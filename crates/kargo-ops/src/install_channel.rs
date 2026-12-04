//! Which package manager, if any, owns the running binary.
//!
//! `self update` replaces that file in place. A channel with a package manager
//! behind it put the file there and records which version it put there, so
//! replacing it leaves the record and the binary disagreeing until the next
//! install reverts it.

use std::path::Path;

/// The variable a launcher sets to name the channel it belongs to.
///
/// The npm launcher sets it, because a binary inside a platform package sits
/// where a hand-placed one could equally sit.
pub const INSTALLED_BY: &str = "KARGO_INSTALLED_BY";

/// A package manager that owns the Kargo binary.
#[derive(Debug)]
pub struct Owner {
    /// How to name it to a user, and the value [`INSTALLED_BY`] carries for it.
    pub name: &'static str,
    /// The command that updates Kargo installed this way.
    pub update: &'static str,
}

const CHANNELS: &[Owner] = &[
    Owner {
        name: "npm",
        update: "npm i -g @kargobuild/kargo@latest",
    },
    Owner {
        name: "Homebrew",
        update: "brew upgrade kargo",
    },
    Owner {
        name: "Scoop",
        update: "scoop update kargo",
    },
    Owner {
        name: "Snap",
        update: "sudo snap refresh kargo",
    },
    Owner {
        name: "Chocolatey",
        update: "choco upgrade kargo",
    },
    Owner {
        name: "winget",
        update: "winget upgrade KargoBuild.Kargo",
    },
];

/// The package manager that owns the running binary, or `None` when nothing
/// claims it.
///
/// A declaration wins over the path: a launcher that sets [`INSTALLED_BY`]
/// knows which channel it is, where the path can only be read for signs of one.
pub fn owner() -> Option<&'static Owner> {
    std::env::var(INSTALLED_BY)
        .ok()
        .and_then(|declared| named(declared.trim()))
        .or_else(from_exe)
}

fn from_exe() -> Option<&'static Owner> {
    let exe = std::env::current_exe().ok()?;
    // Homebrew's `bin/kargo` is a symlink into the Cellar, and the Cellar is the
    // part of the path that identifies the channel.
    from_path(&std::fs::canonicalize(&exe).unwrap_or(exe))
}

fn named(declared: &str) -> Option<&'static Owner> {
    CHANNELS
        .iter()
        .find(|channel| channel.name.eq_ignore_ascii_case(declared))
}

// Each channel installs to a directory no other channel and no hand-placed
// binary shares; for Snap that is the mount at the root, since `~/snap/<name>`
// is a snap's own data directory. The AUR package installs to /usr/bin, where a
// hand-placed binary is indistinguishable, so it is not guessed at.
fn from_path(exe: &Path) -> Option<&'static Owner> {
    let parts: Vec<String> = exe
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    let under = |dir: &str| parts.iter().any(|part| part == dir);

    if under("cellar") {
        named("Homebrew")
    } else if under("scoop") && under("apps") {
        named("Scoop")
    } else if under("chocolatey") {
        named("Chocolatey")
    } else if under("winget") && under("packages") {
        named("winget")
    } else if exe.starts_with("/snap") {
        named("Snap")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declaration_names_the_command_that_does_work() {
        let owner = named("npm").expect("npm is a channel Kargo publishes to");

        assert_eq!(
            owner.update, "npm i -g @kargobuild/kargo@latest",
            "a refusal is only useful if it names the command to run instead"
        );
    }

    #[test]
    fn a_declaration_is_matched_whatever_its_case() {
        assert!(
            named("HOMEBREW").is_some(),
            "the variable is written by hand as well as by a launcher"
        );
    }

    #[test]
    fn an_unrecognised_declaration_claims_nothing() {
        assert!(named("ansible").is_none(), "only the channels Kargo publishes to count");
        assert!(named("").is_none(), "an unset-looking value is not a declaration");
    }

    #[test]
    fn a_cellar_path_is_homebrew_on_either_platform() {
        for exe in [
            "/opt/homebrew/Cellar/kargo/0.8.0/bin/kargo",
            "/home/linuxbrew/.linuxbrew/Cellar/kargo/0.8.0/bin/kargo",
        ] {
            let owner = from_path(Path::new(exe)).expect("a Cellar path is Homebrew's");
            assert_eq!(owner.name, "Homebrew", "{exe}");
        }
    }

    #[test]
    fn the_windows_channels_are_told_apart_by_their_install_directories() {
        let cases = [
            ("C:/Users/jane/scoop/apps/kargo/current/kargo.exe", "Scoop"),
            ("C:/ProgramData/chocolatey/lib/kargo/tools/kargo.exe", "Chocolatey"),
            (
                "C:/Users/jane/AppData/Local/Microsoft/WinGet/Packages/KargoBuild.Kargo_abc/kargo.exe",
                "winget",
            ),
        ];

        for (exe, expected) in cases {
            let owner = from_path(Path::new(exe)).expect("each of these is a package manager's own directory");
            assert_eq!(owner.name, expected, "{exe}");
        }
    }

    #[test]
    fn a_snap_path_is_snap() {
        let owner = from_path(Path::new("/snap/kargo/42/bin/kargo")).expect("a snap runs from its own mount");

        assert_eq!(owner.name, "Snap");
    }

    #[test]
    fn a_binary_nobody_manages_is_claimed_by_nobody() {
        for exe in [
            "/home/jane/.local/bin/kargo",
            "/usr/local/bin/kargo",
            "/home/jane/src/kargo/target/debug/kargo",
            "C:/Users/jane/AppData/Local/Kargo/kargo.exe",
        ] {
            assert!(
                from_path(Path::new(exe)).is_none(),
                "refusing a hand-placed binary would break the documented install: {exe}"
            );
        }
    }
}
