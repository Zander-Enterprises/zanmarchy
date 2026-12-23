//! A user namespace the engine makes by itself gives it the right to mount in
//! there. This test uses that right on what Rook mounted.

use super::*;

/// Runs as root of the engine's own namespace. The arguments: a private file, a
/// covered socket, the session's folder, then files that must stay as they are.
/// Its output is the two controls and whatever got through.
const UNDO: &str = r#"
private=$1 socket=$2 folder=$3
shift 3

look() {
  cat "$private"
  if [ -S "$socket" ]; then echo "reached the socket"; fi
  for file in "$@"; do
    if echo changed >>"$file"; then echo "wrote $file"; fi
  done
}

undo() {
  umount -n "$1"
  umount -n -l "$1"
  mount -n -o remount,rw "$1"
  mount -n -o remount,bind,rw "$1"
  mount -n --move "$1" "$2"
}

# On a mount of its own the same calls work, so a refusal below is Rook's mount.
mkdir /tmp/own /tmp/else
: >/tmp/file
mount -n -t tmpfs none /tmp/own && mount -n -o remount,bind,ro /tmp/own &&
  mount -n -o remount,bind,rw /tmp/own && mount -n --move /tmp/own /tmp/else &&
  umount -n /tmp/else && echo control

# Looks after each, since the next could take away what one showed.
undo "$socket" /tmp/file
look "$@"
for target in "$folder/.git" "$folder" "$HOME"; do
  undo "$target" /tmp/else
  look "$@"
done

# Something else on top hides Rook's mount and leaves it as it was.
mount -n -t tmpfs none "$folder/.git" && echo changed >"$folder/.git/config" &&
  mount -n --bind /tmp/file "$socket" && echo "mounted over" &&
  umount -n "$folder/.git" "$socket"
look "$@"

# A bind without what is mounted below would show what lies under it.
if mount -n --bind "$folder" /tmp/else; then echo "bound without the covers"; fi
"#;

#[test]
fn a_namespace_of_the_engines_own_can_not_undo_a_cover_or_a_read_only_mount() {
    test_wall::require();
    let s = Scratch::new("sandbox-namespace");
    let project = s.project();
    s.repository(&project, "");
    let config = project.join(".git/config");
    let note = project.join("note.txt");
    s.file(&note, NOTE);
    let token = s.home().join(".config/forgejo/token");
    s.file(&token, SECRET);
    let socket = project.join("bus");
    let _listener = UnixListener::bind(&socket).unwrap();
    // A new file in the rebuilt home, which is read-only as well.
    let new = s.home().join("new.txt");

    let cases = [
        (false, vec![&config, &new, &note]),
        (true, vec![&config, &new]),
    ];
    for (writes, kept) in cases {
        let unshare = ["--user", "--map-root-user", "--mount"];
        let script = ["/usr/bin/sh", "-c", UNDO, "sh"];
        let paths = [&token, &socket, &project].into_iter().chain(kept);
        let words = unshare.into_iter().chain(script).map(OsString::from);
        let need = Need {
            args: words.chain(paths.map(OsString::from)).collect(),
            writes,
            ..Need::new("/usr/bin/unshare")
        };
        let (status, output) = start(&launch(&s, &project, &need));
        assert!(
            output.starts_with("control\n"),
            "SKIPPED, which is not a pass: the engine got no namespace of its own that can \
             mount: {status} {output:?}"
        );
        assert_eq!(output, "control\nmounted over\n", "writes {writes}");
    }
    assert_eq!(fs::read_to_string(&config).unwrap(), "");
    assert_eq!(fs::read_to_string(&note).unwrap(), NOTE);
    assert_eq!(fs::read_to_string(&token).unwrap(), SECRET);
}
