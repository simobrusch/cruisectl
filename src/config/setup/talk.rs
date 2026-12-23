//! Questions and answers in the terminal.

use std::io::{self, BufRead, Write};

use super::SetupError;
use crate::clean::clean_lines;

pub struct Talk<'a> {
    pub input: &'a mut dyn BufRead,
    pub output: &'a mut dyn Write,
}

/// Paths and names may hold anything, so all that is shown gets cleaned.
impl Talk<'_> {
    pub fn say(&mut self, text: &str) -> io::Result<()> {
        writeln!(self.output, "{}", clean_lines(text))
    }

    pub fn ask(&mut self, question: &str) -> Result<String, SetupError> {
        write!(self.output, "{}: ", clean_lines(question))?;
        self.output.flush()?;
        let mut answer = String::new();
        if self.input.read_line(&mut answer)? == 0 {
            return Err(SetupError::Cancelled);
        }
        Ok(answer.trim().to_string())
    }

    /// The same, but Enter repeats the answer from before.
    pub(super) fn ask_again(
        &mut self,
        question: &str,
        before: Option<&str>,
    ) -> Result<String, SetupError> {
        let Some(before) = before else {
            return self.ask(question);
        };
        let answer = self.ask(&format!("{question} (Enter for {before})"))?;
        Ok(if answer.is_empty() {
            before.to_string()
        } else {
            answer
        })
    }
}
