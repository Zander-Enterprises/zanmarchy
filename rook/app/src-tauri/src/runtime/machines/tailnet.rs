//! Which other machines are the owner's, as the Tailscale on this PC says. The
//! one place that gives out an address off this PC for a local model (P-D34).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::net::IpAddr;
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::runtime::proc::run_with_limit;

const LIMIT: Duration = Duration::from_secs(5);
/// Systems that Ollama runs on, as Tailscale names them. This leaves out phones.
const SYSTEMS: [&str; 3] = ["linux", "windows", "macOS"];

pub(super) const NOT_YOURS: &str =
    "Tailscale doesn't list that machine as yours, so Rook doesn't contact it.";

/// One of the owner's other machines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Machine {
    /// Tailscale's, which stays when the machine gets another name.
    pub id: String,
    pub name: String,
    pub system: String,
    pub is_online: bool,
    /// Its sign-in to Tailscale has run out.
    pub has_expired: bool,
    /// Only `Tailnet::address` gives it out, after its checks.
    #[serde(skip)]
    address: Option<IpAddr>,
}

/// The part Rook reads of `tailscale status --json`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Status {
    backend_state: String,
    #[serde(rename = "TUN", default)]
    has_network: bool,
    #[serde(rename = "Self")]
    this: Option<Node>,
    peer: Option<BTreeMap<String, Node>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Node {
    #[serde(rename = "ID")]
    id: String,
    #[serde(rename = "UserID")]
    user: u64,
    #[serde(default)]
    host_name: String,
    #[serde(rename = "DNSName", default)]
    dns_name: String,
    #[serde(rename = "OS", default)]
    system: String,
    #[serde(default)]
    online: bool,
    /// Left out while the sign-in is valid.
    #[serde(default)]
    expired: bool,
    /// A machine with tags belongs to the network and not to a person.
    tags: Option<Vec<String>>,
    #[serde(rename = "TailscaleIPs")]
    addresses: Option<Vec<IpAddr>>,
}

impl Node {
    fn is_tagged(&self) -> bool {
        self.tags.as_ref().is_some_and(|tags| !tags.is_empty())
    }

    fn into_machine(self) -> Machine {
        // The name in the owner's own list of machines, without the network's.
        let name = match self.dns_name.split('.').next() {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => self.host_name,
        };
        let mut addresses = self.addresses.unwrap_or_default().into_iter();
        Machine {
            id: self.id,
            name,
            system: self.system,
            is_online: self.online,
            has_expired: self.expired,
            address: addresses.find(|address| is_tailscales(*address)),
        }
    }
}

pub(super) struct Tailnet {
    /// `tailscale`, with any leading arguments.
    command: Vec<OsString>,
    /// `LIMIT`, except in tests.
    limit: Duration,
}

impl Tailnet {
    pub fn new(command: Vec<OsString>) -> Tailnet {
        Tailnet {
            command,
            limit: LIMIT,
        }
    }

    /// The other machines signed in as the same user as this PC.
    pub fn machines(&self) -> Result<Vec<Machine>, String> {
        read(&self.status()?)
    }

    /// The address of the machine `id`, if it is the owner's, online and still
    /// signed in now. It comes from this answer and from no name lookup.
    pub fn address(&self, id: &str) -> Result<IpAddr, String> {
        let mut machines = self.machines()?.into_iter();
        let machine = machines.find(|machine| machine.id == id).ok_or(NOT_YOURS)?;
        if machine.has_expired {
            return Err(
                "That machine's sign-in to Tailscale has run out. Sign in there again.".into(),
            );
        }
        if !machine.is_online {
            return Err("Tailscale says that machine is offline.".into());
        }
        machine
            .address
            .ok_or_else(|| "Tailscale gave no address of its own for that machine.".into())
    }

    fn status(&self) -> Result<Vec<u8>, String> {
        let (program, leading) = self.command.split_first().ok_or("no command")?;
        let mut run = Command::new(program);
        run.args(leading).args(["status", "--json"]);
        match run_with_limit(run, self.limit) {
            // It also ends with an error while signed out; what it says tells.
            Ok(Some((_, said))) if !said.is_empty() => Ok(said),
            Ok(Some(_)) => Err("Tailscale isn't running on this PC.".into()),
            Ok(None) => Err("Tailscale did not answer in time.".into()),
            Err(error) => Err(format!("Tailscale could not be asked: {error}")),
        }
    }
}

fn read(said: &[u8]) -> Result<Vec<Machine>, String> {
    // The parser's own message can quote the answer, so it is dropped.
    let status: Status = serde_json::from_slice(said)
        .map_err(|_| "Tailscale answered in a way Rook doesn't know.")?;
    if status.backend_state != "Running" {
        return Err("Tailscale isn't connected on this PC. Sign in to it first.".into());
    }
    // Without a network device of its own, a connection to such an address would
    // leave by the ordinary network, where someone else may have it.
    if !status.has_network {
        return Err("Tailscale has no network of its own on this PC (userspace mode).".into());
    }
    let this = status
        .this
        .ok_or("Tailscale doesn't say who uses this PC.")?;
    if this.is_tagged() {
        return Err("This PC is signed in to Tailscale with a tag and not as you.".into());
    }
    let peers = status.peer.unwrap_or_default().into_values();
    let mut machines: Vec<Machine> = peers
        .filter(|node| node.user == this.user && !node.is_tagged())
        .filter(|node| SYSTEMS.contains(&node.system.as_str()))
        .map(Node::into_machine)
        .collect();
    machines.sort_by_key(|machine| machine.name.to_ascii_lowercase());
    Ok(machines)
}

/// Whether `address` is in one of the two ranges Tailscale gives out.
fn is_tailscales(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.octets()[0] == 100 && v4.octets()[1] & 0xc0 == 64,
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// An address in Tailscale's range, or beside it.
    fn ip(second: u8, last: u8) -> IpAddr {
        IpAddr::from([100, second, 0, last])
    }

    fn node(changes: Value) -> Value {
        let mut node = json!({
            "ID": "n1", "UserID": 7, "HostName": "Box", "DNSName": "box.example.com.",
            "OS": "linux", "Online": true, "TailscaleIPs": [ip(64, 2), "fd7a:115c:a1e0::2"],
        });
        for (key, value) in changes.as_object().unwrap() {
            node[key] = value.clone();
        }
        node
    }

    fn found(this: Value, peer: Value) -> Result<Vec<Machine>, String> {
        let status =
            json!({ "BackendState": "Running", "TUN": true, "Self": this, "Peer": { "k": peer } });
        read(status.to_string().as_bytes())
    }

    fn this() -> Value {
        node(json!({ "ID": "n0" }))
    }

    #[test]
    fn a_machine_of_the_same_user_is_listed() {
        let machines = found(this(), node(json!({}))).unwrap();
        let expected = Machine {
            id: "n1".into(),
            name: "box".into(),
            system: "linux".into(),
            is_online: true,
            has_expired: false,
            address: Some(ip(64, 2)),
        };
        assert_eq!(machines, [expected]);
        // Without a name in the network, its own.
        let machines = found(this(), node(json!({ "DNSName": "" }))).unwrap();
        assert_eq!(machines[0].name, "Box");
    }

    #[test]
    fn another_users_a_tagged_machine_and_a_phone_are_not() {
        for changes in [
            json!({ "UserID": 8 }),
            json!({ "Tags": ["tag:server"] }),
            json!({ "OS": "iOS" }),
        ] {
            assert_eq!(
                found(this(), node(changes.clone())),
                Ok(vec![]),
                "{changes}"
            );
        }
        assert_eq!(found(this(), node(json!({ "Tags": [] }))).unwrap().len(), 1);
    }

    #[test]
    fn a_pc_with_a_tag_shares_its_user_with_every_tagged_machine_so_none_is_listed() {
        let this = node(json!({ "ID": "n0", "Tags": ["tag:desk"] }));
        assert!(found(this, node(json!({}))).unwrap_err().contains("tag"));
    }

    #[test]
    fn a_tailscale_that_is_not_connected_or_not_understood_lists_none() {
        for (said, why) in [
            (json!({ "BackendState": "NeedsLogin" }), "isn't connected"),
            (
                json!({ "BackendState": "Stopped", "Self": this() }),
                "isn't connected",
            ),
            (
                json!({ "BackendState": "Running", "TUN": true }),
                "who uses this PC",
            ),
            (
                json!({ "BackendState": "Running", "TUN": false, "Self": this() }),
                "userspace",
            ),
            (
                json!({ "BackendState": "Running", "Self": this() }),
                "userspace",
            ),
            (
                json!({ "BackendState": "Running", "Self": { "ID": "n0" } }),
                "doesn't know",
            ),
            (json!([]), "doesn't know"),
        ] {
            let error = read(said.to_string().as_bytes()).unwrap_err();
            assert!(error.contains(why), "{said}: {error}");
        }
        let alone = json!({ "BackendState": "Running", "TUN": true, "Self": this(), "Peer": null });
        assert_eq!(read(alone.to_string().as_bytes()), Ok(vec![]));
    }

    #[test]
    fn only_an_address_from_tailscales_ranges_is_used() {
        let address = |addresses: Value| {
            found(this(), node(json!({ "TailscaleIPs": addresses }))).unwrap()[0].address
        };
        assert_eq!(address(json!(["192.0.2.7", ip(64, 3)])), Some(ip(64, 3)));
        assert_eq!(address(json!([ip(127, 3)])), Some(ip(127, 3)));
        let six: IpAddr = "fd7a:115c:a1e0::3".parse().unwrap();
        assert_eq!(address(json!([six])), Some(six));
        let others = [
            ip(63, 3),
            ip(128, 3),
            IpAddr::from([101, 64, 0, 1]),
            IpAddr::from([127, 0, 0, 1]),
            "fd7a:115c::1".parse().unwrap(),
        ];
        for other in others {
            assert_eq!(address(json!([other])), None, "{other}");
        }
        assert_eq!(address(Value::Null), None);
    }

    #[test]
    fn a_tailscale_that_hangs_is_given_up_on() {
        crate::test_wall::require();
        let mut tailnet = Tailnet::new(["/bin/sh", "-c", "sleep 60"].map(Into::into).into());
        tailnet.limit = Duration::from_millis(50);
        assert!(tailnet.machines().unwrap_err().contains("in time"));
    }
}
