//! Opens a web link in the owner's browser, never in Rook. A link in a
//! description is anyone's text, so only a plain web address goes out.

use std::process::{Command, Stdio};

use super::super::screen::Problem;

/// Omarchy's own command, which starts the desktop's default browser.
#[cfg(not(test))]
const BROWSER: &str = "omarchy-launch-browser";
/// Nothing, so that no test can start the real one.
#[cfg(test)]
const BROWSER: &str = "/nonexistent/no-browser-in-tests";

/// How long an address may be.
const LONGEST: usize = 2000;

/// Whether `url` is `http` or `https`, in plain characters, and names its host
/// without a user before it, which could pass for the host.
fn is_web_address(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://");
    let Some(rest) = rest.or_else(|| lower.strip_prefix("http://")) else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // A browser reads a backslash as a slash, so what is shown would mislead.
    let is_plain = url
        .bytes()
        .all(|byte| byte.is_ascii_graphic() && byte != b'\\');
    url.len() <= LONGEST && is_plain && !host.is_empty() && !host.contains('@')
}

fn open(browser: &str, url: &str) -> Result<(), Problem> {
    if !is_web_address(url) {
        let why = "Rook did not open this address. It opens only http and https addresses written in plain characters, \
             so none with an international domain name, and none with a user name.";
        return Err(Problem::other(why));
    }
    // The launcher may pass it through `systemd-run`, which expands `${NAME}` and
    // turns `$$` into `$`: a page could send out a variable of the service manager.
    let argument = url.replace('$', "%24");
    let mut child = Command::new(browser)
        .arg(argument)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|why| Problem::other(format!("The browser did not start: {why}")))?;
    // Only so that no ended process stays behind. It is never signalled.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The owner clicked a link.
#[tauri::command]
pub fn git_pull_browse(url: String) -> Result<(), Problem> {
    open(BROWSER, &url)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::super::test_repo::{TestRepo, wait_for};
    use super::*;

    #[test]
    fn only_a_plain_web_address_reaches_the_browser_as_one_argument() {
        let r = TestRepo::new("pulls-browser");
        let root = r.root.display().to_string();
        let program = r.script(
            "browser",
            &format!("echo \"$#:$1\" > '{root}/new'\nmv '{root}/new' '{root}/opened'"),
        );
        let program = program.to_str().unwrap();
        let long = format!("https://example.com/{}", "a".repeat(LONGEST));
        let refused = [
            "",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "--private",
            "ftp://example.com/x",
            "https://",
            "https:///path",
            "https://user@example.com/",
            // Split so tests/privacy-check doesn't read a made-up address as an email.
            concat!("https://example.com", "@evil.example/"),
            "https://example.com\\@evil.example/",
            "https://example.com\\.evil.example/",
            "https://example.com/a b",
            "https://example.com/\n--flag",
            "https://exämple.com/",
            long.as_str(),
        ];
        for url in refused {
            let problem = open(program, url).unwrap_err();
            assert!(problem.message.contains("only http"), "{url:?}");
        }
        assert!(!r.root.join("opened").exists());

        // An @ after the host is part of the page's address. No `$` goes out as it
        // is, or a variable could be filled into the address on the way.
        let cases = [
            (
                "HTTPS://example.com:8443/a?b=c&d=(e);@f#g",
                "HTTPS://example.com:8443/a?b=c&d=(e);@f#g",
            ),
            ("http://example.com", "http://example.com"),
            (
                "https://example.com/${HOME}",
                "https://example.com/%24{HOME}",
            ),
            (
                "https://example.com/?a=$NAME",
                "https://example.com/?a=%24NAME",
            ),
            ("https://example.com/#$$", "https://example.com/#%24%24"),
        ];
        for (url, sent) in cases {
            open(program, url).unwrap();
            wait_for(&r.root.join("opened"));
            let opened = fs::read_to_string(r.root.join("opened")).unwrap();
            assert_eq!(opened, format!("1:{sent}\n"), "{url}");
            fs::remove_file(r.root.join("opened")).unwrap();
        }
    }

    #[test]
    fn a_browser_that_cannot_start_is_said() {
        // What the command starts in a test: nothing, never the real launcher.
        assert!(!std::path::Path::new(BROWSER).exists());
        assert!(BROWSER.starts_with("/nonexistent/"));
        let problem = git_pull_browse("https://example.com".into()).unwrap_err();
        assert!(problem.message.contains("did not start"));
    }
}
