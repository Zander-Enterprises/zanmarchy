//! Which lines of the editor's text are new, changed or gone since the last
//! commit. Only line numbers leave here, never the committed text.

use std::borrow::Borrow;
use std::time::Duration;

use serde::Serialize;

use super::{Editor, MAX_BYTES, owner};
use crate::change::{LINE_LIMIT, diff_lines};
use crate::git::committed::committed;
use crate::git::patch::{Hunk, Line, LineKind};
use crate::git::run::Git;
use crate::policy::{EditorVerdict, Policy};
use crate::store::SessionId;

/// The longest all of Git's calls for one answer may take. Finding Git, which
/// the first request does, has a limit of its own.
const GIT_TIME: Duration = Duration::from_secs(3);

/// Lines of the given text, from 1.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct LineMarks {
    pub added: Vec<u32>,
    pub changed: Vec<u32>,
    /// Lines that committed lines were removed just before. One past the last
    /// line when they were removed at the end.
    pub removed: Vec<u32>,
}

impl Editor {
    /// How `text` differs from the committed version of the file at `path`.
    /// None where there is nothing to mark: a file that asks first or is
    /// refused, no committed version, too large, or Git can't say.
    pub fn marks(&self, session: i64, path: &str, text: &str) -> Result<Option<LineMarks>, String> {
        self.marks_with(|| self.found_git(), GIT_TIME, session, path, text)
    }

    fn found_git(&self) -> Option<&Git> {
        if self.git.get().is_none() {
            // Another request may have been quicker, with the same Git.
            let _ = self.git.set(Git::find().ok()?);
        }
        self.git.get()
    }

    pub(super) fn marks_with<G: Borrow<Git>>(
        &self,
        git: impl FnOnce() -> Option<G>,
        time: Duration,
        session: i64,
        path: &str,
        text: &str,
    ) -> Result<Option<LineMarks>, String> {
        let session = self.session(SessionId(session))?;
        let policy = Policy::new(&self.desk.var).map_err(owner)?;
        let project = self.project_folder(&policy, &session.folder)?;
        // The rule of opening a file, without the owner's yes.
        let EditorVerdict::Allowed(target) = policy.judge_editor(&project, path.as_ref()) else {
            return Ok(None);
        };
        if target.is_folder() != Some(false) || text.len() as u64 > MAX_BYTES {
            return Ok(None);
        }
        // The real path: a link within the project shows its target's text.
        let Ok(real) = target.path().strip_prefix(&project) else {
            return Ok(None);
        };
        let Some(git) = git() else {
            return Ok(None);
        };
        let before = committed(git.borrow(), &project, real.as_os_str(), MAX_BYTES, time);
        Ok(before.and_then(|before| marks_between(&before, text)))
    }
}

/// The marks from `before` to `text`, unless it is not text or too much differs.
fn marks_between(before: &[u8], text: &str) -> Option<LineMarks> {
    if before.contains(&0) {
        return None;
    }
    // Git may check a file out with Windows line breaks that it stores without;
    // its conversion isn't run here, so then those count as the same.
    let unix;
    let has_windows_breaks = before.windows(2).any(|pair| pair == b"\r\n");
    let text = if has_windows_breaks {
        text
    } else {
        unix = text.replace("\r\n", "\n");
        &unix
    };
    let diff = diff_lines(before, text.as_bytes(), LINE_LIMIT).ok()?;
    let mut marks = LineMarks::default();
    for hunk in &diff.hunks {
        mark_hunk(hunk, &mut marks);
    }
    Some(marks)
}

/// Adds one hunk's runs of changed lines to `marks`.
fn mark_hunk(hunk: &Hunk, marks: &mut LineMarks) {
    // The number the next line of the new text has.
    let mut next = hunk.new_start + u32::from(hunk.new_lines == 0);
    let is_context = |line: &Line| line.kind == LineKind::Context;
    for run in hunk.lines.chunk_by(|a, b| is_context(a) == is_context(b)) {
        let new: Vec<u32> = run.iter().filter_map(|line| line.new).collect();
        let has_removed = run.iter().any(|line| line.kind == LineKind::Removed);
        let end = new.last().map(|line| line + 1);
        match (is_context(&run[0]), new.is_empty(), has_removed) {
            (true, ..) => {}
            (false, true, _) => marks.removed.push(next),
            (false, false, true) => marks.changed.extend(new),
            (false, false, false) => marks.added.extend(new),
        }
        next = end.unwrap_or(next);
    }
}

#[cfg(test)]
mod tests;
