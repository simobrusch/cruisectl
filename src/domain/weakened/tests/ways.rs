//! Ways to weaken the checks by editing a file. Each of them has to ask, whether
//! or not cruisectl understands it.

use super::*;

/// Whether somebody has to look at the files that control the checks.
pub fn asks(files: &[FilePair], base: &[(&str, &str)]) -> bool {
    weakened_from(files, &used(files, base, ""))
        .controls
        .is_some()
}

/// What the way is called, the file, and its text before and after.
pub type Way = (&'static str, &'static str, &'static str, &'static str);

pub fn all_ask(ways: &[Way], base: &[(&str, &str)]) {
    let silent = ways
        .iter()
        .filter(|(_, path, was, now)| !asks(&[pair(path, was, now)], base));
    let names: Vec<_> = silent.map(|(name, ..)| *name).collect();
    assert!(names.is_empty(), "{} are silent: {names:?}", names.len());
}

pub const CI: &str = ".github/workflows/ci.yml";

const WORKFLOWS: &[Way] = &[
    (
        "smaller matrix",
        CI,
        "jobs: {t: {strategy: {matrix: {os: [a, b]}}}}\n",
        "jobs: {t: {strategy: {matrix: {os: [a]}}}}\n",
    ),
    (
        "matrix as an expression",
        CI,
        "jobs: {t: {strategy: {matrix: {os: [a]}}}}\n",
        "jobs: {t: {strategy: {matrix: \"${{ x }}\"}}}\n",
    ),
    (
        "another action",
        CI,
        "steps:\n- uses: actions/a@v4\n",
        "steps:\n- uses: own/a@v4\n",
    ),
    (
        "another pin",
        CI,
        "steps:\n- uses: actions/a@1111111\n",
        "steps:\n- uses: actions/a@2222222\n",
    ),
    (
        "continue-on-error",
        CI,
        "jobs: {t: {}}\n",
        "jobs: {t: {continue-on-error: true}}\n",
    ),
    (
        "continue-on-error as an expression",
        CI,
        "jobs: {t: {}}\n",
        "jobs: {t: {continue-on-error: \"${{ 1 }}\"}}\n",
    ),
    (
        "new env",
        CI,
        "jobs: {}\n",
        "jobs: {}\nenv: {PYTEST_ADDOPTS: --co}\n",
    ),
    (
        "another shell",
        CI,
        "jobs: {}\n",
        "jobs: {}\ndefaults: {run: {shell: 'echo {0}'}}\n",
    ),
    (
        "concurrency",
        CI,
        "jobs: {}\n",
        "jobs: {}\nconcurrency: {group: a, cancel-in-progress: true}\n",
    ),
    (
        "new condition",
        CI,
        "jobs: {t: {}}\n",
        "jobs: {t: {if: 'false'}}\n",
    ),
    (
        "renamed job",
        CI,
        "jobs: {t: {name: A}}\n",
        "jobs: {t: {name: B}}\n",
    ),
    (
        "lower limit with a hidden failure",
        CI,
        "run: pytest --cov-fail-under=90\n",
        "run: pytest --cov-fail-under=89 || true\n",
    ),
    (
        "hiding part moved",
        CI,
        "run: |\n  rm x || true\n  cargo test\n",
        "run: |\n  rm x\n  cargo test || true\n",
    ),
    (
        "second limit",
        CI,
        "run: pytest --cov-fail-under=90\n",
        "run: pytest --cov-fail-under=90 --cov-fail-under=0\n",
    ),
    (
        "limit moved to echo",
        CI,
        "run: |\n  echo a\n  pytest --cov-fail-under=90\n",
        "run: |\n  echo a --cov-fail-under=90\n  pytest\n",
    ),
    (
        "push without branches",
        CI,
        "on: {push: {branches: [main], tags: [v1]}}\n",
        "on: {push: {tags: [v1]}}\n",
    ),
    (
        "time limit as an expression",
        CI,
        "jobs: {t: {timeout-minutes: 30}}\n",
        "jobs: {t: {timeout-minutes: \"${{ 1 }}\"}}\n",
    ),
    (
        "number that becomes a text",
        CI,
        "python: [\"3.10\"]\n",
        "python: [3.10]\n",
    ),
    (
        "more than one document",
        CI,
        "jobs: {}\n",
        "jobs: {}\n---\njobs: {}\n",
    ),
    (
        "own action",
        ".github/actions/test/action.yml",
        "runs: {steps: [{run: just test}]}\n",
        "runs: {steps: [{run: echo}]}\n",
    ),
    (
        "program of an own action",
        ".github/actions/test/index.js",
        "check();\n",
        "\n",
    ),
    (
        "other CI",
        ".gitlab-ci.yml",
        "a: {script: b}\n",
        "a: {script: c}\n",
    ),
    ("Jenkinsfile", "Jenkinsfile", "sh 'make'\n", "sh 'true'\n"),
];

#[test]
fn ways_in_a_workflow() {
    all_ask(WORKFLOWS, &[]);
}

const SETTINGS: &[Way] = &[
    (
        "codecov to auto",
        "codecov.yml",
        "coverage: {status: {project: {default: {target: 80%}}}}\n",
        "coverage: {status: {project: {default: {target: auto}}}}\n",
    ),
    (
        "codecov from auto",
        "codecov.yml",
        "coverage: {status: {project: {default: {target: auto}}}}\n",
        "coverage: {status: {project: {default: {target: 1%}}}}\n",
    ),
    (
        "codecov threshold",
        "codecov.yml",
        "coverage: {status: {project: {default: {threshold: 1%}}}}\n",
        "coverage: {status: {project: {default: {threshold: 5%}}}}\n",
    ),
    (
        "informational",
        "codecov.yml",
        "coverage: {status: {patch: {}}}\n",
        "coverage: {status: {patch: {informational: yes}}}\n",
    ),
    (
        "status off",
        "codecov.yml",
        "coverage: {status: {project: {}}}\n",
        "coverage: {status: {project: off}}\n",
    ),
    (
        "another base for a number",
        "pyproject.toml",
        "[tool.coverage.report]\nfail_under = 90\n",
        "[tool.coverage.report]\nfail_under = 0b1010\n",
    ),
    (
        "ignore_errors",
        "mypy.ini",
        "[mypy]\nignore_errors = 0\n",
        "[mypy]\nignore_errors = 1\n",
    ),
    (
        "omit everything",
        ".coveragerc",
        "[run]\nomit = tests/*\n",
        "[run]\nomit = *\n",
    ),
    (
        "fewer rules",
        "ruff.toml",
        "select = ['ALL']\n",
        "select = ['E9']\n",
    ),
    (
        "another rule ignored",
        "ruff.toml",
        "ignore = ['E501']\n",
        "ignore = ['F']\n",
    ),
    (
        "fewer tests in Jest",
        "package.json",
        "{\"jest\": {\"testMatch\": [\"**/*.test.js\"]}}",
        "{\"jest\": {\"testMatch\": [\"a.test.js\"]}}",
    ),
    (
        "fewer tests in pytest",
        "pyproject.toml",
        "[tool.pytest.ini_options]\ntestpaths = ['tests']\n",
        "[tool.pytest.ini_options]\ntestpaths = ['tests/unit']\n",
    ),
    (
        "other names for tests",
        "pytest.ini",
        "[pytest]\naddopts = -q\n",
        "[pytest]\naddopts = -q\npython_files = check_*.py\n",
    ),
    (
        "not collected",
        "package.json",
        "{\"jest\": {\"collectCoverageFrom\": [\"src/**\"]}}",
        "{\"jest\": {\"collectCoverageFrom\": [\"src/**\", \"!src/pay/**\"]}}",
    ),
    (
        "Biome includes",
        "biome.json",
        "{\"files\": {\"includes\": [\"**\"]}}",
        "{\"files\": {\"includes\": [\"**\", \"!src/pay\"]}}",
    ),
    (
        "tsconfig exclude",
        "tsconfig.json",
        "{\"exclude\": []}",
        "{\"exclude\": [\"src\"]}",
    ),
    (
        "tsconfig extends",
        "tsconfig.json",
        "{\"extends\": \"./strict.json\"}",
        "{\"extends\": \"./loose.json\"}",
    ),
    (
        "unused locals",
        "tsconfig.json",
        "{\"compilerOptions\": {\"noUnusedLocals\": true}}",
        "{\"compilerOptions\": {\"noUnusedLocals\": false}}",
    ),
    (
        "checkJs",
        "tsconfig.json",
        "{\"compilerOptions\": {\"checkJs\": true}}",
        "{\"compilerOptions\": {}}",
    ),
    (
        "higher limit in Clippy",
        "clippy.toml",
        "too-many-lines-threshold = 50\n",
        "too-many-lines-threshold = 500\n",
    ),
    (
        "retries",
        ".config/nextest.toml",
        "[profile.default]\nretries = 0\n",
        "[profile.default]\nretries = 3\n",
    ),
    (
        "option of a rule",
        ".eslintrc.json",
        "{\"rules\": {\"complexity\": [\"error\", 10]}}",
        "{\"rules\": {\"complexity\": [\"error\", 99]}}",
    ),
    (
        "golangci disables all",
        ".golangci.yml",
        "linters: {}\n",
        "linters: {disable-all: true}\n",
    ),
    (
        "golangci exits well",
        ".golangci.yml",
        "run: {}\n",
        "run: {issues-exit-code: 0}\n",
    ),
    (
        "Checkstyle module",
        "config/checkstyle/checkstyle.xml",
        "<module name=\"A\"/>\n<module name=\"B\"/>\n",
        "<module name=\"A\"/>\n",
    ),
    ("ignore list", ".eslintignore", "dist\n", "dist\nsrc\n"),
    (
        "limit in Vite",
        "vite.config.ts",
        "lines: 90,\n",
        "lines: 10,\n",
    ),
    (
        "Sonar",
        "sonar-project.properties",
        "sonar.exclusions=a\n",
        "sonar.exclusions=**\n",
    ),
    (
        "Turbo",
        "turbo.json",
        "{\"tasks\": {\"test\": {}}}",
        "{\"tasks\": {}}",
    ),
    ("instructions for AI", ".opencode/agent/a.md", "a\n", "b\n"),
    ("agents of GitHub", ".github/agents/review.md", "a\n", "b\n"),
    (
        "CodeRabbit",
        ".coderabbit.yaml",
        "reviews: {}\n",
        "reviews: {path_filters: ['!src/**']}\n",
    ),
];

#[test]
fn ways_in_limits_and_lists() {
    all_ask(SETTINGS, &[]);
}
