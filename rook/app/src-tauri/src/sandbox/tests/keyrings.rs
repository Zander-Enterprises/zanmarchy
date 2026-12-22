//! The kernel's keyrings, which no namespace separates. The key here is a fake
//! one in a new keyring of the test's own thread, and goes with that thread.

use libc::c_long;

use super::*;

// linux/keyctl.h.
const JOIN_SESSION_KEYRING: c_long = 1;
const SETPERM: c_long = 5;
const READ: c_long = 11;
const SESSION_KEYRING: c_long = -3;
/// All rights for who holds the key and for the same user.
const FOR_THE_USER: c_long = 0x3f3f_0000;
const NONE: c_long = 0;

pub fn read_key(number: c_long) -> Option<String> {
    let mut text = [0_u8; 64];
    // SAFETY: the kernel writes at most `text.len()` bytes.
    let length = unsafe {
        libc::syscall(
            libc::SYS_keyctl,
            READ,
            number,
            text.as_mut_ptr(),
            text.len(),
            NONE,
        )
    };
    let text = text.get(..usize::try_from(length).ok()?)?;
    String::from_utf8(text.to_vec()).ok()
}

#[test]
fn a_key_of_the_owners_can_not_be_read_by_its_number() {
    test_wall::require();
    let s = Scratch::new("sandbox-key");
    // SAFETY: the names end in zero, and all of it outlives the calls.
    let number = unsafe {
        let joined = libc::syscall(libc::SYS_keyctl, JOIN_SESSION_KEYRING, NONE);
        assert_ne!(joined, -1, "{}", io::Error::last_os_error());
        let number = libc::syscall(
            libc::SYS_add_key,
            c"user".as_ptr(),
            c"rook-sandbox-test".as_ptr(),
            SECRET.as_ptr(),
            SECRET.len(),
            SESSION_KEYRING,
        );
        assert_ne!(number, -1, "{}", io::Error::last_os_error());
        let set = libc::syscall(libc::SYS_keyctl, SETPERM, number, FOR_THE_USER);
        assert_ne!(set, -1, "{}", io::Error::last_os_error());
        number
    };
    assert_eq!(read_key(number), text(SECRET), "the key itself");
    let number = number.to_string();
    let tries = [("key", Path::new(&number))];
    assert_eq!(tried(&s, &s.project(), &stand_in(), &tries), [None]);
}

/// Not a test: makes one call in the 32-bit ABI, where the keyring's calls have
/// other numbers. Does nothing when run by hand.
#[test]
#[ignore]
fn stand_in_for_a_32_bit_program() {
    if std::env::var_os(TRIES).is_none() {
        return;
    }
    // SAFETY: neither touches memory; call 20 is getpid there. The first keeps
    // the system from storing a crash report.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, NONE, NONE, NONE, NONE);
        std::arch::asm!("int 0x80", inout("eax") 20 => _);
    }
}

#[test]
fn a_call_in_the_32_bit_abi_ends_the_program() {
    test_wall::require();
    let s = Scratch::new("sandbox-abi");
    let program = std::env::current_exe().unwrap();
    let test = "sandbox::tests::keyrings::stand_in_for_a_32_bit_program";
    let need = Need {
        read: vec![program.clone()],
        args: ["--ignored", "--exact", test].map(OsString::from).into(),
        env: vec![(TRIES.into(), "".into())],
        ..Need::new(program)
    };
    let (status, _) = start(&launch(&s, &s.project(), &need));
    // How `bwrap` passes on that a signal ended its child.
    assert_eq!(status.code(), Some(128 + libc::SIGSYS));
}
