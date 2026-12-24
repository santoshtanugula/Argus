//! What the table takes for a range's two ends side by side: the columns, a
//! process's readings at both, and the headings its rows are gathered under.
use super::super::state::Section;
use super::{Column, Kind, Recorded, column, label};
use crate::frontend::theme::Palette;
use argus_view_logic::history_compare::{Compared, Fate};
use gpui_kit::gpui::Hsla;

pub(super) const COMPARE: [Column; 8] = [
    column("memBefore", "mem", Kind::Bytes, 92., true, true),
    column("memAfter", "mem", Kind::Bytes, 92., true, true),
    column("memChange", "", Kind::BytesChange, 92., true, true),
    column("cpuBefore", "cpu", Kind::Percent, 82., true, true),
    column("cpuAfter", "cpu", Kind::Percent, 82., true, true),
    column("cpuChange", "", Kind::PercentChange, 82., false, true),
    column("started", "", Kind::Time, 128., true, false),
    column("seen", "", Kind::Duration, 96., true, false),
];

impl Recorded for Compared<'_> {
    fn name(&self) -> &str {
        Compared::name(self)
    }

    fn pid(&self) -> u32 {
        Compared::pid(self)
    }

    fn create_time(&self) -> Option<i64> {
        Compared::create_time(self)
    }

    fn reading(&self, key: &str) -> Option<f64> {
        Compared::reading(self, key)
    }

    fn gpu_on(&self, _: &str) -> Option<f64> {
        None
    }
}

/// What a heading of the table gathers: a category of programs, or the
/// processes that one thing became of between the two moments compared.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Gathered {
    Category(Section),
    Fate(Fate),
}

impl Gathered {
    /// Its name among the folded headings (`history.foldedSections`).
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Category(section) => section.key(),
            Self::Fate(fate) => fate.key(),
        }
    }

    pub(super) fn title(self) -> String {
        match self {
            Self::Category(section) => label(&format!("processes.section.{}", section.key())),
            Self::Fate(fate) => label(&format!("history.fate.{}", fate.key())),
        }
    }

    pub(super) fn tone(self, p: &Palette) -> Hsla {
        match self {
            Self::Category(Section::Apps) => p.group_apps,
            Self::Category(Section::Background) => p.group_background,
            Self::Category(Section::Windows) => p.group_windows,
            Self::Fate(Fate::Started) => p.accent,
            Self::Fate(Fate::Passed) => p.io,
            Self::Fate(Fate::Gone) => p.danger,
            Self::Fate(Fate::Kept) => p.group_background,
        }
    }
}

/// What a group's row is known by: its name, which stands under more than
/// one heading while two moments are compared.
pub(super) fn group_id(fate: Option<Fate>, name: &str) -> String {
    match fate {
        Some(fate) => format!("{}:{name}", fate.key()),
        None => name.to_owned(),
    }
}
