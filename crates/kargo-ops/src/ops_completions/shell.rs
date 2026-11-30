//! Where each shell looks for a completion script.
//!
//! Bash, fish and zsh load scripts from a directory, so writing the file there
//! is the whole installation. PowerShell and Elvish have no such directory, so
//! their scripts go under `~/.kargo` and the user adds one line to an rc file
//! -- which is why that line is part of a location rather than a docs footnote:
//! a path on its own is not something the user can act on.

use std::path::PathBuf;

/// Where a shell's completion script goes, and what is left to do by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// The file to write the script to.
    pub path: PathBuf,
    /// Set only for the shells that do not load a directory on their own.
    pub activation: Option<Activation>,
}

/// The one line a shell needs in an rc file before the script takes effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activation {
    /// The file to add the line to, named the way a user would name it.
    pub rc_file: String,
    /// The line itself.
    pub line: String,
}

/// Resolve where `shell` wants its script.
///
/// `None` means Kargo knows no convention for that shell, which today is
/// unreachable: every shell `clap_complete` generates for is listed below. It
/// becomes reachable the day `clap_complete` adds one, and the caller turns it
/// into advice to redirect the script by hand.
pub fn location(shell: &str) -> Option<Location> {
    locate(shell, &Dirs::from_env())
}

/// The base directories a location is built from.
///
/// A parameter rather than a lookup inside [`locate`] so the per-shell layout
/// is testable without environment variables, which a parallel test run shares.
struct Dirs {
    home: PathBuf,
    data: PathBuf,
    config: PathBuf,
    kargo: PathBuf,
}

impl Dirs {
    fn from_env() -> Self {
        let home = kargo_util::home_path();
        Self {
            data: xdg("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local").join("share")),
            config: xdg("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")),
            kargo: kargo_util::dirs_path().join("completions"),
            home,
        }
    }
}

fn locate(shell: &str, dirs: &Dirs) -> Option<Location> {
    match shell {
        "bash" => Some(self_loading(
            dirs.data.join("bash-completion").join("completions").join("kargo"),
        )),
        "fish" => Some(self_loading(
            dirs.config.join("fish").join("completions").join("kargo.fish"),
        )),
        "zsh" => Some(zsh(dirs)),
        "powershell" => Some(powershell(dirs)),
        "elvish" => Some(elvish(dirs)),
        _ => None,
    }
}

/// A location the shell discovers by itself, with nothing left to activate.
fn self_loading(path: PathBuf) -> Location {
    Location { path, activation: None }
}

/// `~/.zfunc/_kargo`, the convention rustup established.
///
/// The filename is not a choice: zsh finds a completion function by the file
/// being named for it. And `compinit` builds the table from `fpath`, so an
/// `fpath` line below it is read too late to register anything.
fn zsh(dirs: &Dirs) -> Location {
    Location {
        path: dirs.home.join(".zfunc").join("_kargo"),
        activation: Some(Activation {
            rc_file: "~/.zshrc, above its compinit line".to_string(),
            line: "fpath=(~/.zfunc $fpath)".to_string(),
        }),
    }
}

fn powershell(dirs: &Dirs) -> Location {
    let path = dirs.kargo.join("kargo.ps1");
    Location {
        activation: Some(Activation {
            rc_file: "$PROFILE".to_string(),
            line: format!(". \"{}\"", path.display()),
        }),
        path,
    }
}

fn elvish(dirs: &Dirs) -> Location {
    let path = dirs.kargo.join("kargo.elv");
    Location {
        activation: Some(Activation {
            rc_file: "~/.config/elvish/rc.elv".to_string(),
            line: format!("eval (slurp < {})", path.display()),
        }),
        path,
    }
}

/// An XDG base directory, honoured only when absolute, as the spec requires a
/// reader to treat a relative value as unset.
fn xdg(var: &str) -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os(var)?);
    path.is_absolute().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> Dirs {
        Dirs {
            home: PathBuf::from("/h"),
            data: PathBuf::from("/h/.local/share"),
            config: PathBuf::from("/h/.config"),
            kargo: PathBuf::from("/h/.kargo/completions"),
        }
    }

    /// `locate` is private, and these assert the paths it returns per shell.
    #[test]
    fn the_shells_that_load_a_directory_need_no_activation() {
        for (shell, tail) in [
            ("bash", "bash-completion/completions/kargo"),
            ("fish", "fish/completions/kargo.fish"),
        ] {
            let location = locate(shell, &dirs()).unwrap_or_else(|| panic!("{shell} has a location"));

            assert!(
                location.path.ends_with(tail),
                "{shell} loads its own directory, so the path is the installation: {}",
                location.path.display()
            );
            assert!(
                location.activation.is_none(),
                "{shell} discovers the file itself; telling the user to add a line would be wrong"
            );
        }
    }

    #[test]
    fn zsh_is_named_for_the_function_and_asks_for_an_fpath_line() {
        let location = locate("zsh", &dirs()).expect("zsh has a location");

        assert!(
            location.path.ends_with(".zfunc/_kargo"),
            "zsh finds a completion function by filename: {}",
            location.path.display()
        );
        let activation = location.activation.expect("zsh needs an fpath line");
        assert!(
            activation.line.contains("fpath=") && activation.rc_file.contains("compinit"),
            "the line is useless without the ordering it depends on: {activation:?}"
        );
    }

    #[test]
    fn the_shells_with_no_directory_go_under_kargo_home() {
        for (shell, file, rc_file) in [
            ("powershell", "kargo.ps1", "$PROFILE"),
            ("elvish", "kargo.elv", "rc.elv"),
        ] {
            let location = locate(shell, &dirs()).unwrap_or_else(|| panic!("{shell} has a location"));

            assert!(
                location.path.ends_with(file),
                "{shell} has nowhere of its own, so the script is Kargo's to keep: {}",
                location.path.display()
            );
            let activation = location.activation.unwrap_or_else(|| panic!("{shell} needs a line"));
            assert!(
                activation.rc_file.contains(rc_file),
                "{shell} should be told which file to edit: {activation:?}"
            );
            assert!(
                activation.line.contains(file),
                "the line has to name the script it loads: {activation:?}"
            );
        }
    }

    #[test]
    fn a_shell_with_no_known_convention_has_no_location() {
        assert!(
            locate("nushell", &dirs()).is_none(),
            "guessing a path would install a script where nothing reads it"
        );
    }
}
