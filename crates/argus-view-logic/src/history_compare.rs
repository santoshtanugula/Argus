//! What became of the processes between two recorded moments, for the history
//! page's side-by-side list.
//!
//! A record keeps the busiest processes only (unless all active ones are
//! recorded), so one missing from it may still have been running. What
//! tells more is used where there is any: the time a process was created,
//! and whether it runs now.
use argus_core::history::{FrameProcess, HistoryComparison, TableProcess};
use std::collections::{HashMap, HashSet};

/// What became of a process between the two moments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fate {
    /// Started after the first moment, and still there at the second.
    Started,
    /// Started after the first moment, and no longer recorded at the second.
    Passed,
    /// Recorded at the first moment only, and not running now: it ended, or
    /// was no longer busy enough to be recorded.
    Gone,
    /// There at both moments.
    Kept,
}

impl Fate {
    pub const ALL: [Fate; 4] = [Fate::Started, Fate::Passed, Fate::Gone, Fate::Kept];

    pub const fn key(self) -> &'static str {
        match self {
            Fate::Started => "started",
            Fate::Passed => "passed",
            Fate::Gone => "gone",
            Fate::Kept => "kept",
        }
    }
}

/// A process of the comparison, with what was recorded of it.
#[derive(Clone, Copy, Debug)]
pub struct Compared<'a> {
    pub fate: Fate,
    /// Its readings at the first moment.
    pub before: Option<&'a FrameProcess>,
    /// Its readings at the second moment.
    pub after: Option<&'a FrameProcess>,
    /// What the range recorded of one that neither moment holds.
    pub between: Option<&'a TableProcess>,
}

impl<'a> Compared<'a> {
    fn frame(&self) -> Option<&'a FrameProcess> {
        self.after.or(self.before)
    }

    pub fn name(&self) -> &'a str {
        self.frame()
            .map(|p| p.name.as_str())
            .or(self.between.map(|p| p.name.as_str()))
            .unwrap_or_default()
    }

    pub fn pid(&self) -> u32 {
        self.frame()
            .map(|p| p.pid)
            .or(self.between.map(|p| p.pid))
            .unwrap_or_default()
    }

    pub fn create_time(&self) -> Option<i64> {
        self.frame()
            .and_then(|p| p.create_time)
            .or(self.between.and_then(|p| p.create_time))
    }

    /// Its reading in the list's column `key`; none where it is not known.
    pub fn reading(&self, key: &str) -> Option<f64> {
        let mem = |p: &FrameProcess| p.mem as f64;
        let cpu = |p: &FrameProcess| f64::from(p.cpu);
        match key {
            "memBefore" => self.before.map(mem),
            "memAfter" => self.after.map(mem),
            "memChange" => self.change(mem),
            "cpuBefore" => self.before.map(cpu),
            "cpuAfter" => self.after.map(cpu),
            "cpuChange" => self.change(cpu),
            "started" => self.create_time().map(|at| at as f64),
            // The others' is that of the whole range, which was not read.
            "seen" => self.between.map(|p| p.seen as f64),
            _ => None,
        }
        .filter(|value| value.is_finite())
    }

    /// The second reading less the first. One that started in between had
    /// none before; where only one of the two is recorded, it is not known.
    fn change(&self, reading: impl Fn(&FrameProcess) -> f64) -> Option<f64> {
        let after = reading(self.after?);
        match self.before {
            Some(before) => Some(after - reading(before)),
            None => (self.fate == Fate::Started).then_some(after),
        }
    }
}

/// Tells the processes of `comparison` apart by what became of them.
/// `running` says whether the process with a PID and a creation time runs now.
pub fn compare(
    comparison: &HistoryComparison,
    running: impl Fn(u32, i64) -> bool,
) -> Vec<Compared<'_>> {
    let (Some(before), Some(after)) = (&comparison.before, &comparison.after) else {
        return Vec::new();
    };
    fn identity(p: &FrameProcess) -> (u32, Option<i64>, &str) {
        (p.pid, p.create_time, p.name.as_str())
    }
    let runs = |pid: u32, created: Option<i64>| created.is_some_and(|at| running(pid, at));
    let later: HashMap<_, _> = after.processes.iter().map(|p| (identity(p), p)).collect();
    let mut known = HashSet::with_capacity(before.processes.len());
    let mut list = Vec::with_capacity(before.processes.len() + comparison.between.len());
    for process in &before.processes {
        known.insert(identity(process));
        let after = later.get(&identity(process)).copied();
        // Running now, it was running at the second moment too.
        let kept = after.is_some() || runs(process.pid, process.create_time);
        list.push(Compared {
            fate: if kept { Fate::Kept } else { Fate::Gone },
            before: Some(process),
            after,
            between: None,
        });
    }
    for process in &after.processes {
        if known.contains(&identity(process)) {
            continue;
        }
        let started = process.create_time.is_some_and(|at| at > before.ts);
        list.push(Compared {
            fate: if started { Fate::Started } else { Fate::Kept },
            before: None,
            after: Some(process),
            between: None,
        });
    }
    for process in &comparison.between {
        let kept = runs(process.pid, process.create_time);
        list.push(Compared {
            fate: if kept { Fate::Started } else { Fate::Passed },
            before: None,
            after: None,
            between: Some(process),
        });
    }
    list
}

/// Rows as text a spreadsheet takes by pasting: cells apart by tabs. Tabs
/// and line breaks within a cell become spaces, and one that would start a
/// formula there gets a leading apostrophe, unless it is a number.
pub fn tab_separated<'a>(rows: impl IntoIterator<Item = Vec<&'a str>>) -> String {
    let mut text = String::new();
    for row in rows {
        for (index, cell) in row.into_iter().enumerate() {
            if index > 0 {
                text.push('\t');
            }
            let cell = cell.trim();
            let signed = cell
                .strip_prefix(['+', '-'])
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
            if cell.starts_with(['=', '+', '-', '@']) && !signed {
                text.push('\'');
            }
            text.extend(cell.chars().map(|c| if c.is_control() { ' ' } else { c }));
        }
        text.push_str("\r\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::history::HistoryFrame;

    const FIRST: i64 = 1_000_000;

    fn process(name: &str, pid: u32, created: Option<i64>, mem: u64) -> FrameProcess {
        serde_json::from_value(serde_json::json!({
            "name": name, "pid": pid, "createTime": created, "mem": mem, "cpu": 2.0,
        }))
        .unwrap()
    }

    fn frame(ts: i64, processes: Vec<FrameProcess>) -> Option<HistoryFrame> {
        Some(HistoryFrame {
            ts,
            span: 5000,
            processes,
            ..HistoryFrame::default()
        })
    }

    fn fates(comparison: &HistoryComparison, now: &[u32]) -> Vec<(u32, Fate)> {
        let mut told: Vec<_> = compare(comparison, |pid, _| now.contains(&pid))
            .iter()
            .map(|p| (p.pid(), p.fate))
            .collect();
        told.sort_unstable_by_key(|(pid, _)| *pid);
        told
    }

    #[test]
    fn what_became_of_each_process_is_told_by_more_than_its_absence() {
        let old = Some(FIRST - 500);
        let comparison = HistoryComparison {
            before: frame(
                FIRST,
                vec![
                    process("both.exe", 1, old, 10),
                    process("ended.exe", 2, old, 10),
                    process("quiet.exe", 3, old, 10),
                ],
            ),
            after: frame(
                FIRST + 60_000,
                vec![
                    process("both.exe", 1, old, 30),
                    process("new.exe", 4, Some(FIRST + 9000), 7),
                    process("woke.exe", 5, old, 7),
                    // The PID of one that ended, given to another.
                    process("ended.exe", 2, Some(FIRST + 5000), 7),
                ],
            ),
            between: vec![
                TableProcess {
                    name: "brief.exe".into(),
                    pid: 6,
                    create_time: Some(FIRST + 9000),
                    seen: 10_000,
                    ..TableProcess::default()
                },
                TableProcess {
                    name: "idle.exe".into(),
                    pid: 7,
                    create_time: Some(FIRST + 9000),
                    ..TableProcess::default()
                },
            ],
        };
        let mut expected = vec![
            (1, Fate::Kept),
            (2, Fate::Gone),
            (2, Fate::Started),
            // Not recorded at one of the moments, but running at both.
            (3, Fate::Kept),
            (4, Fate::Started),
            (5, Fate::Kept),
            (6, Fate::Passed),
            (7, Fate::Started),
        ];
        assert_eq!(fates(&comparison, &[1, 3, 4, 5, 7]), expected);
        // Not running now, the one that went quiet may have ended.
        expected[3].1 = Fate::Gone;
        expected[7].1 = Fate::Passed;
        assert_eq!(fates(&comparison, &[]), expected);
    }

    #[test]
    fn a_change_is_told_only_where_both_readings_are_known() {
        let old = Some(FIRST - 500);
        let comparison = HistoryComparison {
            before: frame(
                FIRST,
                vec![process("a", 1, old, 30), process("b", 2, old, 30)],
            ),
            after: frame(
                FIRST + 5000,
                vec![
                    process("a", 1, old, 10),
                    process("c", 3, Some(FIRST + 1), 8),
                    process("d", 4, old, 8),
                ],
            ),
            between: Vec::new(),
        };
        let mut changes: Vec<_> = compare(&comparison, |_, _| false)
            .iter()
            .map(|p| (p.pid(), p.reading("memChange")))
            .collect();
        changes.sort_unstable_by_key(|(pid, _)| *pid);
        assert_eq!(
            changes,
            [(1, Some(-20.)), (2, None), (3, Some(8.)), (4, None)]
        );
    }

    #[test]
    fn one_moment_alone_compares_nothing() {
        let only = HistoryComparison {
            before: frame(FIRST, vec![process("a", 1, None, 1)]),
            ..HistoryComparison::default()
        };
        assert!(compare(&only, |_, _| true).is_empty());
    }

    #[test]
    fn pasted_cells_stay_apart_and_run_no_formula() {
        let text = tab_separated([vec!["a\tb\n", "=1+1", "-20 MB"], vec!["-x", "", "+3"]]);
        assert_eq!(text, "a b\t'=1+1\t-20 MB\r\n'-x\t\t+3\r\n");
    }
}
