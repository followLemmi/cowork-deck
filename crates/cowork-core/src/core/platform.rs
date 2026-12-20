//! What kind of machine this is.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostPlatform {
    /// "macos" | "windows" | "linux"
    pub os: String,
    /// The distribution's `ID` from `/etc/os-release`; `None` on macOS and Windows.
    pub distro: Option<String>,
    /// Whether this platform lets the app say where a window goes.
    ///
    /// False on Wayland, where `set_position` returns `Ok` and silently does
    /// nothing. The tear-out gesture is built on putting the new window under
    /// the cursor, so it is not offered where that cannot work — the plain
    /// trigger does the same job and reads as the way to do it, rather than as
    /// the fallback beside a gesture that looks broken.
    #[serde(rename = "placesWindows")]
    pub places_windows: bool,
}

/// Read `ID=` out of `/etc/os-release`. The value may legitimately be quoted.
pub fn parse_os_release_id(contents: &str) -> Option<String> {
    contents.lines().find_map(|l| {
        l.strip_prefix("ID=")
            .map(|v| v.trim().trim_matches('"').to_string())
            .filter(|v| !v.is_empty())
    })
}

/// Report facts about the OS, and nothing more. The install command's text is
/// composed on the front end, so the whole platform matrix is covered by one set
/// of tests rather than two in two languages.
pub fn host_platform() -> HostPlatform {
    let os = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    };
    let distro = if os == "linux" {
        std::fs::read_to_string("/etc/os-release").ok().as_deref().and_then(parse_os_release_id)
    } else {
        None
    };
    // Whether this platform lets an app say where a window goes.
    //
    // `set_position` compiles and returns `Ok` on Wayland and silently does
    // nothing: the compositor owns placement. The tear-out gesture is built on
    // putting the new window under the cursor, so on Wayland it cannot work at
    // all — and a gesture that half-works is worse than one that is not offered,
    // because the plain trigger is right there and reads as broken beside it.
    //
    // Named for the capability rather than the display server, because that is
    // what the caller needs to know and it stays true if another platform ever
    // makes the same choice.
    let places_windows = !(os == "linux"
        && std::env::var("XDG_SESSION_TYPE")
            .map(|t| t.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false));
    HostPlatform { os: os.to_string(), distro, places_windows }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_distro_id_is_taken_from_os_release() {
        let sample = "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\nVERSION_ID=\"24.04\"\n";
        assert_eq!(parse_os_release_id(sample).as_deref(), Some("ubuntu"));
        assert_eq!(parse_os_release_id("ID=fedora\n").as_deref(), Some("fedora"));
        assert_eq!(parse_os_release_id("ID=\"opensuse-tumbleweed\"\n").as_deref(), Some("opensuse-tumbleweed"));
        assert_eq!(parse_os_release_id("NAME=\"Weird\"\n"), None);
        assert_eq!(parse_os_release_id(""), None);
        // `ID_LIKE` must not win: `strip_prefix("ID=")` does not match it.
        assert_eq!(parse_os_release_id("ID_LIKE=debian\nID=pop\n").as_deref(), Some("pop"));
    }
}
