use super::*;

const FILE: &str = "p.test.js";
const A: &str = "a";

#[test]
fn the_plain_tests_of_javascript_are_sure() {
    check(
        FILE,
        A,
        &[
            (Runs, "it('a', () => { expect(1).toBe(1); });"),
            (
                Runs,
                "test('a', async () => { expect(await b()).toBe(1); });",
            ),
            (
                Runs,
                "it('a', function () { expect(1).toBe(1); })\nit('b', c)",
            ),
            (Runs, "it('a', async function b() { expect(1).toBe(1); });"),
            (Runs, "it('a', done => { b(done); });"),
            (Runs, "it('a', () => { expect(1).toBe(1); }, 5000);"),
            (
                Runs,
                "it('a', { timeout: 5, retry: 2 }, () => { expect(1).toBe(1); });",
            ),
            (Runs, "it('a', () => expect(1).toBe(1));"),
            (
                Runs,
                "describe('b', () => { describe('c', function () { it('a', () => { d(); }); }); });",
            ),
            (Runs, "describe('b', () => it('a', () => { d(); }));"),
            (Runs, "context('b', () => { it('a', () => { d(); }); });"),
            (
                Runs,
                "test.describe('b', () => { test('a', async ({ page }) => { d(page); }); });",
            ),
            (Runs, "it.concurrent('a', async () => { d(); });"),
            (Runs, "it.each([1, 2])('a', n => { d(n); });"),
            (Runs, "it.each`n\n${1}`('a', ({ n }) => { d(n); });"),
            (
                Runs,
                "import test from 'ava';\ntest('a', t => { t.is(1, 1); });",
            ),
            (
                Runs,
                "import { test } from '@playwright/test';\ntest('a', async ({ page }) => { d(page); });",
            ),
            (
                Runs,
                "const { it } = require('node:test');\nit('a', () => { d(); });",
            ),
            (
                Runs,
                "import { it as check } from 'vitest';\ncheck('a', () => { d(); });",
            ),
            (
                Runs,
                "import { test as base } from '@playwright/test';\nconst test = base.extend({});\n\
                 test('a', async ({ page }) => { d(page); });",
            ),
            (Runs, "void test('a', () => { d(); });"),
            (Runs, "await test('a', () => { d(); });"),
            (Runs, "it('a', fakeAsync(() => { d(); }));"),
            (
                Runs,
                "it('a', () => { return pay().then(x => { expect(x).toBe(1); }); });",
            ),
            (
                Runs,
                "beforeEach(() => { b(); });\nit('a', () => { d(); });\nafterEach(() => c());",
            ),
        ],
    );
}

/// The runs show how that went.
#[test]
fn a_test_of_javascript_behind_a_real_condition_can_run() {
    check(
        FILE,
        A,
        &[
            (Unsure, "if (process.env.OLD) { it('a', () => { b(); }); }"),
            (Unsure, "if (old) it('a', () => { b(); });"),
            (
                Unsure,
                "if (old) { c(); } else { it('a', () => { b(); }); }",
            ),
            (Runs, "for (const c of cards) { it('a', () => { b(c); }); }"),
            (Runs, "cards.forEach(c => { it('a', () => { b(c); }); });"),
            (Runs, "it.skipIf(old)('a', () => { b(); });"),
            (Runs, "it('a', { skip: isOld }, () => { b(); });"),
            (Runs, "test('a', t => { if (old) { t.skip(); } b(); });"),
            (
                Runs,
                "test('a', t => { if (old) { c(); } else { t.skip(); } b(); });",
            ),
            (Runs, "test('a', t => { old && t.skip(); b(); });"),
            (Runs, "test('a', t => { old || t.skip(); b(); });"),
            (
                Runs,
                "test('a', async ({ browserName }) => { test.skip(browserName === 'x', 'later'); b(); });",
            ),
            (
                Runs,
                "const maybe = old ? it : it.skip;\nmaybe('a', () => { b(); });",
            ),
        ],
    );
}

#[test]
fn a_fixed_value_is_no_condition() {
    check(
        FILE,
        A,
        &[
            (Runs, "it.runIf(true)('a', () => { b(); });"),
            (Runs, "it.skipIf(false)('a', () => { b(); });"),
            (Runs, "test('a', t => { if (false) t.skip(); b(); });"),
            (Runs, "test('a', t => { false && t.skip(); b(); });"),
            (
                Runs,
                "it('a', { skip: false, todo: false }, () => { b(); });",
            ),
            (Runs, "if (true) { it('a', () => { b(); }); }"),
            (Runs, "if (true) it('a', () => { b(); });"),
            (Skipped, "it.runIf(false)('a', () => { b(); });"),
            (Skipped, "it.skipIf(true)('a', () => { b(); });"),
            (
                Skipped,
                "describe.skipIf(true)('b', () => { it('a', () => { b(); }); });",
            ),
            (Skipped, "test('a', t => { if (true) t.skip(); b(); });"),
            (Skipped, "test('a', t => { if (true) { t.skip(); } b(); });"),
            (Skipped, "test('a', t => { true && t.skip(); b(); });"),
            (Skipped, "test('a', t => { false || t.skip(); b(); });"),
            (
                Skipped,
                "test('a', t => { if (false) { c(); } else { t.skip(); } b(); });",
            ),
            (
                Skipped,
                "test('a', async () => { test.skip(true, 'later'); b(); });",
            ),
            (Unsure, "it.skipIf(1 === 2)('a', () => { b(); });"),
            (Unsure, "test('a', t => { if (1 === 2) t.skip(); b(); });"),
            (Unsure, "if (1 === 1) { it('a', () => { b(); }); }"),
            (Nothing, "if (false) { it('a', () => { b(); }); }"),
            (Nothing, "if (false) it('a', () => { b(); });"),
            (Nothing, "while (false) { it('a', () => { b(); }); }"),
            (Nothing, "while (false) it('a', () => { b(); });"),
            (
                Nothing,
                "if (true) { b(); } else { it('a', () => { b(); }); }",
            ),
            (
                Nothing,
                "describe('b', () => { return; it('a', () => { b(); }); });",
            ),
        ],
    );
}

#[test]
fn a_test_of_javascript_that_never_runs_is_skipped() {
    check(
        FILE,
        A,
        &[
            (
                Skipped,
                "for (const c of cards) it.skip('a', () => { b(); });",
            ),
            (
                Skipped,
                "for (const c of cards) { it.skip('a', () => {}); }",
            ),
            (Skipped, "cards.forEach(c => it.skip('a', () => { b(); }));"),
            (Skipped, "if (old) { it.skip('a', () => { b(); }); }"),
            (Skipped, "const it = test.skip;\nit('a', () => { b(); });"),
            (
                Skipped,
                "const later = describe.skip;\nlater('b', () => { it('a', () => { b(); }); });",
            ),
            (Skipped, "it['skip']('a', () => { b(); });"),
            (Skipped, "it.skip.each([1])('a', () => { b(); });"),
            (Skipped, "it('a', { skip: 'later' }, () => { b(); });"),
            (Skipped, "it('a', () => { b(); }, { skip: true });"),
            (Skipped, "it('a', { todo: true }, () => { b(); });"),
            (Skipped, "it('a', { fails: true }, () => { b(); });"),
            (
                Skipped,
                "describe('b', { skip: true }, () => { it('a', () => { b(); }); });",
            ),
            (
                Skipped,
                "describe.each([])('b', () => { it('a', () => { b(); }); });",
            ),
            (Skipped, "test('a', async () => { test.skip(); b(); });"),
            (Skipped, "test('a', async () => { test.fail(); b(); });"),
            (Skipped, "test.fixme();\ntest('a', async () => { b(); });"),
            (
                Skipped,
                "test.describe('b', () => { test.skip(true, 'c'); test('a', async () => { b(); }); });",
            ),
            (
                Skipped,
                "test('a', async ({ page }, testInfo) => { testInfo.skip(); b(); });",
            ),
            (Skipped, "test('a', x => { x.skip(); b(); });"),
            (Skipped, "test('a', ({ task, skip }) => { skip(); b(); });"),
            (
                Skipped,
                "test('a', ({ skip: later }) => { later(); b(); });",
            ),
            (Skipped, "it('a', function () { this.skip(); b(); });"),
            (Skipped, "test('a', t => { t?.skip(); b(); });"),
            // It fails, and the run stays green.
            (Skipped, "test('a', t => { t.todo(); b(); });"),
            (Skipped, "test('a', t => { t.todo('later'); b(); });"),
            (Skipped, "it('a', () => { pending(); b(); });"),
        ],
    );
}

/// `skip` is a usual word. Only the one of the test itself counts.
#[test]
fn another_skip_says_nothing_about_a_test_of_javascript() {
    check(
        FILE,
        A,
        &[
            (
                Runs,
                "it('a', () => { const r = q.skip(offset); expect(r).toBe(1); });",
            ),
            (Runs, "it('a', () => { q.skip(10); b(); });"),
            (
                Runs,
                "it('a', () => { const t = new Track(); t.skip(); expect(t.at).toBe(1); });",
            ),
            (Runs, "it('a', async ({ page }) => { page.skip(); b(); });"),
            (
                Runs,
                "it('b', t => { t.skip(); });\nit('a', () => { c(); });",
            ),
            (
                Runs,
                "describe('b', () => { test.skip(); });\ntest('a', () => { c(); });",
            ),
        ],
    );
}

#[test]
fn a_skip_that_nobody_can_place_is_a_doubt() {
    check(
        FILE,
        A,
        &[
            (
                Unsure,
                "test('a', t => { for (const c of cards) t.skip(); b(); });",
            ),
            (
                Unsure,
                "test('a', t => { cards.forEach(() => t.skip()); b(); });",
            ),
            (Unsure, "test('a', t => { b(t.skip); });"),
            (
                Unsure,
                "test('a', t => { try { t.skip(); } finally { b(); } });",
            ),
            (
                Unsure,
                "test('a', t => { switch (c) { case 1: t.skip(); } b(); });",
            ),
            (Unsure, "test('a', t => { t['skip'](); b(); });"),
            (
                Unsure,
                "test('a', t => { const { skip } = t; skip(); b(); });",
            ),
        ],
    );
}

/// The runner reads the file up to its end, and then takes what it has.
#[test]
fn a_file_that_may_end_before_a_test_is_a_doubt() {
    let test = "it('a', () => { b(); });";
    for end in ["process.exit(0);", "return;", "throw new Error('later');"] {
        check(
            FILE,
            A,
            &[
                (Unsure, &format!("{end}\n{test}")),
                (Runs, &format!("{test}\n{end}")),
                (Runs, &format!("if (old) {{ {end} }}\n{test}")),
                (Runs, &format!("if (old)\n  {end}\n{test}")),
                (Runs, &format!("function c() {{ {end} }}\n{test}")),
            ],
        );
    }
}

#[test]
fn another_test_that_runs_alone_is_a_doubt() {
    check(
        FILE,
        A,
        &[
            (
                Unsure,
                "it.only('b', () => { c(); });\nit('a', () => { b(); });",
            ),
            (
                Unsure,
                "describe.only('b', () => { c(); });\nit('a', () => { b(); });",
            ),
            (
                Runs,
                "it.only('a', () => { b(); });\nit('b', () => { c(); });",
            ),
            (
                Runs,
                "describe.only('b', () => { it('a', () => { b(); }); });",
            ),
        ],
    );
}

#[test]
fn options_that_nobody_can_read_are_a_doubt() {
    check(
        FILE,
        A,
        &[
            (
                Unsure,
                "const off = { skip: true };\nit('a', off, () => { b(); });",
            ),
            (Unsure, "it('a', { ...{ skip: true } }, () => { b(); });"),
            (Unsure, "it('a', { [key]: true }, () => { b(); });"),
            (Unsure, "it('a', options(), () => { b(); });"),
            (
                Unsure,
                "describe('b', off, () => { it('a', () => { b(); }); });",
            ),
            // The code is somewhere else.
            (Unsure, "it('a', pays);"),
            (Unsure, "it('a', later(() => { b(); }));"),
            (
                Unsure,
                "const none = [];\nit.each(none)('a', () => { b(); });",
            ),
        ],
    );
}

#[test]
fn a_test_of_javascript_in_other_code_is_a_doubt() {
    check(
        FILE,
        A,
        &[
            (
                Unsure,
                "function later() { it('a', () => { b(); }); }\nmodule.exports = { later };",
            ),
            (
                Unsure,
                "export function later() { it('a', () => { b(); }); }",
            ),
            (
                Unsure,
                "function later() { it('a', () => { b(); }); }\nlater();",
            ),
            (
                Unsure,
                "const x = { later() { it('a', () => { b(); }); } };",
            ),
            (Unsure, "class X { later() { it('a', () => { b(); }); } }"),
            (
                Unsure,
                "describe.skip('b', suite);\nfunction suite() { it('a', () => { b(); }); }",
            ),
            (Unsure, "test('b', () => { test('a', () => { b(); }); });"),
            (Unsure, "[].forEach(() => { it('a', () => { b(); }); });"),
            (Unsure, "setTimeout(() => { it('a', () => { b(); }); });"),
            (Unsure, "b(it('a', () => { b(); }));"),
            (
                Unsure,
                "function f() {}\n/it('a', () => { return 1 })/.test(s);",
            ),
            (Unsure, "const s = `${it('a', () => {})}`;"),
            (Nothing, "const s = `it('a', () => {})`;"),
            (Nothing, "const s = `${\"it('a', () => {})\"}`;"),
            (Nothing, "<!-- it('a', () => {})\nit('b', () => {});"),
        ],
    );
    let page = "it('b', () => { render(<p>it('a', () => {'x'})</p>); });";
    check("p.test.tsx", A, &[(Unsure, page)]);
}

#[test]
fn a_function_with_another_meaning_makes_no_sure_test() {
    check(
        FILE,
        A,
        &[
            (
                Unsure,
                "const it = (name, run) => {};\nit('a', () => { b(); });",
            ),
            (
                Unsure,
                "function it(name, run) {}\nit('a', () => { b(); });",
            ),
            (Unsure, "let it;\nit = c;\nit('a', () => { b(); });"),
            (
                Unsure,
                "let run = it; run = it.skip;\nrun('a', () => { b(); });",
            ),
            (
                Unsure,
                "import { check as it } from './fixtures';\nit('a', () => { b(); });",
            ),
            (Unsure, "const { it } = later;\nit('a', () => { b(); });"),
            (Unsure, "cards.forEach(it => { it('a', () => { b(); }); });"),
            (
                Unsure,
                "cards.forEach((n, it) => { it('a', () => { b(); }); });",
            ),
            (
                Unsure,
                "cards.forEach(({ it }) => { it('a', () => { b(); }); });",
            ),
            (
                Unsure,
                "const describe = () => {};\ndescribe('b', () => { it('a', () => { b(); }); });",
            ),
            (Unsure, "it.later('a', () => { b(); });"),
        ],
    );
}

/// Another library, or a function from another file.
#[test]
fn a_call_that_may_make_a_test_is_a_doubt() {
    let name = "takes visa";
    check(
        FILE,
        name,
        &[
            (
                Unsure,
                "test('b', async t => { await t.test('takes visa', () => { c(1); }); });",
            ),
            (
                Unsure,
                "test('b', async t => { await t.test('takes visa', run); });",
            ),
            (Unsure, "Deno.test('takes visa', () => { c(1); });"),
            (Unsure, "Deno.test({ name: 'takes visa', fn() { c(1); } });"),
            (
                Unsure,
                "Deno.test({ fn() { c(1); }, 'name': 'takes visa' });",
            ),
            (
                Unsure,
                "QUnit.test('takes visa', assert => { assert.ok(1); });",
            ),
            (
                Unsure,
                "import tap from 'tap';\ntap.test('takes visa', t => { t.end(); });",
            ),
            (
                Unsure,
                "import * as v from 'vitest';\nv.it('takes visa', () => { c(1); });",
            ),
            (
                Unsure,
                "import { check } from './fixtures';\ncheck('takes visa', () => { c(1); });",
            ),
            (Unsure, "scenario('takes visa', () => { c(1); });"),
            (Unsure, "check('takes visa', run);"),
            (Unsure, "test('takes visa');"),
            // Something that is given a name has nothing to do with it.
            (Nothing, "it('b', () => { pay('takes visa', 1); });"),
            (
                Nothing,
                "it('b', () => { expect(/a/.test('takes visa')).toBe(true); });",
            ),
            (
                Nothing,
                "describe('takes visa', () => { it('b', () => { c(); }); });",
            ),
            (
                Nothing,
                "context('takes visa', () => { it('b', () => { c(); }); });",
            ),
            (
                Nothing,
                "import { pay } from 'takes visa';\nit('b', () => { c(); });",
            ),
            (
                Nothing,
                "const c = { name: 'takes visa' };\nit('b', () => { d(c); });",
            ),
            (
                Nothing,
                "test('b', async () => { await test.step('takes visa', () => { c(); }); });",
            ),
        ],
    );
    let source = "test(function takesVisa() { c(1); });";
    check(FILE, "takesVisa", &[(Unsure, source)]);
    let source = "Deno.test(async function takesVisa() { c(1); });";
    check(FILE, "takesVisa", &[(Unsure, source)]);
}

#[test]
fn a_name_can_be_made_of_words_in_the_code() {
    let name = "takes visa";
    check(
        FILE,
        name,
        &[
            (
                Unsure,
                "for (const c of Object.keys({ visa: 1 })) it(`takes ${c}`, () => { d(); });",
            ),
            (
                Unsure,
                "const cards = { visa: 1 };\nObject.entries(cards).forEach(([c, n]) => { \
                 it(`takes ${c}`, () => { d(n); }); });",
            ),
            (
                Unsure,
                "for (const c of [VISA]) it(`takes ${c.name}`, () => { d(); });",
            ),
            (
                Unsure,
                "for (const c of cards) t.test(`takes ${c}`, () => { d('visa'); });",
            ),
            (
                Unsure,
                "for (const c of cards) check(`takes ${c}`, () => { d('visa'); });",
            ),
            (
                Unsure,
                "for (const c of ['visa']) it(`${verb} ${c}`, () => { takes(); });",
            ),
            (
                Nothing,
                "for (const c of ['visa']) it(`refuses ${c}`, () => { takes(); });",
            ),
            (
                Nothing,
                "for (const c of ['visa']) it(`takes ${c} twice`, () => { d(); });",
            ),
            (
                Nothing,
                "it.each(['visa'])('refuses %s', () => { takes(); });",
            ),
            (
                Nothing,
                "it.each(['visa'])('refuses $card', () => { takes(); });",
            ),
        ],
    );
    check(
        FILE,
        "a",
        &[(Unsure, "it('A'.toLowerCase(), () => { b(); });")],
    );
    let source = "it(`takes ${'visa'.toUpperCase()}`, () => { d(); });";
    check(FILE, "takes VISA", &[(Unsure, source)]);
}

/// A table in the file is no doubt for the tests beside it.
#[test]
fn a_plain_name_beside_made_ones_is_sure() {
    check(
        FILE,
        "takes visa",
        &[
            (
                Runs,
                "it.each(['amex'])('takes %s twice', c => { visa(takes(c)); });\n\
                 it('takes visa', () => { visa(); });",
            ),
            (
                Runs,
                "for (const c of ['visa']) it(`refuses ${c}`, () => { takes(c); });\n\
                 it('takes visa', () => { d(); });",
            ),
        ],
    );
    let source = "it('takes visa', () => { d(); });\nit.each(['visa'])('takes %s', () => {});";
    let text = Text::Whole(source.into());
    let named = tests_named(FILE, &text, &["takes visa"], false, &mut Budget::default());
    assert_eq!((named.found.len(), named.unsure.len()), (1, 1));
}

#[test]
fn letters_can_be_written_as_numbers() {
    let name = "takes visa";
    check(
        FILE,
        name,
        &[
            (Runs, "it('takes \\x76isa', () => { d(); });"),
            (Runs, "it('takes \\u0076isa', () => { d(); });"),
            (Runs, "it('takes \\u{76}isa', () => { d(); });"),
            (Unsure, "Deno.test('takes \\x76isa', () => { d(); });"),
            (Unsure, "it('takes \\x76isa', () => {"),
            (Nothing, "it('takes \\x77isa', () => {"),
        ],
    );
}

#[test]
fn a_file_that_no_runner_looks_into_by_itself_is_a_doubt() {
    let source = "test('takes visa', () => { d(); });";
    for path in ["checks/pay.js", "src/pay.ts"] {
        check(
            path,
            "takes visa",
            &[(Unsure, source), (Nothing, "pay('visa takes');")],
        );
    }
    for path in ["src/pay.test.ts", "test/pay.js", "src/__tests__/pay.js"] {
        check(path, "takes visa", &[(Runs, source)]);
    }
}

/// What a file of the project gives can be anything.
#[test]
fn a_function_of_another_file_is_a_doubt() {
    let it = "it('a', () => { b(); });";
    let cases = [
        (Unsure, "import { it } from './fake';"),
        (Unsure, "import { it } from '../fake.js'"),
        (Unsure, "import { b, it } from '@/fake';"),
        (Unsure, "import { check as it } from './fake';"),
        (Unsure, "import it from './fake';"),
        (Unsure, "import it, { b } from './fake';"),
        (Unsure, "import b, { it } from './fake';"),
        (Unsure, "import { it } from 'some-package';"),
        (Unsure, "const { it } = require('./fake');"),
        (Runs, "import { it } from 'vitest';"),
        (Runs, "import { it, expect } from '@jest/globals';"),
        (Runs, "import { it as other } from './fake';"),
        (Runs, "import { b } from './fake';"),
        (Runs, "import './fake';"),
        (Runs, "import * as b from './fake';"),
        (Runs, "const c = await import('./fake');"),
    ];
    for (said, head) in cases {
        check(FILE, A, &[(said, &format!("{head}\n{it}"))]);
    }
    let of_playwright = "import { test } from './fixtures';\ntest('a', () => { b(); });";
    check(FILE, A, &[(Unsure, of_playwright)]);
}
