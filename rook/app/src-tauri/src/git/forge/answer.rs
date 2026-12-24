//! Turns what a host answered into Rook's own form. Anything unexpected is an
//! error, never an empty list. Each error completes "... can't be used: ".

use serde_json::Value;

use super::super::hosts::literal_host;
use super::super::read::plain;
use super::super::rule::Side;
use super::super::run::redact;
use super::{
    Check, CheckState, Commit, CommitId, Merging, Method, Pull, PullState, RepoName, Repository,
    Text, is_on,
};

/// How many characters of others' texts are kept.
const TITLE: usize = 500;
const NAME: usize = 255;
const DESCRIPTION: usize = 65_536;
const REASON: usize = 300;

type Read<T> = Result<T, String>;

/// One page of a list.
pub(super) struct Page<T> {
    /// Each with what tells it apart, since one can move to the next page
    /// while Rook reads.
    pub items: Vec<(String, T)>,
    /// How many there are at least on all pages, if the host says so.
    pub total: usize,
}

/// Untrusted text on one line, with odd characters written as escapes.
pub(super) fn one_line(text: &str, limit: usize) -> Text {
    cut(plain(text, false), limit)
}

fn many_lines(text: &str, limit: usize) -> Text {
    let lines: Vec<String> = text.lines().map(|line| plain(line, true)).collect();
    cut(lines.join("\n"), limit)
}

fn cut(mut text: String, limit: usize) -> Text {
    let end = text.char_indices().nth(limit).map(|(end, _)| end);
    if let Some(end) = end {
        text.truncate(end);
    }
    Text {
        text,
        cut: end.is_some(),
    }
}

fn part<'a>(from: &'a Value, key: &str) -> Read<&'a Value> {
    from.get(key).ok_or_else(|| format!("it has no `{key}`"))
}

fn text<'a>(from: &'a Value, key: &str) -> Read<&'a str> {
    let text = part(from, key)?.as_str();
    text.ok_or_else(|| format!("its `{key}` is not a text"))
}

fn number(from: &Value, key: &str) -> Read<u64> {
    let number = part(from, key)?.as_u64();
    number.ok_or_else(|| format!("its `{key}` is not a number"))
}

fn flag(from: &Value, key: &str) -> Read<bool> {
    let flag = part(from, key)?.as_bool();
    flag.ok_or_else(|| format!("its `{key}` is not yes or no"))
}

/// A text that may be missing.
fn maybe<'a>(from: &'a Value, path: &str) -> Option<&'a str> {
    from.pointer(path).and_then(Value::as_str)
}

fn commit_id(text: &str) -> Read<CommitId> {
    CommitId::parse(text).ok_or_else(|| "it names a commit without a whole ID".into())
}

fn list<T>(from: &Value, item: impl Fn(&Value) -> Read<(String, T)>) -> Read<Page<T>> {
    let items = from.as_array().ok_or("it holds no list")?;
    Ok(Page {
        items: items.iter().map(item).collect::<Read<_>>()?,
        total: 0,
    })
}

/// Whether this is an answer at all, not the page of a proxy or a sign-in.
pub(super) fn connection(from: &Value, side: Side) -> Read<()> {
    match side {
        Side::Forgejo => repositories(from, side).map(drop),
        Side::GitHub => text(from, "login").map(drop),
    }
}

pub(super) fn repositories(from: &Value, side: Side) -> Read<Page<Repository>> {
    let repos = match side {
        Side::Forgejo if from.get("ok") == Some(&Value::Bool(false)) => {
            return Err("its search failed".into());
        }
        Side::Forgejo => part(from, "data")?,
        Side::GitHub => from,
    };
    list(repos, |repo| {
        let repo = repository(repo, side)?;
        Ok((repo.name.to_string(), repo))
    })
}

fn repository(from: &Value, side: Side) -> Read<Repository> {
    let name = RepoName::parse(text(from, "full_name")?)
        .ok_or("it names a repository in a way Rook can't read")?;
    let address = |key: &str| {
        let url = maybe(from, key)?;
        let names_it = RepoName::in_address(side, url)? == name;
        (names_it && is_on(side, &literal_host(url))).then(|| url.to_string())
    };
    Ok(Repository {
        description: one_line(maybe(from, "/description").unwrap_or_default(), TITLE),
        private: flag(from, "private")?,
        ssh: address("/ssh_url"),
        https: address("/clone_url").filter(|url| url.starts_with("http") && !url.contains('@')),
        name,
    })
}

pub(super) fn pulls(from: &Value, side: Side) -> Read<Page<Pull>> {
    list(from, |one| {
        let pull = pull(one, side)?;
        Ok((pull.number.to_string(), pull))
    })
}

pub(super) fn pull(from: &Value, side: Side) -> Read<Pull> {
    let (source, target) = (part(from, "head")?, part(from, "base")?);
    // GitHub's lists have only the time.
    let is_merged = from.get("merged") == Some(&Value::Bool(true))
        || maybe(from, "/merged_at").is_some_and(|time| !time.is_empty());
    let state = match text(from, "state")? {
        "open" => PullState::Open,
        "closed" if is_merged => PullState::Merged,
        "closed" => PullState::Closed,
        _ => return Err("it has a pull request in a state Rook does not know".into()),
    };
    let head = match text(source, "sha")? {
        "" if state != PullState::Open => None,
        id => Some(commit_id(id)?),
    };
    // The source has none once its repository is deleted.
    let repo_of = |end| maybe(end, "/repo/full_name").map(str::to_lowercase);
    let own = repo_of(target).ok_or("it does not say which repository the pull request is in")?;
    let (from_branch, into_branch) = (text(source, "ref")?, text(target, "ref")?);
    Ok(Pull {
        number: number(from, "number")?,
        title: one_line(text(from, "title")?, TITLE),
        description: many_lines(maybe(from, "/body").unwrap_or_default(), DESCRIPTION),
        author: maybe(from, "/user/login").map(|name| one_line(name, NAME)),
        source: one_line(from_branch, NAME),
        from_fork: repo_of(source).as_ref() != Some(&own),
        target: one_line(into_branch, NAME),
        head,
        state,
        draft: flag(from, "draft")?,
        mergeable: from
            .get("mergeable")
            .and_then(Value::as_bool)
            .filter(|_| state == PullState::Open),
        page: maybe(from, "/html_url")
            .filter(|url| is_web_page(url, side))
            .map(String::from),
        exact_source: from_branch.into(),
        exact_target: into_branch.into(),
        repository: own,
        merge_state: maybe(from, "/mergeable_state").map(String::from),
    })
}

/// GitHub's settings for the ways to merge.
const GITHUB_WAYS: [(&str, Method); 3] = [
    ("allow_merge_commit", Method::Merge),
    ("allow_squash_merge", Method::Squash),
    ("allow_rebase_merge", Method::Rebase),
];

/// GitHub leaves all of them out of a repository it shows to an account that
/// may not push to it.
pub(super) fn hides_merging(from: &Value) -> bool {
    let is_left_out = |(key, _): &(&str, Method)| from.get(key).is_none();
    from.get("default_branch").is_some() && GITHUB_WAYS.iter().all(is_left_out)
}

/// What a repository allows for a merge.
pub(super) fn merging(from: &Value, side: Side) -> Read<Merging> {
    let ways: &[(&str, Method)] = match side {
        Side::Forgejo => &[
            ("allow_merge_commits", Method::Merge),
            ("allow_squash_merge", Method::Squash),
            ("allow_rebase", Method::Rebase),
            ("allow_rebase_explicit", Method::RebaseMerge),
        ],
        Side::GitHub => &GITHUB_WAYS,
    };
    let mut methods = Vec::new();
    for &(key, method) in ways {
        if flag(from, key)? {
            methods.push(method);
        }
    }
    // An older Forgejo does not have this one.
    let fast_forward = from.get("allow_fast_forward_only_merge");
    if side == Side::Forgejo && fast_forward == Some(&Value::Bool(true)) {
        methods.push(Method::FastForward);
    }
    Ok(Merging {
        methods,
        default_branch: text(from, "default_branch")?.into(),
        deletes_branch: side == Side::GitHub && flag(from, "delete_branch_on_merge")?,
    })
}

/// The reason in a host's answer to a refused change, safe to show.
pub(super) fn reason(answer: &[u8]) -> Option<String> {
    let from: Value = serde_json::from_slice(answer).ok()?;
    let errors = from.get("errors").and_then(Value::as_array);
    let mut words: Vec<&str> = maybe(&from, "/message").into_iter().collect();
    // GitHub lists what was wrong, each as a text or with a `message`.
    for error in errors.into_iter().flatten() {
        words.extend(error.as_str().or_else(|| maybe(error, "/message")));
    }
    let words = one_line(&redact(&words.join(": ")), REASON).text;
    (!words.is_empty()).then_some(words)
}

/// Whether the browser may be sent there.
fn is_web_page(url: &str, side: Side) -> bool {
    let is_plain_http = url.starts_with("http://") && side == Side::Forgejo;
    let is_web = is_plain_http || url.starts_with("https://");
    is_web && url.chars().all(|c| c.is_ascii_graphic()) && is_on(side, &literal_host(url))
}

pub(super) fn commits(from: &Value) -> Read<Page<Commit>> {
    list(from, |one| {
        let id = commit_id(text(one, "sha")?)?;
        let message = text(part(one, "commit")?, "message")?;
        let commit = Commit {
            title: one_line(message.lines().next().unwrap_or_default(), TITLE),
            author: maybe(one, "/commit/author/name").map(|name| one_line(name, NAME)),
            id,
        };
        Ok((commit.id.to_string(), commit))
    })
}

/// GitHub's check runs for `commit`.
pub(super) fn check_runs(from: &Value, commit: &CommitId) -> Read<Page<Check>> {
    let page = list(part(from, "check_runs")?, |run| {
        if text(run, "head_sha")? != commit.as_str() {
            return Err("it is about another commit".into());
        }
        // Only a run that ended has a result.
        let word = match text(run, "status")? {
            "completed" => text(run, "conclusion")?,
            status => status,
        };
        let id = format!("run {}", number(run, "id")?);
        Ok((id, check(text(run, "name")?, word)?))
    })?;
    with_total(page, from)
}

/// The latest status of each service for `commit`.
pub(super) fn statuses(from: &Value, side: Side, commit: &CommitId) -> Read<Page<Check>> {
    let found = part(from, "statuses")?;
    let none = Value::Array(Vec::new());
    // Forgejo writes "none" so, and then leaves the commit empty.
    let is_none = found.is_null() && number(from, "total_count")? == 0;
    let page = list(if is_none { &none } else { found }, |status| {
        let word = text(
            status,
            match side {
                Side::Forgejo => "status",
                Side::GitHub => "state",
            },
        )?;
        let id = format!("status {}", number(status, "id")?);
        Ok((id, check(text(status, "context")?, word)?))
    })?;
    if !page.items.is_empty() && text(from, "sha")? != commit.as_str() {
        return Err("it is about another commit".into());
    }
    with_total(page, from)
}

fn with_total<T>(page: Page<T>, from: &Value) -> Read<Page<T>> {
    let total = number(from, "total_count")?;
    Ok(Page {
        total: usize::try_from(total).unwrap_or(usize::MAX),
        ..page
    })
}

fn check(name: &str, word: &str) -> Read<Check> {
    let state = match word {
        "success" => CheckState::Passed,
        // `stale`: GitHub gave up waiting for it. `warning`: Forgejo does not
        // count it as a success.
        "failure" | "error" | "warning" | "cancelled" | "timed_out" | "action_required"
        | "startup_failure" | "stale" => CheckState::Failed,
        "queued" | "in_progress" | "waiting" | "requested" | "pending" => CheckState::Running,
        "skipped" | "neutral" => CheckState::Skipped,
        _ => {
            let word = one_line(word, NAME).text;
            return Err(format!("Rook does not know the check result {word:?}"));
        }
    };
    Ok(Check {
        name: one_line(name, NAME),
        state,
        word: word.into(),
    })
}
