use kargo_core::lockfile::{LockedDependencyRef, LockedPackage, Lockfile, ResolvedPackageInfo};

#[test]
fn round_trip_serialize_deserialize() {
    let lockfile = Lockfile {
        package: vec![LockedPackage {
            name: "kotlin-stdlib".to_string(),
            group: "org.jetbrains.kotlin".to_string(),
            version: "1.9.0".to_string(),
            checksum: Some("abc123".to_string()),
            source: Some("maven".to_string()),
            scope: None,
            targets: vec![],
            dependencies: vec![LockedDependencyRef {
                name: "annotations".to_string(),
                group: "org.jetbrains".to_string(),
                version: "24.0.0".to_string(),
            }],
        }],
    };

    let serialized = lockfile.to_string_pretty().unwrap();
    let deserialized: Lockfile = toml::from_str(&serialized).unwrap();

    assert_eq!(deserialized.package.len(), 1);
    assert_eq!(deserialized.package[0].name, lockfile.package[0].name);
    assert_eq!(deserialized.package[0].group, lockfile.package[0].group);
    assert_eq!(deserialized.package[0].version, lockfile.package[0].version);
    assert_eq!(
        deserialized.package[0].checksum,
        lockfile.package[0].checksum
    );
    assert_eq!(deserialized.package[0].source, lockfile.package[0].source);
    assert_eq!(
        deserialized.package[0].dependencies.len(),
        lockfile.package[0].dependencies.len()
    );
}

#[test]
fn lockfile_empty_packages_serializes_deserializes() {
    let lockfile = Lockfile { package: vec![] };
    let serialized = lockfile.to_string_pretty().unwrap();
    let deserialized: Lockfile = toml::from_str(&serialized).unwrap();
    assert!(deserialized.package.is_empty());
}

#[test]
fn generate_sorted_lockfile() {
    let packages = vec![
        ResolvedPackageInfo {
            group: "org.z".to_string(),
            artifact: "z-lib".to_string(),
            version: "1.0".to_string(),
            scope: Some("compile".to_string()),
            source: None,
            checksum: None,
            targets: vec![],
            dependencies: vec![],
        },
        ResolvedPackageInfo {
            group: "org.a".to_string(),
            artifact: "a-lib".to_string(),
            version: "2.0".to_string(),
            scope: Some("compile".to_string()),
            source: None,
            checksum: None,
            targets: vec![],
            dependencies: vec![("org.z".into(), "z-lib".into(), "1.0".into())],
        },
    ];

    let lf = Lockfile::generate(packages);
    assert_eq!(lf.package.len(), 2);
    assert_eq!(lf.package[0].group, "org.a");
    assert_eq!(lf.package[1].group, "org.z");
    assert_eq!(lf.package[0].dependencies.len(), 1);
}

/// Complements `round_trip_serialize_deserialize`, which starts from a `Lockfile`
/// literal: this one enters through `generate` and pins `targets`, the one field
/// that literal does not populate.
#[test]
fn generate_round_trips_through_toml() {
    let lf = Lockfile::generate(vec![ResolvedPackageInfo {
        group: "org.example".to_string(),
        artifact: "lib".to_string(),
        version: "1.0".to_string(),
        scope: Some("compile".to_string()),
        source: Some("https://repo.maven.apache.org/maven2".to_string()),
        checksum: Some("abc123".to_string()),
        targets: vec!["jvm".to_string()],
        dependencies: vec![],
    }]);

    let toml_str = lf.to_string_pretty().unwrap();
    let parsed: Lockfile = toml::from_str(&toml_str).unwrap();
    assert_eq!(parsed.package.len(), 1);
    assert_eq!(parsed.package[0].targets, vec!["jvm"]);
}

#[test]
fn is_up_to_date_check() {
    let lf = Lockfile {
        package: vec![LockedPackage {
            name: "lib".to_string(),
            group: "org.example".to_string(),
            version: "1.0".to_string(),
            checksum: None,
            source: None,
            scope: None,
            targets: vec![],
            dependencies: vec![],
        }],
    };

    assert!(lf.is_up_to_date(&[("org.example".into(), "lib".into(), "1.0".into())]));
    assert!(!lf.is_up_to_date(&[("org.example".into(), "lib".into(), "2.0".into())]));
}

#[test]
fn locked_version_lookup() {
    let lf = Lockfile {
        package: vec![LockedPackage {
            name: "lib".to_string(),
            group: "org.example".to_string(),
            version: "1.0".to_string(),
            checksum: None,
            source: None,
            scope: None,
            targets: vec![],
            dependencies: vec![],
        }],
    };

    assert_eq!(lf.locked_version("org.example", "lib"), Some("1.0"));
    assert_eq!(lf.locked_version("org.missing", "lib"), None);
}
