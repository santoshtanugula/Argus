//! The listed processes as text for a spreadsheet or a file: a row for each
//! name, with its PIDs and the shown columns as the table writes them.
use super::{PreparedCell, PreparedRow, PreparedTable, label};
use argus_view_logic::history_compare::tab_separated;

/// The rows under open headings, below a line with what the table lists
/// (`title`) and one with the columns' names. Two moments compared, each row
/// also tells what became of its processes.
pub(super) fn copied_text(
    title: &str,
    column_names: &[String],
    table: &PreparedTable,
    compared: bool,
) -> String {
    let missing = label("format.missing");
    let separator = label("common.listSeparator");
    let mut head = Vec::new();
    if compared {
        head.push(label("common.status"));
    }
    head.extend([label("common.name"), "PID".to_owned()]);
    head.extend_from_slice(column_names);
    let mut rows = vec![vec![title.to_owned()], head];
    let mut heading = String::new();
    for row in &table.rows {
        match row {
            PreparedRow::Heading { gathered, .. } => heading = gathered.title(),
            PreparedRow::Group {
                name, pids, cells, ..
            } => {
                let mut line = Vec::new();
                if compared {
                    line.push(heading.clone());
                }
                line.extend([name.clone(), pids.join(&separator)]);
                line.extend(cells.iter().map(|PreparedCell { text, .. }| {
                    if *text == missing {
                        String::new()
                    } else {
                        text.to_string()
                    }
                }));
                rows.push(line);
            }
            // Their group's row counts them already.
            PreparedRow::Instance { .. } | PreparedRow::Rest { .. } => {}
        }
    }
    tab_separated(
        rows.iter()
            .map(|row| row.iter().map(String::as_str).collect()),
    )
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::super::super::state::Marked;
    use super::super::compare::Gathered;
    use super::super::{MarkHints, name_marks};
    use super::{PreparedCell, PreparedRow, PreparedTable, copied_text, label};
    use argus_view_logic::history_compare::Fate;

    fn cell(text: String) -> PreparedCell {
        PreparedCell {
            alpha: 0.,
            quiet: false,
            text: text.into(),
        }
    }

    #[test]
    fn a_copied_row_names_its_processes_and_what_became_of_them() {
        crate::catalog::register();
        let group = PreparedRow::Group {
            id: "gone:a.exe".into(),
            name: "a.exe".into(),
            expandable: true,
            expanded: true,
            icon_id: None,
            publisher: None,
            count_badge: None,
            single_pid_badge: None,
            marks: MarkHints::last_seen(Marked::default(), name_marks::Shown::default()),
            single_pid: String::new(),
            pids: ["4".to_owned(), "8".to_owned()].into(),
            target: None,
            cells: vec![cell("12 MB".into()), cell(label("format.missing"))],
        };
        let rest = PreparedRow::Rest {
            label: "rest".into(),
            cells: Vec::new(),
        };
        let heading = PreparedRow::Heading {
            gathered: Gathered::Fate(Fate::Gone),
            count: "1".into(),
            open: true,
            cells: Vec::new(),
        };
        let table = PreparedTable {
            net_missing: false,
            rows: vec![heading, group, rest],
        };
        let columns = ["Before".to_owned(), "After".to_owned()];
        let text = copied_text("title", &columns, &table, true);
        let lines: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(lines[0], ["title"]);
        assert_eq!(lines[1][2..], ["PID", "Before", "After"]);
        let fate = Gathered::Fate(Fate::Gone).title();
        let pids = format!("4{}8", label("common.listSeparator"));
        assert_eq!(lines[2], [fate.as_str(), "a.exe", pids.trim(), "12 MB", ""]);
        assert_eq!(lines.len(), 3);
        // Without a comparison there is nothing that became of them.
        let text = copied_text("title", &columns, &table, false);
        assert!(text.lines().nth(2).unwrap().starts_with("a.exe\t"));
    }
}
