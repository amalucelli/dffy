//! Reading an index that nobody knows the changes of: every way there is to
//! make it of a script, which differ in what they have of the lines that say
//! the same.
//!
//! A way goes through the steps and the index's lines side by side, each step
//! made or not, so all of them together are the paths of a graph whose nodes
//! are how far each is. Only those count that leave the fewest of the index's
//! lines unexplained. They all come to the same exactly when, at every node on
//! one of them, whichever way led there put the same lines before it: what
//! comes after is then the same too.

use rustc_hash::FxHashMap;

use super::{Cant, Edit, Script, Step, Text, puts};

/// What an index comes to.
pub(super) struct Read<'s> {
    /// The lines of the side that changes, after.
    pub now: Vec<&'s [u8]>,
    /// Per step, whether it's made, where nothing is loose.
    pub made: Option<Vec<bool>>,
    /// There's one way only that counts.
    pub one_way: bool,
    /// The index has lines that nothing explains, or lacks unchanged ones.
    pub loose: bool,
}

/// How many lines may be unexplained, each tried where the one before isn't
/// enough.
const LOOSE: [u16; 5] = [0, 2, 16, 128, 1024];

/// The most nodes that are looked at, as many as six of their states each, and
/// the most bounds that are kept.
const MOST: usize = 4_000_000;

/// What's put for lines that were edited since they were staged and that only
/// some were picked of.
const PART: u32 = u32::MAX;

/// What the lines before a node say, where none did yet.
const NONE: u32 = u32::MAX;

const NEVER: u32 = u32::MAX;

/// What a line that's unexplained costs, more than all the stretches of a way
/// may, and what the end of one costs at least.
const LINE: u32 = 1 << 21;
const TURN: u32 = 512;

/// Which of the ways count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ways {
    All,
    /// Those that have every line picked as it's to be.
    Done,
    /// Those that have what's made in the fewest stretches, as lines are
    /// staged next to each other.
    Likeliest,
}

/// What the index has `script` made as, with `edit` done to the lines picked:
/// for certain, or else with a `guess` as is likeliest.
pub(super) fn read<'s>(
    script: &'s Script<'_>,
    index: &'s Text,
    edit: Edit,
    guess: bool,
) -> Result<Read<'s>, Cant> {
    let search = Search::new(script, index, edit);
    let mut bounds = Vec::new();
    for most in LOOSE {
        if usize::from(most).saturating_mul(search.steps.len()) > MOST {
            return Err(Cant::TooLarge);
        }
        search.bound(&mut bounds, most);
        let Some(found) = search.run(&bounds, Ways::All)? else {
            continue;
        };
        let read = search.told(&found);
        if !matches!(read, Err(Cant::Unsure)) {
            return read;
        }
        let as_good = |ways| {
            let of = search.run(&bounds, ways)?;
            Ok(of.filter(|of| of.best / LINE == found.best / LINE))
        };
        // Whether all of it may be done already.
        if as_good(Ways::Done)?.is_some() {
            return Err(Cant::Alike);
        }
        if !guess {
            return Err(Cant::Unsure);
        }
        let likeliest = as_good(Ways::Likeliest)?;
        return search.told(&likeliest.ok_or(Cant::Unsure)?);
    }
    Err(Cant::Unsure)
}

/// Where a way is within the lines between two that both the script and the
/// index have.
///
/// The index's lines there that nothing explains come before the steps it
/// lacks, so that there's one way to say the same. They're in place of those
/// steps: all of them picked, the lines go with them, and else they stay and
/// none of the steps may be one to do. Which of the two it's going to be is
/// part of where a way is.
mod place {
    /// Nothing yet.
    pub(super) const FRESH: usize = 0;
    /// Steps, with no line unexplained.
    pub(super) const PLAIN: usize = 1;
    /// Lines that go, then steps that are all picked.
    pub(super) const GOES: usize = 2;
    const GONE: usize = 3;
    /// Lines that stay, then steps: from [`KEPT`] on, with whether one is to
    /// do, and two for whether one isn't picked.
    pub(super) const STAYS: usize = 4;
    const KEPT: usize = 5;
    /// How many there are, and with no line unexplained.
    pub(super) const ALL: usize = 9;
    pub(super) const EXPLAINED: usize = 2;

    /// With another step that the index doesn't have.
    pub(super) fn missing(at: usize, picked: bool, to_do: bool) -> Option<usize> {
        let of = usize::from(to_do) | usize::from(!picked) << 1;
        match at {
            FRESH | PLAIN => Some(PLAIN),
            GOES | GONE => picked.then_some(GONE),
            STAYS => Some(KEPT + of),
            _ => Some(KEPT + ((at - KEPT) | of)),
        }
    }

    /// Whether a way can go on from there, and then whether it has lines that
    /// can't be told from those to do.
    pub(super) fn ends(at: usize) -> Option<bool> {
        match at {
            FRESH | PLAIN | GONE | STAYS => Some(false),
            GOES => None,
            _ if (at - KEPT) & 2 == 0 => None,
            _ => Some((at - KEPT) & 1 == 1),
        }
    }
}

/// The states of a node: a place, and for the likeliest ways whether the last
/// change, of those next to each other, is made: 0 with none, 1 or 2 for not.
#[derive(Clone, Copy)]
struct States {
    ways: Ways,
    places: usize,
}

impl States {
    fn all(self) -> usize {
        let lasts = if self.ways == Ways::Likeliest { 3 } else { 1 };
        self.places * lasts
    }
}

/// What it costs to get to a step, from line `first` of the index on, by line
/// and by state.
struct Row {
    first: usize,
    states: usize,
    costs: Vec<u32>,
}

impl Row {
    fn new(first: usize, states: usize) -> Self {
        let costs = Vec::new();
        Self {
            first,
            states,
            costs,
        }
    }

    fn lines(&self) -> usize {
        self.costs.len() / self.states
    }

    /// Where `line` and `at` are, if it goes that far.
    fn place(&self, line: usize, at: usize) -> Option<usize> {
        let of = line.checked_sub(self.first)? * self.states + at;
        (of < self.costs.len()).then_some(of)
    }

    fn get(&self, line: usize, at: usize) -> u32 {
        self.place(line, at).map_or(NEVER, |of| self.costs[of])
    }

    fn lower(&mut self, line: usize, at: usize, cost: u32) {
        let lines = line - self.first + 1;
        if lines > self.lines() {
            self.costs.resize(lines * self.states, NEVER);
        }
        let old = &mut self.costs[(lines - 1) * self.states + at];
        *old = cost.min(*old);
    }
}

/// All the ways that are as good as any.
struct Found {
    best: u32,
    rows: Vec<Row>,
    states: States,
}

#[derive(Clone, Copy)]
struct Move {
    /// To the next step, or else past a line that nothing explains.
    on: bool,
    made: bool,
    line: usize,
    /// The state there.
    at: usize,
    cost: u32,
    /// Lines end here that can't be told from those to do.
    part: bool,
    /// What it puts on the side that changes.
    puts: Option<u32>,
}

struct Search<'s> {
    steps: &'s [Step<'s>],
    /// By what the index's lines say, and per step what puts it.
    index: Vec<u32>,
    says: Vec<[u32; 2]>,
    /// What each of those is.
    texts: Vec<&'s [u8]>,
    edit: Edit,
}

impl<'s> Search<'s> {
    fn new(script: &'s Script<'_>, index: &'s Text, edit: Edit) -> Self {
        let mut ids: FxHashMap<&'s [u8], u32> = FxHashMap::default();
        let mut texts = Vec::new();
        let mut id = |line: &'s [u8]| {
            *ids.entry(line).or_insert_with(|| {
                texts.push(line);
                u32::try_from(texts.len() - 1).unwrap_or(u32::MAX - 1)
            })
        };
        let says = script.steps.iter().map(|step| step.says.map(&mut id));
        let says = says.collect();
        let index = index.lines().map(&mut id).collect();
        Self {
            steps: &script.steps,
            index,
            says,
            texts,
            edit,
        }
    }

    /// Adds to `bounds` up to as many lines unexplained as `most`: per how
    /// many and per step, the first line of the index from which on the steps
    /// there are can have it all.
    fn bound(&self, bounds: &mut Vec<Vec<usize>>, most: u16) {
        while bounds.len() <= usize::from(most) {
            let fewer = bounds.last();
            let mut line = self.index.len().saturating_sub(bounds.len());
            let mut of = vec![line; self.steps.len() + 1];
            for e in (0..self.steps.len()).rev() {
                let has = line.checked_sub(1).map(|before| self.index[before]);
                line -= usize::from(has.is_some_and(|has| self.says[e].contains(&has)));
                line = fewer.map_or(line, |of| line.min(of[e].saturating_sub(1)));
                of[e] = line;
            }
            bounds.push(of);
        }
    }

    /// What it costs that a stretch ends before step `e`, within changes next
    /// to each other. Where the same lines could be one stretch or that a few
    /// lines on, what's whole is likelier, as git's diffs have it: the next
    /// one starts at a line that's indented the least, best after a blank
    /// one, and that isn't blank or only closes a block.
    fn turn(&self, e: usize) -> u32 {
        let [before, after] = [e - 1, e].map(|e| self.steps[e].says[0]);
        let indent = after.iter().take_while(|b| matches!(b, b' ' | b'\t'));
        let indent = indent.take(60).count();
        let opens = |b: &u8| b.is_ascii_alphanumeric() || !b.is_ascii();
        if after.iter().any(opens) {
            let blank = before.trim_ascii().is_empty();
            TURN + 2 * u32::try_from(indent).unwrap_or(60) + u32::from(!blank)
        } else {
            TURN + 2 * 60 + 2
        }
    }

    /// What may come at step `e` after `line` lines of the index, in `state`.
    fn moves(
        &self,
        (e, line, state): (usize, usize, usize),
        of: States,
    ) -> impl Iterator<Item = Move> + '_ {
        let (at, last) = (state % of.places, state / of.places);
        let keeps = last * of.places;
        let has = self.index.get(line).copied();
        let after = if at == place::FRESH {
            [Some(place::GOES), Some(place::STAYS)]
        } else {
            [Some(at), None]
        };
        let loose = has.filter(|_| of.places == place::ALL);
        let loose = loose.filter(|_| matches!(at, place::FRESH | place::GOES | place::STAYS));
        let loose = loose.into_iter().flat_map(move |has| {
            let each = after.into_iter().flatten();
            each.map(move |at| Move {
                on: false,
                made: false,
                line: line + 1,
                at: at + keeps,
                cost: LINE,
                part: false,
                // A discard has them back in place of the file's.
                puts: ((at == place::GOES) == (self.edit == Edit::Discard)).then_some(has),
            })
        });
        let steps = [false, true].into_iter().filter_map(move |made| {
            let (step, says) = (self.steps.get(e)?, self.says[e]);
            let to_do = step.picked && made != (self.edit != Edit::Unstage);
            if of.ways == Ways::Done && to_do || made && !step.changed() {
                return None;
            }
            let now = match (of.ways, step.changed()) {
                (Ways::Likeliest, true) => 2 - usize::from(made),
                _ => 0,
            };
            let turns = now != 0 && last != 0 && now != last;
            let cost = if turns { self.turn(e) } else { 0 };
            let now = now * of.places;
            let here = step.is_here(made);
            let fits = here && has.is_some_and(|has| says.contains(&has));
            if fits && let Some(part) = place::ends(at) {
                return Some(Move {
                    on: true,
                    made,
                    line: line + 1,
                    at: place::FRESH + now,
                    cost,
                    part,
                    puts: self.put(step, made, (e, Some(line))),
                });
            }
            (!here).then_some(())?;
            Some(Move {
                on: true,
                made,
                line,
                at: place::missing(at, step.picked, to_do)? + now,
                cost,
                part: false,
                puts: self.put(step, made, (e, None)),
            })
        });
        // An unchanged line that the index lacks.
        let lacks = self.steps.get(e).filter(|step| !step.changed());
        let lacks = lacks.and_then(move |step| {
            Some(Move {
                on: true,
                made: false,
                line,
                at: place::missing(at, false, false)?,
                cost: LINE,
                part: false,
                puts: self.put(step, false, (e, None)),
            })
        });
        loose.chain(steps).chain(lacks)
    }

    /// [`puts`] of step `e`, whose line the index has at `line`, or lacks.
    fn put(&self, step: &Step<'s>, made: bool, (e, line): (usize, Option<usize>)) -> Option<u32> {
        let has = line.map(|line| self.index[line]);
        let text = |id: u32| self.texts[id as usize];
        puts(step, made, has.map(text), self.edit)?;
        Some(match has.filter(|_| self.edit != Edit::Discard) {
            Some(has) => has,
            None => self.says[e][1],
        })
    }

    /// The ways that cost the least, with at most as many lines unexplained as
    /// `bounds` has. `None` where each leaves more.
    fn run(&self, bounds: &[Vec<usize>], ways: Ways) -> Result<Option<Found>, Cant> {
        // How many more there are from there on, at least.
        let more = |e: usize, line: usize| {
            let more = bounds.partition_point(|of| of[e] > line);
            u32::try_from(more).ok().filter(|_| more < bounds.len())
        };
        let most = u32::try_from(bounds.len() - 1).unwrap_or(u32::MAX);
        if more(0, 0).is_none() {
            return Ok(None);
        }
        let places = if most == 0 {
            place::EXPLAINED
        } else {
            place::ALL
        };
        let states = States { ways, places };
        let mut rows: Vec<Row> = Vec::with_capacity(self.steps.len() + 1);
        let mut row = Row::new(0, states.all());
        row.lower(0, place::FRESH, 0);
        let mut looked = 0;
        for e in 0..=self.steps.len() {
            let never = row.costs.iter().take_while(|cost| **cost == NEVER).count();
            let never = never / states.all();
            row.costs.drain(..never * states.all());
            row.first += never;
            let mut next = Row::new(row.first, states.all());
            let mut line = row.first;
            while line < row.first + row.lines() {
                for at in 0..states.all() {
                    let cost = row.get(line, at);
                    if cost == NEVER {
                        continue;
                    }
                    for to in self.moves((e, line, at), states) {
                        // Stretches are never as many as a line.
                        if cost % LINE + to.cost % LINE >= LINE {
                            return Err(Cant::TooLarge);
                        }
                        let cost = cost + to.cost;
                        let left = more(e + usize::from(to.on), to.line);
                        if left.is_some_and(|left| cost / LINE + left <= most) {
                            let row = if to.on { &mut next } else { &mut row };
                            row.lower(to.line, to.at, cost);
                        }
                    }
                }
                line += 1;
            }
            looked += row.lines() * states.all().div_ceil(6);
            if looked > MOST {
                return Err(Cant::TooLarge);
            }
            if row.costs.is_empty() {
                return Ok(None);
            }
            rows.push(std::mem::replace(&mut row, next));
        }
        let Some(end) = rows.last() else {
            return Ok(None);
        };
        let ends = (0..states.all()).filter(|&at| place::ends(at % places).is_some());
        let best = ends.map(|at| end.get(self.index.len(), at)).min();
        let best = best.filter(|&best| best != NEVER);
        Ok(best.map(|best| Found { best, rows, states }))
    }

    /// What the ways `found` come to, if that's one and the same.
    fn told(&self, found: &Found) -> Result<Read<'s>, Cant> {
        let (rows, states) = (&found.rows, found.states);
        let on = self.on(found);
        let mut put = Puts::default();
        // What each state of a row's nodes puts before it: nothing at the
        // start.
        let mut row = vec![NONE; rows[0].costs.len()];
        row[place::FRESH] = 0;
        let mut one_way = true;
        for (e, of) in rows.iter().enumerate() {
            let mut next = vec![NONE; rows.get(e + 1).map_or(0, |of| of.costs.len())];
            for i in 0..row.len() {
                let before = row[i];
                if before == NONE || !on[e][i] {
                    continue;
                }
                let (line, at) = (of.first + i / states.all(), i % states.all());
                let mut ways = 0;
                for to in self.moves((e, line, at), states) {
                    let Some(there) = goes((rows, &on), (e, of.costs[i]), &to) else {
                        continue;
                    };
                    ways += 1;
                    let part = to.part.then_some(PART);
                    let after = put.all(before, part.into_iter().chain(to.puts));
                    let there = if to.on {
                        &mut next[there]
                    } else {
                        &mut row[there]
                    };
                    if *there != NONE && *there != after {
                        return Err(Cant::Unsure);
                    }
                    *there = after;
                }
                one_way &= ways <= 1;
            }
            if e < self.steps.len() {
                row = next;
            }
        }
        let last = rows.last().and_then(|of| of.place(self.index.len(), 0));
        let ends = last.map_or(&[][..], |last| &row[last..last + states.all()]);
        let mut all = None;
        for (at, &before) in ends.iter().enumerate() {
            if let Some(part) = place::ends(at % states.places).filter(|_| before != NONE) {
                let after = put.all(before, part.then_some(PART));
                one_way &= all.is_none();
                if *all.get_or_insert(after) != after {
                    return Err(Cant::Unsure);
                }
            }
        }
        let now = put.of(all.ok_or(Cant::Unsure)?);
        if now.contains(&PART) {
            return Err(Cant::Part);
        }
        let loose = found.best >= LINE;
        Ok(Read {
            now: now.into_iter().map(|id| self.texts[id as usize]).collect(),
            made: (!loose).then(|| self.way(found, &on)),
            one_way,
            loose,
        })
    }

    /// Per row, which states of its nodes one of the ways goes through.
    fn on(&self, Found { best, rows, states }: &Found) -> Vec<Vec<bool>> {
        let mut on: Vec<Vec<bool>> = rows
            .iter()
            .map(|row| vec![false; row.costs.len()])
            .collect();
        for (e, row) in rows.iter().enumerate().rev() {
            for (i, &cost) in row.costs.iter().enumerate().rev() {
                if cost == NEVER {
                    continue;
                }
                let (line, at) = (row.first + i / states.all(), i % states.all());
                let ended = (e, line) == (self.steps.len(), self.index.len())
                    && cost == *best
                    && place::ends(at % states.places).is_some();
                let mut moves = self.moves((e, line, at), *states);
                on[e][i] = ended || moves.any(|to| goes((rows, &on), (e, cost), &to).is_some());
            }
        }
        on
    }

    /// Per step, whether the first of the ways has it made.
    fn way(&self, Found { rows, states, .. }: &Found, on: &[Vec<bool>]) -> Vec<bool> {
        let mut made = Vec::with_capacity(self.steps.len());
        let (mut line, mut at) = (0, place::FRESH);
        while made.len() < self.steps.len() {
            let e = made.len();
            let cost = rows[e].get(line, at);
            let mut moves = self.moves((e, line, at), *states);
            let Some(to) = moves.find(|to| goes((rows, on), (e, cost), to).is_some()) else {
                break;
            };
            made.push(to.made);
            (line, at) = (to.line, to.at);
        }
        made
    }
}

/// Where `to` goes in its row, from a node of row `e` that it costs `cost` to
/// get to, if that's on a way that's `on`.
fn goes((rows, on): (&[Row], &[Vec<bool>]), (e, cost): (usize, u32), to: &Move) -> Option<usize> {
    let next = e + usize::from(to.on);
    let row = rows.get(next)?;
    let there = row.place(to.line, to.at)?;
    (on[next][there] && row.costs[there] == cost + to.cost).then_some(there)
}

/// Lines put one after another, each such run of them once: two are the same
/// when their numbers are. 0 is none of them.
#[derive(Default)]
struct Puts {
    known: FxHashMap<(u32, u32), u32>,
    /// What each is after, and its last line.
    each: Vec<(u32, u32)>,
}

impl Puts {
    fn all(&mut self, before: u32, lines: impl IntoIterator<Item = u32>) -> u32 {
        lines.into_iter().fold(before, |before, line| {
            *self.known.entry((before, line)).or_insert_with(|| {
                self.each.push((before, line));
                u32::try_from(self.each.len()).unwrap_or(NONE - 1)
            })
        })
    }

    fn of(&self, mut run: u32) -> Vec<u32> {
        let mut out = Vec::new();
        while run != 0 {
            let (before, line) = self.each[run as usize - 1];
            out.push(line);
            run = before;
        }
        out.reverse();
        out
    }
}
