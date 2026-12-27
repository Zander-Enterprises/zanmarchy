# Rook design handoff

The look of Rook, designed by ChatGPT from the Rook design prompt (owner
decisions 10 and 19) and built from by Claude. Decision D4 (#6) records
whether it is accepted; R5 (#23) applies it to the unstyled shell.

## What arrived

- **When and how:** from the owner on 2026-12-21, as a ZIP export from
  ChatGPT. The owner keeps the original ZIP outside this repository.
- **Format:** static HTML and CSS with no framework, plus SVG icons and two
  bundled fonts. Nothing has to be built or installed to look at it.
- **Where:** this folder. Open `Rook.html` in a browser; the index at
  `Rook.html#vindex` links every frame.

| File | What it is |
|---|---|
| `rook.css` | The tokens, as CSS custom properties on `:root`, and the shell rules. |
| `Rook.html` | Every screen as a numbered frame (`#v1` to `#v62`), plus the component library at `#vcomponents`. |
| `storage.html`, `storage.css`, `storage.js` | The interactive disk treemap for Storage, with its nine sample states (`storage.html?scene=whole` and so on). The Storage frames link to it. |
| `assets/*.svg` | The Rook lockup (`icon0.svg`), the bird-and-tower mark (`rook21.svg`), the Z mark (`rook27.svg`) and the outline icons. `team.svg` was drawn for the Team page (AT2) and did not come with the handoff. |
| `assets/Geist.ttf`, `assets/GeistMono.ttf` | Geist 1.800 and Geist Mono 1.701, under the SIL Open Font License; see `assets/OFL.txt`. |

The Git section has its own handoff decision (G22, #95) and its own files.
The hub has its own folder, [`hub/`](hub/README.md) (#154).

## What was left out or changed

Only the design itself was copied. The handoff was checked for personal
names, accounts, host names and addresses first, and `tests/privacy-check`
finds nothing in this folder.

- **Left out:** the build and packaging scripts (`build.py`, `integrate.py`,
  `package.py`); they were read, not run. Also the assembled one-file preview
  (`index.html`, 8.5 MB with everything embedded), which is their output.
- **Left out:** the sample media, `rook17.png`, `rook18.png` (2.3 MB each) and
  `rook28.webm`, because where they come from is unknown. `Rook.html` no
  longer refers to them. The image and video cards in frames 7, 47, 48 and
  57 show a plain `--soft` box with the same label, and the video player
  became such a box.
- **Added:** `assets/OFL.txt`, the font license, which the fonts must travel
  with. The handoff did not include it.
- **Changed, by the owner's decision in #6** ("projects default to empty;
  user adds existing folders or creates new ones"): the mockup's sample
  projects and device are gone. No frame shows two of the projects or the
  device name any more. Frame v1, the first session, now shows the default:
  a Home session, and under Projects only "No project folders yet." with
  "Add an existing folder" and "Create a new folder". Its "Open in Git"
  link was removed, since a Home session has no repository. The other frames
  keep one made-up project folder, Moonseed (`~/Documents/Projects/Moonseed`),
  for their sample sessions. The Git screens (#121) use the same folder. The
  mockup had the owner's real project there. "Zanmarchy" and "Zempire" remain
  only where they name the OS and its parts ("About Zanmarchy",
  `zanmarchy update`). The device label is "This PC". The folder picker (v9) offers the two actions instead of the
  sample folders. The component gallery adds the empty state under
  FolderGroup. The search results (v10) and the Storage treemap sample
  (`storage.js`) use other made-up names.
- **Changed:** the sidebar's Git item leads to `screens/changes.html`, the
  Git screens of G22 (#121). It appears 62 times in `Rook.html` and once in
  `storage.html`. On its own, #120 left the item without a link
  (`aria-disabled="true"`). The only "Open in Git" button was in v1 and
  was removed with it.
- **Added:** `storage.html`, a page that loads `storage.js` and `storage.css`
  as they came, so the treemap works without the left-out preview. It
  uses the sidebar of frame v34. The Storage and Cleanup frames (v34, v35)
  gain an "Explore disk usage" link to it.
- Nothing else was changed.

## What it covers

**Tokens: present.** `rook.css` defines colour (`--canvas #000`, `--surface
#111`, `--soft`, `--hover`, `--edge #303030`, `--control`, `--secondary
#B5B5B5`, `--primary #FAFAFA`, `--veil`), type (`--sans`, `--mono`, sizes
`--xs` 12 to `--title` 26), spacing (`--a` 4 to `--g` 32), radius (`--r`,
`--lg`, `--pill`), borders (`--line`, `--outline`), one shadow, motion
(`--ease`, 0 under reduced motion), z-index (`--overlay`, `--popover`,
`--tip`), the focus ring (`--focus`) and the 34 px hit size (`--hit`). No
coloured accents.

**Colours the design supplied in the Storage treemap.** `storage.js` hard-codes
30 colours of its own, outside the tokens. They are kept unchanged here; the
owner decides whether they stay or turn grey, and R5 (#23) makes tokens of
whatever stays.

| Tiles coloured by | Dark, light |
|---|---|
| Kind: Model weights | `#49336c`, `#bd9bff` |
| Kind: Media | `#693051`, `#ff98c7` |
| Kind: Code | `#21456e`, `#7fbbff` |
| Kind: Caches | `#614416`, `#f9c35b` |
| Kind: Documents | `#15565d`, `#61d6e1` |
| Kind: Apps | `#33417c`, `#9daaff` |
| Kind: Conversations | `#18523e`, `#68deb0` |
| Kind: Security quarantine | `#712e39`, `#ff8990` |
| Kind: Backups | `#404f20`, `#c6dc75` |
| Kind: System files | `#414451`, `#c2c9df` |
| Kind: Other | `#683825`, `#ffa578` |
| Age: this week | `#154f54`, `#72ded3` |
| Age: 7–29 days | `#274376`, `#92baff` |
| Age: 30–59 days | `#523672`, `#c9a2ff` |
| Age: 60+ days | `#653b26`, `#ffb279` |

There are also four translucent black tints on nested tiles: `#0001`,
`#0002`, `#0003` and `#0004`. `storage.css` adds only greys and
translucent black and white.

`Rook.html` carries its own inline copy of the `rook.css` tokens, with the
same values, and does not link `rook.css`. R5 should take the tokens from
`rook.css` alone.

**Components: present as a gallery.** `#vcomponents` shows each component
of the prompt's list with its size, anatomy, ARIA role, keyboard behaviour and
the default, hover, focus, active, disabled, loading and error states.

**Screens: all 49 of the prompt are present** (frames are named, not
checked state by state). The frame numbers differ from the prompt's:

| Prompt | Frames |
|---|---|
| 1–16 Chat and sessions | v1–v16; media also v47 (image edit), v48 (video), v57 (wallpaper result) |
| 17–18 Apps | v17, v18 |
| 19–21 Models | v19, v20, v21 |
| 22–29 Security | v22–v26, v27 (Security AI in chat), v28, v29; Wall setup v50; approvals v51 |
| 30–33 Updates | v30–v33; rollback v52 |
| 34–38 Storage | v34, v35, v53; the treemap in `storage.html` |
| 39–44 Settings | v36–v41 (About with the Z mark in v41); v54 delete chats; v62 folder scope |
| 45–49 System | v42, v55, v56 (setup), v43 (Doctor), v44 (notifications), v45 and v60 (states), v46 (quick ask) |
| Shell sizes | the 960 layout below 1050 px wide; the collapsed sidebar (`.rail`) |

## The window's second design

On 2026-12-26 the owner chose a newer interface design, also made with ChatGPT, for the
window itself: the sidebar, the chat page, Settings, Git, the editor and Storage. It is not
in this folder, because its sample pictures show the owner's own machines. The built pages
follow its layout, and keep the tokens, icons and fonts of this folder. Where the two
differ, the newer one counts:

- The sidebar holds pages, in the groups This PC, Systems, Hub and Settings, and folds to
  icons. The chats have moved from it to a panel that "Sessions" opens.
- The chat is a page of its own, and not a tray beside the others.

What the newer design shows but Rook can't do yet was left out instead of drawn as a
sample: a terminal, updates, security, pausing, a list of past notifications, and the
load of the processor and the memory.

## Gaps

One thing the prompt asked for that the handoff does not give:

1. **No app icon sizes.** The mark is one 32 × 32 SVG (`assets/rook21.svg`).
   There are no 16, 48, 128 or 256 px versions and no raster icon.

Not gaps, but worth knowing:

- The main screens come as one `Rook.html`, the format the prompt asked for.
  R5 (#23) cuts the components out of it as planned.
- The colours in the Storage treemap are an open point for the owner (see
  above).

## Not tested

The files were read and checked with `tests/privacy-check`, and
`storage.js` was parsed with `node --check`. A script checked that every
`href`, `src` and `url()` in this folder's HTML, CSS and Markdown leads to a
file, and to an existing `id` where it names one. Nothing was opened in a
browser, including `storage.html` and the empty sidebar, and nothing in the
export was run.
