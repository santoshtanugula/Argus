//! The graphics card each program should use, as Windows keeps it for its
//! own page (**Settings → System → Display → Graphics**): one string value
//! per program under `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`,
//! named by the executable's path, or by `Family!AppId` for a packaged app.
//! The value is a list of `Name=Data;` fields. `GpuPreference` tells the kind
//! of card and `SpecificAdapter` one card; the others (`AutoHDREnable`,
//! `SwapEffectUpgradeEnable` and more) belong to other options of that page
//! and are never touched. A program reads its value as it starts.

#![cfg_attr(not(windows), allow(dead_code))]

use serde::{Deserialize, Serialize};

const PREFERENCE: &str = "GpuPreference";
const ADAPTER: &str = "SpecificAdapter";
/// Set in `GpuPreference` where `SpecificAdapter` names the card.
const SPECIFIC: u32 = 0x4000_0000;

/// Which graphics card a program should use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuChoice {
    /// Windows decides, as for a program without a preference.
    Automatic,
    PowerSaving,
    HighPerformance,
    /// One card, by its `adapter_key`.
    Adapter(String),
    /// A preference this version cannot read. Never written.
    Other,
}

/// A program's recorded choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramGpu {
    pub program: String,
    pub choice: GpuChoice,
}

/// The current user's choices.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GpuPreferences {
    /// Whether this Windows lets a program use one named card (Windows 11).
    pub specific: bool,
    pub programs: Vec<ProgramGpu>,
}

impl GpuPreferences {
    /// The choice for `program`; Windows decides where none is recorded.
    /// Registry value names, like paths, do not tell cases apart.
    pub fn choice(&self, program: &str) -> &GpuChoice {
        let program = program.to_lowercase();
        self.programs
            .iter()
            .find(|entry| entry.program.to_lowercase() == program)
            .map_or(&GpuChoice::Automatic, |entry| &entry.choice)
    }
}

/// How `SpecificAdapter` names a PCI graphics card: its vendor, device and
/// subsystem in hexadecimal without leading zeros, from its device instance
/// ID (`PCI\VEN_10DE&DEV_28E0&SUBSYS_…`). Two cards of the same model share
/// a key. `None` for an adapter that is no PCI device.
pub(crate) fn adapter_key(instance: &str) -> Option<String> {
    let instance = instance.to_ascii_uppercase();
    let ids = instance.strip_prefix(r"PCI\")?.split('\\').next()?;
    let id = |name: &str| {
        ids.split('&')
            .find_map(|part| part.strip_prefix(name))
            .and_then(|id| u32::from_str_radix(id, 16).ok())
    };
    Some(key(id("VEN_")?, id("DEV_")?, id("SUBSYS_")?))
}

fn key(vendor: u32, device: u32, subsystem: u32) -> String {
    format!("{vendor:X}&{device:X}&{subsystem:X}")
}

/// `text` as `key` writes it, however its digits are padded or cased.
fn normal_key(text: &str) -> Option<String> {
    let mut ids = text
        .split('&')
        .map(|id| u32::from_str_radix(id.trim(), 16).ok());
    let key = key(ids.next()??, ids.next()??, ids.next()??);
    ids.next().is_none().then_some(key)
}

fn fields(value: &str) -> impl Iterator<Item = &str> {
    value.split(';').filter(|field| !field.trim().is_empty())
}

/// The data of the field `name`, if `field` is one.
fn data<'a>(field: &'a str, name: &str) -> Option<&'a str> {
    let (known, data) = field.split_once('=')?;
    known
        .trim()
        .eq_ignore_ascii_case(name)
        .then_some(data.trim())
}

/// The choice a program's value records; `None` when it is about other
/// options only.
fn parse(value: &str) -> Option<GpuChoice> {
    let find = |name| fields(value).find_map(|field| data(field, name));
    let preference = find(PREFERENCE)?;
    Some(match preference.parse::<u32>() {
        Ok(0) => GpuChoice::Automatic,
        Ok(1) => GpuChoice::PowerSaving,
        Ok(2) => GpuChoice::HighPerformance,
        Ok(SPECIFIC) => find(ADAPTER)
            .and_then(normal_key)
            .map_or(GpuChoice::Other, GpuChoice::Adapter),
        _ => GpuChoice::Other,
    })
}

/// `value` with `choice` in place of the one it holds, and its other fields
/// as they were. Empty when nothing is left to record; `None` for a choice
/// that cannot be written.
fn with_choice(value: &str, choice: &GpuChoice) -> Option<String> {
    let mut changed = match choice {
        GpuChoice::Automatic => String::new(),
        GpuChoice::PowerSaving => format!("{PREFERENCE}=1;"),
        GpuChoice::HighPerformance => format!("{PREFERENCE}=2;"),
        GpuChoice::Adapter(key) => {
            format!("{ADAPTER}={};{PREFERENCE}={SPECIFIC};", normal_key(key)?)
        }
        GpuChoice::Other => return None,
    };
    for field in fields(value) {
        if data(field, PREFERENCE).is_none() && data(field, ADAPTER).is_none() {
            changed.push_str(field);
            changed.push(';');
        }
    }
    Some(changed)
}

#[cfg(windows)]
mod native {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    use super::{GpuChoice, GpuPreferences, ProgramGpu, parse, with_choice};
    use crate::actions::ActionError;
    use crate::util::{from_wide, wide};

    const KEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
    /// Windows 11's first build.
    const SPECIFIC_CARDS: u32 = 22000;
    /// The longest name a registry value can have, and its NUL.
    const NAME: usize = 16384;
    /// Far beyond any value Windows writes here.
    const DATA: usize = 4096;

    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    pub fn read() -> GpuPreferences {
        GpuPreferences {
            specific: crate::nt::windows_build().is_some_and(|build| build >= SPECIFIC_CARDS),
            programs: programs(KEY).unwrap_or_else(|error| {
                crate::diagnostics::windows_failure("GPU preferences read", &error);
                Vec::new()
            }),
        }
    }

    /// Records `choice` for each of `programs`.
    pub fn set(programs: &[String], choice: &GpuChoice) -> Result<(), ActionError> {
        set_in(KEY, programs, choice)
    }

    pub(super) fn programs(path: &str) -> windows::core::Result<Vec<ProgramGpu>> {
        let path = wide(path);
        let mut raw = HKEY::default();
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                KEY_QUERY_VALUE,
                &mut raw,
            )
        };
        // No program has had a preference yet.
        if opened == ERROR_FILE_NOT_FOUND {
            return Ok(Vec::new());
        }
        opened.ok()?;
        let key = Key(raw);
        let mut programs = Vec::new();
        let mut name = vec![0u16; NAME];
        let mut value = vec![0u16; DATA / 2];
        for index in 0.. {
            let mut name_len = name.len() as u32;
            let mut size = DATA as u32;
            let mut kind = 0u32;
            let status = unsafe {
                RegEnumValueW(
                    key.0,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut kind),
                    Some(value.as_mut_ptr().cast()),
                    Some(&mut size),
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            if status == ERROR_MORE_DATA {
                continue;
            }
            status.ok()?;
            if kind != REG_SZ.0 {
                continue;
            }
            // `DirectXUserGlobalSettings` holds no GPU field, so it never
            // passes for a program.
            if let Some(choice) = parse(&from_wide(&value[..size as usize / 2])) {
                programs.push(ProgramGpu {
                    program: from_wide(&name[..name_len as usize]),
                    choice,
                });
            }
        }
        Ok(programs)
    }

    pub(super) fn set_in(
        path: &str,
        programs: &[String],
        choice: &GpuChoice,
    ) -> Result<(), ActionError> {
        let path = wide(path);
        let mut raw = HKEY::default();
        unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                None,
                &mut raw,
                None,
            )
        }
        .ok()?;
        let key = Key(raw);
        for program in programs {
            // An unnamed value is the key's default, no program's.
            if program.is_empty() {
                return Err(ActionError::NotFound);
            }
            let name = wide(program);
            let old = text(&key, &name)?;
            let new = with_choice(old.as_deref().unwrap_or_default(), choice)
                .ok_or(ActionError::Refused)?;
            if new.is_empty() {
                if old.is_some() {
                    unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) }.ok()?;
                }
            } else if old.as_deref() != Some(new.as_str()) {
                let data: Vec<u8> = wide(&new).into_iter().flat_map(u16::to_le_bytes).collect();
                unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&data)) }
                    .ok()?;
            }
        }
        Ok(())
    }

    /// The text of a value; `None` when there is none. A value that holds no
    /// text, or more than Windows writes here, is refused, not replaced.
    fn text(key: &Key, name: &[u16]) -> Result<Option<String>, ActionError> {
        let mut value = vec![0u16; DATA / 2];
        let mut size = DATA as u32;
        let mut kind = Default::default();
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(value.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        status.ok()?;
        if kind != REG_SZ {
            return Err(ActionError::Failed);
        }
        Ok(Some(from_wide(&value[..size as usize / 2])))
    }
}
#[cfg(windows)]
pub use native::{read, set};

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: &str = "10DE&28E0&88A81043";

    #[test]
    fn a_card_is_named_by_its_pci_ids() {
        assert_eq!(
            adapter_key(r"PCI\VEN_10DE&DEV_28E0&SUBSYS_88A81043&REV_A1\4&1A2B3C4D&0&0008")
                .as_deref(),
            Some(CARD)
        );
        assert_eq!(
            adapter_key(r"PCI\VEN_1002&DEV_73EF&SUBSYS_00001EFE&REV_C1\0").as_deref(),
            Some("1002&73EF&1EFE")
        );
        // A virtual adapter, and a card without a subsystem.
        assert_eq!(adapter_key(r"ROOT\DISPLAY\0000"), None);
        assert_eq!(adapter_key(r"PCI\VEN_10DE&DEV_28E0\0"), None);
    }

    #[test]
    fn values_windows_writes_are_read() {
        for (value, choice) in [
            ("GpuPreference=0;", Some(GpuChoice::Automatic)),
            ("GpuPreference=1;", Some(GpuChoice::PowerSaving)),
            (
                "AutoHDREnable=1;gpupreference = 2",
                Some(GpuChoice::HighPerformance),
            ),
            (
                "SpecificAdapter=10de&28E0&88A81043;GpuPreference=1073741824;",
                Some(GpuChoice::Adapter(CARD.into())),
            ),
            (
                "SpecificAdapter=1002&73EF&00001EFE;GpuPreference=1073741824;",
                Some(GpuChoice::Adapter("1002&73EF&1EFE".into())),
            ),
            // The kind of card holds, whatever card was named before.
            (
                "SpecificAdapter=10DE&28E0&88A81043;GpuPreference=2;",
                Some(GpuChoice::HighPerformance),
            ),
            ("GpuPreference=1073741824;", Some(GpuChoice::Other)),
            (
                "SpecificAdapter=10DE&28E0;GpuPreference=1073741824;",
                Some(GpuChoice::Other),
            ),
            ("GpuPreference=7;", Some(GpuChoice::Other)),
            ("AutoHDREnable=1;SwapEffectUpgradeEnable=1;", None),
            ("VRROptimizeEnable=0;", None),
            ("", None),
        ] {
            assert_eq!(parse(value), choice, "{value}");
        }
    }

    #[test]
    fn a_choice_replaces_only_the_gpu_fields() {
        let card = GpuChoice::Adapter(CARD.into());
        for (value, choice, expected) in [
            ("", &GpuChoice::PowerSaving, "GpuPreference=1;"),
            (
                "GpuPreference=2;AutoHDREnable=1;",
                &card,
                "SpecificAdapter=10DE&28E0&88A81043;GpuPreference=1073741824;AutoHDREnable=1;",
            ),
            (
                "SwapEffectUpgradeEnable=1;SpecificAdapter=10DE&28E0&88A81043;GpuPreference=1073741824;Unknown",
                &GpuChoice::HighPerformance,
                "GpuPreference=2;SwapEffectUpgradeEnable=1;Unknown;",
            ),
            (
                "SpecificAdapter=10DE&28E0&88A81043;GpuPreference=1073741824;AutoHDREnable=1;",
                &GpuChoice::Automatic,
                "AutoHDREnable=1;",
            ),
            ("GpuPreference=2;", &GpuChoice::Automatic, ""),
        ] {
            assert_eq!(
                with_choice(value, choice).as_deref(),
                Some(expected),
                "{value}"
            );
        }
        assert_eq!(with_choice("", &GpuChoice::Other), None);
        assert_eq!(with_choice("", &GpuChoice::Adapter("x;y=1".into())), None);
    }

    #[test]
    fn a_program_is_found_whatever_its_case() {
        let preferences = GpuPreferences {
            specific: true,
            programs: vec![ProgramGpu {
                program: r"C:\Program Files\Contoso\Übung.exe".into(),
                choice: GpuChoice::PowerSaving,
            }],
        };
        assert_eq!(
            preferences.choice(r"c:\program files\contoso\übung.EXE"),
            &GpuChoice::PowerSaving
        );
        assert_eq!(
            preferences.choice(r"C:\Program Files\Contoso\Other.exe"),
            &GpuChoice::Automatic
        );
    }

    /// Against a key of the test's own, never the user's choices.
    #[cfg(windows)]
    #[test]
    fn choices_are_kept_in_the_registry() {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
        use windows::core::PCWSTR;

        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let path = crate::util::wide(&self.0);
                unsafe {
                    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()));
                }
            }
        }
        let key = Cleanup(format!(
            r"Software\ArgusGpuPreferenceTest-{}",
            std::process::id()
        ));
        let choices = || native::programs(&key.0).unwrap();
        assert_eq!(choices(), []);

        let programs = [
            r"C:\Contoso\App.exe".to_owned(),
            "Contoso.App_8wekyb3d8bbwe!App".to_owned(),
        ];
        let card = GpuChoice::Adapter(CARD.into());
        native::set_in(&key.0, &programs, &card).unwrap();
        assert_eq!(
            choices(),
            programs.clone().map(|program| ProgramGpu {
                program,
                choice: card.clone()
            })
        );
        // Another case names the same program.
        let same = [r"c:\contoso\APP.exe".to_owned()];
        native::set_in(&key.0, &same, &GpuChoice::PowerSaving).unwrap();
        assert_eq!(choices().len(), 2);
        assert_eq!(choices()[0].choice, GpuChoice::PowerSaving);

        native::set_in(&key.0, &programs, &GpuChoice::Automatic).unwrap();
        // Done twice: there is nothing left to delete.
        native::set_in(&key.0, &programs, &GpuChoice::Automatic).unwrap();
        assert_eq!(choices(), []);
        assert!(native::set_in(&key.0, &[String::new()], &card).is_err());
    }
}
