//! The rules for the addresses the owner types: the server's and each app's.
//! An address Rook would have to guess at is refused.

use tauri::Url;

/// The server's address: scheme, host and port, to which apps' paths are added.
/// A path, query or fragment is refused, not dropped. A `/` alone is fine.
pub fn server(text: &str) -> Option<Url> {
    let url = full(typed(text)?)?;
    let is_bare = url.path() == "/" && url.query().is_none() && url.fragment().is_none();
    is_bare.then_some(url)
}

/// An app's address: a path on the server such as `/jellyfin/`, or a full
/// address on the server's own host, over either scheme and on any port. Hub
/// apps are only the ones the server hosts, so any other host is refused.
pub fn app(text: &str, server: &Url) -> Option<Url> {
    let text = typed(text)?;
    if text.starts_with('/') {
        return path(text, server);
    }
    // The host as the parser reads it, so case doesn't matter. A name that
    // only begins or ends like the server's, or has a dot after it, is another.
    full(text).filter(|url| url.host_str() == server.host_str())
}

/// Whether refused `text` may hold a name or password: they stand before an `@`,
/// written plainly, escaped or as a look-alike. The whole text is searched, as a
/// password with a `/` in it puts the `@` where a path seems to be. So it errs
/// toward yes, and is not for an address that was accepted.
pub fn may_hold_sign_in(text: &str) -> bool {
    // U+FF20 and U+FE6B are the full-width and the small `@`.
    ["@", "%40", "\u{FF20}", "\u{FE6B}"]
        .iter()
        .any(|sign| text.contains(sign))
}

/// The address without the space around it. A parser drops line breaks and
/// reads `\` as `/`, so text with either could lead elsewhere than it reads.
fn typed(text: &str) -> Option<&str> {
    let text = text.trim();
    let is_odd = |c: char| c.is_whitespace() || c.is_control() || c == '\\';
    (!text.is_empty() && !text.contains(is_odd)).then_some(text)
}

/// A full `https://` or `http://` address with no name or password in it.
fn full(text: &str) -> Option<Url> {
    let (scheme, rest) = text.split_once("://")?;
    let is_web = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http");
    // With a third slash the parser would take the path for the host.
    if !is_web || rest.starts_with('/') {
        return None;
    }
    Url::parse(text).ok().filter(|url| !has_sign_in(url))
}

/// A path on the server's own scheme, host and port.
fn path(text: &str, server: &Url) -> Option<Url> {
    // `//name` is another host, not a path.
    if text.starts_with("//") {
        return None;
    }
    server.join(text).ok()
}

fn has_sign_in(url: &Url) -> bool {
    !url.username().is_empty() || url.password().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "hub.example.invalid";

    fn home() -> Url {
        server("https://hub.example.invalid:8443").unwrap()
    }

    fn resolved(text: &str) -> Option<String> {
        app(text, &home()).map(|url| url.to_string())
    }

    #[test]
    fn a_path_is_resolved_against_the_server() {
        for (typed, url) in [
            ("/jellyfin/", "https://hub.example.invalid:8443/jellyfin/"),
            ("/", "https://hub.example.invalid:8443/"),
            (
                " /shelf/?a=1&b=2#lang=eng ",
                "https://hub.example.invalid:8443/shelf/?a=1&b=2#lang=eng",
            ),
        ] {
            assert_eq!(resolved(typed), Some(url.into()), "{typed}");
        }
    }

    #[test]
    fn the_servers_host_may_be_reached_over_either_scheme_and_any_port() {
        for (typed, url) in [
            (
                "https://hub.example.invalid/",
                "https://hub.example.invalid/",
            ),
            (
                "http://hub.example.invalid:8096/app?a=1#b",
                "http://hub.example.invalid:8096/app?a=1#b",
            ),
            (
                "HTTPS://HUB.Example.Invalid/",
                "https://hub.example.invalid/",
            ),
        ] {
            assert_eq!(resolved(typed), Some(url.into()), "{typed}");
        }
    }

    #[test]
    fn another_site_is_refused_over_either_scheme() {
        for typed in [
            "https://library.example.invalid/read?page=2#lang=eng",
            "http://library.example.invalid/",
            // The server's own port on another host.
            "https://library.example.invalid:8443/",
        ] {
            assert_eq!(resolved(typed), None, "{typed}");
        }
    }

    #[test]
    fn a_host_that_only_looks_like_the_servers_is_another_site() {
        for host in [
            "xhub.example.invalid",
            "hub.example.invalid.other.example.invalid",
            "sub.hub.example.invalid",
            "example.invalid",
            "hub.example.invalid.",
        ] {
            assert_eq!(resolved(&format!("https://{host}/")), None, "{host}");
            assert_eq!(resolved(&format!("http://{host}/")), None, "{host}");
        }
        // The server's name in the query or fragment changes nothing.
        let typed = format!("https://other.example.invalid/?to={HOST}#{HOST}");
        assert_eq!(resolved(&typed), None);
    }

    #[test]
    fn a_name_or_password_in_an_address_is_refused() {
        for typed in [
            format!("https://name:secret@{HOST}/"),
            format!("https://name@{HOST}/"),
            format!("https://:secret@{HOST}/"),
            format!("https://{HOST}@other.example.invalid/"),
        ] {
            assert_eq!(resolved(&typed), None, "{typed}");
            assert!(server(&typed).is_none(), "{typed}");
        }
    }

    #[test]
    fn ipv6_hosts_are_compared_as_addresses() {
        let server = server("http://[::1]:8080").unwrap();
        let is_allowed = |text| app(text, &server).is_some();
        assert!(is_allowed("http://[0:0:0:0:0:0:0:1]/a"));
        assert!(!is_allowed("https://[::2]/"));
        assert!(!is_allowed("http://[::2]/"));
    }

    #[test]
    fn anything_else_is_refused() {
        for typed in [
            "",
            "  ",
            "shelf",
            "jellyfin/",
            "hub.example.invalid",
            "//other.example.invalid/x",
            "/\\other.example.invalid",
            "/a\tb",
            "https:\\\\hub.example.invalid",
            "https:/hub.example.invalid",
            "https:hub.example.invalid",
            "https://",
            "https:///jellyfin/",
            "https://hub.example.invalid:port/",
            "https://hub.example.invalid/a b",
            "https://hub\n.example.invalid",
            "https://hub.example.invalid/\u{7}",
            "ftp://hub.example.invalid/",
            "file:///etc",
            "javascript:alert(1)",
        ] {
            assert_eq!(resolved(typed), None, "{typed:?}");
        }
    }

    #[test]
    fn the_server_address_is_only_a_scheme_host_and_port() {
        for typed in [
            "https://hub.example.invalid",
            "https://hub.example.invalid/",
            "http://hub.example.invalid:8080",
        ] {
            assert!(server(typed).is_some(), "{typed}");
        }
        for typed in [
            "",
            "hub.example.invalid",
            "/jellyfin/",
            "https://hub.example.invalid/base/",
            "https://hub.example.invalid/a",
            "https://hub.example.invalid//",
            "https://hub.example.invalid/?a=1",
            "https://hub.example.invalid?",
            "https://hub.example.invalid/#a",
        ] {
            assert!(server(typed).is_none(), "{typed}");
        }
    }
}
