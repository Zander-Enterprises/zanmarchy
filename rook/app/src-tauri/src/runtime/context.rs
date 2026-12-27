//! Gives a local model as much context as fits wholly on the graphics card, or
//! the least, slowly, where not even that fits. OpenCode can't name a length in
//! a request, so Rook keeps an Ollama entry of its own for the model, with
//! `num_ctx` set. See "Context" in docs/rook-runtime.md.

mod kept;

use std::cell::Cell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

pub(crate) use kept::Machine;

use super::children::lock;
use super::locality::Locality;
use super::ollama::{self, Ollama, Placed};
use super::{Runtime, RuntimeError, memory};
use crate::policy::Refusal;

/// How close to the largest size that fits the search gets, in tokens, and how
/// far above a size the room set it looks for more.
const STEP: u32 = 4096;
/// After this long, a size that the room set is tried for more.
const LOOK_AGAIN_AFTER: Duration = Duration::from_secs(60 * 60);

/// Rook's entry for a model, ready with this much context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fitted {
    pub(super) entry: String,
    pub(super) context: u32,
    /// Part of it is in ordinary memory, so its answers are slow.
    pub(super) slow: bool,
}

/// The size Rook last found for a model.
#[derive(Clone, Copy)]
pub(super) struct Found {
    context: u32,
    /// The card or free memory set it, not the model, so more may fit later.
    by_room: bool,
    /// The least size, not all of it on the card.
    slow: bool,
    at: Instant,
}

impl Found {
    /// The size a server was started for. It is loaded again, unless it is above
    /// the least and its figure was dropped.
    fn held(context: u32) -> Found {
        Found {
            context,
            by_room: false,
            slow: false,
            at: Instant::now(),
        }
    }

    fn slow(context: u32) -> Found {
        Found {
            slow: true,
            ..Found::held(context)
        }
    }

    fn may_be_more(&self) -> bool {
        self.by_room && self.at.elapsed() > LOOK_AGAIN_AFTER
    }
}

/// How a model got on beside the owner's second one.
#[derive(Clone, Default)]
pub(super) struct Pairing {
    /// The size it has beside it. Kept apart from its size alone, which is larger.
    found: Option<Found>,
    /// When the two last didn't fit together at any size.
    failed: Option<Instant>,
    /// The sizes servers held that didn't fit beside it.
    too_large: Vec<u32>,
}

impl Pairing {
    /// Whether the two may fit now, with the size a server has `held` or any.
    fn is_worth_a_try(&self, held: Option<u32>) -> bool {
        match (held, self.failed) {
            (Some(held), None) => !self.too_large.contains(&held),
            // The server was started for a model that had the card alone.
            (Some(_), Some(_)) => false,
            (None, failed) => failed.is_none_or(|at| at.elapsed() > LOOK_AGAIN_AFTER),
        }
    }

    /// Notes how a try went: the size `found`, or None if they didn't fit.
    fn note(&mut self, held: Option<u32>, found: Option<Found>) {
        match (held, found) {
            (None, Some(_)) => {
                *self = Pairing {
                    found,
                    ..Pairing::default()
                }
            }
            (None, None) => (self.found, self.failed) = (None, Some(Instant::now())),
            (Some(held), None) => self.too_large.push(held),
            (Some(_), Some(_)) => {}
        }
    }
}

/// What a model's loads that were wholly on the card took.
#[derive(Clone, Copy)]
pub(super) struct Measured {
    /// The latest, for a larger size.
    last: Took,
    /// The one with the fewest tokens, for the least size, which a larger one
    /// would make need far too much.
    smallest: Took,
}

/// What Ollama said an entry with `context` tokens took, beyond its model's
/// files.
#[derive(Clone, Copy)]
struct Took {
    context: u32,
    /// The model's files when this was measured.
    files: u64,
    /// Not the total: a tag pulled again may have other files.
    beyond: u64,
}

impl Took {
    /// Whether the files haven't become smaller since this was measured.
    fn still_counts(self, files: u64) -> bool {
        files >= self.files
    }

    /// What `context` tokens are taken to need beyond the files: more for more
    /// tokens (really only part of it grows), rounded up.
    fn beyond_at(self, context: u32) -> u64 {
        // Never less for fewer: part of it doesn't shrink with the tokens.
        let tokens = u128::from(context.max(self.context));
        let grown = u128::from(self.beyond) * tokens;
        let grown = grown.div_ceil(u128::from(self.context.max(1)));
        // More than a u64 holds is more than any PC has.
        u64::try_from(grown).unwrap_or(u64::MAX)
    }
}

/// How a try at one size went.
enum Tried {
    /// Wholly on the card, with this many tokens.
    Fits(u32),
    /// Loaded with this many tokens, and not all of it on the card.
    Partly(u32),
    /// Ollama couldn't load it, and why, in words for the owner.
    Failed(String),
    /// Not loaded: the PC hasn't the ordinary memory for it.
    Short(RuntimeError),
    /// Not loaded: a larger size isn't taken before a new measurement.
    Unmeasured,
}

/// What a load with a size is taken to need before it is made.
enum Need {
    /// The bytes it is taken to need.
    Bytes(u64),
    /// A larger size than the least, not taken until the model is measured.
    Unmeasured,
}

impl Runtime {
    /// The context Rook last found for `model`, alone or beside another, or else
    /// the one kept from an earlier run. None before its first search and after
    /// a refusal.
    pub(crate) fn context_of(&self, model: &str) -> Option<u32> {
        let source = ollama::full_name(model);
        let last = lock(&self.last_contexts).get(&source).copied();
        last.or_else(|| Some(self.remembered(&source)?.context))
    }

    /// The size from this run, or else the one kept from before.
    fn remembered(&self, source: &str) -> Option<Found> {
        let now = lock(&self.contexts).get(source).copied();
        if now.is_some() {
            return now;
        }
        let (found, measured) = self.recall(source)?;
        // With what it took then, the memory check is as strict as before.
        lock(&self.measured)
            .entry(source.to_string())
            .or_insert(measured);
        let mut contexts = lock(&self.contexts);
        Some(*contexts.entry(source.to_string()).or_insert(found))
    }

    /// Loads the model a chat without a pin would use, so that the first answer
    /// comes sooner. A chat sent meanwhile waits for it. Ollama frees the memory
    /// again when no one uses the model for five minutes. Only opening Rook takes
    /// the card from no other program: with a model loaded or ComfyUI running,
    /// nothing is loaded before a message is sent.
    pub(crate) fn warm_up(
        &self,
        families: &[&str],
        chosen: Option<&str>,
        least: u32,
    ) -> Result<(), RuntimeError> {
        let model = match chosen {
            // The owner's choice that is gone is not replaced by another.
            Some(model) if !self.can_use_chat_model(model)? => return Ok(()),
            Some(model) => model.to_string(),
            None => self.choose_model(families)?,
        };
        let is_card_used = super::children::answers(self.config.comfyui.addr);
        if is_card_used || !self.ollama.loaded()?.is_empty() {
            return Ok(());
        }
        let ended = || self.is_exiting();
        let super::ChatModel::Ready(_turn) = self.check_chat_model(&model, &ended)? else {
            return Ok(());
        };
        self.fit_context(&model, least, None, &ended).map(drop)
    }

    /// Loads Rook's entry for `source` with as much context as fits wholly on
    /// the card, or else with `least` tokens, slowly. No load is made unless the
    /// PC has the ordinary memory for it: where it lacks that for a larger size,
    /// a smaller one is used. `held` is the size a server was
    /// started for: it is loaded again, and no more is looked for, as another
    /// size would end its answer, unless its figure was dropped by smaller files.
    /// The owner's second model stays loaded beside it where both fit wholly on
    /// the card; otherwise this one has the card alone.
    /// Call it with the turn held, and only for a model just found local.
    pub(super) fn fit_context(
        &self,
        source: &str,
        least: u32,
        held: Option<u32>,
        ended: &dyn Fn() -> bool,
    ) -> Result<Fitted, RuntimeError> {
        let source = ollama::full_name(source);
        let mut model = self.model(source, ended);
        model.refuse_a_foreign_entry()?;
        // First, as it also brings back what a load took, for the memory check.
        let remembered = self.remembered(&model.source);
        if let Some(found) = self.fit_beside(&mut model, least, held)? {
            if held.is_none() {
                lock(&self.last_contexts).insert(model.source, found.context);
            }
            return Ok(Fitted {
                entry: model.entry,
                context: found.context,
                slow: false,
            });
        }
        let known = held
            .map(Found::held)
            .or(remembered.filter(|found| found.context >= least));
        let found = model.find(least, known).inspect_err(|error| {
            model.unload();
            // A size that led nowhere isn't tried first again. One that memory
            // kept from being loaded wasn't tried.
            if matches!(error, RuntimeError::Refused(_)) && !model.refused_for_memory.get() {
                lock(&self.contexts).remove(&model.source);
                lock(&self.last_contexts).remove(&model.source);
                self.keep(&model.source, None);
            }
        })?;
        // A held size that still fits wholly on the card says nothing new.
        if held != Some(found.context) || found.slow {
            lock(&self.contexts).insert(model.source.clone(), found);
            lock(&self.last_contexts).insert(model.source.clone(), found.context);
            self.keep(&model.source, Some(found));
        }
        Ok(Fitted {
            entry: model.entry,
            context: found.context,
            slow: found.slow,
        })
    }

    fn model<'a>(&'a self, source: String, ended: &'a dyn Fn() -> bool) -> Model<'a> {
        Model {
            ollama: &self.ollama,
            entry: entry_name(&source),
            source,
            ended,
            meminfo: &self.config.meminfo,
            measured: &self.measured,
            refused_for_memory: Cell::new(false),
            second: None,
        }
    }

    /// Loads `model` beside the owner's second model. None where there is no
    /// usable second one or the two don't fit together; then `model` is left
    /// without a second, to be loaded alone. As each try loads both, a pair that
    /// didn't fit is tried again only after a while, and never at a size a
    /// server holds.
    fn fit_beside<'a>(
        &'a self,
        model: &mut Model<'a>,
        least: u32,
        held: Option<u32>,
    ) -> Result<Option<Found>, RuntimeError> {
        let Some(second) = self.second_for(model, least) else {
            return Ok(None);
        };
        let before = lock(&self.pairs).get(&model.source).cloned();
        let before = before.unwrap_or_default();
        if !before.is_worth_a_try(held) {
            return Ok(None);
        }
        model.second = Some(Box::new(second));
        let answer = match held {
            Some(held) => model.hold(least, held),
            None => {
                let known = before.found.filter(|found| found.context >= least);
                model.find(least, known).map(Some)
            }
        };
        let found = match answer {
            Ok(found) => found.filter(|found| !found.slow),
            Err(error @ (RuntimeError::TurnNotWanted | RuntimeError::Exiting)) => {
                model.unload();
                model.unload_unsettled_second(least);
                return Err(error);
            }
            // The second model must never cost the owner a chat, so any other
            // trouble leaves the card to the chat's model, which reports its own.
            Err(_) => None,
        };
        lock(&self.pairs)
            .entry(model.source.clone())
            .or_default()
            .note(held, found);
        if found.is_none() {
            model.second = None;
        }
        Ok(found)
    }

    /// The owner's second model, unless it is `model` itself or can't be used.
    /// Asked before anything is unloaded for it.
    fn second_for<'a>(&'a self, model: &Model<'a>, least: u32) -> Option<Model<'a>> {
        let name = ollama::full_name(self.config.second_model.as_ref()?);
        if name.eq_ignore_ascii_case(&model.source) {
            return None;
        }
        let second = self.model(name, model.ended);
        second
            .can_be_second(least)
            .unwrap_or(false)
            .then_some(second)
    }

    /// Puts the last failed tries beside the second model further back.
    #[cfg(test)]
    pub(crate) fn age_pairs(&self, age: Duration) {
        for pair in lock(&self.pairs).values_mut() {
            pair.failed = pair.failed.map(|at| at.checked_sub(age).unwrap());
        }
    }

    /// Puts the size remembered for `model` further back, as if that long had
    /// passed.
    #[cfg(test)]
    pub(crate) fn age_context(&self, model: &str, age: Duration) {
        let mut contexts = lock(&self.contexts);
        let found = contexts.get_mut(&ollama::full_name(model)).unwrap();
        found.at = found.at.checked_sub(age).unwrap();
    }
}

/// One model while Rook looks for its size.
struct Model<'a> {
    ollama: &'a Ollama,
    source: String,
    entry: String,
    ended: &'a dyn Fn() -> bool,
    /// Where the free memory is read.
    meminfo: &'a Path,
    /// What fits of each model took, for the memory check.
    measured: &'a Mutex<HashMap<String, Measured>>,
    /// The memory check refused the chat, with nothing tried.
    refused_for_memory: Cell<bool>,
    /// The model that must stay wholly on the card beside this one.
    second: Option<Box<Model<'a>>>,
}

impl Model<'_> {
    /// An entry with Rook's name is replaced only if it carries Rook's mark.
    fn refuse_a_foreign_entry(&self) -> Result<(), RuntimeError> {
        let mark = mark(&self.source);
        match self.ollama.license(&self.entry)? {
            Some(license) if !license.lines().any(|line| line == mark) => Err(refused(format!(
                "Rook needs the name {} in Ollama for {}, but the entry there was not made by \
                 Rook, so it is left alone. Remove or rename it, then send your message again",
                self.entry, self.source
            ))),
            _ => Ok(()),
        }
    }

    /// The size for now: the one found before where it still holds, or else a
    /// new search.
    fn find(&self, least: u32, known: Option<Found>) -> Result<Found, RuntimeError> {
        let Some(mut known) = known else {
            return self.search(least, None);
        };
        self.unload_rest(&[&self.entry])?;
        if known.may_be_more() && self.ollama.placed(&self.entry)?.is_none() {
            if let Some(more) = self.look_above(least, known.context)? {
                return Ok(more);
            }
            // Looked: not again for another while.
            known.at = Instant::now();
        }
        match self.reuse(least, known.context)? {
            // A slow model that fits now: the card has room again.
            Tried::Fits(got) if got == known.context && known.slow => {
                // Reloaded by another's request, it may never have been
                // measured: `search` loads and measures `least` first.
                if !lock(self.measured).contains_key(&self.source) {
                    return self.search(least, None);
                }
                let most = self.ollama.max_context(&self.source)?;
                self.climb(least, most, (got, got), None)
            }
            Tried::Fits(got) if got == known.context => Ok(known),
            // Ollama gives the model less now.
            Tried::Fits(_) => self.search(least, None),
            // The least size, partly on the card, is the slow way.
            Tried::Partly(got) if got == least && known.context == least => Ok(Found::slow(least)),
            // `least` itself just didn't load.
            Tried::Failed(why) if known.context <= least => Err(self.no_room(least, &why)),
            // A dropped figure gives way to a search with no upper limit.
            Tried::Unmeasured => self.search(least, None),
            Tried::Partly(_) | Tried::Failed(_) | Tried::Short(_) => {
                self.search(least, Some(known.context))
            }
        }
    }

    /// Tries one step above a size the room set, and climbs on only if that
    /// fits, so that a PC where nothing changed costs at most two loads.
    fn look_above(&self, least: u32, known: u32) -> Result<Option<Found>, RuntimeError> {
        let most = self.ollama.max_context(&self.source)?;
        let next = known.saturating_add(STEP).min(most);
        match self.try_size(least, next)? {
            Tried::Fits(got) => self.climb(least, most, (next, got), None).map(Some),
            // A dropped figure needs a fresh search, not a look marked done.
            Tried::Unmeasured => self.search(least, None).map(Some),
            Tried::Partly(_) | Tried::Failed(_) | Tried::Short(_) => Ok(None),
        }
    }

    /// The size a server holds, beside the second model. None if they don't fit
    /// together: another size would end the server's answer.
    fn hold(&self, least: u32, held: u32) -> Result<Option<Found>, RuntimeError> {
        self.unload_rest(&[&self.entry])?;
        let fits = matches!(self.reuse(least, held)?, Tried::Fits(got) if got == held);
        Ok(fits.then(|| Found::held(held)))
    }

    /// Unloads every model but those in `keep` and the second one.
    fn unload_rest(&self, keep: &[&str]) -> Result<(), RuntimeError> {
        let mut keep = keep.to_vec();
        keep.extend(self.second.as_ref().map(|second| second.entry.as_str()));
        self.ollama.unload_others(&keep)
    }

    /// Whether the second model, if there is one, is wholly on the card with
    /// `least` tokens. It is loaded where it isn't.
    fn settle_second(&self, least: u32) -> Result<bool, RuntimeError> {
        let Some(second) = &self.second else {
            return Ok(true);
        };
        if second.is_settled(least)? {
            second.check_entry()?;
            // Ollama would unload it five minutes after its last use. An error
            // says nothing about the room, so only where it is now counts.
            let _ = self.ollama.load(&second.entry);
            return second.is_settled(least);
        }
        if (self.ended)() {
            return Err(RuntimeError::TurnNotWanted);
        }
        second.unload();
        let tried = second.load_size(least, least)?;
        // That load can take minutes.
        if (self.ended)() {
            return Err(RuntimeError::TurnNotWanted);
        }
        Ok(matches!(tried, Tried::Fits(got) if got == least))
    }

    /// Unloads the second model where it isn't wholly on the card, after a chat
    /// that ended while it was loading.
    fn unload_unsettled_second(&self, least: u32) {
        if let Some(second) = &self.second
            && !second.is_settled(least).unwrap_or(false)
        {
            second.unload();
        }
    }

    /// Whether this model may be loaded beside another: it is local, takes
    /// `least` tokens, and Rook's name for it is free or Rook's.
    fn can_be_second(&self, least: u32) -> Result<bool, RuntimeError> {
        if self.ollama.check(&self.source)? != Locality::Local {
            return Ok(false);
        }
        self.refuse_a_foreign_entry()?;
        Ok(self.ollama.max_context(&self.source)? >= least)
    }

    /// Whether this model is wholly on the card with exactly `context` tokens.
    fn is_settled(&self, context: u32) -> Result<bool, RuntimeError> {
        let placed = self.ollama.placed(&self.entry)?;
        Ok(placed.is_some_and(|placed| placed.is_whole() && placed.context == context))
    }

    /// Loads the size found before, unless the model still has it: wholly on the
    /// card, or slowly at `least`.
    fn reuse(&self, least: u32, known: u32) -> Result<Tried, RuntimeError> {
        // First, as loading the second model may push this one out.
        if !self.settle_second(least)? {
            return Ok(Tried::Partly(known));
        }
        if let Some(placed) = self.ollama.placed(&self.entry)?
            && placed.context == known
            && (placed.is_whole() || known == least)
        {
            self.check_entry()?;
            return Ok(tried(&placed, known));
        }
        self.try_size(least, known)
    }

    /// The largest size that fits, or `least` slowly. Each try loads the model:
    /// `least` first, and `climb` goes on from there. `over` is a size that just
    /// didn't fit.
    fn search(&self, least: u32, over: Option<u32>) -> Result<Found, RuntimeError> {
        let most = self.ollama.max_context(&self.source)?;
        if most < least {
            return Err(refused(format!(
                "{} can't be used for a chat: it takes at most {most} tokens, and Rook needs at \
                 least {least}. Use a model that takes more",
                self.source
            )));
        }
        match self.try_size(least, least)? {
            Tried::Fits(got) => self.climb(least, most, (least, got), over),
            // Kept at `least`: no larger size is tried.
            Tried::Partly(got) => self.slowly(least, got),
            Tried::Failed(why) => Err(self.no_room(least, &why)),
            // Only here is a load refused for memory: a larger size gives way.
            Tried::Short(refusal) => {
                self.refused_for_memory.set(true);
                Err(refusal)
            }
            // Never for `least`, which needs no measurement. An error, as a new
            // search from here would not end.
            Tried::Unmeasured => Err(self.no_room(least, "Rook has not measured it")),
        }
    }

    /// `least`, partly on the card: slow, unless Ollama gave it fewer tokens.
    fn slowly(&self, least: u32, got: u32) -> Result<Found, RuntimeError> {
        if got < least {
            return Err(self.too_few(least, got));
        }
        Ok(Found::slow(least))
    }

    /// Goes from a size that fit, `asked` for and `got`, to the largest that
    /// does: twice as much until one doesn't, then halfway to that, until the
    /// two are `STEP` apart or the model takes no more. So no size asked for is
    /// more than twice one that fitted, now or, for a remembered size, earlier.
    fn climb(
        &self,
        least: u32,
        most: u32,
        (mut asked, mut got): (u32, u32),
        mut over: Option<u32>,
    ) -> Result<Found, RuntimeError> {
        let mut missed = false;
        // Less than asked means Ollama gives this model no more.
        while got == asked && got < most {
            let twice = got.saturating_mul(2).min(most);
            let next = match over {
                None => twice,
                Some(over) if over.saturating_sub(got) <= STEP => break,
                Some(over) => ((got + (over - got) / 2) / 1024 * 1024).min(twice),
            };
            match self.try_size(least, next)? {
                Tried::Fits(more) => (asked, got, missed) = (next, more, false),
                Tried::Unmeasured => return self.search(least, None),
                Tried::Partly(_) | Tried::Failed(_) | Tried::Short(_) => {
                    (over, missed) = (Some(next), true);
                }
            }
        }
        // The last try left the entry too large or unloaded, so it is made again
        // as it fit.
        if missed {
            got = match self.try_size(least, asked)? {
                Tried::Fits(again) => again,
                // The slow way, as where `least` never fitted.
                Tried::Partly(again) if asked == least => return self.slowly(least, again),
                // Memory got short meanwhile: the least, and no higher.
                Tried::Short(_) => return self.search(least, Some(least)),
                Tried::Unmeasured => return self.search(least, None),
                Tried::Partly(_) | Tried::Failed(_) => {
                    return Err(refused(format!(
                        "the room on the graphics card changed while Rook measured {}. Send your \
                         message again",
                        self.source
                    )));
                }
            };
        }
        if got < least {
            return Err(self.too_few(least, got));
        }
        Ok(Found {
            context: got,
            by_room: over.is_some() && got == asked,
            slow: false,
            at: Instant::now(),
        })
    }

    /// What a load with `context` tokens is taken to need: the files, and once
    /// a fit was measured, what it took beyond them. An estimate that errs high.
    fn expected(&self, least: u32, context: u32, files: u64) -> Need {
        let Some(measured) = lock(self.measured).get(&self.source).copied() else {
            return Need::Bytes(files);
        };
        if context <= least {
            let smallest = measured.smallest;
            if !smallest.still_counts(files) {
                return Need::Bytes(files);
            }
            return Need::Bytes(files.saturating_add(smallest.beyond_at(context)));
        }
        let last = measured.last;
        // A dropped figure wasn't a size that didn't fit: it needs a new
        // measurement before any larger size is taken.
        if !last.still_counts(files) {
            return Need::Unmeasured;
        }
        // Nothing beyond the files: Ollama's report doesn't count the context,
        // so no larger size can be checked. More than any PC has, so none is
        // taken.
        if last.beyond == 0 {
            return Need::Bytes(u64::MAX);
        }
        Need::Bytes(files.saturating_add(last.beyond_at(context)))
    }

    /// Tries one size alone, or beside the second model, which then has to stay
    /// wholly on the card too.
    fn try_size(&self, least: u32, context: u32) -> Result<Tried, RuntimeError> {
        if (self.ended)() {
            return Err(RuntimeError::TurnNotWanted);
        }
        // So that what doesn't fit is this model's doing.
        self.unload_rest(&[])?;
        if !self.settle_second(least)? {
            return Ok(Tried::Partly(context));
        }
        let tried = self.load_size(least, context)?;
        // Ollama makes room by unloading a model no one uses at the moment.
        if let Some(second) = &self.second
            && !second.is_settled(least)?
        {
            return Ok(Tried::Partly(context));
        }
        Ok(tried)
    }

    /// Makes the entry with `context` tokens, loads it and looks where it is.
    fn load_size(&self, least: u32, context: u32) -> Result<Tried, RuntimeError> {
        // Before every load: Rook can't know that the card still has room, and
        // what doesn't fit there takes ordinary memory. So a model that would
        // fit is refused too where little is free (#252).
        let files = self.ollama.size(&self.source)?;
        let needed = match files.map(|files| self.expected(least, context, files)) {
            Some(Need::Bytes(bytes)) => Some(bytes),
            Some(Need::Unmeasured) => return Ok(Tried::Unmeasured),
            None => None,
        };
        if let Err(refusal) = memory::check(self.meminfo, &self.source, needed) {
            return Ok(Tried::Short(refusal));
        }
        let mark = mark(&self.source);
        self.ollama
            .create(&self.entry, &self.source, &mark, context)?;
        self.check_entry()?;
        match self.ollama.load(&self.entry) {
            Ok(()) => {}
            // Ollama answers with an error for what it can't load. Only one that
            // still answers has said that.
            Err(RuntimeError::Protocol(why)) => {
                self.ollama.version()?;
                return Ok(Tried::Failed(format!("Ollama could not load it ({why})")));
            }
            Err(error) => return Err(error),
        }
        let placed = self
            .ollama
            .placed(&self.entry)?
            .ok_or_else(|| RuntimeError::Protocol(format!("{} did not stay loaded", self.entry)))?;
        let outcome = tried(&placed, context);
        if let Tried::Fits(got) = outcome {
            self.measure(got, &placed, files);
        }
        Ok(outcome)
    }

    /// Keeps what a load that fits took, for the memory check. `files` is known
    /// here, as the check refuses where it isn't.
    fn measure(&self, context: u32, placed: &Placed, files: Option<u64>) {
        let Some(files) = files else {
            return;
        };
        let last = Took {
            context,
            files,
            beyond: placed.size.saturating_sub(files),
        };
        let mut measured = lock(self.measured);
        let fewer = measured.get(&self.source).map(|before| before.smallest);
        // A new look at as few tokens replaces the old one, and a figure from
        // larger files doesn't survive a smaller pull.
        let smallest = fewer
            .filter(|took| took.context < context && took.still_counts(files))
            .unwrap_or(last);
        measured.insert(self.source.clone(), Measured { last, smallest });
    }

    /// After a failure, so that no try that may not fit stays loaded. Only
    /// Rook's entry: the other models did nothing wrong. Its own error is
    /// dropped, as it would hide the one that led here.
    fn unload(&self) {
        let _ = self.ollama.unload_if_loaded(&self.entry);
    }

    /// The entry must pass the same locality check as its model.
    fn check_entry(&self) -> Result<(), RuntimeError> {
        match self.ollama.check(&self.entry)? {
            Locality::Local => Ok(()),
            Locality::Refused { reason } => Err(RuntimeError::NotLocal(reason)),
            Locality::LeavesMachine { endpoint } => Err(RuntimeError::NotLocal(format!(
                "{} is at {endpoint}",
                self.entry
            ))),
        }
    }

    fn no_room(&self, least: u32, why: &str) -> RuntimeError {
        refused(format!(
            "{} can't be used for a chat: Rook needs it loaded with room for {least} tokens, and \
             {why}. Close other programs, or choose a smaller model, then send your message again",
            self.source
        ))
    }

    fn too_few(&self, least: u32, got: u32) -> RuntimeError {
        self.no_room(least, &format!("Ollama gave it only {got} tokens"))
    }
}

fn refused(why: String) -> RuntimeError {
    RuntimeError::Refused(Refusal::new(why))
}

/// What a loaded entry made with `context` tokens is like.
fn tried(placed: &Placed, context: u32) -> Tried {
    // Never more than was asked: the entry holds no more.
    let got = placed.context.min(context);
    if placed.is_whole() {
        Tried::Fits(got)
    } else {
        Tried::Partly(got)
    }
}

/// The name of Rook's entry for `source`: readable in `ollama list`, and one
/// for each model. Ollama tells names apart without their case.
pub(super) fn entry_name(source: &str) -> String {
    let source = source.to_ascii_lowercase();
    let readable: String = source
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '.' | '_' => c,
            _ => '-',
        })
        .take(40)
        .collect();
    let hash = Sha256::digest(source.as_bytes());
    let short = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]);
    format!("rook-{readable}-{short:08x}:latest")
}

/// Whether `name` is one that `entry_name` makes.
pub(super) fn is_entry_name(name: &str) -> bool {
    let inner = name
        .strip_prefix("rook-")
        .and_then(|rest| rest.strip_suffix(":latest"));
    let hash = inner.and_then(|inner| inner.rsplit_once('-'));
    hash.is_some_and(|(_, hash)| hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Rook's sign on its own entry, added beside the model's licences.
fn mark(source: &str) -> String {
    format!(
        "Rook made this entry of {} to set its context length, and replaces it as it needs.",
        source.to_ascii_lowercase()
    )
}

#[cfg(test)]
mod tests;
