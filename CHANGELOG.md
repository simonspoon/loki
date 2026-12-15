# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **`scripts/install.ps1`: one-line Windows installer.** `irm https://raw.githubusercontent.com/simonspoon/loki/main/scripts/install.ps1 | iex` downloads `loki-windows-amd64.zip` from the latest release, installs `loki.exe` to `%LOCALAPPDATA%\Programs\loki` (re-running upgrades in place), and adds that folder to the user `PATH` once. No admin needed; works on Windows PowerShell 5.1. Pin a release with `$env:LOKI_VERSION = 'v0.6.0'` (the `v` is optional).

## [0.6.0] - 2026-12-14

### Added

- **Windows support** via the new `loki-windows` crate (Win32, UI Automation, SendInput, GDI); `loki-cli` picks the backend by `target_os`. Build from a Mac with `cargo xwin build -p loki-cli --target x86_64-pc-windows-msvc`. Releases publish `loki-windows-amd64.zip`. Differences from macOS are in `docs/usage.md`.

## [0.5.0] - 2026-07-25

### Added

- **`windows --require-match` exits 1 when no window matched, and an empty listing now explains itself.** `windows` is the first line of nearly every loki script — `WID=$(loki -f json windows --title MyApp | jq -r '.[0].window_id')` — so a mistyped or wrong title didn't fail there: it returned `[]` at exit 0, `$WID` became the string `"null"`, and the *next* command died with `invalid value 'null' for '<WINDOW_ID>': invalid digit found in string`. One wrong title read as a broken loki, the same cascade a wrong targeting flag used to produce. `wait-window` already exited 3 on a miss, leaving `windows` the odd one out. As with `find`, the default exit code stays **0** so a script polling for absence (`windows … | jq length` = 0) survives `set -e`, and `-f json` still returns `[]` on that path — what changed unconditionally is the text output, which names what was searched and which *relaxation* of the query would have hit. It separates causes that used to print the same three words: an anchoring near-miss (`near-miss (contains "Center" but the glob above did not match): "Control Center"`), a mistyped `--bundle-id` (near-miss bundle IDs present) versus one whose app simply hasn't opened a window yet (pointing at `wait-window`), a stale `--pid`, two flags that each match but describe different windows, and — the cause no caller can see — **windows dropped for having an empty title before any flag was applied**, which now says `8 window(s) match the rest of the query but have an empty title — `--all` would have included them`.

- **`find --require-match` exits 1 when the query matched nothing, and an empty result now explains itself.** `find` printed `No elements found.` at exit 0 for every cause — a mistyped query, a wrong `--role`, the wrong window, or an element that genuinely isn't there were byte-identical, so a typo read as an app bug. (0.4.0's case-insensitive matching removed *one* cause of a silent miss, not the failure shape.) The default exit code is unchanged at 0, because a script asserting absence — the `find … | jq length` pattern in `docs/usage.md` — must not die under `set -e`; `--require-match` opts into the failure. What changed unconditionally is the text output, which now names what was searched and which relaxation of the query would have hit: `no element matched role "AXButton" + title "bold"` / `searched: 47 elements in window 3408 (pid 39658)` / `1 element(s) matched the text but not the role — they are: AXCheckBox`. It separates the four causes that used to look the same — wrong role (as above), wrong window or a WKWebView UI the AX API can't see (`searched: 0 elements`), an out-of-range `--index` (which is applied *after* filtering, so it silently empties a result set that did match — the line reports the highest valid index), and text present under a field the query doesn't read (`--title` reads title/description/identifier, `--label` also reads `AXValue`). `-f json` is untouched on the default path: an empty result is still `[]`, so machine-readable callers see no change; under `--require-match` the diagnostic is an error on stderr in both formats.

- **`--bundle-id` is now accepted everywhere `--pid` is.** `click`, `drag`, `wheel`, `type` and `key` join `menu`/`menu-state` in taking the same three targeting flags — `--pid`, `--window`, `--bundle-id` — all resolving to the same PID, and checked in that order when more than one is passed. Previously `loki key "cmd+s" --bundle-id com.apple.Finder` exited 2 with `unexpected argument`, even though the resolution was already implemented for the menu commands: naming an app by bundle ID meant a `loki windows --bundle-id … | jq .window_id` round-trip first. `--relative` resolves its frame origin from `--bundle-id` too, on the same one-on-screen-window rule as `--pid`. The exit-2 was worse than one failed command in practice — landing mid-script, the next line's `$WID` capture resolved to `null` and every command after it died on an unrelated `invalid digit found in string`, so one wrong flag read as four broken commands.

- **A wrong targeting flag now names the ones the command accepts.** clap reports what you passed but never what is available, and targeting is the one place loki's surface isn't uniform: `screenshot` takes `--window` only, and `find`/`tree`/`click-element`/`wait-for`/`wait-gone`/`wait-title` take a bare `<WINDOW_ID>` positional with no flag at all. `loki screenshot --pid 123` now adds `note: loki screenshot targets with --window` after the usage block; `loki find --bundle-id X` adds `note: loki find targets with <WINDOW_ID>`. The note only appears for targeting flags — an ordinary typo is left alone — and the accepted set is read out of clap's own command tree, so adding a flag to a command can't leave it stale.

- `--relative` flag on `click`, `drag` and `wheel`: read `X`,`Y` as offsets from the `--window`/`--pid` target's frame origin instead of absolute screen coordinates. Driving a windowed app previously meant converting every window-relative point by hand out of `loki -f json windows` `frame.x/y` — a conversion every caller re-derived. `drag` offsets *both* endpoints, and the origin is resolved once before the gesture, so a `drag --relative` that moves the window still measures from where the window was. The command echoes the screen coordinates it actually used next to the input (`Dragged from (770, 145) to (820, 175) [relative (300, 12) → (350, 42) from window origin (470, 133)]`), and `-f json` carries both spaces — top-level coordinates are the resolved screen point, plus a `relative` object holding the origin and the numbers you typed — so a mis-resolved origin shows up in stdout rather than only in a screenshot. Without the flag the `relative` key is absent, leaving absolute-mode JSON byte-identical to before. Absolute coordinates remain the default; the flag is opt-in and `--window`/`--pid` still mean "activate this app" on their own. The frame must be unambiguous, because resolving against the wrong window lands a plausible-looking click and exits 0: `--window <ID>` names one window and wins, `--pid` resolves only when that app owns exactly one on-screen window (otherwise exit 1 listing the candidates with their `--window` ids), and `--relative` with neither flag exits 1.

## [0.4.0] - 2026-07-25

### Changed

- **Text matching is now case-insensitive everywhere.** `--title`, `--label`, `--value` and `--description` on `find`/`click-element`/`wait-for`/`wait-gone`, and the *window* `--title` on `windows`/`wait-window`/`wait-title`/`screenshot`, all fold case: `loki find $WID --title save` now finds an `AXButton` titled `"Save"`, and `loki windows --title ash-md` finds a window titled `"ASH-MD"`. Roles and `menu` path levels have always folded case, so the rest of the tool now agrees with them. A case-only miss used to return an empty result indistinguishable from "the element isn't there" — the failure mode that reads as an app bug rather than a typo, and which had already produced one wrong bug report. `--id` is unchanged: still an exact, case-sensitive compare, and still the escape hatch when two elements differ only by case. Two consequences of the `glob` crate's case-insensitive mode are worth knowing: an *alphabetic* character range now matches both cases (`[a-z]` also matches `Q`; `[0-9]` and symbol ranges are unaffected), and folding is ASCII-only (`café` still will not match `CAFÉ`).

- `wait-window`'s timeout diagnostic no longer reports a case near-miss, since case can no longer cause a miss. The near-miss line now names what is left — a title that contains the text you typed but that your glob's anchoring or metacharacters excluded, e.g. `"ash-md*"` against `"the ash-md window"`.

- Every command taking a *window* title — `windows`, `wait-window`, `wait-title`, `screenshot --window <title>` — now auto-wraps bare patterns as substring matches, the same treatment `--label` got in 0.2.2: `--title ash-md` matches a window titled `ash-md — README.md`. Explicit glob metacharacters (`*`, `?`, `[..]`) still pass through verbatim, so `--title "ash-m[d]"` pins the whole title. Element `--title` (`find`, `click-element`, `wait-for`, `wait-gone`) is unchanged and still strict.

### Fixed

- `click-element` no longer clicks the first match in tree order. A query that matches both a caption and the control it labels now lands on the control: driving a save panel, `--label Save` matched the "Save As:" `AXStaticText` (`id=nameFieldLabel`) *before* the Save `AXButton`, clicked the caption, and exited 0 — a silent no-op indistinguishable from a successful save. Actionable roles (`AXButton`, `AXMenuItem`, `AXMenuBarItem`, `AXMenuButton`, `AXPopUpButton`, `AXCheckBox`, `AXRadioButton`, `AXDisclosureTriangle`, `AXLink`, `AXTextField`, `AXTextArea`, `AXComboBox`) now outrank everything else. When *several* actionable elements match there is no safe guess, so the command refuses with exit 1 and lists the candidates in `find` format rather than clicking one of them. When nothing actionable matches, first-match order still stands — a webview's text content (Tauri/wry, Safari) is all `AXStaticText`, which is the case `--label` exists for.

- `wait-window` timeouts now say what they were waiting for instead of a bare `timed out after 10000ms`: the glob actually matched, how many windows were visible, how many belong to a `--bundle-id`, any case-insensitive near-miss, and the usual cause — a freshly built `.app` can take 15s+ to open its first window because macOS scans a new binary on first launch. Exit code is still 3. The bare message had made slow launches look like a matching bug between `wait-window` and `windows`, which share one code path and have never differed.

### Added

- `wheel` command: scroll at screen coordinates with a real OS-level wheel event, e.g. `loki wheel 640 400 0,300`. `key pagedown` cannot stand in for a webview pane with `overflow-y: auto` and no `tabindex`: the pane can never take focus, so the key scrolls the document behind it, the pane doesn't move, and the identical screenshot reads as an app bug. A wheel event carries its own location, so it reaches whatever pane sits under `X,Y`. Coordinates are absolute screen coordinates like `click`/`drag` — `--window`/`--pid` activate the target app and do not change the coordinate space. The delta is a `dX,dY` pixel pair matching `khora wheel`, with the DOM's `WheelEvent` signs (positive `dY` scrolls down, positive `dX` right); the pair is required, since a bare number is ambiguous between axes. `--steps` splits the delta across several events for momentum/smooth scrollers, in whole-pixel increments that still sum to exactly the requested delta.

- `drag` command: drag between two screen points with real OS-level mouse events, e.g. `loki drag 404 300 244 300 --window $WID`. Posts a press → N intermediate moves → release at `kCGHIDEventTap`, because a divider, resizer or slider will accept nothing weaker: untrusted synthetic events are never granted `setPointerCapture`, so a webview resizer silently ignores them and the missing motion reads as "drag doesn't work". `--steps` (default 10) is the number of intermediate moves and `--delay` (default 16ms) the pause between events, which is what lets a controlled component re-render mid-gesture — don't cut `--steps` to 1, a single-jump drag succeeded 5/6 on a window move where the default went 6/6. A raw mouse event carries no activation and an inactive app can swallow the whole gesture without an error, so pass `--pid`/`--window` and loki activates the app for you. Negative coordinates are accepted: a display left of the primary has a negative origin.

- `menu-state` command: read an application menu item's state without pressing it, e.g. `loki menu-state "View>Theme"`. `menu` only *presses*, and `find $WID` cannot see the menu bar at all, so there was previously no way to assert a checkmark short of an osascript detour. Prints the item the path names plus its immediate children, each with title / marked / mark / enabled / has-submenu; separators are dropped. Nothing is invoked — reading a leaf such as `"File>New"` creates no document, because only an item that owns a submenu is ever opened, and anything opened is cancelled again on the way out. Text output marks checked items with a leading `✓`; `-f json` adds the raw mark character, keeping a radio bullet `•` distinct from a checkmark. Same targeting flags as `menu`. The "exactly one checkmark" assert is `loki -f json menu-state "View>Theme" | jq -r '[.children[] | select(.marked) | .title]'`.

- `install.sh` for installs without Homebrew: `curl -fsSL https://raw.githubusercontent.com/simonspoon/loki/main/install.sh | sh` downloads the release asset for the host architecture, verifies it runs, and installs it to `/usr/local/bin` (override with `LOKI_INSTALL_DIR`, pin with `LOKI_VERSION`), using `sudo` only when the target directory actually needs it.

## [0.3.0] - 2026-07-23

### Added

- `menu` command: navigate and press an application menu-bar item by path, e.g. `loki menu "File>Open File…"`. The menu bar hangs off the *application* AX element (`AXMenuBar`), not the window tree, so window-scoped `find`/`click-element` can't reach it, and coordinate `click` on an open NSMenu is swallowed by its modal event loop. `menu` walks the app's `AXMenuBar` and fires `AXPress` on the target item — no visual opening required. Path levels split on `>` (override with `--separator`); each level matches exact-first, then case-insensitive substring/glob, ignoring a trailing ellipsis (so `"Save As"` matches `"Save As…"`). Nested submenus add levels (`"Format>Font>Bold"`). Targets the frontmost app unless `--pid`, `--bundle-id`, or `--window` is given; a miss lists the available titles at that level.

## [0.2.2] - 2026-04-13

### Changed

- CLI: `--label` now auto-wraps bare patterns (no glob metacharacters) as substring matches. Previously `--label "Projects"` required an exact literal match; now it matches any text field containing "Projects". Explicit glob metacharacters (`*`, `?`, `[..]`) continue to work unchanged. Users who relied on bare-literal exact-match semantics can switch to `--title` or `--id` for strict field matching.

## [0.2.1] - 2026-04-13

### Added

- `--label` query flag on `find`, `click-element`, `wait-for`, and `wait-gone` commands. Matches elements where any text field (title, value, description, or identifier) glob-matches the pattern. Distinct from `--title`, which remains strict. This enables finding webview (Tauri/wry, Safari) text elements whose content lives in `AXValue` rather than `AXTitle`.

## [0.2.0] - earlier

- Prior releases not tracked in this file.
