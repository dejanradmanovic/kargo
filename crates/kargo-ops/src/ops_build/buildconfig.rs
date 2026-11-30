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
        kotlin_package.as_deref(),
        &ctx.manifest.package.name,
        &ctx.manifest.package.version,
        profile_name,
        is_debug,
        &fields,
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

    fn manifest(body: &str) -> Manifest {
        Manifest::parse_toml(&format!(
            "[package]
name = \"demo\"
version = \"0.1.0\"
kotlin = \"2.3.0\"
{body}"
        ))
        .expect("the fixture parses")
    }

    #[test]
    fn a_manifest_without_flavors_contributes_no_fields() {
        assert!(
            selected_flavor_fields(&manifest("")).is_empty(),
            "a project with no flavors has no flavor-specific build config"
        );
    }

    #[test]
    fn every_selected_dimension_contributes_its_flavors_fields() {
        let m = manifest(
            r#"
[flavors]
dimensions = ["tier", "environment"]
default = { tier = "free", environment = "staging" }

[flavors.tier.free]
build-config = { ADS = "true" }

[flavors.tier.paid]
build-config = { ADS = "false" }

[flavors.environment.staging]
build-config = { API_URL = "staging" }
"#,
        );

        let mut fields = selected_flavor_fields(&m);
        fields.sort();

        assert_eq!(
            fields,
            vec![
                ("ADS".to_string(), "true".to_string()),
                ("API_URL".to_string(), "staging".to_string()),
            ],
            "each selected dimension contributes, and the unselected flavor does not"
        );
    }

    #[test]
    fn a_flavor_config_with_no_default_selects_nothing() {
        let m = manifest(
            r#"
[flavors]
dimensions = ["tier"]

[flavors.tier.free]
build-config = { ADS = "true" }
"#,
        );

        assert!(
            selected_flavor_fields(&m).is_empty(),
            "a flavor nobody selected must not leak its fields into the build"
        );
    }

    #[test]
    fn a_selection_naming_an_unknown_flavor_is_skipped() {
        let m = manifest(
            r#"
[flavors]
dimensions = ["tier"]
default = { tier = "nonexistent" }

[flavors.tier.free]
build-config = { ADS = "true" }
"#,
        );

        assert!(
            selected_flavor_fields(&m).is_empty(),
            "an unknown flavor name contributes nothing rather than panicking"
        );
    }
}
