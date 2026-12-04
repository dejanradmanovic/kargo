//! Which package manager, if any, owns the running binary.
//!
//! `self update` replaces that file in place. A channel with a package manager
//! behind it put the file there and records which version it put there, so
//! replacing it leaves the record and the binary disagreeing until the next
//! install reverts it.

use std::path::Path;

/// The variable a launcher sets to name the channel it belongs to.
///
/// The npm launcher sets it, for the trees where the platform package is not
/// visible in the path it resolved.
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
/// The path decides wherever it carries a channel's own layout, and a
/// declaration only fills the gap: [`INSTALLED_BY`] is inherited by everything
/// Kargo runs, so it must not relabel a binary a descendant launched instead.
pub fn owner() -> Option<&'static Owner> {
    from_exe().or_else(declared)
}

fn declared() -> Option<&'static Owner> {
    named(std::env::var(INSTALLED_BY).ok()?.trim())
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

// What each channel puts between its own root and the binary, `*` for the
// version. Matched against the end of the path, not searched for within it.
const LAYOUTS: &[(&str, &[&str])] = &[
    ("npm", &["@kargobuild", "kargo-*", "bin"]),
    ("Homebrew", &["cellar", "kargo", "*", "bin"]),
    ("Scoop", &["scoop", "apps", "kargo", "*"]),
    ("Chocolatey", &["chocolatey", "lib", "kargo", "tools"]),
    ("winget", &["winget", "packages", "kargobuild.kargo*"]),
];

// The same tails under a root the user moved, which only the installer's own
// variable can point at.
const RELOCATABLE: &[(&str, &str, &[&str])] = &[
    ("Scoop", "SCOOP", &["apps", "kargo", "*"]),
    ("Scoop", "SCOOP_GLOBAL", &["apps", "kargo", "*"]),
    ("Chocolatey", "ChocolateyInstall", &["lib", "kargo", "tools"]),
];

// `/snap` is a compatibility symlink to the second, which `from_exe`
// canonicalizes to.
const SNAP_MOUNTS: &[&str] = &["/snap", "/var/lib/snapd/snap"];

fn from_path(exe: &Path) -> Option<&'static Owner> {
    if SNAP_MOUNTS.iter().any(|mount| exe.starts_with(mount)) {
        return named("Snap");
    }

    let dirs: Vec<String> = exe
        .parent()?
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
        .collect();

    LAYOUTS
        .iter()
        .find(|(_, layout)| ends_with(&dirs, layout))
        .and_then(|(channel, _)| named(channel))
        .or_else(|| from_root(exe, &dirs, |var| std::env::var(var).ok()))
}

fn from_root(exe: &Path, dirs: &[String], root_of: impl Fn(&str) -> Option<String>) -> Option<&'static Owner> {
    RELOCATABLE
        .iter()
        .find(|(_, var, layout)| ends_with(dirs, layout) && under(exe, root_of(var).as_deref()))
        .and_then(|(channel, ..)| named(channel))
}

fn under(exe: &Path, root: Option<&str>) -> bool {
    root.map(str::trim)
        .filter(|root| !root.is_empty())
        .is_some_and(|root| exe.starts_with(std::fs::canonicalize(root).unwrap_or_else(|_| root.into())))
}

fn ends_with(dirs: &[String], layout: &[&str]) -> bool {
    dirs.len() >= layout.len()
        && dirs[dirs.len() - layout.len()..]
            .iter()
            .zip(layout)
            .all(|(dir, want)| part_matches(dir, want))
}

// A trailing `*` matches the rest of a component, so a bare `*` matches any.
fn part_matches(dir: &str, want: &str) -> bool {
    match want.strip_suffix('*') {
        Some(prefix) => dir.starts_with(prefix),
        None => dir == want,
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
    fn an_npm_platform_package_is_npm_without_the_variable() {
        let exe = "/usr/lib/node_modules/@kargobuild/kargo-linux-x64/bin/kargo";

        let owner = from_path(Path::new(exe)).expect("the platform package names the channel");

        assert_eq!(
            owner.name, "npm",
            "the variable is inherited by every child process, so the path has to carry \
             the claim wherever it can"
        );
    }

    #[test]
    fn a_winget_package_that_is_not_kargos_is_not_claimed() {
        let exe = "C:/Users/jane/AppData/Local/Microsoft/WinGet/Packages/SomeOther.Tool_abc/kargo.exe";

        assert!(
            from_path(Path::new(exe)).is_none(),
            "`winget upgrade KargoBuild.Kargo` does not manage a copy winget filed under \
             another package"
        );
    }

    #[test]
    fn a_relocated_root_is_still_its_channel() {
        let cases = [
            ("D:/Tools/ScoopDir", "SCOOP", "apps/kargo/current/kargo.exe", "Scoop"),
            ("E:/ScoopGlobal", "SCOOP_GLOBAL", "apps/kargo/0.8.0/kargo.exe", "Scoop"),
            (
                "C:/ChocoRoot",
                "ChocolateyInstall",
                "lib/kargo/tools/kargo.exe",
                "Chocolatey",
            ),
        ];

        for (root, var, tail, expected) in cases {
            let exe = format!("{root}/{tail}");
            let owner = resolve(&exe, var, root).expect("the installer's own variable points at its root");
            assert_eq!(owner.name, expected, "{exe}");
        }
    }

    #[test]
    fn a_relocated_root_claims_nothing_on_its_own() {
        assert!(
            resolve("D:/Tools/ScoopDir/kargo.exe", "SCOOP", "D:/Tools/ScoopDir").is_none(),
            "a binary dropped in the root is not one Scoop installed into it"
        );
        assert!(
            from_path(Path::new("D:/Tools/ScoopDir/apps/kargo/current/kargo.exe")).is_none(),
            "without the variable there is nothing to say that root is Scoop's"
        );
    }

    fn resolve(exe: &str, var: &'static str, root: &str) -> Option<&'static Owner> {
        let exe = Path::new(exe);
        let dirs: Vec<String> = exe
            .parent()
            .expect("the fixture paths all have a parent")
            .components()
            .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
            .collect();

        from_root(exe, &dirs, |asked| (asked == var).then(|| root.to_string()))
    }

    #[test]
    fn either_snap_mount_is_snap() {
        for exe in ["/snap/kargo/42/bin/kargo", "/var/lib/snapd/snap/kargo/42/bin/kargo"] {
            let owner = from_path(Path::new(exe)).expect("a snap runs from one of the two mounts");
            assert_eq!(owner.name, "Snap", "{exe}");
        }
    }

    #[test]
    fn a_binary_nobody_manages_is_claimed_by_nobody() {
        for exe in [
            "/home/jane/.local/bin/kargo",
            "/usr/local/bin/kargo",
            "/home/jane/src/kargo/target/debug/kargo",
            "C:/Users/jane/AppData/Local/Kargo/kargo.exe",
            "/home/jane/cellar/kargo/target/debug/kargo",
            "/home/jane/scoop/kargo/apps/kargo.exe",
            "/home/jane/snap/kargo/42/bin/kargo",
        ] {
            assert!(
                from_path(Path::new(exe)).is_none(),
                "refusing a hand-placed binary would break the documented install: {exe}"
            );
        }
    }
}
