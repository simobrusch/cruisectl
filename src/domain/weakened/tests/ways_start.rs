//! Ways to weaken the checks by editing what starts them, or behind a comment.

use super::ways::{CI, Way, all_ask};

const STARTS: &[Way] = &[
    (
        "hiding part moved",
        "justfile",
        "test:\n    -rm x || true\n    cargo test\n",
        "test:\n    -rm x\n    cargo test || true\n",
    ),
    (
        "second limit in just",
        "justfile",
        "test:\n    pytest --cov-fail-under=90\n",
        "test:\n    pytest --cov-fail-under=90 --cov-fail-under=0\n",
    ),
    (
        "second limit in npm",
        "package.json",
        "{\"scripts\": {\"test\": \"c8 --lines 90 a\"}}",
        "{\"scripts\": {\"test\": \"c8 --lines 90 --lines 0 a\"}}",
    ),
    (
        "jscpd",
        "package.json",
        "{\"scripts\": {\"dup\": \"jscpd --threshold 1\"}}",
        "{\"scripts\": {\"dup\": \"jscpd --threshold 90\"}}",
    ),
    (
        "script with another name",
        "package.json",
        "{\"scripts\": {\"verify\": \"node tools/verify.js\"}}",
        "{\"scripts\": {\"verify\": \"true\"}}",
    ),
    (
        "lint-staged emptied",
        "package.json",
        "{\"lint-staged\": {\"*.ts\": \"eslint\"}}",
        "{\"lint-staged\": {}}",
    ),
    (
        "own package as Jest",
        "package.json",
        "{\"devDependencies\": {\"jest\": \"^30.0.0\"}}",
        "{\"devDependencies\": {\"jest\": \"file:./jest\"}}",
    ),
    (
        "runner of Cargo",
        ".cargo/config.toml",
        "",
        "[target.'cfg(all())']\nrunner = 'true'\n",
    ),
    (
        "cap-lints",
        ".cargo/config.toml",
        "",
        "[build]\nrustflags = ['--cap-lints=allow']\n",
    ),
    (
        "no target for tests",
        "Cargo.toml",
        "[package]\nname = 'a'\n",
        "[package]\nname = 'a'\n[[test]]\nname = 'b'\ntest = false\n",
    ),
    (
        "member gone",
        "Cargo.toml",
        "[workspace]\nmembers = ['a', 'b']\n",
        "[workspace]\nmembers = ['a']\n",
    ),
    (
        "lints of the workspace gone",
        "Cargo.toml",
        "[lints]\nworkspace = true\n",
        "",
    ),
    (
        "Maven settings",
        ".mvn/maven.config",
        "-B\n",
        "-B\n-DskipTests\n",
    ),
    (
        "limit commented out",
        "pom.xml",
        "<minimum>0.90</minimum>\n",
        "<!-- <minimum>0.90</minimum> -->\n",
    ),
    (
        "JaCoCo exclude",
        "pom.xml",
        "<excludes>\n</excludes>\n",
        "<excludes>\n<exclude>a/**</exclude>\n</excludes>\n",
    ),
    (
        "second minimum",
        "build.gradle",
        "minimum = 0.9\n",
        "minimum = 0.9\nminimum = 0.0\n",
    ),
    (
        "Gradle ignores failures",
        "build.gradle.kts",
        "\n",
        "isIgnoreFailures.set(true)\n",
    ),
    (
        "Gradle runs no test",
        "build.gradle",
        "\n",
        "test { enabled = false }\n",
    ),
    (
        "another Gradle file",
        "gradle/jacoco.gradle",
        "minimum = 0.9\n",
        "minimum = 0.1\n",
    ),
    (
        "Rust toolchain",
        "rust-toolchain.toml",
        "[toolchain]\ncomponents = ['clippy']\n",
        "[toolchain]\ncomponents = []\n",
    ),
    (
        "local lefthook",
        "lefthook-local.yml",
        "a: 1\n",
        "pre-commit: {skip: true}\n",
    ),
    (
        "args of a hook",
        ".pre-commit-config.yaml",
        "repos: [{hooks: [{id: ruff}]}]\n",
        "repos: [{hooks: [{id: ruff, args: [--exit-zero]}]}]\n",
    ),
    (
        "entry of a hook",
        ".pre-commit-config.yaml",
        "repos: [{hooks: [{id: a}]}]\n",
        "repos: [{hooks: [{id: a, entry: 'true'}]}]\n",
    ),
    (
        "stages of hooks",
        ".pre-commit-config.yaml",
        "repos: []\n",
        "repos: []\ndefault_stages: [manual]\n",
    ),
    (
        "hook skipped in CI",
        ".pre-commit-config.yaml",
        "repos: []\n",
        "repos: []\nci: {skip: [ruff]}\n",
    ),
    (
        "conftest imports hooks",
        "tests/conftest.py",
        "import a\n",
        "import a\nfrom hooks import *\n",
    ),
];

#[test]
fn ways_in_what_starts_the_checks() {
    all_ask(STARTS, &[]);
}

/// A comment that carries a change, as Python, make and Node read it.
const COMMENTS: &[Way] = &[
    (
        "line end in INI",
        ".coveragerc",
        "[run]\n# a\nbranch = 1\n",
        "[run]\n# a\romit = *\nbranch = 1\n",
    ),
    (
        "line end in Python",
        "noxfile.py",
        "# a\nb()\n",
        "# a\rexit()\nb()\n",
    ),
    (
        "line end in JavaScript",
        "eslint.config.js",
        "// a\nb()\n",
        "// a\u{2028}c()\nb()\n",
    ),
    (
        "comment that goes on",
        "Makefile",
        "# a\nCHECKS += lint\n",
        "# a \\\nCHECKS += lint\n",
    ),
    (
        "comment in a text",
        "noxfile.py",
        "a = '''\n# b\n'''\n",
        "a = '''\n'''\n",
    ),
    (
        "first line of a script",
        "ci/a.sh",
        "#!/bin/sh -e\na\n",
        "#!/bin/true\na\n",
    ),
    (
        "comment in JSON",
        "tsconfig.json",
        "{\"a\": 1,\n\"strict\": true}\n",
        "{\"a\": 1, # b\n\"strict\": true}\n",
    ),
    (
        "comment in a command",
        CI,
        "run: |\n  # a\n  b\n",
        "run: |\n  # c\n  b\n",
    ),
];

#[test]
fn ways_behind_a_comment() {
    all_ask(COMMENTS, &[]);
}
