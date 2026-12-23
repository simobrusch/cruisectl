//! Logs of common tools, in the format GitHub uses.

use super::tests::{EXIT, found, step};

/// Checks the message, a line that must be shown with it, and the place.
fn check(command: &str, output: &str, message: &str, shown: &str, place: Option<(&str, u32)>) {
    let earlier = step("./prepare.sh", "error: no cache yet, building everything");
    let later = "Post job cleanup.\nerror: unrelated\n";
    let log = earlier + &step(command, output) + EXIT + later;
    let (found, finding) = found(&log).unwrap_or_else(|| panic!("nothing found: {command}"));
    assert_eq!(found, message, "{command}");
    assert!(
        finding.text.iter().any(|line| line == shown),
        "{finding:#?}"
    );
    let at = finding.place.as_ref().map(|p| (p.path.as_str(), p.line));
    assert_eq!(
        at,
        place.map(|(path, line)| (path, Some(line))),
        "{command}"
    );
}

#[test]
fn cargo_build() {
    let output = "\
\u{1b}[1m\u{1b}[92m   Compiling\u{1b}[0m shop v0.1.0 (/home/runner/work/shop/shop)
\u{1b}[1m\u{1b}[33mwarning\u{1b}[0m\u{1b}[1m: unused variable: `error`\u{1b}[0m
 \u{1b}[1m\u{1b}[94m--> \u{1b}[0msrc/lib.rs:2:9

\u{1b}[1m\u{1b}[91merror[E0308]\u{1b}[0m\u{1b}[1m: mismatched types\u{1b}[0m
  \u{1b}[1m\u{1b}[94m--> \u{1b}[0msrc/cart.rs:12:5
   |
12 |     total
   |     ^^^^^ expected `u32`, found `u64`

error[E0425]: cannot find value `sum` in this scope
error: could not compile `shop` (lib) due to 2 previous errors; 1 warning emitted";
    check(
        "cargo build",
        output,
        "error[E0308]: mismatched types",
        "   |     ^^^^^ expected `u32`, found `u64`",
        Some(("src/cart.rs", 12)),
    );
}

#[test]
fn cargo_test() {
    let output = "\
running 2 tests
test cart::tests::adds ... FAILED
test cart::tests::empty ... ok

failures:

---- cart::tests::adds stdout ----

thread 'cart::tests::adds' (8579) panicked at src/cart.rs:40:9:
assertion `left == right` failed
  left: 4
 right: 5
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace


failures:
    cart::tests::adds

test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

error: test failed, to rerun pass `--lib`";
    check(
        "cargo test",
        output,
        "thread 'cart::tests::adds' (8579) panicked at src/cart.rs:40:9:",
        " right: 5",
        Some(("src/cart.rs", 40)),
    );
}

#[test]
fn npm_script() {
    let output = "
> shop@1.0.0 build
> tsc -p .

src/cart.ts(12,5): error TS2322: Type 'string' is not assignable to type 'number'.
npm error Lifecycle script `build` failed with error:
npm error code 2
npm error path /home/runner/work/shop/shop
npm error command failed
npm error command sh -c tsc -p .";
    let message =
        "src/cart.ts(12,5): error TS2322: Type 'string' is not assignable to type 'number'.";
    check(
        "npm run build",
        output,
        message,
        message,
        Some(("src/cart.ts", 12)),
    );
}

#[test]
fn npm_install() {
    let output = "\
npm warn deprecated glob@7.2.3: Glob versions prior to v9 are no longer supported
npm error code ERESOLVE
npm error ERESOLVE could not resolve
npm error
npm error While resolving: shop@1.0.0
npm error A complete log of this run can be found in: /home/runner/.npm/_logs/debug-0.log";
    check(
        "npm ci",
        output,
        "npm error code ERESOLVE",
        "npm error While resolving: shop@1.0.0",
        None,
    );
}

#[test]
fn vitest_and_jest() {
    let output = "
 ❯ src/cart.test.ts (2 tests | 1 failed) 5ms
   × adds 3ms
     → expected 3 to be 4 // Object.is equality

⎯⎯⎯⎯⎯⎯⎯ Failed Tests 1 ⎯⎯⎯⎯⎯⎯⎯

 FAIL  src/cart.test.ts > adds
AssertionError: expected 3 to be 4 // Object.is equality

 ❯ src/cart.test.ts:8:23

 Test Files  1 failed (1)
npm error code ELIFECYCLE
npm error errno 1";
    check(
        "npm test",
        output,
        " FAIL  src/cart.test.ts > adds",
        "AssertionError: expected 3 to be 4 // Object.is equality",
        Some(("src/cart.test.ts", 8)),
    );
    let output = "\
PASS src/price.test.js
FAIL src/cart.test.js
  ● adds

    expect(received).toBe(expected) // Object.is equality

    Expected: 4
    Received: 3

      at Object.toBe (src/cart.test.js:8:23)";
    check(
        "npx jest",
        output,
        "FAIL src/cart.test.js",
        "    Received: 3",
        None,
    );
}

#[test]
fn pytest() {
    let output = "\
============================= test session starts ==============================
collected 2 items

tests/test_cart.py F.                                                    [100%]

=================================== FAILURES ===================================
__________________________________ test_total __________________________________

    def test_total():
>       assert total([1, 2]) == 4
\u{1b}[1m\u{1b}[31mE       assert 3 == 4\u{1b}[0m
E        +  where 3 = total([1, 2])

tests/test_cart.py:8: AssertionError
=========================== short test summary info ============================
FAILED tests/test_cart.py::test_total - assert 3 == 4
========================= 1 failed, 1 passed in 0.03s ==========================";
    check(
        "pytest",
        output,
        "E       assert 3 == 4",
        ">       assert total([1, 2]) == 4",
        Some(("tests/test_cart.py", 8)),
    );
}

#[test]
fn python_script() {
    let output = "\
Traceback (most recent call last):
  File \"/home/runner/work/shop/shop/tools/sync.py\", line 21, in <module>
    main()
KeyError: 'SHOP_URL'";
    check(
        "python tools/sync.py",
        output,
        "KeyError: 'SHOP_URL'",
        "    main()",
        Some(("tools/sync.py", 21)),
    );
}

#[test]
fn go_test() {
    let output = "\
ok  \texample.test/shop/price\t0.002s
--- FAIL: TestTotal (0.00s)
    cart_test.go:12: got 3, want 4
FAIL
FAIL\texample.test/shop/cart\t0.003s
FAIL";
    check(
        "go test ./...",
        output,
        "--- FAIL: TestTotal (0.00s)",
        "    cart_test.go:12: got 3, want 4",
        Some(("cart_test.go", 12)),
    );
    let output = "\
# example.test/shop/cart [example.test/shop/cart.test]
cart/cart.go:10:2: undefined: price
FAIL\texample.test/shop/cart [build failed]
FAIL";
    check(
        "go test ./...",
        output,
        "cart/cart.go:10:2: undefined: price",
        "# example.test/shop/cart [example.test/shop/cart.test]",
        Some(("cart/cart.go", 10)),
    );
}

#[test]
fn shell_script() {
    let output = "\
Uploading the shop
cp: cannot stat 'dist/old': No such file or directory
Trying the new folder
./deploy.sh: line 14: kubectl: command not found";
    let message = "./deploy.sh: line 14: kubectl: command not found";
    check("./deploy.sh", output, message, message, None);
    let output = "Checking the version\nfatal: not a git repository (or any parent): .git";
    let message = "fatal: not a git repository (or any parent): .git";
    check("./deploy.sh", output, message, message, None);
    let output = "Checking the bucket\nDeploy failed: the bucket is gone\nSee the handbook";
    let message = "Deploy failed: the bucket is gone";
    check("./deploy.sh", output, message, message, None);
}

#[test]
fn docker_build() {
    let output = "\
#1 [internal] load build definition from Dockerfile
#1 DONE 0.0s
#9 [4/5] RUN npm ci
#9 0.812 npm warn deprecated glob@7.2.3
#9 1.204 npm error code EUSAGE
#9 1.204 npm error `npm ci` can only install with an existing package-lock.json
#9 ERROR: process \"/bin/sh -c npm ci\" did not complete successfully: exit code: 1
------
 > [4/5] RUN npm ci:
1.204 npm error code EUSAGE
------
Dockerfile:5
--------------------
   5 | >>> RUN npm ci
--------------------
ERROR: failed to build: failed to solve: process \"/bin/sh -c npm ci\" did not complete successfully: exit code: 1";
    check(
        "docker build .",
        output,
        "#9 1.204 npm error code EUSAGE",
        "#9 1.204 npm error `npm ci` can only install with an existing package-lock.json",
        Some(("Dockerfile", 5)),
    );
    let output = "\
#3 ERROR: node:99-slim: not found
------
Dockerfile:1
ERROR: failed to build: failed to solve: node:99-slim: not found";
    check(
        "docker build .",
        output,
        "#3 ERROR: node:99-slim: not found",
        "#3 ERROR: node:99-slim: not found",
        Some(("Dockerfile", 1)),
    );
}

#[test]
fn other_tools() {
    for (command, output, message) in [
        (
            "eslint .",
            "/home/runner/work/shop/shop/src/a.js\n  3:5  error  'x' is not defined  no-undef\n\n✖ 1 problem (1 error, 0 warnings)",
            "  3:5  error  'x' is not defined  no-undef",
        ),
        (
            "make",
            "gcc -c a.c\na.c:3:5: warning: unused\na.c:4:5: error: expected ';'\nmake: *** [Makefile:2: a.o] Error 1",
            "a.c:4:5: error: expected ';'",
        ),
        (
            "npx tap",
            "not ok 1 - later # TODO\nok 2 - a\nnot ok 3 - b\n  ---",
            "not ok 3 - b",
        ),
        (
            "terraform plan",
            "╷\n│ Error: Invalid reference\n│ \n│   on main.tf line 3",
            "│ Error: Invalid reference",
        ),
        (
            "mvn verify",
            "[INFO] Building shop\n[ERROR] COMPILATION ERROR :\n[INFO] BUILD FAILURE",
            "[ERROR] COMPILATION ERROR :",
        ),
        (
            "cargo fmt --check",
            "Diff in /home/runner/work/shop/shop/src/a.rs:3:\n-a\n+b",
            "Diff in /home/runner/work/shop/shop/src/a.rs:3:",
        ),
        (
            "cargo nextest run",
            "        FAIL [   0.238s] ( 4/21) shop cart::adds\n  stderr ───\n    thread 'cart::adds' panicked at src/a.rs:3:5:\n    no total\nerror: test run failed",
            "    thread 'cart::adds' panicked at src/a.rs:3:5:",
        ),
    ] {
        let log = step(command, output) + EXIT;
        let (found, _) = found(&log).unwrap_or_else(|| panic!("nothing found: {command}"));
        assert_eq!(found, message, "{command}");
    }
}
