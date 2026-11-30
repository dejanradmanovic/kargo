//! Parsing of `[catalog]` from TOML.
//!
//! The existing catalog tests build `CatalogLibrary` values directly, so the
//! TOML spelling of `version.ref` -- the one the manifest reference documents
//! -- had never been parsed by a test.

use kargo_core::manifest::Manifest;

fn catalog(body: &str) -> kargo_core::manifest::CatalogConfig {
    Manifest::parse_toml(&format!(
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n{body}"
    ))
    .expect("the manifest is valid TOML")
    .catalog
    .expect("the manifest declares a catalog")
}

#[test]
fn a_library_with_a_direct_version_parses() {
    let c = catalog(
        "\n[catalog.libraries]\n\
         lib = { group = \"com.example\", artifact = \"lib\", version = \"1.0.0\" }\n",
    );

    let lib = c.libraries.get("lib").expect("the entry");
    assert_eq!(lib.version.as_deref(), Some("1.0.0"));
    assert_eq!(lib.version_ref, None);
}

#[test]
fn a_library_using_the_documented_version_ref_spelling_parses() {
    // `docs/src/reference/manifest.md` writes this as an inline table with a
    // dotted key: `{ group = "...", artifact = "...", version.ref = "ktor" }`.
    let c = catalog(
        "\n[catalog.versions]\nktor = \"2.3.0\"\n\
         \n[catalog.libraries]\n\
         ktor-core = { group = \"io.ktor\", artifact = \"ktor-server-core\", version.ref = \"ktor\" }\n",
    );

    let lib = c.libraries.get("ktor-core").expect("the entry");
    assert_eq!(
        lib.version_ref.as_deref(),
        Some("ktor"),
        "this is the spelling the manifest reference documents, so it has to work"
    );
}

#[test]
fn the_versions_table_parses() {
    let c = catalog("\n[catalog.versions]\nkotlin = \"2.3.0\"\nktor = \"2.3.0\"\n");

    assert_eq!(c.versions.get("kotlin").map(String::as_str), Some("2.3.0"));
    assert_eq!(c.versions.len(), 2);
}

#[test]
fn a_bundle_parses_as_a_list_of_library_names() {
    let c = catalog(
        "\n[catalog.libraries]\n\
         a = { group = \"com.example\", artifact = \"a\", version = \"1.0.0\" }\n\
         \n[catalog.bundles]\nserver = [\"a\"]\n",
    );

    assert_eq!(
        c.bundles.get("server").map(Vec::as_slice),
        Some(["a".to_string()].as_slice())
    );
}

#[test]
fn the_quoted_version_ref_spelling_still_parses() {
    // One literal key rather than a nested table. Both spellings have to work:
    // this is what anyone who worked around the parse error will have written.
    let c = catalog(
        "\n[catalog.versions]\nktor = \"2.3.0\"\n\
         \n[catalog.libraries]\n\
         ktor-core = { group = \"io.ktor\", artifact = \"ktor-server-core\", \"version.ref\" = \"ktor\" }\n",
    );

    assert_eq!(
        c.libraries
            .get("ktor-core")
            .and_then(|l| l.version_ref.as_deref()),
        Some("ktor")
    );
}

#[test]
fn a_version_ref_in_a_table_section_parses() {
    let c = catalog(
        "\n[catalog.versions]\nktor = \"2.3.0\"\n\
         \n[catalog.libraries.ktor-core]\n\
         group = \"io.ktor\"\nartifact = \"ktor-server-core\"\nversion.ref = \"ktor\"\n",
    );

    let lib = c.libraries.get("ktor-core").expect("the entry");
    assert_eq!(lib.version_ref.as_deref(), Some("ktor"));
    assert_eq!(
        lib.version, None,
        "a reference and a literal are alternatives, not both"
    );
}

#[test]
fn a_library_with_no_version_at_all_parses() {
    let c = catalog(
        "\n[catalog.libraries]\n\
         bom-managed = { group = \"com.example\", artifact = \"managed\" }\n",
    );

    let lib = c.libraries.get("bom-managed").expect("the entry");
    assert_eq!(lib.version, None);
    assert_eq!(
        lib.version_ref, None,
        "a version managed by a BOM is declared without one here"
    );
}

#[test]
fn a_plugin_using_the_documented_version_ref_spelling_parses() {
    let c = catalog(
        "\n[catalog.versions]\nkotlin = \"2.3.0\"\n\
         \n[catalog.plugins]\n\
         serialization = { id = \"org.jetbrains.kotlin.plugin.serialization\", version.ref = \"kotlin\" }\n",
    );

    let plugin = c.plugins.get("serialization").expect("the entry");
    assert_eq!(plugin.id, "org.jetbrains.kotlin.plugin.serialization");
    assert_eq!(
        plugin.version_ref.as_deref(),
        Some("kotlin"),
        "the plugin table documents the same spelling as the library table"
    );
}

#[test]
fn a_plugin_with_the_quoted_spelling_parses() {
    let c = catalog(
        "\n[catalog.plugins]\n\
         serialization = { id = \"org.example.plugin\", \"version.ref\" = \"kotlin\" }\n",
    );

    assert_eq!(
        c.plugins
            .get("serialization")
            .and_then(|p| p.version_ref.as_deref()),
        Some("kotlin")
    );
}

#[test]
fn the_catalog_fixture_parses() {
    // tests/fixtures/with-catalog.toml is what the fixture-driven tests read,
    // and it only uses direct versions; this keeps the two in step.
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("tests/fixtures/with-catalog.toml");

    let manifest = Manifest::from_path(&path).expect("the fixture is a valid manifest");
    let c = manifest.catalog.expect("the fixture declares a catalog");

    assert_eq!(c.versions.len(), 3);
    assert_eq!(c.libraries.len(), 2);
    assert!(c.bundles.contains_key("ktor-server"));
}
