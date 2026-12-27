//! The way to the Ollama of another machine: a port on this PC that passes
//! each connection on, after asking Tailscale whether it still may.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::tailnet::Tailnet;
use crate::port;
use crate::runtime::children::lock;
use crate::runtime::ollama;

const TICK: Duration = Duration::from_millis(20);
const CONNECT_LIMIT: Duration = Duration::from_secs(5);

/// Connects to an address that `Tailnet` gave. Tests lead it to a stand-in.
pub(super) type Dial = Arc<dyn Fn(SocketAddr) -> io::Result<TcpStream> + Send + Sync>;

pub(super) fn dial() -> Dial {
    Arc::new(|address| TcpStream::connect_timeout(&address, CONNECT_LIMIT))
}

/// Dropping it closes the port and every connection.
pub(super) struct Link {
    shared: Arc<Shared>,
    address: SocketAddr,
    acceptor: Option<JoinHandle<()>>,
}

struct Shared {
    tailnet: Arc<Tailnet>,
    /// The machine's.
    id: String,
    dial: Dial,
    closed: AtomicBool,
    /// Both ends of each connection, to close them from outside.
    open: Mutex<HashMap<u64, [TcpStream; 2]>>,
    /// Why a connection got no further, for the latest one that didn't.
    trouble: Mutex<Option<String>>,
}

impl Link {
    pub fn open(tailnet: Arc<Tailnet>, id: &str, dial: Dial) -> io::Result<Link> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            tailnet,
            id: id.to_string(),
            dial,
            closed: AtomicBool::new(false),
            open: Mutex::default(),
            trouble: Mutex::default(),
        });
        let theirs = Arc::clone(&shared);
        let acceptor = thread::Builder::new()
            .name("machine-link".into())
            .spawn(move || accept(&theirs, listener))?;
        Ok(Link {
            shared,
            address,
            acceptor: Some(acceptor),
        })
    }

    /// Not a `Loopback`: what answers there is not on this PC.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn trouble(&self) -> Option<String> {
        lock(&self.shared.trouble).clone()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        // It closes the port before it ends.
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
        for ends in lock(&self.shared.open).values() {
            close(ends);
        }
    }
}

fn close(ends: &[TcpStream; 2]) {
    for end in ends {
        let _ = end.shutdown(Shutdown::Both);
    }
}

fn accept(shared: &Arc<Shared>, listener: TcpListener) {
    let mut number = 0;
    while !shared.closed.load(Ordering::SeqCst) {
        let Ok((here, _)) = listener.accept() else {
            thread::sleep(TICK);
            continue;
        };
        number += 1;
        let theirs = Arc::clone(shared);
        // Without a thread the connection just closes.
        let _ = thread::Builder::new()
            .name("machine-link-pass".into())
            .spawn(move || {
                let passed = pass_on(&theirs, &here, number);
                // Said before the connection closes, so that who waits there
                // finds the reason.
                if let Err(why) = passed {
                    *lock(&theirs.trouble) = Some(why);
                }
                lock(&theirs.open).remove(&number);
            });
    }
    port::close(listener);
}

/// Passes one connection on until both sides are done with it.
fn pass_on(shared: &Shared, here: &TcpStream, number: u64) -> Result<(), String> {
    let address = shared.tailnet.address(&shared.id)?;
    // Asking can take long, and nobody waits for the answer any more.
    if shared.closed.load(Ordering::SeqCst) {
        return Ok(());
    }
    let there = (shared.dial)(SocketAddr::new(address, ollama::DEFAULT_PORT)).map_err(|_| {
        format!(
            "That machine is online, but nothing answers on its port {}. Check that Ollama runs \
             there and listens on Tailscale.",
            ollama::DEFAULT_PORT
        )
    })?;
    let broken = |error: io::Error| format!("The connection to that machine broke: {error}");
    let clones = |one: &TcpStream, other: &TcpStream| -> io::Result<[TcpStream; 2]> {
        Ok([one.try_clone()?, other.try_clone()?])
    };
    lock(&shared.open).insert(number, clones(here, &there).map_err(broken)?);
    // A link that closed meanwhile has closed only what it knew of.
    if shared.closed.load(Ordering::SeqCst) {
        return there.shutdown(Shutdown::Both).map_err(broken);
    }
    let [to_here, from_there] = clones(here, &there).map_err(broken)?;
    let from_here = here.try_clone().map_err(broken)?;
    thread::scope(|scope| {
        scope.spawn(move || copy(from_here, there));
        copy(from_there, to_here);
    });
    Ok(())
}

/// Copies until `from` ends, and says so to the other side. An error ends both.
fn copy(mut from: TcpStream, mut to: TcpStream) {
    match io::copy(&mut from, &mut to) {
        Ok(_) => drop(to.shutdown(Shutdown::Write)),
        Err(_) => close(&[from, to]),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use serde_json::json;

    use super::*;

    fn shared(
        dial: impl Fn(&Shared) -> io::Result<TcpStream> + Send + Sync + 'static,
    ) -> Arc<Shared> {
        let peer = super::super::tests::status(json!({}));
        let tailscale = ["/bin/sh", "-c", "printf %s \"$0\"", &peer].map(Into::into);
        Arc::new_cyclic(|own: &std::sync::Weak<Shared>| {
            let own = own.clone();
            Shared {
                tailnet: Arc::new(Tailnet::new(tailscale.into())),
                id: "n1".into(),
                dial: Arc::new(move |_| dial(&own.upgrade().unwrap())),
                closed: AtomicBool::new(false),
                open: Mutex::default(),
                trouble: Mutex::default(),
            }
        })
    }

    /// Two ends of one connection.
    fn pair() -> [TcpStream; 2] {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let one = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        [one, listener.accept().unwrap().0]
    }

    #[test]
    fn a_link_that_closed_while_tailscale_was_asked_dials_nothing() {
        crate::test_wall::require();
        let shared = shared(|_| panic!("it dialed"));
        shared.closed.store(true, Ordering::SeqCst);
        assert_eq!(pass_on(&shared, &pair()[0], 1), Ok(()));
    }

    #[test]
    fn a_link_that_closed_while_it_dialed_hangs_up() {
        crate::test_wall::require();
        let [there, mut machine] = pair();
        let shared = shared(move |shared| {
            shared.closed.store(true, Ordering::SeqCst);
            there.try_clone()
        });
        assert_eq!(pass_on(&shared, &pair()[0], 1), Ok(()));
        machine.set_read_timeout(Some(CONNECT_LIMIT)).unwrap();
        assert_eq!(machine.read(&mut [0]).unwrap(), 0);
    }
}
