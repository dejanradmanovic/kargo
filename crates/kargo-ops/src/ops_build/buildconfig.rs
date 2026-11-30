//! Generation of `BuildConfig.kt`, with the selected flavors' fields merged
//! over the manifest's own.

use std::path::PathBuf;

use kargo_core::manifest::Manifest;

/// Generate `BuildConfig.kt` for this build.
pub(super) fn generate_build_config(ctx: &crate::BuildContext, profile_name: &str) -> miette::Result<PathBuf> {
    let is_debug = ctx.profile.debug.unwrap_or(profile_name != "release");

    let kotlin_package = ctx.manifest.package.group.clone().or_else(|| {
        ctx.manifest
            .package
            .main_class
            .as_deref()
            .and_then(kargo_compiler::buildconfig::package_from_main_class)
    });

    let mut fields = ctx.manifest.build_config.clone();
    fields.extend(selected_flavor_fields(&ctx.manifest));

    kargo_compiler::buildconfig::generate(
        &ctx.generated_dir,
        &kargo_compiler::buildconfig::BuildConfig {
            kotlin_package: kotlin_package.as_deref(),
            package_name: &ctx.manifest.package.name,
            version: &ctx.manifest.package.version,
            profile: profile_name,
            debug: is_debug,
            custom_fields: &fields,
        },
    )
}

/// The `build_config` entries contributed by the default flavor of each
/// dimension. These override the manifest's own, which is why the caller
/// applies them second.
fn selected_flavor_fields(manifest: &Manifest) -> Vec<(String, String)> {
    let Some(ref flavors) = manifest.flavors else {
        return Vec::new();
    };
    let selected = flavors.default.clone().unwrap_or_default();

    selected
        .iter()
        .filter_map(|(dimension, flavor)| flavors.dimension_flavors.get(dimension)?.get(flavor))
        .flat_map(|def| def.build_config.iter().map(|(k, v)| (k.clone(), v.clone())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_writes_build_config_into_the_generated_directory() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = crate::ops_build::tests::fixture::context(
            tmp.path(),
            crate::ops_build::tests::fixture::manifest("[build-config]\nAPI_URL = \"\\\"x\\\"\"\n"),
        );

        let written = generate_build_config(&ctx, "dev").expect("the generated directory is writable");

        assert!(written.is_file(), "the file has to exist for the compiler to read it");
        let source = std::fs::read_to_string(&written).expect("the generated file is readable");
        assert!(
            source.contains("API_URL"),
            "a declared build-config field has to reach the generated source, got:\n{source}"
        );
    }

    #[test]
    fn the_profiles_own_debug_setting_wins_over_the_profile_name() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let mut ctx =
            crate::ops_build::tests::fixture::context(tmp.path(), crate::ops_build::tests::fixture::manifest(""));
        ctx.profile.debug = Some(false);

        let written = generate_build_config(&ctx, "dev").expect("the generated directory is writable");
        let source = std::fs::read_to_string(&written).expect("the generated file is readable");

        assert!(
            source.contains("const val DEBUG: Boolean = false"),
            "a profile that turns debug off is not overridden by being called `dev`, got:
{source}"
        );
        assert!(
            source.contains("const val BUILD_TYPE: String = \"dev\""),
            "the build type still reports the profile that was asked for"
        );
    }

    #[test]
    fn a_profile_with_no_debug_setting_takes_it_from_the_name() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let mut ctx =
            crate::ops_build::tests::fixture::context(tmp.path(), crate::ops_build::tests::fixture::manifest(""));
        ctx.profile.debug = None;

        let release = generate_build_config(&ctx, "release").expect("the generated directory is writable");
        let source = std::fs::read_to_string(&release).expect("the generated file is readable");

        assert!(
            source.contains("const val DEBUG: Boolean = false"),
            "`release` means not debug when the profile does not say otherwise, got:
{source}"
        );
    }
}
