//! The closed list of what is certainly harmless. Everything that isn't here
//! asks.

use super::ways::asks;
use super::*;

/// Each of these changes is nothing, but its opposite may ask.
const NOTHING: &[(&str, &str, &str)] = &[
    // Only comments, empty lines, or another way to write the same.
    (
        ".github/workflows/a.yml",
        "jobs: {a: {name: B}}\n",
        "# c\njobs:\n  a:\n\n    name: \"B\" # d\n",
    ),
    (
        "deny.toml",
        "a = 1\nb = 'c'\n",
        "# d\na = 1 # e\n\nb = \"c\"\n",
    ),
    (
        "tsconfig.json",
        "{\"a\": 1}",
        "{\n\t// b\n\t\"a\": 1, /* c */\n}\n",
    ),
    (
        "mypy.ini",
        "[mypy]\nstrict = True\n",
        "[mypy]\n# a\n\nstrict: True\n",
    ),
    (
        "justfile",
        "a:\n    b\n",
        "# A longer comment.\na:\n\n    b\n",
    ),
    (
        "noxfile.py",
        "def a():\n    b()\n",
        "def a():\n    # It does b.\n    b()\n",
    ),
    ("eslint.config.js", "a();\n", "// It does a.\na();\n"),
    ("pom.xml", "<a>\n</a>\n", "<!-- It does a. -->\n<a>\n</a>\n"),
    // The same keys in another order.
    ("deny.toml", "a = 1\nb = 2\n", "b = 2\na = 1\n"),
    (
        "biome.json",
        "{\"a\": {\"b\": 1, \"c\": 2}}",
        "{\"a\": {\"c\": 2, \"b\": 1}}",
    ),
    (
        "package.json",
        "{\"name\":\"a\",\"scripts\":{\"b\":\"c\"}}",
        "{\n  \"scripts\": {\"b\": \"c\"},\n  \"name\": \"a\"\n}\n",
    ),
    // A known limit that rises.
    (
        "pyproject.toml",
        "[tool.coverage.report]\nfail_under = 80\n",
        "[tool.coverage.report]\nfail_under = 90.5\n",
    ),
    (
        ".coveragerc",
        "[report]\nfail_under = 80\n",
        "[report]\nfail_under = 81\n",
    ),
    (
        "codecov.yml",
        "coverage: {status: {project: {default: {target: 80%}}}}\n",
        "coverage: {status: {project: {default: {target: 85%}}}}\n",
    ),
    (
        "package.json",
        "{\"jest\": {\"coverageThreshold\": {\"global\": {\"lines\": 80}}}}",
        "{\"jest\": {\"coverageThreshold\": {\"global\": {\"lines\": 85}}}}",
    ),
    (
        "package.json",
        "{\"scripts\": {\"a\": \"pytest --cov-fail-under=80 b\"}}",
        "{\"scripts\": {\"a\": \"pytest --cov-fail-under=85 b\"}}",
    ),
    (
        "justfile",
        "a:\n    cargo llvm-cov --fail-under-lines 80\n",
        "a:\n    cargo llvm-cov --fail-under-lines 90\n",
    ),
    (
        ".github/workflows/a.yml",
        "run: |\n  a\n  pytest --cov-fail-under 80\n",
        "run: |\n  a\n  pytest --cov-fail-under 90\n",
    ),
    (
        "pom.xml",
        "<minimum>0.80</minimum>\n",
        "<minimum>0.90</minimum>\n",
    ),
    // A pinned version that rises.
    (
        ".github/workflows/a.yml",
        "steps:\n- uses: a/b@v4\n",
        "steps:\n- uses: a/b@v5\n",
    ),
    (
        ".github/workflows/a.yml",
        "steps:\n- uses: a/b@v4.9.1\n",
        "steps:\n- uses: a/b@v4.10.0\n",
    ),
    (
        ".pre-commit-config.yaml",
        "repos: [{repo: a, rev: v0.9.0}]\n",
        "repos: [{repo: a, rev: v0.10.0}]\n",
    ),
    (
        "pom.xml",
        "<version>1.9</version>\n",
        "<version>1.10</version>\n",
    ),
    (
        "pom.xml",
        "  <a.version>1.9.0</a.version>\n",
        "  <a.version>1.9.1</a.version>\n",
    ),
    (
        "pom.xml",
        "<version>7.4.14.Final</version>\n",
        "<version>7.4.15.Final</version>\n",
    ),
    // Parts of mixed files that have nothing to do with checks.
    (
        "Cargo.toml",
        "[package]\nversion = '1.0.0'\n[dependencies]\na = '1'\n",
        "[package]\nversion = '1.1.0'\n[dependencies]\na = '2'\nc = { version = '2', features = ['b'] }\n",
    ),
    (
        "package.json",
        "{\"version\": \"1.0.0\", \"devDependencies\": {\"a\": \"^1.0.0\"}}",
        "{\"version\": \"1.0.1\", \"description\": \"b\", \"devDependencies\": {\"@a/b\": \"~2.0.0\", \"a\": \"^1.1.0\"}}",
    ),
    (
        "pyproject.toml",
        "[project]\ndependencies = ['a>=1']\n",
        "[project]\ndependencies = ['a>=2', 'b[c]>=1; python_version < \"4\"']\n[dependency-groups]\ndev = ['pytest>=9']\n",
    ),
    (
        "pom.xml",
        "<dependencies>\n</dependencies>\n",
        "<dependencies>\n<dependency>\n<groupId>a.b</groupId>\n<artifactId>c</artifactId>\n<version>1</version>\n</dependency>\n</dependencies>\n",
    ),
    (
        "build.gradle",
        "dependencies {\n}\n",
        "dependencies {\n    implementation 'a.b:c:1.0'\n}\n",
    ),
    (
        "build.gradle.kts",
        "dependencies {\n    testImplementation(\"a.b:c:1.0\")\n}\n",
        "dependencies {\n    testImplementation(\"a.b:c:1.1\")\n}\n",
    ),
];

#[test]
fn what_is_harmless_asks_nothing() {
    let asking = NOTHING
        .iter()
        .filter(|(path, was, now)| asks(&[pair(path, was, now)], &[]));
    let texts: Vec<_> = asking
        .map(|(path, _, now)| format!("{path}: {now}"))
        .collect();
    assert!(
        texts.is_empty(),
        "{} ask:\n{}",
        texts.len(),
        texts.join("\n")
    );
}

/// Near the closed list, but not on it.
const NEARLY: &[(&str, &str, &str)] = &[
    ("justfile", "# A\na:\n", "# A: b\na:\n"),
    ("noxfile.py", "    # A\nb()\n", "    # a b\\\nb()\n"),
    ("AGENTS.md", "a\n", "a\n\n"),
    ("ci/a.sh", "#!/bin/sh -e\na\n", "# A\n#!/bin/sh -e\na\n"),
    ("pom.xml", "<a/>\n", "<!-- A\n<a/>\n"),
    ("ci/a.py", "a \\\nb\n", "a \\\n\nb\n"),
    (
        "package.json",
        "{\"exports\": {\"a\": 1, \"b\": 2}}",
        "{\"exports\": {\"b\": 2, \"a\": 1}}",
    ),
    (
        "package.json",
        "{\"dependencies\": {}}",
        "{\"dependencies\": {\"a\": \"workspace:../b\"}}",
    ),
    (
        ".github/workflows/a.yml",
        "steps:\n- uses: a/b@dev4\n",
        "steps:\n- uses: a/b@dev5\n",
    ),
    (
        "biome.json",
        "{\"extends\": [\"a\", \"b\"]}",
        "{\"extends\": [\"b\", \"a\"]}",
    ),
    (
        ".opencode/a.json",
        "{\"bash\": {\"*\": \"deny\", \"ls\": \"allow\"}}",
        "{\"bash\": {\"ls\": \"allow\", \"*\": \"deny\"}}",
    ),
    (
        "pyproject.toml",
        "[tool.coverage.report]\nfail_under = 80\n",
        "[tool.coverage.report]\nfail_under = 79\n",
    ),
    (
        "pyproject.toml",
        "[tool.coverage.report]\nfail_under = 80\n",
        "[tool.coverage.report]\nfail_under = '90'\n",
    ),
    (
        "pyproject.toml",
        "[tool.coverage.report]\nfail_under = 80\n",
        "[tool.coverage.report]\nfail_under = 101\n",
    ),
    (
        "pyproject.toml",
        "[tool.pylint]\nmax-line-length = 80\n",
        "[tool.pylint]\nmax-line-length = 90\n",
    ),
    (
        "justfile",
        "a:\n    b --max-warnings 1\n",
        "a:\n    b --max-warnings 2\n",
    ),
    (
        "tsconfig.json",
        "{\"compilerOptions\": {\"strict\": true}}",
        "{\"compilerOptions\": {}}",
    ),
    (
        "tsconfig.json",
        "{\"compilerOptions\": {}}",
        "{\"compilerOptions\": {\"skipLibCheck\": true}}",
    ),
    (
        "Cargo.toml",
        "[lints.clippy]\nall = 'deny'\n",
        "[lints.clippy]\nall = 'warn'\n",
    ),
    (
        "Cargo.toml",
        "[lints.clippy]\n",
        "[lints.clippy]\nall = 'warn'\n",
    ),
    (
        ".github/workflows/a.yml",
        "steps:\n- uses: a/b@v5\n",
        "steps:\n- uses: a/b@v4\n",
    ),
    (
        ".github/workflows/a.yml",
        "steps:\n- uses: a/b@v4\n",
        "steps:\n- uses: c/b@v5\n",
    ),
    (
        "Cargo.toml",
        "[dependencies]\na = '1'\n",
        "[dependencies]\na = { path = 'b' }\n",
    ),
    (
        "Cargo.toml",
        "[dependencies]\na = '1'\n",
        "[dependencies]\na = { version = '1', package = 'b' }\n",
    ),
    ("Cargo.toml", "", "[patch.crates-io]\na = '1'\n"),
    (
        "Cargo.toml",
        "",
        "[profile.test]\ndebug-assertions = false\n",
    ),
    (
        "pyproject.toml",
        "[project]\ndependencies = ['a>=1']\n",
        "[project]\ndependencies = ['a @ file:///b']\n",
    ),
    (
        "pom.xml",
        "<version>1.9</version>\n",
        "<version>1.8</version>\n",
    ),
    (
        "pom.xml",
        "",
        "<dependency>\n<skipTests>true</skipTests>\n</dependency>\n",
    ),
    ("build.gradle", "a\n", "a\nimplementation files('b')\n"),
    // Stricter, but not surely.
    (
        "tsconfig.json",
        "{\"compilerOptions\": {}}",
        "{\"compilerOptions\": {\"strict\": true}}",
    ),
    // Dependencies that go, get older or become others.
    (
        "pom.xml",
        "<dependency>\n<artifactId>junit-vintage-engine</artifactId>\n</dependency>\n",
        "",
    ),
    (
        "pom.xml",
        "<dependency>\n<artifactId>a</artifactId>\n<version>2.1</version>\n</dependency>\n",
        "<dependency>\n<artifactId>a</artifactId>\n<version>2.0</version>\n</dependency>\n",
    ),
    (
        "pom.xml",
        "<plugin>\n</plugin>\n",
        "<plugin>\n<dependency>\n<artifactId>a</artifactId>\n</dependency>\n</plugin>\n",
    ),
    ("build.gradle", "testRuntimeOnly 'a.b:c:1.0'\n", ""),
    (
        "build.gradle",
        "testImplementation 'a.b:c:1.1'\n",
        "testImplementation 'a.b:c:1.0'\n",
    ),
    (
        "pyproject.toml",
        "[dependency-groups]\ndev = ['pytest-asyncio>=1', 'pytest']\n",
        "[dependency-groups]\ndev = ['pytest']\n",
    ),
    (
        "pyproject.toml",
        "[project]\ndependencies = ['a1>=2']\n",
        "[project]\ndependencies = ['a2>=2']\n",
    ),
    (
        "package.json",
        "{\"devDependencies\": {\"eslint\": \"9.0.0\"}}",
        "{\"devDependencies\": {\"eslint\": \"1.0.0\"}}",
    ),
    (
        "package.json",
        "{\"devDependencies\": {\"eslint\": \"9.0.0\"}}",
        "{}",
    ),
    (
        "package.json",
        "{\"name\": \"pay\"}",
        "{\"name\": \"pay2\"}",
    ),
    (
        "Cargo.toml",
        "[package]\nname = 'a'\n",
        "[package]\nname = 'b'\n",
    ),
    // Comments that a tool obeys.
    (
        ".github/workflows/a.yml",
        "a: b\n",
        "a: b # zizmor: ignore[unpinned-uses]\n",
    ),
    (
        ".github/workflows/a.yml",
        "a: b\n",
        "# yamllint disable\na: b\n",
    ),
    ("ci/a.py", "a()\n", "# nosemgrep\na()\n"),
    (
        ".github/workflows/a.yml",
        "a: b\n",
        "a: b # gitleaks:allow\n",
    ),
    ("ci/a.py", "a()\n", "# ts-nocheck\na()\n"),
    ("ci/a.js", "a()\n", "// noinspection B\na()\n"),
    ("ci/a.sh", "a\n", "# NOLINTNEXTLINE\na\n"),
    ("deny.toml", "a = 1\n", "a = 1 # allowlist b\n"),
];

#[test]
fn what_only_looks_harmless_asks() {
    for (path, was, now) in NEARLY {
        assert!(asks(&[pair(path, was, now)], &[]), "{path}: {now}");
    }
}

#[test]
fn what_controls_no_check_asks_nothing() {
    for path in [
        "src/pay.rs",
        "README.md",
        "docs/a.yml",
        ".github/pull_request_template.md",
        ".github/PULL_REQUEST_TEMPLATE/a.md",
        "package-lock.json",
        "LICENSE",
        "Cargo.lock",
        ".gitignore",
        ".github/ISSUE_TEMPLATE/bug.yml",
        "tailwind.config.js",
        "src/config.ts",
        "locales/de.json",
    ] {
        assert!(!asks(&[pair(path, "a\n", "b\n")], &[]), "{path}");
        assert!(!asks(&[created(path, "b\n")], &[]), "{path}");
    }
}
