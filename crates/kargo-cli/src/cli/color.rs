//! The `--color` flag's accepted values.

use clap::ValueEnum;

use kargo_util::ui::ColorChoice;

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
