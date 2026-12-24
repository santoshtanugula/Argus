//! The two ends of a range side by side: the processes recorded at its first
//! and at its last frame, and those started in between that neither frame holds.
//!
//! A frame keeps the busiest processes only (unless all active ones are
//! recorded), so a process missing from one need not have ended: whether it
//! started after the first frame is told by its creation time, not by its
//! absence there.
use super::*;
use crate::history::reading::nearest_frame;
use crate::history::table::{list, query_range};

/// The longest a frame covers: a merged minute.
const LONGEST_FRAME: i64 = 60_000;

#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HistoryComparison {
    /// The first frame recorded in the range; none when nothing is.
    pub before: Option<HistoryFrame>,
    /// The last frame recorded in the range; none when it is also the first.
    pub after: Option<HistoryFrame>,
    /// The processes started after the first frame began and recorded in the
    /// range, but in neither of the two frames: busiest first.
    pub between: Vec<TableProcess>,
}

/// Compares the first and the last frame recorded from `from` to `to`.
pub fn compare(dir: &Path, from: i64, to: i64) -> HistoryComparison {
    let _read = maintenance::PUBLICATION
        .read()
        .unwrap_or_else(|e| e.into_inner());
    let Some(mut query) = query_range(dir, from, to, "cpu", 0) else {
        return HistoryComparison::default();
    };
    let totals = || query.rows.iter().map(|(_, row)| &row.totals);
    let (Some(first), Some(last)) = (
        totals().map(|t| t.first).min(),
        totals().map(|t| t.last).max(),
    ) else {
        return HistoryComparison::default();
    };
    // The last frame starting by the first record, which a frame that began
    // before the range may cover, and by the last.
    let frame_by = |ts: i64| nearest_frame(dir, ts.saturating_sub(LONGEST_FRAME), ts, ts);
    let before = frame_by(first);
    let after = frame_by(last - 1)
        .filter(|after| before.as_ref().is_none_or(|before| before.ts < after.ts));
    let start = before.as_ref().map_or(first, |frame| frame.ts);
    query.rows.retain(|(id, _)| {
        id.created > start
            && !before
                .iter()
                .chain(&after)
                .flat_map(|frame| &frame.processes)
                .any(|p| p.pid == id.pid && p.create_time == Some(id.created))
    });
    HistoryComparison {
        before,
        between: list(query, 0, TableSort::Cpu).processes,
        after,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{proc, snapshot, temp_dir};
    use crate::identity::ProcessBirthMs;

    const BASE: i64 = 20_737 * DAY_MS;

    fn born(pid: u32, name: &str, created: i64) -> crate::ProcessRow {
        let mut row = proc(pid, name, 5., 8192);
        row.create_time = ProcessBirthMs::from_raw(created);
        row
    }

    /// Twelve frames: `stays` in all of them, `ends` in the first four,
    /// `starts` from the ninth on, `passes` in the sixth and seventh.
    fn recorded(dir: &Path) {
        let mut recorder = HistoryRecorder::new(dir.to_owned());
        for i in 0..12 {
            let mut rows = vec![born(1, "stays.exe", BASE - 60_000)];
            if i < 4 {
                rows.push(born(2, "ends.exe", BASE - 60_000));
            }
            if i >= 8 {
                rows.push(born(3, "starts.exe", BASE + 40_000));
            }
            if (5..7).contains(&i) {
                rows.push(born(4, "passes.exe", BASE + 25_000));
            }
            recorder.record(&snapshot(BASE + i * 5000, 1., rows));
        }
    }

    fn names(frame: Option<&HistoryFrame>) -> Vec<&str> {
        let mut names: Vec<&str> = frame
            .iter()
            .flat_map(|frame| &frame.processes)
            .map(|p| p.name.as_str())
            .collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn the_ends_of_a_range_are_its_first_and_last_records() {
        let dir = temp_dir("compare");
        recorded(&dir);
        // Asked well beyond what is recorded.
        let ends = compare(&dir, BASE - 600_000, BASE + 600_000);
        let (before, after) = (ends.before.as_ref(), ends.after.as_ref());
        assert_eq!(before.unwrap().ts, BASE);
        assert_eq!(names(before), ["ends.exe", "stays.exe"]);
        assert_eq!(names(after), ["starts.exe", "stays.exe"]);
        assert!(after.unwrap().ts >= BASE + 50_000);
        // Started and gone again: in neither of the two frames.
        let passed: Vec<_> = ends.between.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(passed, ["passes.exe"]);
        assert!(ends.between[0].last <= BASE + 40_000);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_range_with_one_frame_has_no_second_end() {
        let dir = temp_dir("compare-one");
        recorded(&dir);
        let ends = compare(&dir, BASE + 5000, BASE + 10_000);
        assert!(ends.before.is_some());
        assert!(ends.after.is_none());
        assert!(ends.between.is_empty());
        let nothing = compare(&dir, BASE - 60_000, BASE - 30_000);
        assert!(nothing.before.is_none() && nothing.after.is_none());
        let backwards = compare(&dir, BASE + 10_000, BASE);
        assert!(backwards.before.is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}
