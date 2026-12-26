//! Finds the status of Jira in which a story waits for the team's review, or says
//! why that isn't clear.
//!
//! Each team names its columns and statuses as it likes and in its own language.
//! A story in the wrong column misleads the whole team, while one that stays only
//! costs the user a move. So in doubt it stays, and the setting `review_column`
//! decides.

use std::fmt;

use icu_normalizer::ComposingNormalizerBorrowed;

use super::{Column, Status, in_quotes};
use crate::clean::clean;

/// What Jira and the settings say about one story.
#[derive(Clone, Copy, Debug)]
pub struct ReviewFacts<'a> {
    /// `review_column` of the repo: a status that the board shows, or else a column,
    /// or else a hidden status.
    pub setting: Option<&'a str>,
    /// Those of the board from left to right. Empty as long as nobody has read them.
    pub columns: &'a [Column],
    /// All that a story of this project and work type can have, also those that the
    /// workflow doesn't allow right now. The board can have others, which belong to
    /// other projects. `None` if they could not be read. One without a name counts as
    /// not read, since it could be the right one. So does one in `now` or `ways` that
    /// isn't in here.
    pub statuses: Option<&'a [Status]>,
    pub now: &'a Status,
    /// Where Jira lets the user move the story from there. `None` if that could not
    /// be read.
    pub ways: Option<&'a [Status]>,
}

/// What to do with a story that goes to the team.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewMove {
    /// Move it to exactly this status. Another one in the same column can mean
    /// something else.
    Go {
        to: Status,
        /// Where the board shows it, if it does.
        column: Option<String>,
    },
    /// It is there already.
    There,
    /// Leave it where it is.
    Stay(Why),
}

/// Why nobody can tell where the story should go, or why it can't go there. To show
/// it, format it: that cleans the names, which are from Jira.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    NotRead(Part),
    /// Neither a column nor a status has a name that says it.
    NothingFits,
    /// These could all be meant.
    Several(Vec<Candidate>),
    /// The name has to do with a review, but perhaps with another one, such as
    /// `Legal Review`.
    Unsure(String),
    /// The story would vanish from the board.
    OffBoard(String),
    /// The status is in the last column, whose stories count as done.
    CountsAsDone(String),
    /// The column in the setting has only statuses that this story can't have.
    EmptyColumn(String),
    /// The setting names nothing where this story can be.
    WrongSetting(String),
    /// The story is in a column after it.
    Past {
        now: String,
        target: String,
        /// Nobody has set where the team reviews, and there are columns after this
        /// one, so another name can be the right one.
        may_be_elsewhere: bool,
    },
    /// The workflow doesn't lead there from where the story is.
    NoWay {
        now: String,
        target: String,
    },
    /// Jira offers no move at all.
    NoMoves(String),
}

/// A status that could be meant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub status: String,
    /// Its column, if only the name of that says so.
    pub column: Option<String>,
}

/// What could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Columns,
    Statuses,
    Ways,
}

/// Words that say that somebody looks at the work of others. Revising it, as in
/// `Needs revision`, is something else.
const REVIEW: [&str; 10] = [
    "review",
    "reviewing",
    "codereview",
    "inreview",
    "überprüfung",
    "revue",
    "revisión",
    "revisão",
    "revisione",
    "ревью",
];
/// Words that can mean it, but also a test or a correction.
const PERHAPS: [&str; 7] = [
    "reviews",
    "prüfung",
    "révision",
    "relecture",
    "beoordeling",
    "проверка",
    "проверке",
];
/// What can stand beside such a word without making it another review. The letters
/// `pr` are also short for a pull request.
const BESIDE: [&str; 45] = [
    "aguardando",
    "attente",
    "auf",
    "awaiting",
    "by",
    "code",
    "codice",
    "código",
    "de",
    "del",
    "der",
    "des",
    "di",
    "em",
    "en",
    "espera",
    "for",
    "für",
    "im",
    "in",
    "need",
    "needed",
    "needs",
    "op",
    "para",
    "peer",
    "pendente",
    "pendiente",
    "pending",
    "per",
    "por",
    "pour",
    "pr",
    "team",
    "the",
    "to",
    "under",
    "voor",
    "wacht",
    "waiting",
    "wartet",
    "zum",
    "zur",
    "код",
    "на",
];
/// The same, but only before it: `Ready for review` waits for one, and `Review ready`
/// can be over.
const BEFORE: [&str; 7] = [
    "bereit", "klaar", "lista", "listo", "pronto", "prêt", "ready",
];
/// Signs within one name. Any other can put two things into it, as in
/// `Review / Testing`, or say how the review ended, as a tick does.
const WITHIN: [char; 7] = ['-', '_', ':', '(', ')', '[', ']'];

/// Finds where the story goes. It never picks one of several places, also not if the
/// workflow allows only that one right now, and never one that only might be right.
pub fn review_move(facts: &ReviewFacts) -> ReviewMove {
    match target(facts) {
        Ok(found) => found,
        Err(why) => ReviewMove::Stay(why),
    }
}

/// A status in which the story could be with the team.
#[derive(Clone, Copy)]
struct Place<'a> {
    status: &'a Status,
    /// The position of its column.
    column: Option<usize>,
    /// The name that says so, if it isn't certain.
    doubt: Option<&'a str>,
    /// Only the name of the column says so, not that of the status.
    by_column: bool,
}

fn target(facts: &ReviewFacts) -> Result<ReviewMove, Why> {
    if facts.columns.is_empty() {
        return Err(Why::NotRead(Part::Columns));
    }
    let has_name = |status: &Status| !plain(&status.name).is_empty();
    let statuses = facts.statuses.filter(|all| !all.is_empty());
    let statuses = statuses.filter(|all| all.iter().all(has_name));
    let statuses = statuses.ok_or(Why::NotRead(Part::Statuses))?;
    let mut places: Vec<Place> = Vec::new();
    // The story or the workflow can have changed since the statuses were read.
    let ways = facts.ways.unwrap_or_default();
    let is_known = |status: &Status| statuses.iter().any(|known| known.id == status.id);
    let is_clear = |status: &Status| has_name(status) || is_known(status);
    if !ways.iter().all(is_clear) {
        return Err(Why::NotRead(Part::Ways));
    }
    if !is_clear(facts.now) {
        return Err(Why::NotRead(Part::Statuses));
    }
    for status in statuses.iter().chain(ways).chain([facts.now]) {
        if places.iter().all(|place| place.status.id != status.id) {
            places.push(Place {
                status,
                column: column_of(status, facts.columns),
                doubt: None,
                by_column: false,
            });
        }
    }
    let fitting = match facts.setting {
        Some(setting) => set_places(&places, setting, facts.columns)?,
        None => named_places(&places, facts.columns)?,
    };
    if is_there(&fitting, facts.now) {
        return Ok(ReviewMove::There);
    }
    // The one in `now` can be without a name that the list knows.
    let now = places.iter().find(|place| place.status.id == facts.now.id);
    let now = now.map_or(&facts.now.name, |place| &place.status.name);
    // Before any question about the places, since the story would go to none of them.
    if let Some(target) = place_before(&fitting, facts) {
        let is_last = column_of(facts.now, facts.columns) == last_column(facts.columns);
        return Err(Why::Past {
            now: now.clone(),
            target,
            may_be_elsewhere: facts.setting.is_none() && !is_last,
        });
    }
    let [place] = fitting[..] else {
        return Err(several(&fitting, facts));
    };
    if facts.setting.is_none() {
        surely(place)?;
    }
    let to = place.status;
    if facts.setting.is_none() && place.column == last_column(facts.columns) {
        return Err(Why::CountsAsDone(to.name.clone()));
    }
    let ways = facts.ways.ok_or(Why::NotRead(Part::Ways))?;
    if ways.is_empty() {
        return Err(Why::NoMoves(now.clone()));
    }
    if ways.iter().all(|way| way.id != to.id) {
        let (now, target) = (now.clone(), to.name.clone());
        return Err(Why::NoWay { now, target });
    }
    Ok(ReviewMove::Go {
        to: to.clone(),
        column: place.column.map(|at| facts.columns[at].name.clone()),
    })
}

/// Whether the story is in one of the places. If only the column says that they are
/// right and it has several, this one can also be for stories that came back.
fn is_there(fitting: &[Place], now: &Status) -> bool {
    let is_alone = |place: &Place| {
        let beside = fitting.iter().filter(|other| other.column == place.column);
        beside.count() == 1
    };
    let is_sure = |place: &Place| place.doubt.is_none() && (!place.by_column || is_alone(place));
    let mut fitting = fitting.iter();
    fitting.any(|place| place.status.id == now.id && is_sure(place))
}

/// The name of the last place if the story is in a column after all of them.
fn place_before(fitting: &[Place], facts: &ReviewFacts) -> Option<String> {
    let now = column_of(facts.now, facts.columns)?;
    if fitting.iter().any(|place| place.column.is_none()) {
        return None;
    }
    let last = fitting.iter().max_by_key(|place| place.column)?;
    let at = last.column.filter(|at| *at < now)?;
    Some(if last.by_column {
        facts.columns[at].name.clone()
    } else {
        last.status.name.clone()
    })
}

/// What the user set. A question names statuses, so a status comes first, or the
/// answer could lead to another one.
fn set_places<'a>(
    places: &[Place<'a>],
    setting: &str,
    columns: &'a [Column],
) -> Result<Vec<Place<'a>>, Why> {
    let is_set = |name: &str| plain(name) == plain(setting);
    let named = places.iter().filter(|place| is_set(&place.status.name));
    let (shown, hidden): (Vec<Place>, _) = named.partition(|place| place.column.is_some());
    if !shown.is_empty() {
        return Ok(shown);
    }
    let of_column = |place: &&Place| place.column.is_some_and(|at| is_set(&columns[at].name));
    let inside: Vec<Place> = places.iter().filter(of_column).copied().collect();
    if !inside.is_empty() {
        return Ok(in_set_column(&inside));
    }
    if !hidden.is_empty() {
        return Ok(hidden);
    }
    let has_column = columns.iter().any(|column| is_set(&column.name));
    let name = setting.into();
    Err(if has_column {
        Why::EmptyColumn(name)
    } else {
        Why::WrongSetting(name)
    })
}

/// Of several statuses in the column only a sure name can tell the right one. The
/// others can be for stories that came back or that nobody has sent yet, and an
/// unsure name says nothing about them.
fn in_set_column<'a>(inside: &[Place<'a>]) -> Vec<Place<'a>> {
    let own = inside.iter();
    let own = own.filter_map(|place| fitting(*place, &place.status.name));
    let own: Vec<Place> = own.collect();
    if own.iter().any(|place| place.doubt.is_none()) {
        return own;
    }
    let all = inside.iter().map(|place| Place {
        by_column: true,
        ..*place
    });
    all.collect()
}

/// Those whose own name fits. The name of a column speaks for the others in it, but
/// only if none of its statuses surely fits.
fn named_places<'a>(places: &[Place<'a>], columns: &'a [Column]) -> Result<Vec<Place<'a>>, Why> {
    let by_own_name = |place: &Place<'a>| fitting(*place, &place.status.name);
    let has_sure = |at: usize| {
        let inside = places.iter().filter(|place| place.column == Some(at));
        let mut own = inside.filter_map(by_own_name);
        own.any(|place| place.doubt.is_none())
    };
    let by_column = |place: &Place<'a>| {
        let at = place.column.filter(|at| !has_sure(*at))?;
        let place = Place {
            by_column: true,
            ..*place
        };
        fitting(place, &columns[at].name)
    };
    let found = places.iter();
    let found = found.filter_map(|place| by_own_name(place).or_else(|| by_column(place)));
    let found: Vec<_> = found.collect();
    if found.is_empty() {
        return Err(Why::NothingFits);
    }
    Ok(found)
}

fn fitting<'a>(place: Place<'a>, name: &'a str) -> Option<Place<'a>> {
    let doubt = match meaning(name) {
        Meaning::Review => None,
        Meaning::Perhaps => Some(name),
        Meaning::Other => return None,
    };
    Some(Place { doubt, ..place })
}

/// Without the setting, an unsure name isn't enough, and a hidden status neither.
fn surely(place: Place) -> Result<(), Why> {
    if let Some(name) = place.doubt {
        return Err(Why::Unsure(name.into()));
    }
    if place.column.is_none() {
        return Err(Why::OffBoard(place.status.name.clone()));
    }
    Ok(())
}

/// All that could be meant. If a single unsure name of a column speaks for all of
/// them, that is what the user has to know first.
fn several(places: &[Place], facts: &ReviewFacts) -> Why {
    let doubt = places.first().and_then(|place| place.doubt);
    if let Some(name) = doubt.filter(|_| places.iter().all(|place| place.doubt == doubt)) {
        return Why::Unsure(name.into());
    }
    let column = |place: &Place| {
        let at = place.column.filter(|_| place.by_column)?;
        // One that the user set needs no explanation.
        let is_new = facts.setting.is_none();
        is_new.then(|| facts.columns[at].name.clone())
    };
    let candidates = places.iter().map(|place| Candidate {
        status: place.status.name.clone(),
        column: column(place),
    });
    Why::Several(candidates.collect())
}

fn column_of(status: &Status, columns: &[Column]) -> Option<usize> {
    let has_it = |column: &Column| column.statuses.contains(&status.id);
    columns.iter().position(has_it)
}

/// The last one that has a status.
fn last_column(columns: &[Column]) -> Option<usize> {
    columns
        .iter()
        .rposition(|column| !column.statuses.is_empty())
}

enum Meaning {
    Review,
    Perhaps,
    Other,
}

/// Looks at whole words, since `Preview` and `Reviewed` are something else.
fn meaning(name: &str) -> Meaning {
    let name = plain(name);
    let words = name.split(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let words = words.join(" ").replace("pull request", "pr");
    let words: Vec<&str> = words.split(' ').collect();
    let Some(at) = words.iter().position(|word| REVIEW.contains(word)) else {
        let perhaps = words.iter().any(|word| PERHAPS.contains(word));
        return if perhaps {
            Meaning::Perhaps
        } else {
            Meaning::Other
        };
    };
    let is_usual = |c: char| c.is_alphanumeric() || c == ' ' || WITHIN.contains(&c);
    let is_beside = |word: &&str| REVIEW.contains(word) || BESIDE.contains(word);
    let (before, after) = words.split_at(at);
    let mut before = before.iter();
    let is_one = before.all(|word| is_beside(word) || BEFORE.contains(word))
        && after.iter().all(is_beside)
        && name.chars().all(is_usual);
    if is_one {
        Meaning::Review
    } else {
        Meaning::Perhaps
    }
}

/// The name as people read it: without the signs that nobody sees, and the same in
/// whatever way its accents and capitals are written.
fn plain(name: &str) -> String {
    let name = clean(name).to_lowercase();
    let name = ComposingNormalizerBorrowed::new_nfc().normalize(&name);
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set = "set review_column for this repo in your settings";
        match self {
            Self::NotRead(part) => {
                let what = match part {
                    Part::Columns => "the columns of the board",
                    Part::Statuses => "which statuses this story can have",
                    Part::Ways => "where Jira lets you move this story",
                };
                write!(
                    f,
                    "cruisectl couldn't read {what}, so the story stays where it is. Try again."
                )
            }
            Self::NothingFits => write!(
                f,
                "cruisectl found no column or status for reviews by its name, so the story \
                 stays where it is. If it should go somewhere, {set}."
            ),
            Self::Several(names) => write!(
                f,
                "The story could go to {}, so it stays where it is. To choose one, \
                 set the name of that status as review_column in your settings.",
                choice(names)
            ),
            Self::Unsure(name) => write!(
                f,
                "{} may be for another review, so the story stays where it is. To say \
                 where it should go, {set}.",
                in_quotes(name)
            ),
            Self::OffBoard(name) => write!(
                f,
                "The board doesn't show {}, so the story stays where it is. To say where \
                 it should go, {set}.",
                in_quotes(name)
            ),
            Self::CountsAsDone(name) => write!(
                f,
                "{} is in the last column, where stories count as done, so the story stays \
                 where it is. To say where it should go, {set}.",
                in_quotes(name)
            ),
            Self::EmptyColumn(name) => write!(
                f,
                "The column {}, which your settings name as review_column, has no status for \
                 this story, so it stays where it is. Move it yourself if it should go on.",
                in_quotes(name)
            ),
            Self::WrongSetting(name) => write!(
                f,
                "This story can't be in {}, which your settings name as review_column, so it \
                 stays where it is. Correct the name.",
                in_quotes(name)
            ),
            Self::Past {
                now,
                target,
                may_be_elsewhere,
            } => {
                let (now, target) = (in_quotes(now), in_quotes(target));
                write!(
                    f,
                    "The story is in {now}, which comes after {target}, so it stays there."
                )?;
                if *may_be_elsewhere {
                    write!(f, " If the team reviews somewhere else, {set}.")?;
                }
                Ok(())
            }
            Self::NoWay { now, target } => write!(
                f,
                "Jira's workflow has no way from {} to {}, so the story stays where it is. \
                 Move it yourself, one step at a time.",
                in_quotes(now),
                in_quotes(target)
            ),
            Self::NoMoves(now) => write!(
                f,
                "Jira offers you no way out of {}, so the story stays there. You may lack \
                 the permission to move stories.",
                in_quotes(now)
            ),
        }
    }
}

/// Such as `"A", "B" or "C"`. All of them, since any can be the right one.
fn choice(candidates: &[Candidate]) -> String {
    let name = |candidate: &Candidate| {
        let status = in_quotes(&candidate.status);
        let column = candidate.column.as_ref();
        column.map_or(status.clone(), |column| {
            format!("{status} in {}", in_quotes(column))
        })
    };
    let shown: Vec<String> = candidates.iter().map(name).collect();
    match shown.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => shown.concat(),
    }
}

#[cfg(test)]
mod tests;
