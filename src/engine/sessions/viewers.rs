//! The clients that look at a session. Its program has only one size, so one of
//! them decides.

use std::cmp::Reverse;
use std::sync::Arc;

use uuid::Uuid;

use super::desk::{Desk, Mail};
use crate::terminal::{Colors, Size};

#[derive(Clone, Default)]
pub struct Viewers {
    /// In the order in which they opened the session.
    all: Vec<Viewer>,
    /// Grows whenever another client is typed in.
    turn: u64,
}

#[derive(Clone)]
pub struct Viewer {
    client: Client,
    size: Size,
    /// Whether the user types in it now.
    has_focus: bool,
    /// The last turn in which it was typed in, or 0.
    turn: u64,
}

/// What a client is for all of its sessions.
#[derive(Clone)]
pub struct Client {
    pub id: Uuid,
    pub desk: Desk,
    pub colors: Arc<Colors>,
}

impl Viewers {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn open(&mut self, client: Client, size: Size) {
        self.close(client.id);
        self.all.push(Viewer {
            client,
            size,
            has_focus: false,
            turn: 0,
        });
    }

    pub fn close(&mut self, client: Uuid) {
        self.all.retain(|viewer| viewer.client.id != client);
    }

    fn find(&mut self, client: Uuid) -> Option<&mut Viewer> {
        self.all.iter_mut().find(|x| x.client.id == client)
    }

    /// Returns whether this client decides from now on, and didn't before.
    pub fn typed(&mut self, client: Uuid) -> bool {
        let turn = self.turn + 1;
        let is_new = self.leader().is_some_and(|x| x.client.id != client) || self.turn == 0;
        match self.find(client) {
            Some(viewer) if is_new => {
                viewer.turn = turn;
                self.turn = turn;
                true
            }
            _ => false,
        }
    }

    pub fn resize(&mut self, client: Uuid, size: Size) {
        if let Some(viewer) = self.find(client) {
            viewer.size = size;
        }
    }

    pub fn focus(&mut self, client: Uuid, has_focus: bool) {
        if let Some(viewer) = self.find(client) {
            viewer.has_focus = has_focus;
        }
    }

    pub fn set_colors(&mut self, client: Uuid, colors: &Arc<Colors>) {
        if let Some(viewer) = self.find(client) {
            viewer.client.colors = Arc::clone(colors);
        }
    }

    /// The one that was typed in last, or the first.
    fn leader(&self) -> Option<&Viewer> {
        self.all.iter().min_by_key(|viewer| Reverse(viewer.turn))
    }

    /// The size and the colors that the program gets, if anyone looks at it.
    pub fn wishes(&self) -> Option<(Size, &Colors)> {
        let leader = self.leader()?;
        Some((leader.size, &leader.client.colors))
    }

    pub fn tell(&self, session: Uuid, client: Uuid, news: impl FnOnce(&mut Mail)) {
        if let Some(viewer) = self.all.iter().find(|x| x.client.id == client) {
            viewer.client.desk.put(session, news);
        }
    }

    pub fn tell_leader(&self, session: Uuid, news: impl FnOnce(&mut Mail)) {
        if let Some(leader) = self.leader() {
            leader.client.desk.put(session, news);
        }
    }

    /// Only those whose user looks at something else.
    pub fn tell_away(&self, session: Uuid, news: impl Fn(&mut Mail)) {
        for viewer in self.all.iter().filter(|viewer| !viewer.has_focus) {
            viewer.client.desk.put(session, &news);
        }
    }

    pub fn tell_all(&self, session: Uuid, news: impl Fn(&mut Mail)) {
        for viewer in &self.all {
            viewer.client.desk.put(session, &news);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Uuid = Uuid::from_u128(1);
    const B: Uuid = Uuid::from_u128(2);

    fn viewers(clients: &[(Uuid, u16)]) -> Viewers {
        let mut viewers = Viewers::default();
        for (id, columns) in clients {
            let client = Client {
                id: *id,
                desk: Desk::default(),
                colors: Arc::default(),
            };
            viewers.open(client, size(*columns));
        }
        viewers
    }

    fn size(columns: u16) -> Size {
        Size { columns, rows: 10 }
    }

    fn columns(viewers: &Viewers) -> Option<u16> {
        viewers.wishes().map(|(size, _)| size.columns)
    }

    #[test]
    fn the_first_decides_until_another_is_typed_in() {
        let mut viewers = viewers(&[(A, 80), (B, 100)]);
        assert_eq!(columns(&viewers), Some(80));

        assert!(viewers.typed(B));
        assert!(!viewers.typed(B), "nothing changes");
        assert_eq!(columns(&viewers), Some(100));
        viewers.resize(A, size(81));
        assert_eq!(columns(&viewers), Some(100));

        assert!(viewers.typed(A));
        assert_eq!(columns(&viewers), Some(81));
        viewers.close(A);
        assert_eq!(columns(&viewers), Some(100));
        viewers.close(B);
        assert_eq!(columns(&viewers), None);
    }

    #[test]
    fn typing_into_a_closed_session_changes_nothing() {
        let mut viewers = viewers(&[(A, 80)]);

        assert!(!viewers.typed(B));

        assert_eq!(columns(&viewers), Some(80));
    }
}
