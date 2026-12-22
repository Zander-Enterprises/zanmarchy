//! The one rule for "is this model local": the endpoint is on loopback and
//! the model is not a cloud model. Rook and the security AI (#28) both use it.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

use serde::Serialize;
use serde_json::Value;

/// A socket address on this machine: the only kind the runtime connects to
/// or lets a child listen on. `Loopback::new` is the one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Loopback(SocketAddr);

impl Loopback {
    pub fn new(addr: SocketAddr) -> Option<Loopback> {
        addr.ip().is_loopback().then_some(Loopback(addr))
    }

    /// `127.0.0.1:<port>`.
    pub fn port(port: u16) -> Loopback {
        Loopback(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port))
    }

    pub fn addr(self) -> SocketAddr {
        self.0
    }
}

impl fmt::Display for Loopback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Where a runtime answers. Only a loopback endpoint gets an address to
/// connect to; any other is never contacted by the runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    text: String,
    loopback: Option<Loopback>,
}

impl Endpoint {
    /// Reads `http://host:port`, `host:port` or `host` (the forms
    /// `OLLAMA_HOST` takes). As in Ollama, quotes around it are dropped, an
    /// empty value is `127.0.0.1` and `http://` without a port is port 80.
    /// Only literal loopback addresses and `localhost` count as this machine;
    /// a name is never resolved, so `/etc/hosts` can't turn a remote host into
    /// a local one.
    pub fn parse(text: &str, default_port: u16) -> Endpoint {
        let text = text.trim().trim_matches(['"', '\'']).trim();
        let text = match text.trim_end_matches('/') {
            "" => "127.0.0.1",
            text => text,
        };
        Endpoint {
            text: text.to_string(),
            loopback: loopback_address(text, default_port),
        }
    }

    pub fn is_loopback(&self) -> bool {
        self.loopback.is_some()
    }

    /// Whether the address can't be read, or is one of this machine's own
    /// (`0.0.0.0` stands for all of them). What answers there may use this
    /// machine's GPU, though the runtime never connects to it.
    pub fn may_be_this_machine(&self) -> bool {
        let rest = self
            .text
            .split_once("://")
            .map_or(self.text.as_str(), |(_, rest)| rest);
        let authority = rest.split('/').next().unwrap_or_default();
        let Some((host, port)) = split_host_port(authority) else {
            return true;
        };
        let readable = !host.is_empty()
            && !host.contains(char::is_whitespace)
            && port.is_none_or(|port| port.parse::<u16>().is_ok());
        !readable || host.parse().is_ok_and(is_own_address)
    }

    /// The address to connect to, only when it is on this machine.
    pub fn loopback(&self) -> Option<Loopback> {
        self.loopback
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// Whether this machine has `ip`: only then can a socket be bound to it.
/// Nothing is sent.
fn is_own_address(ip: IpAddr) -> bool {
    ip.is_unspecified() || UdpSocket::bind((ip, 0)).is_ok()
}

/// The loopback address `text` names, or `None` for anything else,
/// including text that can't be read.
fn loopback_address(text: &str, default_port: u16) -> Option<Loopback> {
    let (rest, default_port) = match text.split_once("://") {
        Some(("http", rest)) => (rest, 80),
        Some(_) => return None,
        None => (text, default_port),
    };
    let authority = rest.split('/').next().unwrap_or_default();
    let (host, port) = split_host_port(authority)?;
    let port = match port {
        Some(port) => port.parse().ok()?,
        None => default_port,
    };
    let ip = match host {
        "localhost" => IpAddr::V4(Ipv4Addr::LOCALHOST),
        host => host.parse::<IpAddr>().ok()?,
    };
    Loopback::new(SocketAddr::new(ip, port))
}

/// Splits `host:port`, `[v6]:port`, `host` or `[v6]`.
fn split_host_port(authority: &str) -> Option<(&str, Option<&str>)> {
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        return match after {
            "" => Some((host, None)),
            after => Some((host, Some(after.strip_prefix(':')?))),
        };
    }
    match authority.rsplit_once(':') {
        Some((host, _)) if host.contains(':') => None,
        Some((host, port)) => Some((host, Some(port))),
        None => Some((authority, None)),
    }
}

/// The answer to "may a private prompt go to this model".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Locality {
    /// On loopback and not a cloud model.
    Local,
    /// On loopback, but the model is served from elsewhere, or its details
    /// could not be read. Never used.
    Refused { reason: String },
    /// The endpoint is not on this machine. Callers send it through the
    /// cloud preview; the security AI refuses it.
    LeavesMachine { endpoint: String },
}

/// Decides whether `model` at `endpoint` is local. `metadata` holds what the
/// runtime says about the model (Ollama's catalog entry and `/api/show`).
/// No metadata means it can't be shown to be local, so it is refused.
pub fn check(endpoint: &Endpoint, model: &str, metadata: &[Value]) -> Locality {
    if !endpoint.is_loopback() {
        return Locality::LeavesMachine {
            endpoint: endpoint.to_string(),
        };
    }
    // A space could hide a cloud tag from the check below.
    if model.contains(char::is_whitespace) {
        return refused(format!("{model:?} has a space in its name"));
    }
    if is_cloud_tag(model) {
        return refused(format!("{model} is a cloud model"));
    }
    if metadata.is_empty() {
        return refused(format!("the details of {model} could not be read"));
    }
    if let Some(key) = metadata.iter().find_map(remote_key) {
        return refused(format!("{model} is served from another machine ({key})"));
    }
    Locality::Local
}

fn refused(reason: String) -> Locality {
    Locality::Refused { reason }
}

/// Ollama names its cloud models with a tag of `cloud` or one ending in
/// `-cloud`, such as `gpt-oss:120b-cloud`.
pub fn is_cloud_tag(model: &str) -> bool {
    let name = model.rsplit('/').next().unwrap_or(model);
    let Some((_, tag)) = name.rsplit_once(':') else {
        return false;
    };
    let tag = tag.to_ascii_lowercase();
    tag == "cloud" || tag.ends_with("-cloud")
}

/// The first `remote_host` or `remote_model` with a value, at any depth:
/// Ollama sets them on a cloud model in its catalog and in `/api/show`.
fn remote_key(value: &Value) -> Option<&'static str> {
    match value {
        Value::Object(fields) => fields.iter().find_map(|(key, inner)| {
            let key = match key.to_ascii_lowercase().as_str() {
                "remote_host" => Some("remote_host"),
                "remote_model" => Some("remote_model"),
                _ => None,
            };
            match key {
                Some(key) if has_value(inner) => Some(key),
                _ => remote_key(inner),
            }
        }),
        Value::Array(items) => items.iter().find_map(remote_key),
        _ => None,
    }
}

fn has_value(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::String(text) => !text.trim().is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        Value::Array(items) => !items.is_empty(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn local() -> Endpoint {
        Endpoint::parse("http://127.0.0.1:11434", 11434)
    }

    fn ordinary() -> Value {
        json!({"modelfile": "FROM x", "details": {"family": "qwen3", "format": "gguf"}})
    }

    #[test]
    fn loopback_forms_are_this_machine() {
        for text in [
            "http://127.0.0.1:11434",
            "127.0.0.1:11434",
            "127.0.0.1",
            "http://localhost:11434/",
            "localhost",
            "[::1]:11434",
            "http://[::1]",
            "127.4.5.6:80",
        ] {
            assert!(Endpoint::parse(text, 11434).is_loopback(), "{text}");
        }
        for (text, port) in [
            ("localhost", 11434),
            ("", 11434),
            ("  ", 11434),
            ("\"\"", 11434),
            ("' '", 11434),
            ("\"127.0.0.1\"", 11434),
            (" '127.0.0.1:9000' ", 9000),
            ("http://127.0.0.1", 80),
        ] {
            assert_eq!(
                Endpoint::parse(text, 11434).loopback(),
                Some(Loopback::port(port)),
                "{text:?}"
            );
        }
        assert_eq!(Loopback::new("192.0.2.7:80".parse().unwrap()), None);
    }

    #[test]
    fn every_other_endpoint_leaves_this_machine() {
        for text in [
            "http://192.0.2.7:11434",
            "example.com:11434",
            "http://127.0.0.1.example.com:11434",
            "http://localhost.example.com",
            "https://127.0.0.1:11434",
            "http://0.0.0.0:11434",
            "http://[2001:db8::1]:11434",
            "127.0.0.1:notaport",
        ] {
            let endpoint = Endpoint::parse(text, 11434);
            assert!(!endpoint.is_loopback(), "{text}");
            assert_eq!(
                check(&endpoint, "qwen3.5:4b-q4_K_M", &[ordinary()]),
                Locality::LeavesMachine {
                    endpoint: endpoint.to_string()
                },
                "{text}"
            );
        }
    }

    #[test]
    fn an_own_or_unreadable_address_may_be_this_machine() {
        for text in [
            "0.0.0.0",
            "http://0.0.0.0:11434",
            "[::]:11434",
            "https://127.0.0.1:11434",
            "127.0.0.1:notaport",
            ":11434",
            "not a host",
        ] {
            assert!(Endpoint::parse(text, 11434).may_be_this_machine(), "{text}");
        }
        for text in ["http://192.0.2.7:11434", "example.com", "[2001:db8::1]:80"] {
            assert!(
                !Endpoint::parse(text, 11434).may_be_this_machine(),
                "{text}"
            );
        }
    }

    #[test]
    fn a_name_with_a_space_is_refused() {
        for model in [
            "tiny:cloud ",
            " tiny:latest",
            "ti ny:latest",
            "tiny:cloud\n",
        ] {
            assert!(
                matches!(
                    check(&local(), model, &[ordinary()]),
                    Locality::Refused { .. }
                ),
                "{model:?}"
            );
        }
    }

    #[test]
    fn an_ordinary_loopback_model_is_local() {
        assert_eq!(
            check(&local(), "qwen3.5:4b-q4_K_M", &[ordinary()]),
            Locality::Local
        );
        // Empty remote fields, as some versions write them, are not remote.
        let empty = json!({"remote_host": "", "remote_model": null, "details": {}});
        assert_eq!(check(&local(), "tiny:latest", &[empty]), Locality::Local);
    }

    #[test]
    fn cloud_models_on_loopback_are_refused() {
        let cases = [
            ("tiny:cloud", ordinary()),
            ("tiny:v1-cloud", ordinary()),
            ("library/Tiny:V1-CLOUD", ordinary()),
            (
                "tiny:latest",
                json!({"remote_host": "https://ollama.com:443"}),
            ),
            ("tiny:latest", json!({"remote_model": "tiny:120b"})),
            (
                "tiny:latest",
                json!({"details": {"nested": [{"remote_host": "https://ollama.com"}]}}),
            ),
        ];
        for (model, metadata) in cases {
            assert!(
                matches!(
                    check(&local(), model, &[ordinary(), metadata.clone()]),
                    Locality::Refused { .. }
                ),
                "{model} {metadata}"
            );
        }
    }

    #[test]
    fn a_model_without_details_is_refused() {
        assert!(matches!(
            check(&local(), "tiny:latest", &[]),
            Locality::Refused { .. }
        ));
    }
}
