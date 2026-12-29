//! The voices an employee can have on a call. The list is one file, which the screen that picks one reads too.

use super::*;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
pub struct EmployeeVoice {
    /// What an employee's `voice` holds.
    pub id: &'static str,
    /// Its file's name, here and on its publisher's page.
    pub file: &'static str,
    /// The SHA-256 of that file, in hex.
    pub sha256: &'static str,
}

#[derive(Deserialize)]
struct List {
    default: &'static str,
    voices: Vec<EmployeeVoice>,
}

static LIST: LazyLock<List> = LazyLock::new(|| serde_json::from_str(include_str!("../../../src/lib/voices.json")).expect("the list of voices is whole"));

pub fn employee_voices() -> &'static [EmployeeVoice] {
    &LIST.voices
}

fn named(id: &str) -> Option<&'static EmployeeVoice> {
    LIST.voices.iter().find(|v| v.id == id)
}

/// The voice of an employee whose `voice` is `id`: the default when they have none, or one this version does not know.
pub fn employee_voice(id: Option<&str>) -> &'static EmployeeVoice {
    id.and_then(named).or_else(|| named(LIST.default)).expect("the default voice is in the list")
}

/// A voice being saved has to be one there is.
pub fn check_voice(id: Option<&str>) -> Result<()> {
    match id {
        Some(id) if named(id).is_none() => Err(AppError::invalid("that voice is not one of the voices for calls")),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_voice_is_its_own() {
        let voices = employee_voices();
        for part in [|v: &EmployeeVoice| v.id, |v: &EmployeeVoice| v.file, |v: &EmployeeVoice| v.sha256] {
            assert_eq!(voices.iter().map(part).collect::<HashSet<_>>().len(), voices.len());
        }
        assert!(voices.iter().all(|v| v.sha256.len() == 64 && v.file.ends_with(".safetensors") && !v.file.contains('/')));
    }

    #[test]
    fn no_voice_and_one_not_known_are_the_default() {
        assert_eq!(employee_voice(None).id, "reuben");
        assert_eq!(employee_voice(Some("nobody")).id, "reuben");
        assert_eq!(employee_voice(Some("maeve")).id, "maeve");
        assert!(check_voice(None).is_ok() && check_voice(Some("maeve")).is_ok() && check_voice(Some("nobody")).is_err());
    }
}
