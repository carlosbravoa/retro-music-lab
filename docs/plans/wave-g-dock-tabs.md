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

(append here)
