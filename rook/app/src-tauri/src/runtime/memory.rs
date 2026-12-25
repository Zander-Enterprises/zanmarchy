//! Whether the PC has the ordinary memory for a model that may not fit on the
//! graphics card. Running out of it can stall the desktop, so what can't be
//! checked is refused.

use std::fs;
use std::path::Path;

use super::RuntimeError;
use crate::policy::Refusal;

/// Where Linux says how much memory is free.
pub(super) const MEMINFO: &str = "/proc/meminfo";
/// Kept free beside what a load is taken to need, for the desktop, and for the
/// context while that isn't measured. Chosen, not measured.
const RESERVE: u64 = 4 << 30;
const GIB: f64 = (1u64 << 30) as f64;

/// Refuses a load of `model`, taken to need `size` bytes, unless `meminfo`
/// shows that much free and the reserve with it.
pub(super) fn check(meminfo: &Path, model: &str, size: Option<u64>) -> Result<(), RuntimeError> {
    let Some(size) = size else {
        return Err(refused(format!(
            "{model} was not loaded: Ollama didn't say how large it is, so Rook can't tell \
             whether this PC has the memory for it. Send your message again; if this keeps \
             happening, choose another model"
        )));
    };
    let Some(free) = available(meminfo) else {
        return Err(refused(format!(
            "{model} was not loaded: Rook couldn't read how much memory is free, so it can't tell \
             whether this PC has the memory for it. Send your message again; if this keeps \
             happening, report it, as Rook can't start any local model until it can read this"
        )));
    };
    let needed = size.saturating_add(RESERVE);
    if free < needed {
        // Rounded apart, so that the two never read as the same.
        let tenths = |bytes: u64| bytes as f64 * 10.0 / GIB;
        return Err(refused(format!(
            "{model} was not loaded: what doesn't fit on the graphics card takes ordinary memory, \
             so Rook needs {:.1} GiB of it free (what the model takes and {} GiB for the desktop), \
             and {:.1} GiB is free. Close programs, or choose a smaller model, then send your \
             message again",
            tenths(needed).ceil() / 10.0,
            RESERVE >> 30,
            tenths(free).floor() / 10.0
        )));
    }
    Ok(())
}

/// The bytes the kernel says can be used without swapping: free memory and what
/// it can take back, but no swap. None if `meminfo` doesn't say.
fn available(meminfo: &Path) -> Option<u64> {
    let text = fs::read_to_string(meminfo).ok()?;
    let mut lines = text.lines();
    let line = lines.find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let kib: u64 = line.trim().strip_suffix("kB")?.trim_end().parse().ok()?;
    kib.checked_mul(1024)
}

fn refused(why: String) -> RuntimeError {
    RuntimeError::Refused(Refusal::new(why))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::testing::temp_file;

    /// The answer for a model of `size` bytes where the file says `meminfo`.
    fn checked(meminfo: &str, size: Option<u64>) -> Result<(), String> {
        let path = temp_file("meminfo");
        fs::write(&path, meminfo).unwrap();
        check(&path, "tiny:latest", size).map_err(|why| why.to_string())
    }

    /// `/proc/meminfo` with `bytes` free.
    fn free(bytes: u64) -> String {
        format!(
            "MemTotal: 99999999 kB\nMemFree: 1 kB\nMemAvailable:  {} kB\nSwapFree: 99999999 kB\n",
            bytes / 1024
        )
    }

    fn says(answer: Result<(), String>, what: &str) {
        let why = answer.unwrap_err();
        assert!(why.contains(what), "{why}");
    }

    #[test]
    fn a_load_needs_the_models_size_and_the_reserve_free() {
        let size = 3 << 30;
        assert_eq!(checked(&free(size + RESERVE), Some(size)), Ok(()));
        let short = checked(&free(size + RESERVE - 1024), Some(size));
        says(short, "needs 7.0 GiB of it free");
        // Swap is not counted.
        let none = checked(&free(size), Some(size));
        says(
            none,
            "3.0 GiB is free. Close programs, or choose a smaller model",
        );
    }

    #[test]
    fn what_cannot_be_checked_is_refused() {
        says(checked(&free(1 << 40), None), "didn't say how large");
        for meminfo in [
            "",
            "MemTotal: 99999999 kB\nMemFree: 99999999 kB\n",
            "MemAvailable: much kB\n",
            "MemAvailable: 99999999\n",
            // Too large to count in bytes.
            "MemAvailable: 18446744073709551615 kB\n",
        ] {
            says(checked(meminfo, Some(1)), "couldn't read how much memory");
        }
        let missing = temp_file("no-meminfo");
        assert!(check(&missing, "tiny:latest", Some(1)).is_err());
    }
}
