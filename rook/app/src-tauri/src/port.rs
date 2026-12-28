//! Closing a port Rook listened on, at once and for certain.

use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::fd::OwnedFd;

/// Stops listening. Dropping alone is not enough: a program that another thread
/// is starting holds a copy until it runs, and the port stays open that long.
pub(crate) fn close(listener: TcpListener) {
    // std offers `shutdown` for streams only; on Linux it ends a listener too.
    let _ = TcpStream::from(OwnedFd::from(listener)).shutdown(Shutdown::Both);
}

#[cfg(test)]
pub(crate) mod testing {
    use std::io::ErrorKind;
    use std::net::{SocketAddr, TcpListener};
    use std::os::fd::{FromRawFd, OwnedFd};

    /// A second descriptor of the listener at `address`, as a program being
    /// started has one. Take it before anything connects.
    pub fn second_hold(address: SocketAddr) -> TcpListener {
        let copies = (3..4096).filter_map(|number| {
            // SAFETY: a number that is no open descriptor only gives an error.
            let copy = unsafe { libc::fcntl(number, libc::F_DUPFD_CLOEXEC, 0) };
            // SAFETY: `copy` was just made and nothing else owns it.
            (copy >= 0).then(|| TcpListener::from(unsafe { OwnedFd::from_raw_fd(copy) }))
        });
        let mut ours = copies.filter(|copy| copy.local_addr().is_ok_and(|at| at == address));
        ours.next().expect("no listener at that address")
    }

    /// Asks the socket itself: its port may be another test's by now.
    pub fn assert_not_listening(held: &TcpListener) {
        let answer = held.accept().map(drop);
        assert_eq!(answer.map_err(|e| e.kind()), Err(ErrorKind::InvalidInput));
    }
}
