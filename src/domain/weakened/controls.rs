//! Which files control the checks, judged by their paths alone.

use super::reading::{extension, file_name, folders};
use super::tree::has;

/// Folders with nothing but settings and commands, besides those with a dot.
const FOLDERS: &str = "buildsrc ci gradle";
/// Those at the root with a dot that have nothing to do with checks.
const APART_FOLDERS: &str = ".changes .changeset .idea .vscode";
/// The same for files outside of all folders with a dot.
const APART_FILES: &str = ".dockerignore .ds_store .env.example .gitignore .gitkeep .keep \
    .mailmap .npmignore postcss.config.js postcss.config.mjs tailwind.config.js \
    tailwind.config.ts";
const VERSIONS_OF_GRADLE: &str = "gradle/libs.versions.toml";
/// Files next to a manifest that look like settings and are none.
const DOCUMENTS: &str = "authors changelog copying license license-apache license-mit notice \
    npm-shrinkwrap.json package-lock.json pnpm-lock.yaml readme version";
const MANIFESTS: &str = "build.gradle build.gradle.kts cargo.toml composer.json go.mod \
    package.json pom.xml pyproject.toml setup.cfg setup.py";

/// What starts the checks, settings of the tools, and instructions for an AI.
/// Next to a manifest most of them need no name here.
const NAMES: &str = "_typos.toml action.yaml action.yml agent.md agents.md agents.override.md \
    analysis_options.yaml appveyor.yml azure-pipelines.yml biome.json biome.jsonc \
    bitbucket-pipelines.yml buf.yaml bunfig.toml cargo.toml checkstyle.xml claude.local.md \
    claude.md clippy.toml cloudbuild.yaml cmakelists.txt codecov.yaml codecov.yml codeowners \
    conftest.py cspell.json deno.json deno.jsonc deny.toml docker-compose.yml dockerfile \
    earthfile gemini.md gitleaks.toml gnumakefile go.work gradle.properties gradlew gradlew.bat \
    gruntfile.js gulpfile.js jenkinsfile jsconfig.json justfile lerna.json lint.xml magefile.go \
    makefile mise.toml mvnw mvnw.cmd mypy.ini nextest.toml noxfile.py nx.json package.json \
    phpstan.neon phpunit.xml pnpm-workspace.yaml pom.xml pylintrc pyproject.toml \
    pyrightconfig.json pytest.ini pytest.toml rakefile review.md ruff.toml rust-toolchain \
    rust-toolchain.toml rustfmt.toml setup.cfg skill.md sonar-project.properties tarpaulin.toml \
    taskfile.yaml taskfile.yml tox.ini tox.toml tslint.json turbo.json ty.toml typos.toml uv.toml";
/// The names of tools for Java that are a part of many names.
const JAVA: [&str; 5] = ["checkstyle", "detekt", "findbugs", "pmd", "spotbugs"];
/// The end of a program that is the setting of a tool, as in `vite.config.ts`.
const PROGRAMS: &str = "cjs cts js json jsonc mjs mts ts yaml yml";

/// Files that hold commands, though they look like settings.
const COMMANDS: &str = ".mise.toml action.yaml action.yml azure-pipelines.yml \
    bitbucket-pipelines.yml cloudbuild.yaml composer.json deno.json deno.jsonc dockerfile \
    earthfile gnumakefile jenkinsfile justfile makefile mise.toml package.json pyproject.toml \
    rakefile taskfile.yaml taskfile.yml tox.ini";
const WITH_COMMANDS: &str = ".buildkite .cargo .circleci .githooks .husky actions ci workflows";

/// Whether a file has commands in it. Otherwise it also lists what it is about.
pub(super) fn has_commands(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = file_name(&lower);
    let starts = [
        ".cirrus",
        ".drone",
        ".gitlab-ci",
        ".lefthook",
        ".pre-commit",
        ".travis",
        ".woodpecker",
        "lefthook",
        "makefile.",
    ];
    has(COMMANDS, name)
        || has("just mk ps1 py sh", extension(name))
        || starts.iter().any(|start| name.starts_with(start))
        || folders(&lower).any(|folder| has(WITH_COMMANDS, folder))
        // It is only known because the user's own command names it.
        || !controls_checks(path) && !is_settings(name)
}

pub(super) fn is_manifest(path: &str) -> bool {
    has(MANIFESTS, &file_name(path).to_ascii_lowercase())
}

/// Whether a file next to a manifest looks like settings.
pub(super) fn is_like_settings(path: &str) -> bool {
    let name = file_name(path).to_ascii_lowercase();
    (is_settings(&name) || !name.contains('.')) && !has(DOCUMENTS, &name)
}

fn is_settings(name: &str) -> bool {
    has("cfg ini json neon toml xml yaml yml", extension(name))
}

pub(super) fn controls_checks(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = file_name(&lower);
    let end = extension(name);
    let is_program = has(PROGRAMS, end);
    let is_config = [".conf.", ".config.", ".workspace."]
        .iter()
        .any(|part| name.contains(part));
    !is_apart(&lower)
        && (name.starts_with('.')
            || folders(&lower).any(|folder| folder.starts_with('.') || has(FOLDERS, folder))
            || has(NAMES, name)
            || has("gradle just mdc mk", end)
            || name.ends_with(".gradle.kts")
            || name.starts_with("makefile.")
            || name.starts_with("lefthook")
            || name.contains("suppressions")
            || is_config && is_program
            || name.contains("tsconfig") && end == "json"
            || JAVA.iter().any(|tool| name.contains(tool)) && has("xml yaml yml", end))
}

/// Each exception is a whole path, or a whole name at a place that no tool reads.
fn is_apart(lower: &str) -> bool {
    let name = file_name(lower);
    let templates = lower
        .strip_prefix(".github/pull_request_template")
        .unwrap_or_default();
    let is_template = templates == ".md"
        || templates.starts_with('/') && folders(templates).count() == 1 && extension(name) == "md";
    let first = lower.split_once('/').map_or("", |(first, _)| first);
    let is_hidden = folders(lower).any(|folder| folder.starts_with('.'));
    is_template
        || lower.starts_with(".github/issue_template/")
        || lower == VERSIONS_OF_GRADLE
        || has(APART_FOLDERS, first)
        || has(APART_FILES, name) && !is_hidden
}
