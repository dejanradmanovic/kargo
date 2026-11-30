//! Handler for `kargo audit`.

use miette::Result;

use kargo_ops::ops_audit::{self, AuditOptions};

pub async fn exec(fail_on: Option<String>) -> Result<()> {
    let project_root = std::env::current_dir().map_err(kargo_util::errors::KargoError::Io)?;

    if !project_root.join("Kargo.toml").is_file() {
        return Err(kargo_util::errors::KargoError::Manifest {
            message: "No Kargo.toml found in current directory".to_string(),
        }
        .into());
    }

    let manifest_path = project_root.join("Kargo.toml");
    let ignore = load_audit_ignore(&manifest_path);

    let opts = AuditOptions { fail_on, ignore };

    ops_audit::audit(&project_root, &opts).await
}

/// Read `[audit] ignore = [...]` from Kargo.toml if present.
fn load_audit_ignore(manifest_path: &std::path::Path) -> Vec<String> {
    let content = match std::fs::read_to_string(manifest_path) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    // `Table`, not `Value`: `Value`'s `FromStr` parses a bare TOML *value*, so
    // a whole document fails to parse and every advisory stayed un-ignored.
    let doc: toml::Table = match content.parse() {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    doc.get("audit")
        .and_then(|a| a.get("ignore"))
        .and_then(|i| i.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

// `load_audit_ignore` is private and reads a file the user hand-edits, so a
// malformed one must degrade to "ignore nothing" rather than fail the audit.
#[cfg(test)]
mod tests {
    use super::*;

    fn manifest_with(body: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let path = tmp.path().join("Kargo.toml");
        std::fs::write(
            &path,
            format!("[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n{body}"),
        )
        .expect("the temp file is writable");
        (tmp, path)
    }

    #[test]
    fn the_ignore_list_is_read_from_the_audit_section() {
        let (_tmp, path) =
            manifest_with("\n[audit]\nignore = [\"GHSA-1111\", \"CVE-2024-0001\"]\n");

        assert_eq!(
            load_audit_ignore(&path),
            vec!["GHSA-1111".to_string(), "CVE-2024-0001".to_string()],
            "the advisory IDs are passed through in the order they were written"
        );
    }

    #[test]
    fn a_manifest_with_no_audit_section_ignores_nothing() {
        let (_tmp, path) = manifest_with("");

        assert!(
            load_audit_ignore(&path).is_empty(),
            "the section is optional, and absent means ignore nothing"
        );
    }

    #[test]
    fn an_audit_section_without_an_ignore_key_ignores_nothing() {
        let (_tmp, path) = manifest_with("\n[audit]\nfail-on = \"high\"\n");

        assert!(load_audit_ignore(&path).is_empty());
    }

    #[test]
    fn an_empty_ignore_list_ignores_nothing() {
        let (_tmp, path) = manifest_with("\n[audit]\nignore = []\n");

        assert!(load_audit_ignore(&path).is_empty());
    }

    #[test]
    fn a_missing_manifest_ignores_nothing_rather_than_failing() {
        // The caller has already reported the missing manifest; this must not
        // turn that into a second, less useful error.
        assert!(load_audit_ignore(std::path::Path::new("does-not-exist/Kargo.toml")).is_empty());
    }

    #[test]
    fn unparseable_toml_ignores_nothing_rather_than_failing() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let path = tmp.path().join("Kargo.toml");
        std::fs::write(&path, "[package\nname = broken").expect("the temp file is writable");

        assert!(
            load_audit_ignore(&path).is_empty(),
            "a syntax error is the manifest parser's to report, not the audit's"
        );
    }

    #[test]
    fn an_ignore_key_that_is_not_an_array_ignores_nothing() {
        let (_tmp, path) = manifest_with("\n[audit]\nignore = \"GHSA-1111\"\n");

        assert!(
            load_audit_ignore(&path).is_empty(),
            "a bare string is not a list, and guessing at it would silently \
             suppress one advisory the user may not have meant"
        );
    }

    #[test]
    fn non_string_entries_are_skipped_and_the_rest_kept() {
        let (_tmp, path) = manifest_with("\n[audit]\nignore = [\"GHSA-1111\", 42, true]\n");

        assert_eq!(
            load_audit_ignore(&path),
            vec!["GHSA-1111".to_string()],
            "one bad entry must not discard the advisories around it"
        );
    }
}
