//! The per-user CADCraft settings directory (logs, autosave, plotter configurations). The host
//! chooses it ([`set`], possibly to none); without a choice it is the platform's ([`platform`]).

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Mutex;

/// `None`: no choice yet; `Some(None)`: the host chose to have no settings directory.
static CHOSEN: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

/// Obras CAD: the settings folder carries the fork's name (`crates/ui-egui/src/brand.rs`), so it
/// never mixes with a CADCraft installed on the same computer.
pub const FOLDER: &str = "Obras CAD";

/// [`FOLDER`] on Linux and the BSDs, lower case and without a space.
pub const XDG_FOLDER: &str = "obras-cad";

/// The platform's settings directory, with `var` looking up the OS variables: `$XDG_CONFIG_HOME/obras-cad`
/// or `~/.config/obras-cad` on Linux and the BSDs, `~/Library/Application Support/Obras CAD` on
/// macOS, `%APPDATA%\Obras CAD` on Windows. An empty variable counts as unset, so a blank value
/// never means the working directory.
pub fn platform(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |k: &str| var(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        set("HOME").map(|h| h.join("Library/Application Support").join(FOLDER))
    } else if cfg!(windows) {
        set("APPDATA").map(|a| a.join(FOLDER))
    } else {
        // The XDG spec ignores a relative XDG_CONFIG_HOME.
        set("XDG_CONFIG_HOME").filter(|p| p.is_absolute()).or_else(|| set("HOME").map(|h| h.join(".config"))).map(|c| c.join(XDG_FOLDER))
    }
}

/// Use `dir` as the settings directory; `None` means there is none (plotter configurations are
/// neither read nor written).
pub fn set(dir: Option<PathBuf>) {
    if let Ok(mut chosen) = CHOSEN.lock() {
        *chosen = Some(dir);
    }
}

/// The settings directory: the host's choice, else the platform's.
pub fn current() -> Option<PathBuf> {
    match CHOSEN.lock().ok().and_then(|c| c.clone()) {
        Some(choice) => choice,
        None => platform(|k| std::env::var_os(k)),
    }
}

#[cfg(test)]
mod tests {
    use super::platform;
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |k| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| OsString::from(v))
    }

    #[test]
    fn empty_values_are_unset() {
        assert_eq!(platform(env(&[("HOME", ""), ("XDG_CONFIG_HOME", ""), ("APPDATA", "")])), None, "not the working directory");
        assert_eq!(platform(env(&[])), None);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn linux_and_bsd_follow_xdg_config_home() {
        assert_eq!(platform(env(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/home/u")])), Some(PathBuf::from("/x/obras-cad")));
        assert_eq!(platform(env(&[("HOME", "/home/u")])), Some(PathBuf::from("/home/u/.config/obras-cad")));
        // The XDG spec says a relative XDG_CONFIG_HOME is ignored.
        assert_eq!(platform(env(&[("XDG_CONFIG_HOME", "rel"), ("HOME", "/home/u")])), Some(PathBuf::from("/home/u/.config/obras-cad")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_uses_application_support() {
        assert_eq!(platform(env(&[("HOME", "/Users/u")])), Some(PathBuf::from("/Users/u/Library/Application Support/Obras CAD")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_uses_appdata() {
        assert_eq!(
            platform(env(&[("APPDATA", "C:\\Users\\u\\AppData\\Roaming")])),
            Some(PathBuf::from("C:\\Users\\u\\AppData\\Roaming").join("Obras CAD"))
        );
    }
}
