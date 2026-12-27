# Rook: the Storage page

The page shows what fills the disk that holds your home folder. It measures and
shows. It deletes nothing, opens nothing and offers no cleanup: how Rook should
help with cleaning up is not decided.

Opening the page shows used and free space. The folders are measured only when
you press **Measure folders**.

## What is measured

| Part | Folders in your home folder |
|---|---|
| Models | `.ollama` |
| Projects | `Documents/Projects` |
| Documents | `Documents`, without `Projects` |
| Media | `Videos`, `Pictures`, `Music` |
| Downloads | `Downloads` |
| Caches | `.cache` |

**Other** is the rest of the used space: the system, apps and every other folder.
Folders with other names, such as translated ones, and models kept somewhere else
count there too.

## How it measures

- Only sizes are read, as the space each file takes. No file is opened.
- The page sends no path, and no name of a file or folder comes back.
- No link is followed, and no other drive or mount is entered.
- A file with several names counts once.
- A scan stops after 30 seconds, 2 million entries or 64 folders deep. A part
  that was not read to its end says "at least".
- Only one scan runs at a time. Leaving the page does not stop it, and its
  result is not kept.

## What the numbers can't say

On btrfs, copies can share data and compression can shrink it, so the parts can
add up to more than the disk uses. **Other** is then too small, or left out.
Snapshots count in **Other**.

The code is `rook/app/src-tauri/src/storage.rs` and `rook/app/src/lib/storage/`.
