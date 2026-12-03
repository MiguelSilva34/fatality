//! Fatality, this fork's name for what the player sees (the program, its
//! window, its folder under `%LOCALAPPDATA%`). Inside, the crates and the
//! `VICTORY_...` switches keep VIctory-Neo's names, so that Neo's later
//! changes merge as they are.
//!
//! Every switch can also be given as `FATALITY_...`: `FATALITY_FPS_LINE=0` is
//! `VICTORY_FPS_LINE=0`, and wins over it when both are set.
//!
//! Fatality is based on VIctory-Neo by KyleS98, itself based on VIctory by
//! Marvisak and its forks (GPL-3.0-or-later, see LICENSE).

use std::ffi::OsString;

/// The name the player sees.
pub const NAME: &str = "Fatality";

/// The folder under `%LOCALAPPDATA%` for settings, logs, caches and saves.
pub const HOME_DIR: &str = "Fatality";

/// The prefix of the switches' second names.
pub const PREFIX: &str = "FATALITY_";

/// The `VICTORY_...` switches that `vars` (an environment) sets by their
/// `FATALITY_...` names, with their values, sorted by name.
pub fn mapped(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Vec<(String, OsString)> {
    let mut out: Vec<(String, OsString)> = vars
        .into_iter()
        .filter_map(|(k, v)| {
            let k = k.into_string().ok()?;
            let rest = k.strip_prefix(PREFIX)?;
            (!rest.is_empty()).then(|| (format!("VICTORY_{rest}"), v))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// This process's `FATALITY_...` switches as `VICTORY_...` ones.
pub fn overrides() -> Vec<(String, OsString)> {
    mapped(std::env::vars_os())
}

/// Sets `VICTORY_X` for every `FATALITY_X` of this process (which wins).
///
/// # Safety
///
/// Changes the environment: call it before any other thread runs.
pub unsafe fn apply_env() {
    for (k, v) in overrides() {
        // SAFETY: the caller's promise: no other thread reads the environment yet.
        unsafe { std::env::set_var(k, v) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fatality_switches_name_victory_ones() {
        let env = [
            ("FATALITY_FPS_LINE", "0"),
            ("VICTORY_FPS_LINE", "1"),
            ("FATALITY_", "x"),
            ("PATH", "c:\\"),
            ("FATALITY_FREEROAM", "1"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        assert_eq!(
            mapped(env),
            vec![
                ("VICTORY_FPS_LINE".to_owned(), OsString::from("0")),
                ("VICTORY_FREEROAM".to_owned(), OsString::from("1")),
            ]
        );
    }
}
