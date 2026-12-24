//! The graphics card a program uses from its next start: the submenu that
//! shows and changes what Windows's own graphics page keeps per program.
use argus_core::ProcessRow;
use argus_core::gpu_preference::{GpuChoice, GpuPreferences};
use argus_core::hardware::{GpuInfo, GpuStats};

use super::*;

impl Desktop {
    /// "Preferred GPU" for the programs `members` run, called `name` in the
    /// notice. None on a computer with a single graphics card, where there is
    /// nothing to choose, and until the choices are read.
    pub(in crate::frontend) fn gpu_item(
        &self,
        members: &[&ProcessRow],
        name: &str,
    ) -> Option<MenuItem> {
        let gpus = &self.snapshot.as_deref()?.hardware.gpus;
        item(gpus, self.held.gpu_preferences.get()?, members, name)
    }
}

fn item(
    gpus: &[GpuStats],
    preferences: &GpuPreferences,
    members: &[&ProcessRow],
    name: &str,
) -> Option<MenuItem> {
    let cards = cards(gpus);
    if cards.len() < 2 {
        return None;
    }
    let programs = programs(members);
    let shared = shared_choice(preferences, &programs);
    let choice = |label: String, choice: GpuChoice| {
        let checked = shared == Some(&choice);
        MenuItem::new(
            label.clone(),
            FrontendAction::Invoke(crate::app_command::UiCommand::SetGpuPreference {
                programs: programs.clone(),
                choice,
                name: name.to_owned(),
                card: label,
            }),
        )
        .checked(checked)
    };
    let mut choices = vec![
        choice(
            label("processes.gpuPreference.automatic"),
            GpuChoice::Automatic,
        ),
        choice(
            label("processes.gpuPreference.powerSaving"),
            GpuChoice::PowerSaving,
        ),
        choice(
            label("processes.gpuPreference.highPerformance"),
            GpuChoice::HighPerformance,
        ),
    ];
    // Windows names a card by its model alone: two of the same cannot be told
    // apart, so neither is offered.
    let mut named = cards
        .iter()
        .filter(|(key, _)| cards.iter().filter(|(other, _)| other == key).count() == 1)
        .peekable();
    if preferences.specific && named.peek().is_some() {
        choices.push(MenuItem::separator());
        choices.extend(
            named.map(|&(key, info)| choice(info.name.clone(), GpuChoice::Adapter(key.to_owned()))),
        );
    }
    Some(
        MenuItem::new(
            label("processes.menu.preferredGpu"),
            FrontendAction::CloseOverlay,
        )
        .icon("GpuIcon")
        .disabled(programs.is_empty())
        .submenu(choices),
    )
}

/// The PCI graphics cards, each with the key Windows names it by. Virtual
/// adapters have none.
fn cards(gpus: &[GpuStats]) -> Vec<(&str, &GpuInfo)> {
    gpus.iter()
        .filter_map(|gpu| Some((gpu.info.preference_key.as_deref()?, &*gpu.info)))
        .collect()
}

/// The programs `members` run, each once, as Windows names them: a packaged
/// app by its ID, another program by its path. A process whose path cannot be
/// read is left out.
fn programs(members: &[&ProcessRow]) -> Vec<String> {
    let mut programs: Vec<String> = Vec::new();
    for member in members {
        let program = member.app_id.as_deref().or(member.path.as_deref());
        if let Some(program) = program.filter(|program| !program.is_empty())
            && !programs
                .iter()
                .any(|known| known.eq_ignore_ascii_case(program))
        {
            programs.push(program.to_owned());
        }
    }
    programs
}

/// The choice all of `programs` have in common.
fn shared_choice<'a>(
    preferences: &'a GpuPreferences,
    programs: &[String],
) -> Option<&'a GpuChoice> {
    let mut choices = programs.iter().map(|program| preferences.choice(program));
    let first = choices.next()?;
    choices.all(|choice| choice == first).then_some(first)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use argus_core::ProcessRow;
    use argus_core::gpu_preference::{GpuChoice, GpuPreferences, ProgramGpu};
    use argus_core::hardware::{GpuInfo, GpuStats};

    use super::item;
    use crate::app_command::UiCommand;
    use crate::frontend::{FrontendAction, MenuItem};

    const INTEL: &str = "8086&A788&C1017AA";
    const NVIDIA: &str = "10DE&28E0&C1017AA";

    fn gpu(name: &str, key: Option<&str>) -> GpuStats {
        let mut info = GpuInfo::default();
        info.name = name.into();
        info.preference_key = key.map(Into::into);
        GpuStats {
            info: Arc::new(info),
            ..GpuStats::default()
        }
    }

    fn process(path: Option<&str>, app: Option<&str>) -> ProcessRow {
        ProcessRow {
            path: path.map(Into::into),
            app_id: app.map(Into::into),
            ..ProcessRow::default()
        }
    }

    fn preferences(programs: &[(&str, GpuChoice)]) -> GpuPreferences {
        GpuPreferences {
            specific: true,
            programs: programs
                .iter()
                .map(|(program, choice)| ProgramGpu {
                    program: (*program).into(),
                    choice: choice.clone(),
                })
                .collect(),
        }
    }

    fn hybrid() -> Vec<GpuStats> {
        vec![
            gpu("Intel UHD Graphics", Some(INTEL)),
            gpu("NVIDIA GeForce RTX 4060", Some(NVIDIA)),
        ]
    }

    fn checked(item: &MenuItem) -> Vec<&str> {
        item.children
            .iter()
            .filter(|child| child.checked)
            .map(|child| child.label.as_str())
            .collect()
    }

    #[test]
    fn there_is_a_choice_only_between_two_cards() {
        let app = process(Some(r"C:\Contoso\App.exe"), None);
        let none = preferences(&[]);
        let shown = |gpus: &[GpuStats]| item(gpus, &none, &[&app], "App");
        assert!(shown(&[]).is_none());
        assert!(shown(&hybrid()[..1]).is_none());
        // A remote desktop's adapter is no card.
        assert!(shown(&[hybrid().remove(0), gpu("Virtual", None)]).is_none());
        assert_eq!(shown(&hybrid()).unwrap().children.len(), 6);
        // Two of one model: their kind can be chosen, not one of them.
        let twins = [gpu("A", Some(NVIDIA)), gpu("A", Some(NVIDIA))];
        assert_eq!(shown(&twins).unwrap().children.len(), 3);
        // Windows 10 does not know the choice of one card.
        let old = GpuPreferences::default();
        assert_eq!(
            item(&hybrid(), &old, &[&app], "App")
                .unwrap()
                .children
                .len(),
            3
        );
    }

    #[test]
    fn the_choice_programs_share_is_checked() {
        let app = process(Some(r"C:\Contoso\App.exe"), None);
        let same = process(Some(r"c:\contoso\app.exe"), None);
        let store = process(Some(r"C:\WindowsApps\x\y.exe"), Some("Contoso.App_x!App"));
        let chosen = preferences(&[
            (r"C:\CONTOSO\APP.EXE", GpuChoice::Adapter(NVIDIA.into())),
            ("Contoso.App_x!App", GpuChoice::Adapter(INTEL.into())),
        ]);
        let of = |members: &[&ProcessRow]| item(&hybrid(), &chosen, members, "App").unwrap();
        assert_eq!(checked(&of(&[&app, &same])), ["NVIDIA GeForce RTX 4060"]);
        assert_eq!(checked(&of(&[&store])), ["Intel UHD Graphics"]);
        assert!(checked(&of(&[&app, &store])).is_empty());
        // Each program once.
        let menu = of(&[&app, &same, &store]);
        let FrontendAction::Invoke(UiCommand::SetGpuPreference {
            programs, choice, ..
        }) = &menu.children[2].action
        else {
            panic!("not a choice");
        };
        assert_eq!(programs, &[r"C:\Contoso\App.exe", "Contoso.App_x!App"]);
        assert_eq!(choice, &GpuChoice::HighPerformance);
        // Nothing recorded: Windows decides.
        let other = process(Some(r"C:\Contoso\Other.exe"), None);
        assert_eq!(checked(&of(&[&other])).len(), 1);
        assert!(of(&[&other]).children[0].checked);
        // No path can be read: nothing to record a choice for.
        assert!(of(&[&process(None, None)]).disabled);
    }
}
