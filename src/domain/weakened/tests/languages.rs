//! A test in each language, with its code to fill in.

use super::*;

pub(super) const WEAKER: WeakKind = WeakKind::TestWeaker;
pub(super) const UNSURE: NoteKind = NoteKind::Unsure;

/// A language: a path, and what stands before and after the code of a test.
pub(super) struct Tongue {
    pub(super) path: &'static str,
    pub(super) before: &'static str,
    pub(super) after: &'static str,
}

pub(super) const RUST: Tongue = Tongue {
    path: "src/a.rs",
    before: "#[test]\nfn pays() {\n",
    after: "\n}\n",
};
pub(super) const SCRIPT: Tongue = Tongue {
    path: "a.test.ts",
    before: "it('pays', () => {\n",
    after: "\n});\n",
};
pub(super) const PYTHON: Tongue = Tongue {
    path: "test_a.py",
    before: "def test_pays(self):\n",
    after: "\n",
};
pub(super) const GO: Tongue = Tongue {
    path: "a_test.go",
    before: "package a\nfunc TestPays(t *testing.T) {\n",
    after: "\n}\n",
};
pub(super) const JAVA: Tongue = Tongue {
    path: "src/test/ATest.java",
    before: "class ATest {\n@Test void pays() {\n",
    after: "\n}\n}\n",
};

impl Tongue {
    pub(super) fn test(&self, code: &str) -> String {
        [self.before, code, self.after].concat()
    }

    /// The same test under another name.
    pub(super) fn renamed(&self, code: &str) -> String {
        let pays = self.before.replace("pays", "settles");
        [&pays.replace("Pays", "Settles"), code, self.after].concat()
    }

    pub(super) fn verdict(&self, was: &str, now: &str) -> (Vec<WeakKind>, Vec<NoteKind>) {
        verdict(&[pair(self.path, was, now)])
    }

    /// The code before, and what is found for each new one.
    pub(super) fn check(
        &self,
        was: &str,
        expected: &(Vec<WeakKind>, Vec<NoteKind>),
        codes: &[&str],
    ) {
        let of = |code: &&&str| self.verdict(&self.test(was), &self.test(code)) != *expected;
        let wrong: Vec<_> = codes.iter().filter(of).collect();
        assert!(wrong.is_empty(), "not {expected:?} for {was}: {wrong:#?}");
    }
}

pub(super) fn finding() -> (Vec<WeakKind>, Vec<NoteKind>) {
    (vec![WEAKER], vec![])
}

pub(super) fn unsure() -> (Vec<WeakKind>, Vec<NoteKind>) {
    (vec![], vec![UNSURE])
}

pub(super) fn nothing() -> (Vec<WeakKind>, Vec<NoteKind>) {
    (vec![], vec![])
}
