# Wave G: the bottom dock becomes one tabbed panel

Written 2026-11-02. Ground rules: `docs/plans/overnight-roadmap.md` (silent
runs with `SDL_AUDIODRIVER=dummy`, never adb, no sudo, no git push, decide
instead of asking, commit per logical step with the trailers in that file,
append `## Report` here when done). Workflow and verification habits:
`docs/plans/wave-f-sound-picker.md` is the latest example.

## Why

Pads, Channels and Check song are three accordion sections stacked above
the piano (`app/src/dock.rs`, used from `app/src/ui.rs` around line 800).
When more than one is open they share at most 65 % of the central area
and squeeze each other, bottom one first, so on the tablet the drum pads
get small as soon as Channels or Check song opens. Carlos' call: *"the
three of them should be tabs, so they keep their size. The whole panel can
be moved down (collapsed)."*

## What to build

One bottom dock panel with a tab row and one body.

- **Tab row** (replaces the three headers): `Pads`, `Channels`, `Check
  song`, in that order, finger-sized on touch (`dock::header_height()`),
  styled like the right panel's Sound/Assist/Song tabs
  (`egui::Button::selectable`). Only the tabs enabled in the View menu
  exist (View > Pads / Channels / Check song keep their meaning: the tab is
  there or not). One tab is active. Tapping another tab switches the body;
  tapping the active tab, or the chevron at the left of the row, collapses
  the body so only the tab row stays ("moved down"). Tapping any tab while
  collapsed opens it on that tab. A `✕` at the right hides the active tab
  (View brings it back) and, when it was the last tab, the whole dock.
- **Per-tab size**: each tab keeps its own height. Pads: default
  `pads_ui::height()`, min `pads_ui::MIN_HEIGHT`, resizable by dragging
  the top edge; Channels likewise with its constants; Check song sizes to
  its content as today (`uist.check_content_h`, not resizable). Remember a
  dragged height per tab (egui panel state under a per-tab id is fine).
  The dock still takes at most `dock::MAX_SHARE` of the central area, and
  a body squeezed below its min scrolls, as today, but a single tab can
  only be squeezed by a small window, never by the other tabs.
- **Header extras** move into the tab row, after the tabs: the pads target
  menu (`pads_ui::target_menu`) and `· {bank} bank` when Pads is active,
  the Check song verdict (`check_ui::verdict`, in its colour) always, so a
  warning count is visible whichever tab is active. Keep the row's fixed
  height so the panel does not drift (see `dock.rs` `header_height` note).
- **Status bar verdict click** (ui.rs ~line 739): shows the Check song tab
  open; a second click while it is showing collapses the dock. If View had
  Check song off, the click turns it on, as today.
- **Channels repaint rule** (request_repaint_after 50 ms while anything
  sounds) applies only while the Channels tab is open and visible;
  `poll_channels` likewise.
- **State and settings**: replace `pads_open`, `channels_open`,
  `check_open` with `dock_tab` (`pads|channels|check`) and `dock_open`
  (`0|1`) in `UiState` (`app/src/ui.rs`), `Settings` (`app/src/settings.rs`,
  parsed and written; the settings file is `key=value` lines so unknown old
  keys are simply ignored), and the load/save mirror in `app/src/lib.rs`
  (~lines 364 and 406). Defaults: `dock_open` true, `dock_tab` pads on
  touch (where pads are shown by default) else the first shown tab. When
  the active tab is hidden via View or `✕`, the next existing tab becomes
  active. Keep `show_pads`, `show_channels`, `show_check` as they are.
- **`dock.rs`**: rework it around the new shape; delete `plan`/`Want` if
  nothing uses them, or keep a small pure sizing function with tests
  (the one-tab cap and the squeeze-then-scroll rule). Keep `header_height`,
  `chrome`, the touch sizes.

## Verify

- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D
  warnings`, release build.
- State tests in `app/src/state_tests.rs` or `usability_tests.rs`: tab
  switching, collapse/open, the status bar verdict click, hiding the active
  tab via View picks the next tab, settings round trip of `dock_tab` and
  `dock_open`, old settings files without those keys load.
- Silent screenshots at 1280x800 and at touch size (`--size 1056x660
  --scale 1.5` or whatever the tablet-like run in wave F used) with
  `show_pads=1 show_channels=1 show_check=1` in the scratch settings: each
  tab open, the dock collapsed, Check song with findings (`--demo nes`
  plus a scratch score with a warning), and one with a short window to see
  the scroll fallback. Look at them with PIL; fix what looks wrong.
- Docs: `docs/manual.md` "Settings and display" paragraph (the stacking
  text) and the Pads / Channels / Check song mentions (lines ~120, ~244,
  ~343), the F1 list in `ui.rs` (~1604), tooltips, `settings.rs` doc
  comments, `docs/plans/next-round.md` (drop the "Pads shrink first" item),
  `SCOPE.md` only if it describes the dock. Refresh `docs/img/building.png`
  if it shows the stacked sections.

## Report

Built 2026-11-02 by an Opus agent, unattended, every app launch silent
(`SDL_AUDIODRIVER=dummy`), no adb, nothing touched in the Android repo.

### Commits

- `cddfe84` dock: Pads, Channels and Check song are tabs of one bottom panel
- `b111808` docs: the dock's tabs in the manual, F1 and screenshots
- this report

Checks: `cargo test --workspace` (all pass, 8 new tests: three in
`dock.rs` for the sizing rules, two in `settings.rs` for the round trip and
an old file, four in `state_tests.rs` for switching/collapsing, hiding the
active tab, the verdict click and the default tab), `cargo clippy
--workspace --all-targets -- -D warnings`, `cargo build --release`, and
`cargo clippy -p chipsmith --lib --target aarch64-linux-android -- -D
warnings`, all clean.

### What changed

- `dock.rs` is rewritten around the new shape. `plan`, `Want`, `Size`,
  `Part` and `section` are gone. It holds `Tab` (pads, channels, check;
  `id`/`from_id`/`title`), the state rules as methods on `UiState`
  (`dock_tabs`, `dock_fix`, `dock_click`, `dock_show`, `dock_set_shown`,
  `dock_hide`, `verdict_click`, `dock_showing`), three small pure sizing
  functions with tests (`outer_range`, `fit_outer`, `squeezed`), and
  `dock_panel(ctx, app)`, which ui.rs now calls in place of the 60 lines
  that drew the three sections. `header_height`, `chrome`, `closed_height`
  and `MAX_SHARE` are kept.
- One `TopBottomPanel` per tab id (`("dock", "pads")`, `("dock",
  "channels")`, `("dock", "check")`) while open, and `dock_closed` when
  collapsed, so egui keeps a dragged height per tab. Pads and Channels are
  resizable between their minimum and `MAX_SHARE` of the central area;
  Check song is `exact_height` to its list. Below its minimum a body is drawn
  at that minimum inside a scroll area, as before; the floor is the tab row
  plus 24 pt.
- `UiState`: `pads_open`, `channels_open`, `check_open` are replaced by
  `dock_tab: dock::Tab` and `dock_open: bool`. `Settings` likewise
  (`dock_tab=pads|channels|check`, `dock_open=0|1`); `Settings::load` is
  split into `defaults()`, `parse(text)` and `to_text()` so the round trip
  is tested without touching the environment. Old files load (the old keys
  are simply ignored and no longer written).
- `poll_channels` and the 50 ms repaint only run while the Channels tab is
  the open one.

### Decisions where the brief was open

- **View menu turning a tab on opens the dock on that tab** (it was
  probably wanted, since it is what View > Check song did before). Turning
  the active tab off picks the next tab in row order, wrapping round, so
  hiding Check song (the last) goes to Pads.
- **Tab highlight**: the active tab is drawn selected only while the dock is
  open; collapsed, no tab is highlighted and the chevron shows `▸`.
- **The empty part of the tab row also collapses / opens the dock**, as the
  old header line did; on touch that is the biggest target to bring the
  dock back. Tabs, the chevron, the pads menu and `✕` sit on top of it.
- **`· {bank} bank`** shows only while Pads is active *and* the dock is
  collapsed, as before: the open body already shows the bank buttons, and
  the row has little room on the tablet. The `plays:` menu shows whenever
  Pads is the active tab, open or collapsed.
- **The verdict in the tab row** is shown while the Check song tab exists
  (`show_check`), in its colour, without the old `·` prefix. It is a plain
  label (a click on it falls through to the row), not a second button.
- **Verdict click**, second click: collapses the dock but leaves Check song
  in View (before, it hid the section).
- **Default tab**: `Tab::Pads`; `dock_fix` on load moves it to the first
  shown tab, so the desktop with only Check song on opens on Check song.
- **`--pads`** now also makes Pads the active, open tab.
- **Screenshots**: `docs/img/pads.png` shows the Pads tab while the demo
  plays and a new `docs/img/channels.png` the Channels tab (the old picture
  had both stacked); it sits above the Channels paragraph in the manual.
  `building.png` retaken with the Check song tab. `main`, `grid`, `repeats`
  and `picker` have no dock and were left alone.

### Verified by screenshot (PIL, all silent)

1280x800 with all three tabs on: Pads open, Channels open (while playing),
Check song open with `dpcm-kit.score` (2 warnings: the tab row and the status
bar show them in amber), collapsed (tab row only, `▸`, `plays:` and the bank
and verdict on the row); `--scale 2 --size 1056x660` with Pads and with
Channels; 1280x400 with Pads (squeezed: the grid scrolls, last row cut) and
1280x480 with Check song (fits its two findings). Nothing looked wrong. As
in wave F, a desktop run shows the desktop sizes: the 40 pt touch tab row
and 96 pt tab buttons are only seen on the tablet.

### Left out

- **Android README** (`~/extended/devel/chipsmith-android/README.md`, the
  Pads, Channels and "Dock and transport" bullets, lines ~73-89) still
  describes the stacked sections and "the whole header line opens and
  closes the panel". The task said not to touch the Android repo, so it is
  not updated, and the `./gradlew assembleRelease` check was not run.
  Suggested text for the Dock bullet: "Pads, Channels and Check song are
  tabs of one dock above the piano, in a 40 pt tab row; each tab keeps its
  own height (drag the top edge), tapping the active tab collapses the dock
  to its tab row, and any tab brings it back. The dock takes at most 65 %
  of the height between the transport and the piano; a tab too tall for
  that scrolls."
- `SCOPE.md` only says "the UI got a dock": unchanged.

### What the brief got wrong

Nothing that mattered. The F1 list was at ~1550, not ~1604, and the
manual's Check song mention was under Building a song (~343), as said.
`app/src/pads_ui.rs`'s module comment also named `dock::section` and was
updated.

### What to try

1. Tablet: Pads, then Channels, then Pads again: the pads come back at the
   size they had, whatever Channels' size.
2. Tap the active tab: the dock drops to its tab row; tap Check song: it
   opens on Check song.
3. Drag the top edge on Pads, switch to Channels and back: each keeps its
   own height.
4. With a warning in the song, the amber count is in the tab row on every
   tab; tap the status bar verdict: Check song opens; tap again: the dock
   collapses.
5. `✕` on each tab in turn: the next tab takes over; after the last, the dock
   is gone; View > Pads brings it back open.
6. Restart: the dock opens on the same tab, open or collapsed as left.
