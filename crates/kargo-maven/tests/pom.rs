//! POM parsing: dependencies, scopes, properties, parents, BOM imports, exclusions and licences.

use kargo_maven::pom::parse_pom;

const SIMPLE_POM: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
    <modelVersion>4.0.0</modelVersion>
    <groupId>org.example</groupId>
    <artifactId>my-lib</artifactId>
    <version>1.0.0</version>
    <packaging>jar</packaging>

    <properties>
        <kotlin.version>2.3.0</kotlin.version>
    </properties>

    <dependencies>
        <dependency>
            <groupId>org.jetbrains.kotlin</groupId>
            <artifactId>kotlin-stdlib</artifactId>
            <version>${kotlin.version}</version>
        </dependency>
        <dependency>
            <groupId>junit</groupId>
            <artifactId>junit</artifactId>
            <version>4.13.2</version>
            <scope>test</scope>
        </dependency>
    </dependencies>
</project>"#;

#[test]
fn parse_simple_pom() {
    let pom = parse_pom(SIMPLE_POM).unwrap();
    assert_eq!(pom.group_id.as_deref(), Some("org.example"));
    assert_eq!(pom.artifact_id.as_deref(), Some("my-lib"));
    assert_eq!(pom.version.as_deref(), Some("1.0.0"));
    assert_eq!(pom.packaging.as_deref(), Some("jar"));
    assert_eq!(pom.dependencies.len(), 2);
    assert_eq!(pom.properties.get("kotlin.version").unwrap(), "2.3.0");
}

#[test]
fn property_interpolation() {
    let mut pom = parse_pom(SIMPLE_POM).unwrap();
    pom.resolve_properties();
    assert_eq!(pom.dependencies[0].version.as_deref(), Some("2.3.0"));
}

#[test]
fn scope_parsing() {
    let pom = parse_pom(SIMPLE_POM).unwrap();
    assert_eq!(pom.dependencies[0].scope, None);
    assert_eq!(pom.dependencies[1].scope.as_deref(), Some("test"));
}

#[test]
fn dependency_management_and_bom() {
    let xml = r#"<?xml version="1.0"?>
<project>
    <groupId>org.example</groupId>
    <artifactId>parent</artifactId>
    <version>1.0.0</version>

    <dependencyManagement>
        <dependencies>
            <dependency>
                <groupId>org.jetbrains.kotlinx</groupId>
                <artifactId>kotlinx-coroutines-bom</artifactId>
                <version>1.8.0</version>
                <type>pom</type>
                <scope>import</scope>
            </dependency>
            <dependency>
                <groupId>com.google.guava</groupId>
                <artifactId>guava</artifactId>
                <version>32.0.0-jre</version>
            </dependency>
        </dependencies>
    </dependencyManagement>
</project>"#;
    let pom = parse_pom(xml).unwrap();
    assert_eq!(pom.dependency_management.len(), 2);
    let boms = pom.bom_imports();
    assert_eq!(boms.len(), 1);
    assert_eq!(boms[0].artifact_id, "kotlinx-coroutines-bom");

    assert_eq!(pom.managed_version("com.google.guava", "guava"), Some("32.0.0-jre"));
}

#[test]
fn parent_ref_parsing() {
    let xml = r#"<?xml version="1.0"?>
<project>
    <parent>
        <groupId>org.example</groupId>
        <artifactId>parent-pom</artifactId>
        <version>2.0.0</version>
    </parent>
    <artifactId>child</artifactId>
</project>"#;
    let pom = parse_pom(xml).unwrap();
    assert!(pom.parent.is_some());
    assert_eq!(pom.effective_group_id(), Some("org.example"));
    assert_eq!(pom.effective_version(), Some("2.0.0"));
    let p = pom.parent.as_ref().unwrap();
    assert_eq!(p.group_id, "org.example");
    assert_eq!(p.version, "2.0.0");
}

#[test]
fn exclusion_parsing() {
    let xml = r#"<?xml version="1.0"?>
<project>
    <groupId>org.example</groupId>
    <artifactId>app</artifactId>
    <version>1.0</version>
    <dependencies>
        <dependency>
            <groupId>com.example</groupId>
            <artifactId>lib</artifactId>
            <version>1.0</version>
            <exclusions>
                <exclusion>
                    <groupId>commons-logging</groupId>
                    <artifactId>commons-logging</artifactId>
                </exclusion>
            </exclusions>
        </dependency>
    </dependencies>
</project>"#;
    let pom = parse_pom(xml).unwrap();
    assert_eq!(pom.dependencies[0].exclusions.len(), 1);
    assert_eq!(pom.dependencies[0].exclusions[0].group_id, "commons-logging");
}

#[test]
fn license_parsing() {
    let xml = r#"<?xml version="1.0"?>
<project>
    <groupId>org.example</groupId>
    <artifactId>app</artifactId>
    <version>1.0</version>
    <licenses>
        <license>
            <name>Apache-2.0</name>
            <url>https://www.apache.org/licenses/LICENSE-2.0</url>
        </license>
    </licenses>
</project>"#;
    let pom = parse_pom(xml).unwrap();
    assert_eq!(pom.licenses.len(), 1);
    assert_eq!(pom.licenses[0].name.as_deref(), Some("Apache-2.0"));
}

#[test]
fn project_version_interpolation() {
    let xml = r#"<?xml version="1.0"?>
<project>
    <groupId>org.example</groupId>
    <artifactId>lib</artifactId>
    <version>3.0.0</version>
    <dependencies>
        <dependency>
            <groupId>${project.groupId}</groupId>
            <artifactId>sibling</artifactId>
            <version>${project.version}</version>
        </dependency>
    </dependencies>
</project>"#;
    let mut pom = parse_pom(xml).unwrap();
    pom.resolve_properties();
    assert_eq!(pom.dependencies[0].group_id, "org.example");
    assert_eq!(pom.dependencies[0].version.as_deref(), Some("3.0.0"));
}
