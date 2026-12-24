//! Dependencies that no longer count, though their lines are still there.

use super::ways::{Way, all_ask, asks};
use super::*;

const MOVED: &[Way] = &[
    (
        "to dependencyManagement",
        "pom.xml",
        "<dependencyManagement>\n</dependencyManagement>\n<dependencies>\n<dependency>\n<artifactId>junit-vintage-engine</artifactId>\n</dependency>\n</dependencies>\n",
        "<dependencyManagement>\n<dependency>\n<artifactId>junit-vintage-engine</artifactId>\n</dependency>\n</dependencyManagement>\n<dependencies>\n</dependencies>\n",
    ),
    (
        "into a comment of Maven",
        "pom.xml",
        "<!--\n-->\n<dependency>\n<artifactId>a</artifactId>\n</dependency>\n",
        "<!--\n<dependency>\n<artifactId>a</artifactId>\n</dependency>\n-->\n",
    ),
    (
        "into a comment of Gradle",
        "build.gradle",
        "/*\n*/\ntestRuntimeOnly 'a.b:c:1.0'\n",
        "/*\ntestRuntimeOnly 'a.b:c:1.0'\n*/\n",
    ),
    (
        "into a condition",
        "build.gradle.kts",
        "if (a) {\n}\ntestRuntimeOnly(\"a.b:c:1.0\")\n",
        "if (a) {\ntestRuntimeOnly(\"a.b:c:1.0\")\n}\n",
    ),
];

#[test]
fn a_dependency_that_moves_asks() {
    all_ask(MOVED, &[]);
}

/// The second entry can win over the first.
const AGAIN: &[Way] = &[
    (
        "Maven",
        "pom.xml",
        "<dependency>\n<artifactId>a</artifactId>\n<version>2</version>\n</dependency>\n",
        "<dependency>\n<artifactId>a</artifactId>\n<version>2</version>\n</dependency>\n<dependency>\n<artifactId>a</artifactId>\n<version>1</version>\n</dependency>\n",
    ),
    (
        "Maven, for another scope",
        "pom.xml",
        "<a>\n</a>\n<dependency>\n<artifactId>a</artifactId>\n</dependency>\n",
        "<a>\n<dependency>\n<artifactId>a</artifactId>\n<scope>test</scope>\n</dependency>\n</a>\n<dependency>\n<artifactId>a</artifactId>\n</dependency>\n",
    ),
    (
        "Gradle",
        "build.gradle",
        "testImplementation 'a.b:c:2.0'\n",
        "testImplementation 'a.b:c:2.0'\ntestRuntimeOnly 'a.b:c:1.0'\n",
    ),
    (
        "Python",
        "pyproject.toml",
        "[dependency-groups]\ndev = ['pytest']\n",
        "[dependency-groups]\ndev = ['pytest', 'pytest<5']\n",
    ),
    (
        "Python, as another name",
        "pyproject.toml",
        "[dependency-groups]\ndev = ['pytest-cov', {include-group = 'a'}]\n",
        "[dependency-groups]\ndev = ['pytest-cov', {include-group = 'a'}]\nb = ['PyTest_Cov<5']\n",
    ),
    (
        "npm",
        "package.json",
        "{\"dependencies\": {\"eslint\": \"9.0.0\"}}",
        "{\"dependencies\": {\"eslint\": \"9.0.0\"}, \"optionalDependencies\": {\"eslint\": \"1.0.0\"}}",
    ),
    (
        "Cargo",
        "Cargo.toml",
        "[dependencies]\na = '2'\n",
        "[dependencies]\na = '2'\n[target.'cfg(unix)'.dependencies]\na = '1'\n",
    ),
];

#[test]
fn a_second_entry_of_a_dependency_asks() {
    all_ask(AGAIN, &[]);
}

/// Another one next to it doesn't move a dependency.
#[test]
fn a_new_neighbor_asks_nothing() {
    let maven = |names: &[(&str, &str)]| {
        let one = |(name, version): &(&str, &str)| {
            format!(
                "<dependency>\n<artifactId>{name}</artifactId>\n<version>{version}</version>\n</dependency>\n"
            )
        };
        let all: String = names.iter().map(one).collect();
        format!("<dependencies>\n{all}</dependencies>\n<a>\n</a>\n")
    };
    for (path, was, now) in [
        (
            "pom.xml",
            maven(&[("a", "1"), ("b", "1")]),
            maven(&[("c", "1"), ("b", "2"), ("a", "1")]),
        ),
        (
            "build.gradle",
            "a {\n    api 'a:b:1'\n    // B.\n    api 'a:c:1'\n}\n".into(),
            "a {\n    api 'a:d:1'\n\n    api 'a:c:1'\n    api 'a:b:2'\n}\n".into(),
        ),
        (
            "package.json",
            "{\"dependencies\": {\"a\": \"1\"}, \"devDependencies\": {\"b\": \"1\"}}".into(),
            "{\"dependencies\": {\"a\": \"1\", \"c\": \"1\"}, \"devDependencies\": {\"b\": \"2\", \"d\": \"1\"}}".into(),
        ),
    ] {
        assert!(!asks(&[pair(path, &was, &now)], &[]), "{path}");
    }
}
