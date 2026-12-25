//! Gives a local model as much context as fits wholly on the graphics card.
//! OpenCode can't name a length in a request, so Rook keeps an Ollama entry of
//! its own for the model, with `num_ctx` set. See "Context" in
//! docs/rook-runtime.md.

use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::children::lock;
use super::locality::Locality;
use super::ollama::{self, Ollama};
use super::{Runtime, RuntimeError};
use crate::policy::Refusal;

/// How close to the largest size that fits the search gets, in tokens, and how
/// far above a size the card set it looks for more.
const STEP: u32 = 4096;
/// After this long, a size that the card set is tried for more.
const LOOK_AGAIN_AFTER: Duration = Duration::from_secs(60 * 60);

/// Rook's entry for a model, ready with this much context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fitted {
    pub(super) entry: String,
    pub(super) context: u32,
}

/// The size Rook last found for a model.
#[derive(Clone, Copy)]
pub(super) struct Found {
    context: u32,
    /// The card set it, not the model, so with less else there more may fit.
    by_card: bool,
    at: Instant,
}

impl Found {
    /// The size a server was started for. It is never looked past.
    fn held(context: u32) -> Found {
        Found {
            context,
            by_card: false,
            at: Instant::now(),
        }
    }

    fn may_be_more(&self) -> bool {
        self.by_card && self.at.elapsed() > LOOK_AGAIN_AFTER
    }
}

/// How a try at one size went.
enum Tried {
    /// Wholly on the card, with this many tokens.
    Fits(u32),
    /// Not all on the card, and why, in words for the owner.
    Over(String),
}

impl Runtime {
    /// The context Rook last found for `model`. None before its first search
    /// and after a refusal.
    pub(crate) fn context_of(&self, model: &str) -> Option<u32> {
        let contexts = lock(&self.contexts);
        contexts
            .get(&ollama::full_name(model))
            .map(|found| found.context)
    }

    /// Loads Rook's entry for `source` with as much context as fits wholly on
    /// the card, at least `least` tokens. `held` is the size a server was
    /// started for: it is loaded again, and no more is looked for, as another
    /// size would end its answer. Call it with the turn held, and only for a
    /// model just found local.
    pub(super) fn fit_context(
        &self,
        source: &str,
        least: u32,
        held: Option<u32>,
        ended: &dyn Fn() -> bool,
    ) -> Result<Fitted, RuntimeError> {
        let source = ollama::full_name(source);
        let model = Model {
            ollama: &self.ollama,
            entry: entry_name(&source),
            source,
            ended,
        };
        model.refuse_a_foreign_entry()?;
        let remembered = lock(&self.contexts).get(&model.source).copied();
        let known = held
            .map(Found::held)
            .or(remembered.filter(|found| found.context >= least));
        let found = model.find(least, known).inspect_err(|error| {
            model.unload();
            // A size that led nowhere isn't tried first again.
            if matches!(error, RuntimeError::Refused(_)) {
                lock(&self.contexts).remove(&model.source);
            }
        })?;
        // A held size that still fits says nothing new.
        if held != Some(found.context) {
            lock(&self.contexts).insert(model.source.clone(), found);
        }
        Ok(Fitted {
            entry: model.entry,
            context: found.context,
        })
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
        self.ollama.unload_others(Some(&self.entry))?;
        if known.may_be_more() && self.ollama.placed(&self.entry)?.is_none() {
            if let Some(more) = self.look_above(least, known.context)? {
                return Ok(more);
            }
            // Looked: not again for another while.
            known.at = Instant::now();
        }
        match self.reuse(known.context)? {
            Tried::Fits(got) if got == known.context => Ok(known),
            // Ollama gives the model less now.
            Tried::Fits(_) => self.search(least, None),
            // `least` itself just didn't fit.
            Tried::Over(why) if known.context <= least => Err(self.no_room(least, &why)),
            Tried::Over(_) => self.search(least, Some(known.context)),
        }
    }

    /// Tries one step above a size the card set, and climbs on only if that
    /// fits, so that a card where nothing changed costs two loads.
    fn look_above(&self, least: u32, known: u32) -> Result<Option<Found>, RuntimeError> {
        let most = self.ollama.max_context(&self.source)?;
        let next = known.saturating_add(STEP).min(most);
        match self.try_size(next)? {
            Tried::Fits(got) => self.climb(least, most, (next, got), None).map(Some),
            Tried::Over(_) => Ok(None),
        }
    }

    /// Loads the size found before, unless the model still has it.
    fn reuse(&self, known: u32) -> Result<Tried, RuntimeError> {
        let loaded = self.ollama.placed(&self.entry)?;
        if loaded.is_some_and(|placed| placed.is_whole() && placed.context == known) {
            self.check_entry()?;
            return Ok(Tried::Fits(known));
        }
        self.try_size(known)
    }

    /// The largest size that fits. Each try loads the model: `least` first, and
    /// `climb` goes on from there. `over` is a size that just didn't fit.
    fn search(&self, least: u32, over: Option<u32>) -> Result<Found, RuntimeError> {
        let most = self.ollama.max_context(&self.source)?;
        if most < least {
            return Err(refused(format!(
                "{} can't be used for a chat: it takes at most {most} tokens, and Rook needs at \
                 least {least}. Use a model that takes more",
                self.source
            )));
        }
        match self.try_size(least)? {
            Tried::Fits(got) => self.climb(least, most, (least, got), over),
            Tried::Over(why) => Err(self.no_room(least, &why)),
        }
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
            match self.try_size(next)? {
                Tried::Fits(more) => (asked, got, missed) = (next, more, false),
                Tried::Over(_) => (over, missed) = (Some(next), true),
            }
        }
        // The entry was last made too large, so it is made again as it fit.
        if missed {
            got = match self.try_size(asked)? {
                Tried::Fits(again) => again,
                Tried::Over(_) => {
                    return Err(refused(format!(
                        "the room on the graphics card changed while Rook measured {}. Send your \
                         message again",
                        self.source
                    )));
                }
            };
        }
        if got < least {
            return Err(self.no_room(least, &format!("Ollama gave it only {got} tokens")));
        }
        Ok(Found {
            context: got,
            by_card: over.is_some() && got == asked,
            at: Instant::now(),
        })
    }

    /// Makes the entry with `context` tokens, loads it and looks where it is.
    fn try_size(&self, context: u32) -> Result<Tried, RuntimeError> {
        if (self.ended)() {
            return Err(RuntimeError::TurnNotWanted);
        }
        // Alone, so that what doesn't fit is this model's doing.
        self.ollama.unload_others(None)?;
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
                return Ok(Tried::Over(format!("Ollama could not load it ({why})")));
            }
            Err(error) => return Err(error),
        }
        let placed = self
            .ollama
            .placed(&self.entry)?
            .ok_or_else(|| RuntimeError::Protocol(format!("{} did not stay loaded", self.entry)))?;
        if !placed.is_whole() {
            return Ok(Tried::Over(format!(
                "only {} of its {} MiB would be on the graphics card",
                placed.vram >> 20,
                placed.size >> 20
            )));
        }
        // Never more than was asked: the entry holds no more.
        Ok(Tried::Fits(placed.context.min(context)))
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
            "{} can't be used for a chat: Rook needs room for {least} tokens, and {why}. Use a \
             smaller model, or close what uses the graphics card, then send your message again. \
             If Ollama has no graphics card to use on this PC, Rook can't chat with any local \
             model",
            self.source
        ))
    }
}

fn refused(why: String) -> RuntimeError {
    RuntimeError::Refused(Refusal::new(why))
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

/// Rook's sign on its own entry, added beside the model's licences.
fn mark(source: &str) -> String {
    format!(
        "Rook made this entry of {} to set its context length, and replaces it as it needs.",
        source.to_ascii_lowercase()
    )
}

#[cfg(test)]
mod tests;
