//! The text the last commit holds of one file, for the editor's marks. Only
//! reads that run no hook, filter or text converter.

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use super::diff::pointer_size;
use super::run::{Args, Deadline, Git};

/// The file at `path`, from `repo`, as `HEAD` has it. `repo` must be the
/// repository's own top folder: Git is not let look above it. None if it is
/// not one, the file isn't committed as a plain file, it is over `limit`
/// bytes or kept by Git LFS, the repository's config names a program, Git
/// fails, or all calls together take longer than `time`.
pub fn committed(
    git: &Git,
    repo: &Path,
    path: &OsStr,
    limit: u64,
    time: Duration,
) -> Option<Vec<u8>> {
    let within = Deadline::new(time, None);
    git.check_programs(repo, within.options(time)).ok()?;
    let listing = Args::new("ls-tree")
        .opt("-z")
        .opt("--long")
        .name("HEAD")
        .path(path);
    let listing = git
        .read_checked(repo, &listing, within.options(time))
        .ok()?;
    let id = plain_file(&listing.stdout, limit)?;
    let blob = Args::new("cat-file").opt("blob").name(id);
    let text = git
        .read_checked(repo, &blob, within.options(time))
        .ok()?
        .stdout;
    pointer_size(&text).is_none().then_some(text)
}

/// The id in `ls-tree --long`'s first entry, if that is a file (no link, no
/// submodule, no folder) of at most `limit` bytes.
fn plain_file(listing: &[u8], limit: u64) -> Option<&str> {
    let tab = listing.iter().position(|&byte| byte == b'\t')?;
    let mut words = std::str::from_utf8(&listing[..tab])
        .ok()?
        .split_ascii_whitespace();
    let (mode, kind, id, size) = (words.next()?, words.next()?, words.next()?, words.next()?);
    let is_file = matches!(mode, "100644" | "100755") && kind == "blob";
    (is_file && size.parse::<u64>().ok()? <= limit).then_some(id)
}
