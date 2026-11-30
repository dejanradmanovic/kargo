//! CLI argument definitions for Kargo.
//!
//! Uses `clap` derive macros to define the full command surface. Each command
//! corresponds to a handler in the [`super::commands`] module.

use clap::{Parser, Subcommand, ValueEnum};

use kargo_util::ui::{ColorChoice, Verbosity};

#[derive(Parser, Debug)]
#[command(
    name = "kargo",
    version,
    about = "A Cargo-inspired build tool for Kotlin",
    long_about = "Kargo is a fast, modern build and dependency management tool for Kotlin \
                  with first-class support for Kotlin Multiplatform and Compose Multiplatform."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,

    /// Enable verbose output
    #[arg(short, long, global = true, conflicts_with = "quiet")]
    pub verbose: bool,

    /// Print only warnings and errors
    #[arg(short, long, global = true)]
    pub quiet: bool,

    /// Control colored output
    #[arg(long, global = true, value_name = "WHEN", default_value = "auto")]
    pub color: ColorArg,
}

impl Cli {
    /// Resolve the output verbosity from the `-q` and `-v` flags.
    pub fn verbosity(&self) -> Verbosity {
        match (self.quiet, self.verbose) {
            (true, _) => Verbosity::Quiet,
            (false, true) => Verbosity::Verbose,
            (false, false) => Verbosity::Normal,
        }
    }
}

/// Accepted `--color` values.
///
/// Mirrors [`ColorChoice`] rather than reusing it, because `kargo-util` must
/// not depend on `clap`.
#[derive(ValueEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorArg {
    /// Colour when writing to a terminal.
    #[default]
    Auto,
    /// Always colour, even when piped.
    Always,
    /// Never colour.
    Never,
}

impl From<ColorArg> for ColorChoice {
    fn from(arg: ColorArg) -> Self {
        match arg {
            ColorArg::Auto => ColorChoice::Auto,
            ColorArg::Always => ColorChoice::Always,
            ColorArg::Never => ColorChoice::Never,
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Create a new Kargo project
    New {
        /// Project name
        name: String,
        /// Project template: jvm, kmp, cmp, android, lib
        #[arg(short, long, default_value = "jvm")]
        template: String,
    },

    /// Initialize Kargo in an existing directory
    Init {
        /// Project template: jvm, kmp, cmp, android, lib
        #[arg(short, long, default_value = "jvm")]
        template: String,
    },

    /// Build the project
    Build {
        /// Build target (e.g., jvm, ios-arm64, js)
        #[arg(short, long)]
        target: Option<String>,
        /// Build profile
        #[arg(short, long)]
        profile: Option<String>,
        /// Build in release mode
        #[arg(long)]
        release: bool,
        /// Build a specific flavor
        #[arg(long)]
        flavor: Option<String>,
        /// Build a specific variant
        #[arg(long)]
        variant: Option<String>,
        /// Build all variants
        #[arg(long)]
        all_variants: bool,
        /// Use only cached dependencies
        #[arg(long)]
        offline: bool,
        /// Print build timings
        #[arg(long)]
        timings: bool,
    },

    /// Build and run the project
    Run {
        /// Build target
        #[arg(short, long)]
        target: Option<String>,
        /// Build variant
        #[arg(long)]
        variant: Option<String>,
        /// Arguments to pass to the program
        #[arg(last = true)]
        args: Vec<String>,
    },

    /// Run tests
    Test {
        /// Build target
        #[arg(short, long)]
        target: Option<String>,
        /// Filter test names
        #[arg(short, long)]
        filter: Option<String>,
        /// Build flavor
        #[arg(long)]
        flavor: Option<String>,
        /// Build variant
        #[arg(long)]
        variant: Option<String>,
        /// Run tests in parallel
        #[arg(long)]
        parallel: bool,
        /// Enable code coverage
        #[arg(long)]
        coverage: bool,
        /// Report formats (e.g. junit,html)
        #[arg(long)]
        report: Option<String>,
    },

    /// Type-check without compiling
    Check {
        /// Build variant
        #[arg(long)]
        variant: Option<String>,
    },

    /// Remove build artifacts
    Clean {
        /// Clean specific variant only
        #[arg(long)]
        variant: Option<String>,
    },

    /// Add a dependency
    Add {
        /// Dependency coordinate (group:artifact:version)
        dep: String,
        /// Add as dev dependency
        #[arg(long)]
        dev: bool,
        /// Add to a specific target
        #[arg(long)]
        target: Option<String>,
        /// Add to a specific flavor
        #[arg(long)]
        flavor: Option<String>,
    },

    /// Remove a dependency
    #[command(alias = "rm")]
    Remove {
        /// Dependency name
        dep: String,
        /// Remove from dev dependencies
        #[arg(long)]
        dev: bool,
        /// Remove from a specific target
        #[arg(long)]
        target: Option<String>,
        /// Remove from a specific flavor
        #[arg(long)]
        flavor: Option<String>,
    },

    /// Update dependencies to latest compatible versions
    Update {
        /// Allow major version bumps
        #[arg(long)]
        major: bool,
        /// Update a specific dependency only
        #[arg(long)]
        dep: Option<String>,
        /// Show what would be updated without changing files
        #[arg(long)]
        dry_run: bool,
    },

    /// Download dependencies without building
    Fetch {
        /// Re-verify checksums of cached artifacts against the lockfile
        #[arg(long)]
        verify: bool,
    },

    /// Regenerate the lockfile
    Lock,

    /// Print the dependency tree
    Tree {
        /// Maximum depth
        #[arg(long)]
        depth: Option<u32>,
        /// Show duplicate dependencies
        #[arg(long)]
        duplicates: bool,
        /// Show inverted tree (dependents)
        #[arg(long)]
        inverted: bool,
        /// Explain why a dependency is included
        #[arg(long, rename_all = "kebab-case")]
        why: Option<String>,
        /// Show version conflicts
        #[arg(long)]
        conflicts: bool,
        /// Show dependency licenses
        #[arg(long)]
        licenses: bool,
    },

    /// Show outdated dependencies
    Outdated {
        /// Include major version bumps
        #[arg(long)]
        major: bool,
    },

    /// Scan dependencies for known vulnerabilities (OSV database)
    Audit {
        /// Minimum severity to fail on: low, moderate, high, critical
        #[arg(long)]
        fail_on: Option<String>,
    },

    /// Run the linter
    Lint {
        /// Auto-fix violations
        #[arg(long)]
        fix: bool,
    },

    /// Format source code
    Fmt {
        /// Check formatting without modifying files
        #[arg(long)]
        check: bool,
    },

    /// Auto-fix all suggestions
    Fix,

    /// Generate KDoc documentation
    Doc {
        /// Open in browser
        #[arg(long)]
        open: bool,
    },

    /// Run benchmarks
    Bench {
        /// Compare against a baseline
        #[arg(long)]
        compare: Option<String>,
    },

    /// Watch for file changes, rebuild and run
    Watch {
        /// Only build, don't run
        #[arg(long)]
        build_only: bool,
    },

    /// Publish to a Maven repository
    Publish,

    /// Create a distributable package
    Package {
        /// Build a Docker image
        #[arg(long)]
        docker: bool,
        /// Build iOS universal framework
        #[arg(long)]
        ios_universal: bool,
    },

    /// Launch Kotlin REPL
    Repl,

    /// Run a Kotlin script
    Script {
        /// Script file path
        file: String,
    },

    /// Emit machine-readable project metadata
    Metadata {
        /// Output format
        #[arg(long, default_value = "json")]
        format: String,
    },

    /// Generate shell completions
    Completions {
        /// Shell type: bash, zsh, fish, powershell
        shell: String,
    },

    /// Manage plugins
    Plugin {
        #[command(subcommand)]
        action: PluginAction,
    },

    /// Manage KMP targets
    Target {
        #[command(subcommand)]
        action: TargetAction,
    },

    /// Manage build variants
    Variant {
        #[command(subcommand)]
        action: VariantAction,
    },

    /// Manage build flavors
    Flavor {
        #[command(subcommand)]
        action: FlavorAction,
    },

    /// Manage Kotlin toolchains
    Toolchain {
        #[command(subcommand)]
        action: ToolchainAction,
    },

    /// Manage Kargo itself
    #[command(name = "self")]
    SelfCmd {
        #[command(subcommand)]
        action: SelfAction,
    },

    /// Manage build cache
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },

    /// Print resolved environment variables
    Env {
        /// Show secret values unmasked
        #[arg(long)]
        reveal: bool,
    },

    /// Diagnose project health
    Doctor,

    /// Migrate from a Gradle project
    Migrate,

    /// Start Language Server Protocol server
    Lsp,
}

#[derive(Subcommand, Debug)]
pub enum PluginAction {
    /// Install a plugin
    Install { name: String },
    /// List installed plugins
    List,
    /// Remove a plugin
    Remove { name: String },
}

#[derive(Subcommand, Debug)]
pub enum TargetAction {
    /// Add a KMP target
    Add { target: String },
    /// List available/active targets
    List,
    /// Remove a target
    Remove { target: String },
}

#[derive(Subcommand, Debug)]
pub enum VariantAction {
    /// List all build variants
    List,
    /// Show variant details
    Info { name: String },
}

#[derive(Subcommand, Debug)]
pub enum FlavorAction {
    /// Add a flavor to a dimension
    Add { dimension: String, name: String },
    /// Remove a flavor
    Remove { dimension: String, name: String },
}

#[derive(Subcommand, Debug)]
pub enum ToolchainAction {
    /// Download and install a Kotlin version (and optionally a JDK or Android SDK)
    Install {
        /// Kotlin version to install (e.g., 2.3.0)
        version: Option<String>,
        /// Install a JDK, optionally specifying the major version (e.g., --jdk 17)
        #[arg(long, num_args = 0..=1, default_missing_value = "21")]
        jdk: Option<String>,
        /// Install the Android SDK, optionally specifying the compile-sdk level (e.g., --android 34)
        #[arg(long, num_args = 0..=1, default_missing_value = "35")]
        android: Option<String>,
    },
    /// List installed toolchains
    List,
    /// Remove a cached toolchain, JDK, or Android SDK
    Remove {
        /// Kotlin version to remove (e.g., 2.3.0)
        version: Option<String>,
        /// Remove a managed JDK by major version (e.g., --jdk 21)
        #[arg(long)]
        jdk: Option<String>,
        /// Remove the managed Android SDK
        #[arg(long)]
        android: bool,
    },
    /// Set default Kotlin version
    Use { version: String },
    /// Print path to active toolchain
    Path,
}

#[derive(Subcommand, Debug)]
pub enum SelfAction {
    /// Update Kargo to the latest version
    Update {
        /// Only check for updates, don't install
        #[arg(long)]
        check: bool,
    },
    /// Show version, config paths, cache size
    Info,
    /// Clean global caches
    Clean,
}

#[derive(Subcommand, Debug)]
pub enum CacheAction {
    /// Show hit/miss rates and cache size
    Stats,
    /// Clear local build cache
    Clean,
    /// Push build outputs to remote cache
    Push,
    /// Stop the Kotlin compiler daemon
    StopDaemon,
}

pub fn parse() -> Cli {
    Cli::parse()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parse an argument list as `kargo` would, program name included.
    fn parse_args(args: &[&str]) -> Cli {
        let mut argv = vec!["kargo"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv).unwrap_or_else(|e| panic!("`kargo {args:?}` should parse: {e}"))
    }

    /// The error from an argument list that must not parse.
    fn reject(args: &[&str]) -> clap::Error {
        let mut argv = vec!["kargo"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv)
            .err()
            .unwrap_or_else(|| panic!("`kargo {args:?}` should not parse"))
    }

    // -- the command surface is complete ----------------------------------

    #[test]
    fn every_documented_command_parses() {
        // One invocation per subcommand, with its required arguments. A command
        // that stops parsing is one a user cannot reach at all, so this is the
        // broadest guard in the file.
        let invocations: &[&[&str]] = &[
            &["new", "demo"],
            &["init"],
            &["build"],
            &["run"],
            &["test"],
            &["check"],
            &["clean"],
            &["add", "com.example:lib:1.0"],
            &["remove", "lib"],
            &["update"],
            &["fetch"],
            &["lock"],
            &["tree"],
            &["outdated"],
            &["audit"],
            &["lint"],
            &["fmt"],
            &["fix"],
            &["doc"],
            &["bench"],
            &["watch"],
            &["publish"],
            &["package"],
            &["repl"],
            &["script", "build.kts"],
            &["metadata"],
            &["completions", "bash"],
            &["plugin", "list"],
            &["target", "list"],
            &["variant", "list"],
            &["flavor", "add", "tier", "paid"],
            &["toolchain", "list"],
            &["self", "info"],
            &["cache", "stats"],
            &["env"],
            &["doctor"],
            &["migrate"],
            &["lsp"],
        ];

        for args in invocations {
            parse_args(args);
        }
    }

    #[test]
    fn an_unknown_command_is_rejected() {
        assert_eq!(
            reject(&["frobnicate"]).kind(),
            clap::error::ErrorKind::InvalidSubcommand
        );
    }

    #[test]
    fn no_command_at_all_is_rejected() {
        // The subcommand is not optional, so bare `kargo` has to print help
        // rather than do something arbitrary.
        assert!(Cli::try_parse_from(["kargo"]).is_err());
    }

    // -- global flags ------------------------------------------------------

    #[test]
    fn verbosity_follows_the_quiet_and_verbose_flags() {
        assert_eq!(parse_args(&["build"]).verbosity(), Verbosity::Normal);
        assert_eq!(
            parse_args(&["build", "--verbose"]).verbosity(),
            Verbosity::Verbose
        );
        assert_eq!(
            parse_args(&["build", "--quiet"]).verbosity(),
            Verbosity::Quiet
        );
    }

    #[test]
    fn the_short_output_flags_mean_the_same() {
        assert_eq!(parse_args(&["build", "-v"]).verbosity(), Verbosity::Verbose);
        assert_eq!(parse_args(&["build", "-q"]).verbosity(), Verbosity::Quiet);
    }

    #[test]
    fn quiet_and_verbose_together_are_rejected() {
        // Declared as `conflicts_with`, so the contradiction is caught at parse
        // time rather than resolved silently by `verbosity()`.
        assert_eq!(
            reject(&["build", "-q", "-v"]).kind(),
            clap::error::ErrorKind::ArgumentConflict
        );
    }

    #[test]
    fn the_output_flags_are_global() {
        // Declared `global = true`, so they are accepted after the subcommand
        // as well as before it.
        assert_eq!(parse_args(&["-v", "build"]).verbosity(), Verbosity::Verbose);
        assert_eq!(parse_args(&["build", "-v"]).verbosity(), Verbosity::Verbose);
    }

    #[test]
    fn color_defaults_to_auto_and_accepts_each_value() {
        assert_eq!(parse_args(&["build"]).color, ColorArg::Auto);
        assert_eq!(
            parse_args(&["build", "--color", "auto"]).color,
            ColorArg::Auto
        );
        assert_eq!(
            parse_args(&["build", "--color", "always"]).color,
            ColorArg::Always
        );
        assert_eq!(
            parse_args(&["build", "--color", "never"]).color,
            ColorArg::Never
        );
    }

    #[test]
    fn an_unknown_color_value_is_rejected() {
        assert_eq!(
            reject(&["build", "--color", "sometimes"]).kind(),
            clap::error::ErrorKind::InvalidValue
        );
    }

    #[test]
    fn each_color_arg_maps_to_its_util_counterpart() {
        // `kargo-util` must not depend on clap, so the two enums are separate
        // and this conversion is the only thing keeping them in step.
        assert!(matches!(
            ColorChoice::from(ColorArg::Auto),
            ColorChoice::Auto
        ));
        assert!(matches!(
            ColorChoice::from(ColorArg::Always),
            ColorChoice::Always
        ));
        assert!(matches!(
            ColorChoice::from(ColorArg::Never),
            ColorChoice::Never
        ));
    }

    #[test]
    fn the_default_color_arg_is_auto() {
        assert_eq!(ColorArg::default(), ColorArg::Auto);
    }

    // -- new / init --------------------------------------------------------

    #[test]
    fn new_defaults_to_the_jvm_template() {
        match parse_args(&["new", "demo"]).command {
            Command::New { name, template } => {
                assert_eq!(name, "demo");
                assert_eq!(template, "jvm", "the default has to stay documented");
            }
            other => panic!("expected New, got {other:?}"),
        }
    }

    #[test]
    fn new_takes_a_template_either_way() {
        for args in [
            ["new", "demo", "--template", "lib"],
            ["new", "demo", "-t", "lib"],
        ] {
            match parse_args(&args).command {
                Command::New { template, .. } => assert_eq!(template, "lib"),
                other => panic!("expected New, got {other:?}"),
            }
        }
    }

    #[test]
    fn new_without_a_name_is_rejected() {
        assert_eq!(
            reject(&["new"]).kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );
    }

    #[test]
    fn init_defaults_to_the_jvm_template_too() {
        match parse_args(&["init"]).command {
            Command::Init { template } => assert_eq!(template, "jvm"),
            other => panic!("expected Init, got {other:?}"),
        }
    }

    // -- build -------------------------------------------------------------

    #[test]
    fn build_defaults_to_nothing_selected() {
        match parse_args(&["build"]).command {
            Command::Build {
                target,
                profile,
                release,
                flavor,
                variant,
                all_variants,
                offline,
                timings,
            } => {
                assert_eq!((target, profile, flavor, variant), (None, None, None, None));
                assert!(!release && !all_variants && !offline && !timings);
            }
            other => panic!("expected Build, got {other:?}"),
        }
    }

    #[test]
    fn build_accepts_every_flag_it_documents() {
        match parse_args(&[
            "build",
            "--target",
            "jvm",
            "--profile",
            "dev",
            "--release",
            "--flavor",
            "paid",
            "--variant",
            "paidDebug",
            "--all-variants",
            "--offline",
            "--timings",
        ])
        .command
        {
            Command::Build {
                target,
                profile,
                release,
                flavor,
                variant,
                all_variants,
                offline,
                timings,
            } => {
                assert_eq!(target.as_deref(), Some("jvm"));
                assert_eq!(profile.as_deref(), Some("dev"));
                assert_eq!(flavor.as_deref(), Some("paid"));
                assert_eq!(variant.as_deref(), Some("paidDebug"));
                assert!(release && all_variants && offline && timings);
            }
            other => panic!("expected Build, got {other:?}"),
        }
    }

    #[test]
    fn build_takes_the_short_target_and_profile_flags() {
        match parse_args(&["build", "-t", "js", "-p", "release"]).command {
            Command::Build {
                target, profile, ..
            } => {
                assert_eq!(target.as_deref(), Some("js"));
                assert_eq!(profile.as_deref(), Some("release"));
            }
            other => panic!("expected Build, got {other:?}"),
        }
    }

    // -- run ---------------------------------------------------------------

    #[test]
    fn run_passes_trailing_arguments_to_the_program() {
        // `args` is `last = true`, so everything after `--` belongs to the
        // program and must not be read as kargo's own flags.
        match parse_args(&["run", "--", "--verbose", "positional"]).command {
            Command::Run { args, .. } => assert_eq!(
                args,
                vec!["--verbose".to_string(), "positional".to_string()],
                "a flag after `--` is the program's, not kargo's"
            ),
            other => panic!("expected Run, got {other:?}"),
        }
    }

    #[test]
    fn run_without_trailing_arguments_has_none() {
        match parse_args(&["run", "-t", "jvm"]).command {
            Command::Run { target, args, .. } => {
                assert_eq!(target.as_deref(), Some("jvm"));
                assert!(args.is_empty());
            }
            other => panic!("expected Run, got {other:?}"),
        }
    }

    // -- add / remove ------------------------------------------------------

    #[test]
    fn add_takes_a_coordinate_and_its_section_flags() {
        match parse_args(&[
            "add",
            "com.example:lib:1.0",
            "--dev",
            "--target",
            "jvm",
            "--flavor",
            "paid",
        ])
        .command
        {
            Command::Add {
                dep,
                dev,
                target,
                flavor,
            } => {
                assert_eq!(dep, "com.example:lib:1.0");
                assert!(dev);
                assert_eq!(target.as_deref(), Some("jvm"));
                assert_eq!(flavor.as_deref(), Some("paid"));
            }
            other => panic!("expected Add, got {other:?}"),
        }
    }

    #[test]
    fn remove_is_reachable_as_rm() {
        // The alias is documented, so dropping it would break muscle memory.
        match parse_args(&["rm", "lib"]).command {
            Command::Remove { dep, .. } => assert_eq!(dep, "lib"),
            other => panic!("expected Remove, got {other:?}"),
        }
    }

    // -- tree --------------------------------------------------------------

    #[test]
    fn tree_parses_its_report_selectors() {
        match parse_args(&[
            "tree",
            "--depth",
            "2",
            "--duplicates",
            "--inverted",
            "--why",
            "com.example:lib",
            "--conflicts",
            "--licenses",
        ])
        .command
        {
            Command::Tree {
                depth,
                duplicates,
                inverted,
                why,
                conflicts,
                licenses,
            } => {
                assert_eq!(depth, Some(2));
                assert_eq!(why.as_deref(), Some("com.example:lib"));
                assert!(duplicates && inverted && conflicts && licenses);
            }
            other => panic!("expected Tree, got {other:?}"),
        }
    }

    #[test]
    fn a_non_numeric_tree_depth_is_rejected() {
        assert_eq!(
            reject(&["tree", "--depth", "deep"]).kind(),
            clap::error::ErrorKind::ValueValidation
        );
    }

    /// `build` takes `--release`; `test` does not, so a suite cannot be run
    /// against a release build. Pinned because the asymmetry reads as a bug
    /// when the flag is rejected, and because adding it later should be a
    /// deliberate change rather than an accident.
    #[test]
    fn test_does_not_accept_release_the_way_build_does() {
        assert!(
            matches!(
                parse_args(&["build", "--release"]).command,
                Command::Build { release: true, .. }
            ),
            "`build --release` is the flag this is contrasted with"
        );
        assert_eq!(
            reject(&["test", "--release"]).kind(),
            clap::error::ErrorKind::UnknownArgument
        );
    }

    // -- toolchain ---------------------------------------------------------

    #[test]
    fn toolchain_install_takes_a_bare_version() {
        match parse_args(&["toolchain", "install", "2.3.0"]).command {
            Command::Toolchain {
                action:
                    ToolchainAction::Install {
                        version,
                        jdk,
                        android,
                    },
            } => {
                assert_eq!(version.as_deref(), Some("2.3.0"));
                assert_eq!((jdk, android), (None, None));
            }
            other => panic!("expected toolchain install, got {other:?}"),
        }
    }

    #[test]
    fn the_sdk_flags_have_a_default_when_given_no_value() {
        // Declared `num_args = 0..=1` with a `default_missing_value`, so
        // `--jdk` on its own is 21 and `--android` on its own is 35. Those
        // defaults are the documented behaviour of the bare flags.
        match parse_args(&["toolchain", "install", "--jdk", "--android"]).command {
            Command::Toolchain {
                action: ToolchainAction::Install { jdk, android, .. },
            } => {
                assert_eq!(jdk.as_deref(), Some("21"));
                assert_eq!(android.as_deref(), Some("35"));
            }
            other => panic!("expected toolchain install, got {other:?}"),
        }
    }

    #[test]
    fn the_sdk_flags_take_an_explicit_value() {
        match parse_args(&["toolchain", "install", "--jdk", "17", "--android", "34"]).command {
            Command::Toolchain {
                action: ToolchainAction::Install { jdk, android, .. },
            } => {
                assert_eq!(jdk.as_deref(), Some("17"));
                assert_eq!(android.as_deref(), Some("34"));
            }
            other => panic!("expected toolchain install, got {other:?}"),
        }
    }

    #[test]
    fn toolchain_remove_separates_a_version_from_the_sdk_flags() {
        match parse_args(&["toolchain", "remove", "--jdk", "21", "--android"]).command {
            Command::Toolchain {
                action:
                    ToolchainAction::Remove {
                        version,
                        jdk,
                        android,
                    },
            } => {
                assert_eq!(version, None);
                assert_eq!(jdk.as_deref(), Some("21"));
                assert!(android, "`--android` is a bare flag here, not a level");
            }
            other => panic!("expected toolchain remove, got {other:?}"),
        }
    }

    #[test]
    fn toolchain_use_requires_a_version() {
        assert_eq!(
            reject(&["toolchain", "use"]).kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );
        assert!(matches!(
            parse_args(&["toolchain", "use", "2.3.0"]).command,
            Command::Toolchain {
                action: ToolchainAction::Use { .. }
            }
        ));
    }

    // -- nested subcommands ------------------------------------------------

    #[test]
    fn the_self_command_is_spelled_self_not_self_cmd() {
        // The variant is `SelfCmd` because `self` is a keyword; the rename is
        // what makes the documented spelling work.
        assert!(matches!(
            parse_args(&["self", "update", "--check"]).command,
            Command::SelfCmd {
                action: SelfAction::Update { check: true }
            }
        ));
    }

    #[test]
    fn the_cache_actions_each_parse() {
        /// The action behind `kargo cache <...>`, for a one-line comparison.
        fn action(args: &[&str]) -> String {
            match parse_args(args).command {
                Command::Cache { action } => format!("{action:?}"),
                other => panic!("expected Cache, got {other:?}"),
            }
        }

        assert_eq!(action(&["cache", "stats"]), "Stats");
        assert_eq!(action(&["cache", "clean"]), "Clean");
        assert_eq!(action(&["cache", "push"]), "Push");
        assert_eq!(
            action(&["cache", "stop-daemon"]),
            "StopDaemon",
            "a multi-word variant is reachable in kebab-case"
        );
    }

    #[test]
    fn a_nested_action_that_does_not_exist_is_rejected() {
        assert!(Cli::try_parse_from(["kargo", "cache", "obliterate"]).is_err());
        assert!(Cli::try_parse_from(["kargo", "toolchain", "frobnicate"]).is_err());
    }

    #[test]
    fn the_plugin_target_and_flavor_actions_carry_their_names() {
        assert!(matches!(
            parse_args(&["plugin", "install", "ktlint"]).command,
            Command::Plugin {
                action: PluginAction::Install { .. }
            }
        ));
        assert!(matches!(
            parse_args(&["target", "add", "js"]).command,
            Command::Target {
                action: TargetAction::Add { .. }
            }
        ));
        assert!(matches!(
            parse_args(&["flavor", "remove", "tier", "paid"]).command,
            Command::Flavor {
                action: FlavorAction::Remove { .. }
            }
        ));
        assert!(matches!(
            parse_args(&["variant", "info", "paidDebug"]).command,
            Command::Variant {
                action: VariantAction::Info { .. }
            }
        ));
    }

    // -- help and version --------------------------------------------------

    #[test]
    fn help_and_version_are_reported_as_their_own_outcomes() {
        // clap returns these as errors so the caller exits 0 rather than
        // treating the printed help as a failure.
        assert_eq!(
            reject(&["--help"]).kind(),
            clap::error::ErrorKind::DisplayHelp
        );
        assert_eq!(
            reject(&["--version"]).kind(),
            clap::error::ErrorKind::DisplayVersion
        );
    }
}
