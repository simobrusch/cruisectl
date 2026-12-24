//! The comment under the cursor, and what the user hasn't sent yet.

use ratatui::text::Span;
use uuid::Uuid;

use super::doc::Doc;
use super::subject::Subject;
use super::{Detail, Tab};
use crate::domain::{PostKind, PostStage, RichComment, Snapshot, UnsentPost};
use crate::ui::app::unsent_stage;
use crate::ui::text::clean;

impl Detail {
    /// The part of the text with the cursor.
    fn part(&self, s: &Snapshot) -> Option<String> {
        if self.tab != Tab::Story {
            return None;
        }
        Some(self.row(s)?.part)
    }

    /// The comment with the cursor in it.
    pub fn comment(&self, s: &Snapshot) -> Option<&RichComment> {
        let part = self.part(s)?;
        let mut comments = self.details()?.comments.iter();
        comments.find(|comment| part_of(comment) == part)
    }

    /// The unsent one with the cursor in it.
    pub fn unsent(&self, s: &Snapshot) -> Option<Uuid> {
        let part = self.part(s)?;
        let mut posts = s.posts.iter();
        posts
            .find(|post| part_of_unsent(post) == part)
            .map(|post| post.id)
    }
}

/// The time is in it, so that the place stays when an earlier comment gets
/// longer.
pub fn part_of(comment: &RichComment) -> String {
    format!("comment {} {}", comment.at, comment.id)
}

fn part_of_unsent(post: &UnsentPost) -> String {
    format!("unsent {}", post.id)
}

pub fn unsent_of<'a>(subject: &Subject<'a>) -> impl Iterator<Item = &'a UnsentPost> {
    let key = subject.story.map(|story| &story.key);
    let posts = subject.snapshot.posts.iter();
    posts.filter(move |post| Some(&post.key) == key)
}

/// Behind the comments, where they would come.
pub fn draw(doc: &mut Doc, subject: &Subject) {
    let count = unsent_of(subject).count();
    if count == 0 {
        return;
    }
    doc.gap();
    doc.part("unsent");
    doc.heading("Not sent yet", &count.to_string());
    for post in unsent_of(subject) {
        doc.part(part_of_unsent(post));
        let what = match post.kind {
            PostKind::Comment => "Comment",
            PostKind::Reply(_) => "Answer",
            PostKind::Edit(_) => "Changed comment",
            PostKind::Time => "Logged time",
        };
        let state = unsent_stage(&post.stage).unwrap_or("draft");
        let lost = if post.is_on_disk { "" } else { ", not on disk" };
        let style = match post.stage {
            PostStage::Writing | PostStage::Sending => doc.theme.dim(),
            _ => doc.theme.warning(),
        };
        doc.line(vec![
            Span::styled(what, doc.theme.title()),
            Span::styled(format!("   {state}{lost}"), style),
        ]);
        for line in post.start.lines() {
            doc.prose(2, &clean(line));
        }
        if let PostStage::Refused(why) = &post.stage {
            doc.prose(2, &clean(why));
        }
    }
}
