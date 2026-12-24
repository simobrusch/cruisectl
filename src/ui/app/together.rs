//! Typing into several chosen sessions at once.
//!
//! It is only on after the user has said so, and only as long as all the chosen
//! ones can be seen: no key may go where nobody looks.

use uuid::Uuid;

use super::App;
use super::panes::Panes;
use crate::ui::pane::Pane;

const ONLY_SESSIONS: &str = "Only a session or a shell can be chosen.";
const OFF: &str = "Typing together is off.";

#[derive(Debug, Default)]
pub(super) struct Together {
    chosen: Vec<Uuid>,
    is_on: bool,
}

impl Together {
    pub fn has(&self, session: Uuid) -> bool {
        self.chosen.contains(&session)
    }

    pub fn is_on(&self) -> bool {
        self.is_on
    }

    /// Whether there are enough for it.
    pub fn is_ready(&self) -> bool {
        self.chosen.len() > 1
    }
}

impl Panes {
    /// Who gets the keys: the session with the focus, and all the other chosen
    /// ones if it is one of them.
    pub fn recipients(&self) -> Vec<Uuid> {
        let Some(focused) = self.open().and_then(Pane::session) else {
            return Vec::new();
        };
        if !(self.together.is_on && self.together.has(focused)) {
            return vec![focused];
        }
        let others = self.together.chosen.iter().copied();
        let others = others.filter(|session| *session != focused);
        std::iter::once(focused).chain(others).collect()
    }
}

impl App {
    /// Chooses the session with the focus, or takes that back. Returns what to
    /// say about it.
    pub(super) fn choose_pane(&mut self) -> &'static str {
        let session = self.panes.open().filter(|x| !x.has_ended());
        let Some(session) = session.and_then(Pane::session) else {
            return ONLY_SESSIONS;
        };
        let together = &mut self.panes.together;
        if together.has(session) {
            together.chosen.retain(|chosen| *chosen != session);
        } else {
            together.chosen.push(session);
        }
        if together.is_on {
            // Nobody should have to guess who gets the next key.
            together.is_on = false;
            self.follow_typing();
            return OFF;
        }
        ""
    }

    pub(super) fn switch_together(&mut self) -> &'static str {
        self.check_together();
        let together = &mut self.panes.together;
        if together.is_on {
            together.is_on = false;
            self.follow_typing();
            return OFF;
        }
        if !together.is_ready() {
            let key = self.keys_for(crate::ui::Cmd::Pane(crate::ui::PaneCmd::Choose));
            let how = key.map_or(String::new(), |key| format!(", with {key}"));
            let text = format!("Choose at least two panes first{how}.");
            self.messages.inform(&text);
            return "";
        }
        together.is_on = true;
        let count = together.chosen.len();
        self.check_together();
        if self.panes.together.is_on {
            let text = format!("Keys will go to {count} sessions once you type in one of them.");
            self.messages.inform(&text);
        }
        ""
    }

    /// Ends it if one of the chosen ones has ended or can't be seen.
    pub(super) fn check_together(&mut self) {
        self.check_together_after(None);
    }

    /// `closed` is the session of a pane that the user has just closed.
    pub(super) fn check_together_after(&mut self, closed: Option<Uuid>) {
        if self.panes.together.chosen.is_empty() {
            return;
        }
        let tab = self.panes.tabs.current().root().panes().into_iter();
        let there: Vec<_> = tab.filter_map(|pane| self.panes.session_in(pane)).collect();
        let in_view = self.panes.in_view();
        let chosen = self.panes.together.chosen.clone();
        let is_seen = |id: &Uuid| in_view.iter().any(|(other, _)| other == id);
        let mut missing = None;
        let mut kept = Vec::new();
        for id in chosen {
            let runs = self.panes.of(id).is_some_and(|x| !x.has_ended());
            if !(runs && is_seen(&id)) {
                missing.get_or_insert(id);
            }
            if runs && there.contains(&id) {
                kept.push(id);
            }
        }
        self.panes.together.chosen = kept;
        let Some(id) = missing.filter(|_| self.panes.together.is_on) else {
            return;
        };
        self.panes.together.is_on = false;
        self.follow_typing();
        let why = self.why_apart(id, there.contains(&id), closed == Some(id));
        self.messages
            .inform(&format!("Typing together is off, as {why}"));
    }

    /// Why nobody can type into this one together with others.
    fn why_apart(&mut self, id: Uuid, has_pane: bool, is_closed: bool) -> String {
        let has_ended = self.panes.of(id).is_some_and(|x| x.has_ended());
        let runs = self.runs(id);
        let name = self.current_name(id);
        let name = name.unwrap_or_else(|| "one of them".into());
        if has_ended || runs == Some(false) {
            return format!("{name} has ended.");
        }
        if has_pane {
            return format!("{name} is out of view.");
        }
        let what = if is_closed {
            format!("the pane of {name} is closed.")
        } else {
            format!("{name} is no longer in a pane.")
        };
        match runs {
            Some(_) => format!("{what} The session runs on."),
            None => what,
        }
    }

    /// `None` if the snapshot doesn't have it.
    fn runs(&self, id: Uuid) -> Option<bool> {
        self.session_name(id).map(|(_, state)| !state.is_over())
    }

    /// The user has closed a pane with this session.
    pub(super) fn say_closed(&mut self, id: Uuid) {
        let was_on = self.panes.together.is_on;
        self.check_together_after(Some(id));
        let is_told = was_on && !self.panes.together.is_on;
        let is_elsewhere = !self.panes.panes_of(id).is_empty();
        if is_told || is_elsewhere || self.runs(id) != Some(true) {
            return;
        }
        let name = self.name_of(id);
        let text = format!("The pane is closed, but {name} runs on.");
        self.messages.inform(&text);
    }

    /// Forgets the choice as well.
    pub(super) fn end_together(&mut self) {
        if std::mem::take(&mut self.panes.together).is_on {
            self.messages.inform(OFF);
        }
        self.follow_typing();
    }

    /// Those that get the same keys type or navigate like the one with the focus,
    /// and nobody else types.
    pub(super) fn follow_typing(&mut self) {
        let recipients = self.panes.recipients();
        let Some(focused) = self.panes.open() else {
            return self.panes.terminals().for_each(Pane::leave_typing);
        };
        // A shell that is starting has no ID, and nobody else gets its keys.
        let (own, is_typing) = (focused.session(), focused.is_typing());
        for terminal in self.panes.terminals() {
            let session = terminal.session();
            if session == own {
                continue;
            }
            let types = is_typing && session.is_some_and(|id| recipients.contains(&id));
            match (types, terminal.is_typing()) {
                (true, false) => terminal.begin_typing(),
                (false, true) => terminal.leave_typing(),
                _ => {}
            }
        }
    }
}
