//! `BuildConfig` generation, with and without a declared package.

use std::collections::BTreeMap;

use kargo_compiler::buildconfig::{generate, package_from_main_class, BuildConfig};

#[test]
fn generates_buildconfig_with_package() {
    let tmp = tempfile::tempdir().unwrap();
    let mut config = BTreeMap::new();
    config.insert("API_URL".into(), "https://example.com".into());

    let path = generate(
        tmp.path(),
        &BuildConfig {
            kotlin_package: Some("com.example"),
            package_name: "my-app",
            version: "1.0.0",
            profile: "dev",
            debug: true,
            custom_fields: &config,
        },
    )
    .unwrap();
    assert!(path.exists());

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains("package com.example"));
    assert!(content.contains("BUILD_TYPE"));
    assert!(content.contains("VERSION_NAME"));
    assert!(content.contains("DEBUG"));
    assert!(content.contains("API_URL"));
    assert!(content.contains("https://example.com"));
}

#[test]
fn generates_buildconfig_without_package() {
    let tmp = tempfile::tempdir().unwrap();
    let path = generate(
        tmp.path(),
        &BuildConfig {
            kotlin_package: None,
            package_name: "my-app",
            version: "1.0.0",
            profile: "release",
            debug: false,
            custom_fields: &BTreeMap::new(),
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(!content.contains("package "));
    assert!(content.contains("object BuildConfig"));
}

#[test]
fn package_from_main_class_works() {
    assert_eq!(
        package_from_main_class("com.example.MainKt"),
        Some("com.example".into())
    );
    assert_eq!(
        package_from_main_class("com.example.app.MainKt"),
        Some("com.example.app".into())
    );
    assert_eq!(package_from_main_class("MainKt"), None);
}
