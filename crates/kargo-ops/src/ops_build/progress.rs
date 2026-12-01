//! The spinner that says which phase of the build is running.
//!
//! A build does four slow things behind two status lines — annotation
//! processing, the compile, and the jar, after generating `BuildConfig.kt` —
//! and before kargo#191 none of them said so while they ran. Each phase routes
//! its own subprocess through [`during`], so the line on the stream always
//! names what is being waited on.

use kargo_util::ui;

use super::Phase;

/// Run `work` under a spinner naming the phase it covers.
///
/// Quiet is the build's own flag rather than `ui`'s verbosity: `kargo run` and
/// `kargo test` build with `quiet` set because the stream belongs to the
/// program they are about to run, while the invocation itself is not `-q`.
/// Everything else the spinner has to stay out of the way of — `-q`, a
/// redirected stream, a diagnostic printed the moment the work fails — is
/// [`ui::while_spinning`]'s to decide.
pub(crate) fn during<T>(phase: Phase<'_>, label: &str, work: impl FnOnce() -> T) -> T {
    match phase.opts.quiet {
        true => work(),
        false => ui::while_spinning(label, work),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops_build::tests::fixture;
    use crate::ops_build::BuildOptions;

    /// Both branches have to run the work exactly once: the quiet one is the
    /// only path `kargo run` and `kargo test` ever take.
    #[test]
    fn the_work_runs_and_its_value_is_returned_whether_or_not_it_is_spun() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = fixture::context(tmp.path(), fixture::manifest(""));
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());

        for quiet in [true, false] {
            let opts = BuildOptions {
                quiet,
                ..BuildOptions::default()
            };
            let phase = fixture::phase(&ctx, &cache, &opts);
            let mut runs = 0;

            let returned = during(phase, "Packaging demo-0.1.0.jar", || {
                runs += 1;
                "done"
            });

            assert_eq!(runs, 1, "quiet = {quiet} must not skip or repeat the phase");
            assert_eq!(returned, "done", "quiet = {quiet} must hand the work's value back");
        }
    }
}
