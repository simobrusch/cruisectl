use std::collections::HashMap;

use tokio::time::Instant;

use super::super::Setup;

/// Checks that what went to the end is really last in Jira.
#[derive(Default)]
pub struct Ends {
    /// How many wrong ends this has looked at.
    seen: usize,
    /// The reads of Jira after which the engine had no doubts.
    clear: Vec<usize>,
    /// Stories of which the user read that only a sync can tell, with the last
    /// read before that.
    unclear: HashMap<String, (usize, Instant)>,
    /// Stories with a wrong place that the engine could not know of, with the
    /// last read before that. What follows them is as wrong.
    misled: HashMap<String, usize>,
}

impl Ends {
    pub fn note_unclear(&mut self, t: &Setup, plan: &[String]) {
        let stories = plan.iter().filter_map(|call| call.split(": ").next());
        let names = stories.flat_map(|call| call.split(' ').skip(1));
        let now = (t.fake.last_read(), Instant::now());
        let names = names.map(|name| (name.to_string(), now));
        self.unclear.extend(names);
    }

    /// Something may be behind the story that the engine took for the last one
    /// only if a colleague put it there, if the user knew that it is unclear, or
    /// if that story is itself in such a wrong place.
    /// `elsewhere` has the last read before a colleague changed a story.
    pub fn check(&mut self, t: &Setup, elsewhere: &HashMap<String, usize>, when: &str) {
        let all = t.fake.misplaced();
        for wrong in &all[self.seen..] {
            let is_known = |name: &String, misled: Option<&usize>| {
                let told = self.unclear.get(name);
                // What was already waiting then was asked for without knowing.
                let told = told.filter(|(_, at)| *at <= wrong.sent_at);
                let read = elsewhere.get(name).max(told.map(|(read, _)| read));
                let read = read.max(misled);
                let mut clear = self.clear.iter().filter(|at| **at <= wrong.answered);
                read.is_none_or(|read| clear.any(|at| at > read))
            };
            let behind = wrong.list.iter().rev();
            let mut behind = behind.take_while(|name| **name != wrong.last);
            let is_last_known = is_known(&wrong.last, self.misled.get(&wrong.last));
            let is_ours = is_last_known && behind.any(|name| is_known(name, None));
            assert!(
                !is_ours,
                "{when}: {} is not at the end: {wrong:?}",
                wrong.key
            );
            self.misled.insert(wrong.key.clone(), wrong.read);
        }
        self.seen = all.len();
        if t.engine.lock().orders.in_doubt().is_empty() {
            self.clear.push(t.fake.last_answered());
        }
    }
}
