//! Random text that nobody can guess.

use std::fs::File;
use std::io::{self, Read};

/// `N` random bytes from the kernel, in hex.
pub(crate) fn random_hex<const N: usize>() -> io::Result<String> {
    let mut bytes = [0u8; N];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}
