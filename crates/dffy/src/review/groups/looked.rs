//! Which places of a diff the user looked at ([`Overview::places`]), kept
//! by [`Subject`] as an agent's results are, so that a mark lasts across
//! runs of dffy. Each is kept with the digest its code had, and no longer
//! holds once that's another.
//!
//! [`Overview::places`]: dffy_core::overview::Overview::places

use dffy_core::bstr::ByteSlice as _;
use dffy_core::overview::{At, Spot};

use super::kept::{self, Kept};
use super::{Grouping, Subject};
use crate::encode;
use crate::plugin::json::Value;

/// The places of a diff that the user looked at.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Looked(Vec<Mark>);

/// A place, and the digest of its code as it was looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mark {
    place: Place,
    digest: u64,
}

/// Which place: what [`At`] says but for where it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Place {
    Definition { path: String, id: String },
    File(String),
    Part(String),
}

impl Place {
    pub(super) fn new(at: &At) -> Self {
        match at {
            At::Definition { path, id, .. } => Self::Definition {
                path: path.to_str_lossy().into_owned(),
                id: encode::item_id(id),
            },
            At::File(path) => Self::File(path.to_str_lossy().into_owned()),
            At::Part(path) => Self::Part(path.to_str_lossy().into_owned()),
        }
    }

    /// Its fields, for [`Place::decode`].
    pub(super) fn fields(&self) -> Vec<(&'static str, Value)> {
        match self {
            Self::Definition { path, id } => {
                vec![("path", kept::string(path)), ("id", kept::string(id))]
            }
            Self::File(path) => vec![("path", kept::string(path))],
            Self::Part(path) => vec![("part", kept::string(path))],
        }
    }

    pub(super) fn decode(value: &Value) -> Option<Self> {
        let text = |key| kept::text(value, key);
        match (text("part"), text("path"), text("id")) {
            (Some(part), ..) => Some(Self::Part(part)),
            (None, Some(path), Some(id)) => Some(Self::Definition { path, id }),
            (None, Some(path), None) => Some(Self::File(path)),
            (None, None, _) => None,
        }
    }
}

impl Looked {
    /// Whether the user looked at `spot`, and its code is as it was then.
    pub(crate) fn at(&self, spot: &Spot) -> bool {
        let place = Place::new(&spot.at);
        let mark = self.0.iter().find(|mark| mark.place == place);
        mark.is_some_and(|mark| spot.digest == Some(mark.digest))
    }

    /// Marks `spot` as looked at, or with `looked` false, as not. One whose
    /// code isn't all read can't be marked.
    pub(crate) fn mark(&mut self, spot: &Spot, looked: bool) {
        let place = Place::new(&spot.at);
        self.0.retain(|mark| mark.place != place);
        if let Some(digest) = spot.digest.filter(|_| looked) {
            self.0.push(Mark { place, digest });
        }
    }
}

/// A mark to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Marking {
    subject: Subject,
    spot: Spot,
    looked: bool,
}

impl Marking {
    /// [`Subject::mark`].
    pub(crate) fn keep(&self) -> Result<Option<Looked>, String> {
        self.subject.mark(&self.spot, self.looked)
    }
}

impl Grouping {
    /// What the user looked at of the diff shown.
    pub(crate) fn looked(&self) -> &Looked {
        &self.looked
    }

    /// [`Grouping::show`] with what [`Subject::kept_looked`] said. Marks
    /// still to be kept aren't in that.
    pub(crate) fn show_looked(&mut self, subject: Subject, kept: Looked) {
        self.turn_to(subject);
        if self.marking.is_empty() {
            self.looked = kept;
        }
    }

    /// Marks `spot` of the diff shown as looked at, or not. They're kept one
    /// at a time, so that the last mark of a place is the one that's left:
    /// what to keep now, unless one is being kept, after which
    /// [`Grouping::marked`] gives the next.
    pub(crate) fn mark(&mut self, spot: &Spot, looked: bool) -> Option<Marking> {
        self.looked.mark(spot, looked);
        self.marking.push_back(Marking {
            subject: self.shown.clone()?,
            spot: spot.clone(),
            looked,
        });
        (self.marking.front())
            .filter(|_| self.marking.len() == 1)
            .cloned()
    }

    /// The marks still to keep, in order, the one being kept among them.
    pub(crate) fn take_marking(&mut self) -> Vec<Marking> {
        std::mem::take(&mut self.marking).into()
    }

    /// A mark was kept, which gave `kept`, or couldn't be: the next.
    pub(crate) fn marked(&mut self, kept: Option<Looked>) -> Option<Marking> {
        let was = self.marking.pop_front();
        let shown = was.is_some_and(|was| self.shows(&was.subject));
        if let Some(kept) = kept.filter(|_| shown && self.marking.is_empty()) {
            self.looked = kept;
        }
        self.marking.front().cloned()
    }
}

impl Subject {
    /// What the user looked at of it, as [`Subject::kept`] reads its groups.
    pub(crate) fn kept_looked(&self) -> Result<Looked, String> {
        Ok(self.read()?.unwrap_or_default())
    }

    /// Keeps [`Looked::mark`] of `spot`, and gives all that's marked, which
    /// another viewer may have marked some of; `None` outside git, where
    /// nothing is kept. It waits for the file's lock, so it's work for
    /// another thread than one that draws.
    pub(crate) fn mark(&self, spot: &Spot, looked: bool) -> Result<Option<Looked>, String> {
        let Some(dir) = &self.store else {
            return Ok(None);
        };
        kept::update(&dir.join(Looked::FILE), self.kept_as(), |was| {
            let mut now: Looked = was.map(|(was, _)| was).unwrap_or_default();
            now.mark(spot, looked);
            now
        })
        .map(|(now, _)| Some(now))
    }
}

impl Kept for Looked {
    const FILE: &str = "dffy/looked.json";

    fn fields(&self) -> Vec<(&'static str, Value)> {
        let places = self.0.iter().map(|mark| {
            let mut fields = mark.place.fields();
            fields.push(("hash", kept::hash(mark.digest)));
            kept::object(fields)
        });
        vec![("places", Value::Array(places.collect()))]
    }

    fn decode(value: &Value) -> Option<Self> {
        let places = kept::list(value, "places", |place| {
            Some(Mark {
                place: Place::decode(place)?,
                digest: kept::read_hash(place)?,
            })
        })?;
        Some(Self(places))
    }
}
