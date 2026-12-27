//! Tests for looking at another machine's Ollama, with a stand-in Tailscale and
//! a stand-in Ollama. No real machine is contacted.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::port;
use crate::runtime::children::lock;
use crate::runtime::testing::{self, FakeOllama};

const ADDRESS: Ipv4Addr = Ipv4Addr::new(100, 64, 0, 2);

/// This PC, one other machine and what Rook dialed.
pub(super) struct Net {
    status: PathBuf,
    stand: FakeOllama,
    dialed: Arc<Mutex<Vec<SocketAddr>>>,
    pub machines: Machines,
}

impl Net {
    pub fn new() -> Net {
        crate::test_wall::require();
        let model = json!({ "show": { "details": { "format": "gguf" } } });
        let cloud = json!({ "catalog": { "remote_host": "https://ollama.com" } });
        let catalog = BTreeMap::from([("big:30b".into(), model), ("far:120b".into(), cloud)]);
        let stand = testing::ollama(catalog, &[], false);
        let status = testing::temp_file("tailscale-status");
        let dialed: Arc<Mutex<Vec<SocketAddr>>> = Arc::default();
        let (seen, answers) = (Arc::clone(&dialed), stand.fake.addr.addr());
        let dial: Dial = Arc::new(move |address| {
            lock(&seen).push(address);
            TcpStream::connect(answers)
        });
        // It prints the file, whatever it is asked.
        let tailscale = ["/bin/sh", "-c", "cat \"$0\""].map(Into::into);
        let command = tailscale.into_iter().chain([status.clone().into()]);
        let machines = Machines::new(Tailnet::new(command.collect()), dial);
        let net = Net {
            status,
            stand,
            dialed,
            machines,
        };
        net.is(json!({}));
        net
    }

    /// Sets what Tailscale says of the other machine from now on.
    fn is(&self, changes: Value) {
        std::fs::write(&self.status, status(changes)).unwrap();
    }

    pub fn dialed(&self) -> Vec<SocketAddr> {
        lock(&self.dialed).clone()
    }

    fn link(&self) -> Link {
        let dial = Arc::clone(&self.machines.dial);
        Link::open(Arc::clone(&self.machines.tailnet), "n1", dial).unwrap()
    }
}

pub(super) fn status(changes: Value) -> String {
    let mut peer = json!({
        "ID": "n1", "UserID": 7, "DNSName": "box.example.com.", "OS": "linux",
        "Online": true, "TailscaleIPs": [ADDRESS],
    });
    for (key, value) in changes.as_object().unwrap() {
        peer[key] = value.clone();
    }
    let this = json!({ "ID": "n0", "UserID": 7, "OS": "linux", "Online": true });
    json!({ "BackendState": "Running", "TUN": true, "Self": this, "Peer": { "k": peer } })
        .to_string()
}

/// What comes back for a request sent through `link`.
fn through(link: &Link) -> String {
    let mut stream = TcpStream::connect(link.address()).unwrap();
    let limit = Some(Duration::from_secs(10));
    stream.set_read_timeout(limit).unwrap();
    // A refused connection may be closed before all is written or read.
    let _ = stream.write_all(b"GET /api/version HTTP/1.1\r\nHost: x\r\n\r\n");
    let mut said = String::new();
    let _ = stream.read_to_string(&mut said);
    said
}

#[test]
fn the_other_machines_ollama_says_its_version_and_its_own_models() {
    let net = Net::new();
    let answer = net.machines.ask("n1").unwrap();
    assert!(!answer.version.is_empty());
    // The cloud model is no model of that machine.
    assert_eq!(answer.models, ["big:30b"]);
    let wanted = SocketAddr::new(ADDRESS.into(), ollama::DEFAULT_PORT);
    assert!(net.dialed().iter().all(|address| *address == wanted));
}

#[test]
fn listing_and_choosing_contact_no_other_machine() {
    let net = Net::new();
    let id = net.machines.list().unwrap().remove(0).id;
    let chosen = net.machines.choose(&id).unwrap();
    assert_eq!((chosen.id.as_str(), chosen.name.as_str()), ("n1", "box"));
    assert_eq!(net.machines.choose("n2"), Err(tailnet::NOT_YOURS.into()));
    assert!(net.dialed().is_empty());
}

#[test]
fn a_machine_that_may_not_be_used_is_never_dialed() {
    let net = Net::new();
    for (changes, why) in [
        (json!({ "Online": false }), "offline"),
        (json!({ "Expired": true }), "run out"),
        (json!({ "UserID": 8 }), "as yours"),
        (json!({ "Tags": ["tag:x"] }), "as yours"),
        (json!({ "ID": "n2" }), "as yours"),
        (json!({ "TailscaleIPs": ["192.0.2.7"] }), "no address"),
    ] {
        net.is(changes.clone());
        let error = net.machines.ask("n1").unwrap_err();
        assert!(error.contains(why), "{changes}: {error}");
        // Nor by a link that is open already.
        assert_eq!(through(&net.link()), "", "{changes}");
    }
    assert!(net.dialed().is_empty());
    assert!(lock(&net.stand.fake.requests).is_empty());
}

#[test]
fn a_link_asks_tailscale_again_for_each_connection() {
    let net = Net::new();
    let link = net.link();
    assert!(through(&link).contains("version"));
    assert_eq!(net.dialed().len(), 1);
    net.is(json!({ "Online": false }));
    assert_eq!(through(&link), "");
    assert_eq!(net.dialed().len(), 1);
    assert!(link.trouble().unwrap().contains("offline"));
    // And it works again once the machine is back.
    net.is(json!({}));
    assert!(through(&link).contains("version"));
}

#[test]
fn a_closed_link_leaves_no_port_and_no_connection_open() {
    let net = Net::new();
    let link = net.link();
    let address = link.address();
    let held = port::testing::second_hold(address);
    // Passed on, and waiting for the rest of a request.
    let mut waiting = TcpStream::connect(address).unwrap();
    let limit = Some(Duration::from_secs(10));
    waiting.set_read_timeout(limit).unwrap();
    while net.dialed().is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(link);
    port::testing::assert_not_listening(&held);
    // Closed, and not only silent until the limit.
    match waiting.read(&mut [0]) {
        Ok(read) => assert_eq!(read, 0),
        Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset),
    }
}

#[test]
fn a_machine_without_an_ollama_is_said_to_have_none() {
    let mut net = Net::new();
    net.machines.dial = Arc::new(|_| Err(std::io::ErrorKind::ConnectionRefused.into()));
    let error = net.machines.ask("n1").unwrap_err();
    assert!(
        error.contains("nothing answers on its port 11434"),
        "{error}"
    );
}

#[test]
fn something_else_on_that_port_is_no_ollama() {
    let mut net = Net::new();
    let other = testing::serve(|_, _, _| (404, json!({})));
    net.machines.dial = Arc::new(move |_| TcpStream::connect(other.addr.addr()));
    let error = net.machines.ask("n1").unwrap_err();
    assert!(error.contains("could not look at"), "{error}");
    assert!(!error.contains("127.0.0.1"), "{error}");
}

#[test]
fn a_pc_without_tailscale_says_so() {
    crate::test_wall::require();
    let list = |command: &[&str]| {
        let command = command.iter().map(Into::into).collect();
        Machines::new(Tailnet::new(command), link::dial()).list()
    };
    let error = list(&["/nowhere/tailscale"]).unwrap_err();
    assert!(error.contains("could not be asked"), "{error}");
    // One that says nothing.
    let error = list(&["/bin/false"]).unwrap_err();
    assert!(error.contains("isn't running"), "{error}");
}

#[test]
fn a_damaged_model_hides_no_other() {
    let net = Net::new();
    let damaged = json!({ "is_damaged": true });
    let put = |name: &str| {
        lock(&net.stand.catalog).insert(name.into(), damaged.clone());
    };
    put("a:1b");
    assert_eq!(net.machines.ask("n1").unwrap().models, ["big:30b"]);
    // With no other, it is said.
    put("big:30b");
    assert!(net.machines.ask("n1").is_err());
}

#[test]
fn looking_at_a_long_list_of_models_ends() {
    let mut net = Net::new();
    net.machines.ask_limit = Duration::ZERO;
    let error = net.machines.ask("n1").unwrap_err();
    assert!(error.contains("took too long"), "{error}");
}

#[test]
fn a_machine_that_goes_offline_halfway_gives_no_half_list() {
    let mut net = Net::new();
    let (status_file, answers) = (net.status.clone(), net.stand.fake.addr.addr());
    let dials = Mutex::new(0);
    // The version and the list, and then no more.
    net.machines.dial = Arc::new(move |_| {
        let mut dials = lock(&dials);
        *dials += 1;
        if *dials == 2 {
            std::fs::write(&status_file, status(json!({ "Online": false }))).unwrap();
        }
        TcpStream::connect(answers)
    });
    assert!(net.machines.ask("n1").unwrap_err().contains("offline"));
}
