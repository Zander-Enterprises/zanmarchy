//! Which drive a path is on, asked by the Git page's Trash and the change card.

use std::ffi::CString;
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// Which mounted drive a path is on. Not the device number: folders on one Btrfs
/// drive can have different ones.
pub(crate) fn mount_id(path: &Path) -> io::Result<u64> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut about = MaybeUninit::<libc::statx>::zeroed();
    // SAFETY: the path ends in a NUL, and `about` has room for the answer.
    let answer = unsafe {
        libc::statx(
            libc::AT_FDCWD,
            path.as_ptr(),
            0,
            libc::STATX_MNT_ID,
            about.as_mut_ptr(),
        )
    };
    if answer != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it is plain numbers, zeroed before the kernel filled it in.
    let about = unsafe { about.assume_init() };
    if about.stx_mask & libc::STATX_MNT_ID == 0 {
        return Err(io::Error::other(
            "the kernel does not say which drive it is on",
        ));
    }
    Ok(about.stx_mnt_id)
}
