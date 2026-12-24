//! What the board may lack, for those who have to know whether a story exists.

use super::{LastSync, State};
use crate::ports::Part;

impl State {
    /// What the board lacks, or has only from an older answer, such as `the backlog
    /// couldn't be read`. Another cruisectl or a person may have changed it since.
    pub fn unread_lists(&self) -> Option<String> {
        let is_new = self.last_sync == LastSync::Worked;
        let Some((_, missing)) = self.fetched.as_ref().filter(|_| is_new) else {
            return Some("the board couldn't be read".into());
        };
        let failed = self.lists_in(missing);
        let cut = self.lists_in(&self.cut);
        let is = if cut.len() == 1 { "is" } else { "are" };
        let failed = in_a_row(&failed).map(|names| format!("{names} couldn't be read"));
        failed.or_else(|| {
            Some(format!(
                "{} {is} too long to be read in full",
                in_a_row(&cut)?
            ))
        })
    }

    /// Those that stories come from.
    fn lists_in(&self, parts: &[Part]) -> Vec<String> {
        let names = parts.iter().filter_map(|part| match part {
            Part::Stories(list) => Some(self.board.list_name(*list)),
            Part::Sprints => Some("the list of sprints".into()),
            Part::Columns => None,
        });
        names.collect()
    }
}

fn in_a_row(names: &[String]) -> Option<String> {
    let (last, others) = names.split_last()?;
    if others.is_empty() {
        return Some(last.clone());
    }
    Some(format!("{} and {last}", others.join(", ")))
}
