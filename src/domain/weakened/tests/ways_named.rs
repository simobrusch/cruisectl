//! Files that control the checks because something names them, because of where
//! they are, or because no exception fits.

use super::ways::asks;
use super::*;

const CI: &str = ".github/workflows/ci.yml";

/// The file that names, its text, and a file that has to ask then.
const NAMED: &[(&str, &str, &str)] = &[
    (CI, "run: ./check", "check"),
    (CI, "run: bash gate", "gate"),
    (CI, "run: ../scripts/up.sh", "scripts/up.sh"),
    (
        CI,
        "run: bash $GITHUB_WORKSPACE/scripts/ws.sh",
        "scripts/ws.sh",
    ),
    (
        CI,
        "run: ${{ github.workspace }}/scripts/ws.sh",
        "scripts/ws.sh",
    ),
    (CI, "run: .\\scripts\\win.ps1", "scripts/win.ps1"),
    (CI, "run: node scripts/noext", "scripts/noext.js"),
    (CI, "run: node scripts/folder", "scripts/folder/index.js"),
    (CI, "run: go run ./tools/lint", "tools/lint/main.go"),
    (CI, "run: scripts/check-*.sh", "scripts/check-a.sh"),
    (CI, "run: scripts/**/check-*.sh", "scripts/a/b/check-a.sh"),
    (CI, "run: tools/*/run*a*.sh", "x/tools/b/run-1a-2.sh"),
    (
        CI,
        "steps:\n- {uses: ./tools/flow}",
        "tools/flow/action.yml",
    ),
    (CI, "steps:\n- {uses: ./tools/flow}", "tools/flow/src/a.js"),
    (CI, "steps:\n- uses: ./", "action.yml"),
    (CI, "run: pytest -p tools.quiet", "tools/quiet.py"),
    (CI, "run: python -m gate", "gate.py"),
    (CI, "run: out/scripts/a.sh", "scripts/a.sh"),
    (
        ".cargo/config.toml",
        "[alias]\nxtask = \"run --package xtask --\"",
        "xtask/src/main.rs",
    ),
    (CI, "run: cargo run -p gate -- a", "tools/gate/src/main.rs"),
    (
        "tsconfig.json",
        "{\"extends\": \"./configs/strict.json\"}",
        "configs/strict.json",
    ),
    (
        "web/tsconfig.json",
        "{\"extends\": \"../configs/strict\"}",
        "configs/strict.json",
    ),
    ("CLAUDE.md", "See @docs/rules.md.", "docs/rules.md"),
    ("CLAUDE.md", "@RULES.md", "RULES.md"),
    (
        "eslint.config.js",
        "import a from './lint/rules.js';",
        "lint/rules.js",
    ),
    ("web/eslint.config.js", "require('./rules')", "web/rules.js"),
    (
        "package.json",
        "{\"jest\": {\"setupFiles\": [\"<rootDir>/test/setup.js\"]}}",
        "test/setup.js",
    ),
    (
        "pyproject.toml",
        "[tool.poe.tasks]\ncheck = 'python tools/check.py'",
        "tools/check.py",
    ),
    (
        "pyproject.toml",
        "[tool.hatch.envs.a.scripts]\ncheck = 'tools/check.py'",
        "tools/check.py",
    ),
    // Only the lists themselves are left out, not what checks them.
    (CI, "run: tools/check-lock.sh", "tools/check-lock.sh"),
    (CI, "run: tools/a-lock.json.sh a", "tools/a-lock.json.sh"),
    (CI, "run: ./requirements-check.sh", "requirements-check.sh"),
    (
        CI,
        "run: python tools/requirements_check.py",
        "tools/requirements_check.py",
    ),
    (
        "composer.json",
        "{\"scripts\": {\"check\": \"php tools/check.php\"}}",
        "tools/check.php",
    ),
    (
        "deno.json",
        "{\"tasks\": {\"check\": \"deno run -A tools/check.ts\"}}",
        "tools/check.ts",
    ),
    (
        "mise.toml",
        "[tasks.check]\nrun = 'bash tools/check.sh'",
        "tools/check.sh",
    ),
    (
        ".mise.toml",
        "[tasks.check]\nrun = 'bash tools/check.sh'",
        "tools/check.sh",
    ),
    (
        "Earthfile",
        "check:\n    RUN bash tools/check.sh",
        "tools/check.sh",
    ),
    (
        CI,
        "run: cargo run --manifest-path tools/gate/Cargo.toml",
        "tools/gate/src/main.rs",
    ),
    (CI, "run: cargo run --bin gate", "src/bin/gate.rs"),
    (CI, "run: cargo run --bin gate", "src/bin/gate/main.rs"),
    (CI, "run: cargo run --example gate", "examples/gate.rs"),
    (
        CI,
        "run: cargo +nightly run -p gate",
        "tools/gate/src/main.rs",
    ),
    (
        CI,
        "run: |\n  cargo -q run \\\n    -p gate",
        "tools/gate/src/main.rs",
    ),
    (
        CI,
        "run: |\n  cargo run -p \\\n    gate",
        "tools/gate/src/main.rs",
    ),
    (
        CI,
        "run: cargo nextest run && cargo run -p gate",
        "tools/gate/src/main.rs",
    ),
    (
        ".cargo/config.toml",
        "[alias]\ngate = 'run -p gate'",
        "tools/gate/src/main.rs",
    ),
    // A name that only the run knows.
    (CI, "run: bash tools/$TASK.sh", "tools/lint.sh"),
    (CI, "run: bash tools/${TASK}.sh", "tools/lint.sh"),
    (
        CI,
        "run: bash \"tools/${{ matrix.task }}.sh\"",
        "tools/lint.sh",
    ),
    (CI, "run: bash tools/\"$TASK\".sh", "tools/lint.sh"),
    (CI, "run: bash $ROOT/tools/$TASK", "tools/lint"),
    (CI, "run: tools/check-$OS.sh", "tools/check-mac.sh"),
    (CI, "run: tools/check-$OS.sh", "tools/mac"),
    (CI, "run: tools/$OS/check.sh", "tools/mac/check.sh"),
    (CI, "run: tools\\%TASK%.bat", "tools/lint.bat"),
    (
        "justfile",
        "a b:\n    bash tools/{{ b }}.sh",
        "tools/lint.sh",
    ),
    ("Makefile", "a:\n\tbash tools/$(TASK).sh", "tools/lint.sh"),
    ("Makefile", "%:\n\tbash tools/$@.sh", "tools/lint.sh"),
    (
        "Makefile",
        "a:\n\tfor f in b c; do bash tools/$$f.sh; done",
        "tools/lint.sh",
    ),
];

#[test]
fn what_a_text_of_the_base_names_asks() {
    let silent = NAMED.iter().filter(|(from, text, path)| {
        let changes = pair(path, "a = 1\n", "a = 2\n");
        let is_new = created(path, "a = 2\n");
        !asks(&[changes], &[(from, text)]) || !asks(&[is_new], &[(from, text)])
    });
    let silent: Vec<_> = silent.map(|(_, text, _)| *text).collect();
    assert!(silent.is_empty(), "{} are silent: {silent:?}", silent.len());
}

/// They change with every dependency.
#[test]
fn a_list_of_dependencies_asks_nothing() {
    let base = [(
        CI,
        "run: b tools/package-lock.json tools/uv.lock tools/go.mod tools/requirements-dev.txt tools/requirements.in",
    )];
    for path in [
        "tools/package-lock.json",
        "tools/uv.lock",
        "tools/go.mod",
        "tools/requirements-dev.txt",
        "tools/requirements.in",
    ] {
        assert!(!asks(&[pair(path, "a\n", "b\n")], &base), "{path}");
    }
}

/// A script that only another script starts stays open.
#[test]
fn it_is_followed_one_step() {
    let base = [
        (CI, "run: just check"),
        ("justfile", "check:\n    tools/one.sh"),
        ("tools/one.sh", "python tools/two.py"),
    ];
    for (path, is_asked) in [("tools/one.sh", true), ("tools/two.py", false)] {
        assert_eq!(asks(&[created(path, "a\n")], &base), is_asked, "{path}");
    }
}

/// Settings and instructions list what they are about, and patterns a sort of
/// files.
#[test]
fn what_is_only_listed_stays_silent() {
    let base = [
        (CI, "run: eslint src/**/*.ts 'lib/*' scripts/**/check-*.sh"),
        (".oxfmtrc.json", "{\"ignorePatterns\": [\"tools/gen.ts\"]}"),
        ("mkdocs.yml", "nav: [tools/pages.py]"),
        (".github/labeler.yml", "docs: ['tools/made.py']"),
        ("Cargo.toml", "[[bin]]\npath = 'tools/start.rs'"),
        ("AGENTS.md", "The payments are in tools/pay.rs."),
        ("CLAUDE.md", "See https://a.example/tools/log.py"),
        ("vite.config.ts", "a.replace(/\\/\\*\\*\\s*[#@]b/, '')"),
        (
            "composer.json",
            "{\"autoload\": {\"files\": [\"tools/start.php\"]}, \"scripts\": {}}",
        ),
        ("deno.json", "{\"fmt\": {\"include\": [\"tools/a.ts\"]}}"),
        ("codecov.yml", "ignore: [tools/$A.py]"),
        ("ci/a.sh", "cp $A/$B dist/$A.rs /tmp/$B v$A"),
        ("ci/b.sh", "cargo nextest run -p nx; cargo test -p nx"),
    ];
    for path in [
        "src/a.ts",
        "src/a/b.ts",
        "docs/a/check-a.sh",
        "scripts/check-a.py",
        "lib/a.js",
        "tools/gen.ts",
        "tools/pages.py",
        "tools/made.py",
        "tools/start.rs",
        "tools/pay.rs",
        "tools/log.py",
        "web/lib/src/start.ts",
        "tools/start.php",
        "tools/a.ts",
        "src/view.rs",
        "nx/src/b.rs",
    ] {
        assert!(!asks(&[pair(path, "a\n", "b\n")], &base), "{path}");
    }
}

#[test]
fn the_command_of_the_user_names_files() {
    let files = [pair("tools/gate.sh", "a\n", "b\n")];
    let used = used(&files, &[], "bash tools/gate.sh");
    assert!(weakened_from(&files, &used).controls.is_some());
}

/// Each of these looks like a file that has nothing to do with checks.
#[test]
fn no_exception_goes_too_far() {
    for path in [
        ".github/workflows/pull_request_template.yml",
        ".github/workflows/pull_request_template.md",
        ".github/ISSUE_TEMPLATE_x/action.yml",
        ".github/actions/issue_template/action.yml",
        ".github/actions/a/.vscode/index.js",
        ".github/workflows/.gitkeep",
        ".github/PULL_REQUEST_TEMPLATE/a/b.md",
        ".husky/tailwind.config.js",
        "ci/libs.versions.toml",
    ] {
        assert!(asks(&[created(path, "a\n")], &[]), "{path}");
    }
}

#[test]
fn settings_ask_wherever_tools_look() {
    for path in [
        "pylintrc",
        "karma.conf.js",
        "tox.toml",
        "pytest.toml",
        "vitest.workspace.ts",
        "eslint-suppressions.json",
        "ty.toml",
        "mise.toml",
        "tslint.json",
        "config/suppressions.xml",
        "CODEOWNERS",
        "Gruntfile.js",
        "uv.toml",
        "analysis_options.yaml",
        "phpstan.neon",
        "CMakeLists.txt",
        "Dockerfile",
        "docker-compose.yml",
        "tool-of-tomorrow.toml",
        "web/tool-of-tomorrow.json",
    ] {
        let manifest = [("web/package.json", "{}")];
        assert!(asks(&[created(path, "a\n")], &manifest), "{path}");
    }
}

/// These stay silent, each for a reason.
#[test]
fn what_stays_silent() {
    let workflow = "on: {push: {paths: [src/filter.py]}}\njobs: {a: {steps: [{run: node index.js}, {run: cargo nextest run -p pay}]}}";
    let package = "{\"main\": \"lib/start.js\", \"types\": \"lib/start.d.ts\"}";
    let base = [
        (CI, workflow),
        ("package.json", package),
        ("web/package.json", "{}"),
        ("deny.toml", ""),
    ];
    for (path, why) in [
        (".gitignore", "it says what isn't in Git"),
        ("web/index.js", "each folder can have one"),
        ("lib/start.js", "it is the program itself"),
        ("lib/start.d.ts", "it is the program itself"),
        ("src/filter.py", "it only says when a workflow runs"),
        ("pay/src/lib.rs", "its tests run, not the program"),
        ("data/a.json", "it isn't next to a manifest"),
    ] {
        assert!(!asks(&[pair(path, "a\n", "b\n")], &base), "{path}: {why}");
    }
    let harmless = [
        // Whoever uses it has to turn it on.
        (
            "Cargo.toml",
            "[dependencies]\n",
            "[dependencies]\na = { version = '1', optional = true }\n",
        ),
        // It looks like the version of something.
        (
            "pom.xml",
            "<max.errors.version>1</max.errors.version>\n",
            "<max.errors.version>2</max.errors.version>\n",
        ),
    ];
    for (path, was, now) in harmless {
        assert!(!asks(&[pair(path, was, now)], &base), "{path}");
    }
}
