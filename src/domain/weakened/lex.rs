//! Cuts a source text into tokens.
//!
//! Every piece of the text is looked at a fixed number of times. A string that
//! has no end on its line would otherwise be searched again and again.

use super::ends::{nested_end, pattern_end, quoted_end, raw_end, raw_start, rust_char};
use super::hidden::{is_hidden, is_other_letter, is_syntax_in_disguise};
use super::scan::{Comment, Kind, Lost, Token, Tongue, start_of};
use super::work;

/// How much of an address is read to see that it is one.
const MAX_HOST: usize = 100;

/// Words after which `/` starts a regular expression.
const BEFORE_PATTERN: [&str; 14] = [
    "return",
    "typeof",
    "case",
    "in",
    "of",
    "delete",
    "void",
    "throw",
    "new",
    "else",
    "do",
    "await",
    "yield",
    "instanceof",
];

pub(super) fn lex(source: &str, tongue: Tongue) -> Result<(Vec<Token>, Vec<Comment>), Lost> {
    let mut lexer = Lexer {
        source,
        tongue,
        at: 0,
        line: 1,
        is_first: true,
        holes: Vec::new(),
        plain_until: 0,
        heads: Vec::new(),
        is_behind_head: false,
        tokens: Vec::new(),
        comments: Vec::new(),
    };
    lexer.skip_start();
    while let Some(c) = lexer.rest().chars().next() {
        lexer.step(c)?;
    }
    if lexer.holes.is_empty() {
        Ok((lexer.tokens, lexer.comments))
    } else {
        Err(lexer.lost("a string has no end"))
    }
}

struct Lexer<'a> {
    source: &'a str,
    tongue: Tongue,
    at: usize,
    line: u32,
    is_first: bool,
    /// The open `${` of JavaScript, each with the number of `{` in it.
    holes: Vec<usize>,
    /// Up to here, quotes and slashes of JavaScript are signs: this line has
    /// one without an end, as in the text of `<p>Don't</p>`.
    plain_until: usize,
    /// The open round brackets, and whether each belongs to an `if` or a loop.
    heads: Vec<bool>,
    /// Whether the last token ended such a head: then `/` starts a pattern.
    is_behind_head: bool,
    tokens: Vec<Token>,
    comments: Vec<Comment>,
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.at..]
    }

    fn lost(&self, why: &'static str) -> Lost {
        Lost {
            line: self.line,
            why,
        }
    }

    /// Goes on by some bytes and counts the lines in them.
    fn go(&mut self, bytes: usize) -> &'a str {
        work::add(bytes);
        let passed = &self.rest()[..bytes];
        let lines = passed.bytes().filter(|byte| *byte == b'\n').count();
        self.line += u32::try_from(lines).unwrap_or(0);
        self.at += bytes;
        passed
    }

    /// The mark of the encoding, and the line that names the program.
    fn skip_start(&mut self) {
        if self.rest().starts_with('\u{feff}') {
            self.go('\u{feff}'.len_utf8());
        }
        if self.rest().starts_with("#!") && !self.rest().starts_with("#![") {
            self.go(self.rest().find('\n').unwrap_or(self.rest().len()));
        }
    }

    fn step(&mut self, c: char) -> Result<(), Lost> {
        if is_line_end(c) {
            self.is_first = true;
            self.go(c.len_utf8());
        } else if c.is_whitespace() {
            self.go(c.len_utf8());
        } else if let Some(length) = self.comment()? {
            self.add_comment(length)?;
        } else if let Some(length) = self.text(c)? {
            self.add_text(length)?;
        } else if is_word(c) {
            self.word()?;
        } else {
            self.sign(c)?;
        }
        Ok(())
    }

    fn comment(&self) -> Result<Option<usize>, Lost> {
        let rest = self.rest();
        let line = match self.tongue {
            Tongue::Python => rest.starts_with('#'),
            Tongue::Script => {
                rest.starts_with("<!--") || rest.starts_with("//") && !self.is_in_address()
            }
            _ => rest.starts_with("//"),
        };
        if line {
            let ends = |c| match self.tongue {
                Tongue::Rust | Tongue::Go => c == '\n',
                Tongue::Python | Tongue::Java => matches!(c, '\n' | '\r'),
                Tongue::Script => matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'),
            };
            return Ok(Some(rest.find(ends).unwrap_or(rest.len())));
        }
        if self.tongue == Tongue::Python || !rest.starts_with("/*") {
            return Ok(None);
        }
        let end = match self.tongue {
            Tongue::Rust => nested_end(rest),
            _ => rest[2..].find("*/").map(|end| end + 4),
        };
        end.map(Some)
            .ok_or_else(|| self.lost("a comment has no end"))
    }

    /// `https://` in the text of a page.
    /// `https:` can also be a label with a comment behind it. A comment that
    /// means something has no dot in its first word.
    fn is_in_address(&self) -> bool {
        let before = &self.source[..self.at];
        let host = start_of(&self.rest()[2..], MAX_HOST);
        let is_host = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | ':');
        let host = &host[..host.find(|c| !is_host(c)).unwrap_or(host.len())];
        (before.ends_with("http:") || before.ends_with("https:"))
            && (host.contains('.') || host.starts_with("localhost"))
    }

    fn add_comment(&mut self, length: usize) -> Result<(), Lost> {
        let (start, line) = (self.at, self.line);
        let text = self.go(length);
        if self.tongue == Tongue::Java && is_syntax_in_disguise(text) {
            return Err(self.lost("a comment has syntax written as numbers"));
        }
        if self.line > line {
            self.is_first = true;
        }
        self.comments.push(Comment {
            start,
            end: self.at,
            line,
            next: self.tokens.len(),
        });
        Ok(())
    }

    /// How long the string is that starts here, if one does.
    fn text(&mut self, c: char) -> Result<Option<usize>, Lost> {
        let rest = self.rest();
        let end = match (self.tongue, c) {
            (Tongue::Rust, 'r' | 'b' | 'c') => match raw_start(rest) {
                Some(hashes) => raw_end(rest, hashes),
                None => return Ok(None),
            },
            (Tongue::Rust, '\'') => return Ok(rust_char(rest)),
            (Tongue::Rust, '"') => quoted_end(rest, "\"", true),
            (Tongue::Go, '`') => rest[1..].find('`').map(|end| end + 2),
            (Tongue::Script, '`') => {
                self.template(1)?;
                return Ok(Some(0));
            }
            (Tongue::Script, '"' | '\'' | '/') => return Ok(self.script_text(c)),
            (Tongue::Python | Tongue::Java, '"') if rest.starts_with("\"\"\"") => {
                quoted_end(rest, "\"\"\"", true)
            }
            (Tongue::Python, '\'') if rest.starts_with("'''") => quoted_end(rest, "'''", true),
            (Tongue::Python | Tongue::Go | Tongue::Java, '"') => quoted_end(rest, "\"", false),
            (Tongue::Python | Tongue::Go | Tongue::Java, '\'') => quoted_end(rest, "'", false),
            _ => return Ok(None),
        };
        end.map(Some)
            .ok_or_else(|| self.lost("a string has no end"))
    }

    fn script_text(&mut self, c: char) -> Option<usize> {
        if self.at < self.plain_until || c == '/' && !self.may_start_pattern() {
            return None;
        }
        let rest = self.rest();
        let end = match c {
            '/' => pattern_end(rest),
            '"' => quoted_end(rest, "\"", false),
            _ => quoted_end(rest, "'", false),
        };
        if end.is_none() {
            let line = rest.find(is_line_end).unwrap_or(rest.len());
            work::add(line);
            self.plain_until = self.at + line;
        }
        end
    }

    fn may_start_pattern(&self) -> bool {
        let Some(last) = self.tokens.last() else {
            return true;
        };
        let text = &self.source[last.start..last.end];
        match last.kind {
            Kind::Word => BEFORE_PATTERN.contains(&text),
            Kind::Text => false,
            Kind::Sign if self.is_behind_head => true,
            Kind::Sign => !matches!(text, ")" | "]" | "}" | "<"),
        }
    }

    /// The text of a template up to its end or to the next `${`.
    fn template(&mut self, opening: usize) -> Result<(), Lost> {
        let bytes = self.rest().as_bytes();
        let mut end = opening;
        loop {
            match bytes.get(end) {
                None => return Err(self.lost("a string has no end")),
                Some(b'\\') => end += 2,
                Some(b'`') => {
                    self.push(Kind::Text, end + 1);
                    return Ok(());
                }
                Some(b'$') if bytes.get(end + 1) == Some(&b'{') => break,
                Some(_) => end += 1,
            }
        }
        self.push(Kind::Text, end + 1);
        self.push(Kind::Sign, 1);
        self.holes.push(0);
        Ok(())
    }

    fn add_text(&mut self, length: usize) -> Result<(), Lost> {
        if length == 0 {
            return Ok(());
        }
        let text = &self.rest()[..length];
        if self.tongue == Tongue::Java && is_syntax_in_disguise(text) {
            return Err(self.lost("a string has syntax written as numbers"));
        }
        self.push(Kind::Text, length);
        Ok(())
    }

    fn word(&mut self) -> Result<(), Lost> {
        if self.tongue == Tongue::Rust && self.rest().starts_with("r#") {
            let name = self.rest()[2..].chars().next();
            self.go(if name.is_some_and(is_word) { 2 } else { 0 });
        }
        let rest = self.rest();
        let word = &rest[..rest.find(|c| !is_word(c)).unwrap_or(rest.len())];
        if self.tongue == Tongue::Python && word.chars().any(is_other_letter) {
            return Err(self.lost("a name has letters that Python reads as other ones"));
        }
        self.push(Kind::Word, word.len());
        Ok(())
    }

    fn sign(&mut self, c: char) -> Result<(), Lost> {
        if is_hidden(c) {
            return Err(self.lost("the code has an invisible character"));
        }
        if c == '\\' {
            return self.backslash();
        }
        let last = self.tokens.last();
        let last = last.map_or("", |last| &self.source[last.start..last.end]);
        let is_head = matches!(last, "if" | "for" | "while" | "with");
        self.push(Kind::Sign, c.len_utf8());
        match c {
            '(' => self.heads.push(is_head),
            ')' => self.is_behind_head = self.heads.pop().unwrap_or(false),
            _ => {}
        }
        match (c, self.holes.last_mut()) {
            ('{', Some(depth)) => *depth += 1,
            ('}', Some(0)) => {
                self.holes.pop();
                self.template(0)?;
            }
            ('}', Some(depth)) => *depth -= 1,
            _ => {}
        }
        Ok(())
    }

    fn backslash(&mut self) -> Result<(), Lost> {
        let rest = &self.rest()[1..];
        let writes_letters = matches!(self.tongue, Tongue::Java | Tongue::Script);
        if writes_letters && rest.starts_with('u') {
            return Err(self.lost("the code has letters written as numbers"));
        }
        let line_end = ["\r\n", "\n", "\r"]
            .iter()
            .find(|end| rest.starts_with(**end));
        match line_end {
            Some(end) if self.tongue == Tongue::Python => {
                self.go(1 + end.len());
            }
            _ => self.push(Kind::Sign, 1),
        }
        Ok(())
    }

    fn push(&mut self, kind: Kind, length: usize) {
        let (start, line) = (self.at, self.line);
        self.is_behind_head = false;
        self.go(length);
        self.tokens.push(Token {
            kind,
            start,
            end: self.at,
            line,
            is_first: std::mem::take(&mut self.is_first),
        });
    }
}

fn is_line_end(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// Whether a character belongs to a name. Letters of all languages do.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$') || !c.is_ascii() && !is_hidden(c)
}
