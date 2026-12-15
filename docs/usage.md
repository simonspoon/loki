# Usage Guide

## Global flags

All commands accept these flags:

| Flag | Env var | Default | Description |
|------|---------|---------|-------------|
| `--format` / `-f` | `LOKI_FORMAT` | `text` | Output format: `text` or `json` |
| `--timeout` / `-t` | `LOKI_TIMEOUT` | `5000` | Default timeout in milliseconds |

## Permissions

macOS requires accessibility permission for Loki to inspect and interact with
other apps. Grant it once to your terminal (or the `loki` binary if running
outside a terminal).

```bash
# Check current status
loki check-permission

# Prompt to grant (opens System Settings)
loki request-permission
```

After granting, restart your terminal for the permission to take effect.

## App lifecycle

### Launch

Start an app by name, bundle ID, or file path:

```bash
loki launch Calculator                    # By app name
loki launch com.apple.Calculator          # By bundle ID
loki launch /Applications/Safari.app      # By path
loki launch com.apple.TextEdit --args /tmp/test.txt
```

By default, `launch` waits for the app to finish launching before returning.
Use `--wait false` to return immediately.

### Kill

Terminate an app by bundle ID or name:

```bash
loki kill com.apple.Calculator
loki kill Calculator
loki kill --force com.apple.Calculator   # SIGKILL
```

### App info

Get info about a running app:

```bash
loki app-info Calculator                  # By app name
loki app-info com.apple.Calculator        # By bundle ID
loki app-info --pid 12345                 # By process ID
loki app-info --bundle-id com.apple.Calculator
```

Returns PID, bundle ID, name, and whether the app is active.

## Window discovery

List open windows, optionally filtered:

```bash
loki windows                              # Named windows only
loki windows --all                        # Include untitled windows
loki windows --title "Calculator"         # By title (substring)
loki windows --bundle-id com.apple.Safari # By bundle ID
loki windows --pid 12345                  # By process ID
loki windows --title "Calculator" --require-match  # Exit 1 if nothing matched
```

By default, windows with empty titles (system-level helper windows) are hidden.
Use `--all` to include them.

### When nothing matches

`windows` exits **0** on an empty listing by default, so a script polling for
absence (`windows … | jq length` = 0) keeps working under `set -e`. But an empty
listing here does not surface here — it surfaces one command later. The standard
opening line

```bash
WID=$(loki -f json windows --title MyApp | jq -r '.[0].window_id')
```

sets `$WID` to the string `"null"` when nothing matched, and the *next* command
fails with `invalid value 'null' for '<WINDOW_ID>': invalid digit found in
string` — so a mistyped title reads as a broken loki. Two ways out, and you
usually want both:

**Pass `--require-match`** when a miss is a failure. The command exits 1 with
the diagnostic on stderr, so the script stops at the line that is actually
wrong. Capture *before* piping into `jq` — in `loki … | jq` the assignment takes
**jq's** exit code, which is 0, so the pipeline swallows the failure and leaves
`$WID` empty instead:

```bash
LIST=$(loki -f json windows --title MyApp --require-match) || exit 1
WID=$(jq -r '.[0].window_id' <<<"$LIST")
```

**Read the diagnostic**, which is printed unconditionally in text mode. It names
what was searched and which relaxation of the query would have hit:

```console
$ loki windows --title "Center*"
No windows found: no window matched title glob "Center*"
  searched: 191 windows (70 titled, 121 untitled, excluded without --all)
  near-miss (contains "Center" but the glob above did not match): "Control Center", "Notification Center"
```

The causes it separates:

| Line | Cause |
|---|---|
| `N window(s) match the rest of the query but have an empty title — `--all` would have included them` | Untitled windows are dropped *before* any flag is applied, so nothing in your query explains the empty result |
| `near-miss (contains "X" but the glob above did not match)` | The title is there; your glob's leading/trailing anchor excluded it |
| `no window title contains "X"` | Not a case problem (matching is case-insensitive) — the window may not be open yet, so use `wait-window --title` |
| `no window belongs to "com.x.y" — near-miss bundle-ids present` | Mistyped `--bundle-id` |
| `no window belongs to "com.x.y"; if the app is running it has not opened a window yet` | Right bundle ID, no window yet — use `wait-window --bundle-id` |
| `no window belongs to pid N — the process may have exited` | Stale `--pid` |
| `no window satisfies all of them together, though each is satisfiable alone` | Two flags describing different windows |

`-f json` is unaffected on the default path: an empty result is still `[]`, so
existing `jq` callers see no change. Under `--require-match` the diagnostic is an
error on stderr in both formats.

Use `wait-window` instead when the window may still be arriving — it polls and
exits **3** on timeout, with the same style of diagnostic.

### Window title matching

`--title` matches as a **substring**, the same way `--label` does for elements:
`--title ash-md` finds a window titled `ash-md — README.md`. A pattern carrying
glob metacharacters is used verbatim, so you can anchor it:

```bash
loki windows --title "ash-md"      # substring   → matches "ash-md — README.md"
loki windows --title "ash-md*"     # prefix      → matches "ash-md — README.md"
loki windows --title "*README.md"  # suffix      → does not match "…README.md.bak"
loki windows --title "ash-m[d]"    # whole title → matches only "ash-md"
```

Matching is **case-insensitive** (`ash-md` finds `ASH-MD`) — see [Case
sensitivity](#case-sensitivity). Every command that takes a *window* title uses
this identical matching — `windows`, `wait-window`, `wait-title`, and
`screenshot --window <title>` — so if one finds a window, so do the others.
Element queries (`find --title`, `click-element --title`, `wait-for --title`)
are a separate, strict field match; use `--label` there for substring
behaviour.

Each window has a numeric `window_id` used by other commands.

## Accessibility tree

### Dump tree

Inspect the UI element hierarchy of a window:

```bash
loki tree <WINDOW_ID>                     # Full tree
loki tree <WINDOW_ID> --depth 3           # Limit depth
loki tree <WINDOW_ID> --flat              # Flat list instead of tree
```

### Find elements

Search for specific elements:

```bash
loki find <WINDOW_ID> --role AXButton
loki find <WINDOW_ID> --title "Save"
loki find <WINDOW_ID> --role AXTextField --id "username"
loki find <WINDOW_ID> --role AXButton --title "OK" --index 0
loki find <WINDOW_ID> --label "Projects"          # Match webview text by any text field
```

Filters:
- `--role` matches the accessibility role (AXButton, AXTextField, etc.)
- `--title` matches the element title/label (strict — title only)
- `--label` matches any text field (title, value, description, identifier).
  Use this to find webview text elements (Tauri/wry, Safari) whose content
  lives in `AXValue` rather than `AXTitle`. Bare patterns are auto-wrapped as
  substring globs (`"Projects"` becomes `*Projects*`); patterns containing
  `*`, `?`, or `[` are used verbatim.
- `--id` matches the accessibility identifier — an **exact, case-sensitive**
  compare, never a glob
- `--index` selects the Nth match (0-based)
- `--require-match` exits 1 when nothing matched, instead of exiting 0 with an
  empty result

### When nothing matches

`find` exits **0** on an empty result by default, so a script that asserts
absence (`find … | jq length` = 0) keeps working. What it no longer does is
print the same four words for every cause — the text output now names what was
searched and which relaxation of the query *would* have hit:

```console
$ loki find 3408 --role AXButton --title bold
No elements found: no element matched role "AXButton" + title "bold"
  searched: 47 elements in window 3408 (pid 39658)
  1 element(s) matched the text but not the role — they are: AXCheckBox
```

It distinguishes the four causes that used to look identical: wrong `--role`
(above), wrong window (`searched: 0 elements`, which also covers a WKWebView
UI the AX API doesn't expose), an out-of-range `--index` (reports how many
matched the rest of the query), and text that exists but under a field this
query doesn't read (`--title` is title/description/identifier; `--label` also
reads `AXValue`).

Pass `--require-match` when a miss is a failure — the same diagnostic goes to
stderr and the command exits 1, so a mistyped query stops the script instead of
reading as an app bug:

```bash
loki find "$WINDOW" --role AXButton --title "Submit" --require-match || exit 1
```

`-f json` is unaffected on the default path: an empty result is still `[]`.
Under `--require-match` the diagnostic is an error on stderr in both formats.

### Case sensitivity

**Every text match in loki is case-insensitive.** `--title`, `--label`,
`--value`, `--description`, window `--title`, `--role`, and `menu` path levels
all fold case, so a name typed from memory in the wrong case still finds its
element:

```bash
loki find <WINDOW_ID> --title save      # matches an AXButton titled "Save"
loki windows --title ash-md             # matches a window titled "ASH-MD"
loki menu "file>open"                   # matches "File" > "Open…"
```

This is deliberate. A case-only miss returns an empty result, which is
indistinguishable from "the element isn't there" — the failure mode that reads
as an app bug rather than a typo.

Two exceptions and one limit:

- **`--id` is exact and case-sensitive.** An accessibility identifier is code,
  not presentation, so it stays the strict escape hatch when you need to tell
  two elements apart that differ only by case.
- **An alphabetic character range matches both cases.** `[a-z]` also matches
  `Q`, and `[A-Z]` also matches `q`. Numeric and symbol ranges (`[0-9]`,
  `[!.]`) are unaffected.
- **Folding is ASCII-only.** `café` will not match `CAFÉ`; type the accented
  characters in the case you see them, or wildcard past them (`caf*`).

## Input

### Targeting an app

Every input command — `click`, `drag`, `wheel`, `type`, `key` — and both menu
commands take the same three ways of naming the app to act on:

```bash
--pid 12345                      # by process ID
--window <WINDOW_ID>             # by window (its owning app is resolved for you)
--bundle-id com.apple.TextEdit   # by bundle ID (resolved to a PID for you)
```

Pass more than one and they are checked in exactly that order — `--pid` wins,
then `--window`, then `--bundle-id` — so a `--window` that names no live window
errors rather than falling through to the `--bundle-id` beside it.

Naming a target activates the app first, which is load-bearing for
`click`/`drag`/`wheel`: a raw mouse or wheel event carries no activation and an
inactive app can swallow the gesture without erroring. Pass none and the command
goes to whatever app has focus (`menu` and `menu-state` fall back to the
frontmost app).

Two commands sit outside this set, and the difference is worth knowing before
you improvise a flag mid-script:

- `screenshot` takes `--window` only (a numeric ID *or* a window title).
- `find`, `tree`, `click-element`, `wait-for`, `wait-gone` and `wait-title` take
  a bare `<WINDOW_ID>` positional — no flag at all.

Passing a flag a command doesn't have exits 2, and the error names the ones it
does accept:

```
$ loki screenshot --pid 12345
error: unexpected argument '--pid' found
...
note: `loki screenshot` targets with --window
```

### Click at coordinates

```bash
loki click 100 200                        # Left click
loki click 100 200 --double               # Double click
loki click 100 200 --right                # Right click
loki click 100 200 --pid 12345            # Activate app first, then click
loki click 100 200 --bundle-id com.apple.TextEdit   # Same, by bundle ID
loki click 100 200 --window <WINDOW_ID>   # Activate app by window, then click
```

Use `--pid`, `--bundle-id` or `--window` to ensure the target app is frontmost
before clicking (see [Targeting an app](#targeting-an-app)). Without these
flags, the click goes to whatever window is at those coordinates.

### Window-relative coordinates (`--relative`)

`click`, `drag` and `wheel` take absolute screen coordinates by default. Pass
`--relative` and the same numbers are read as offsets from the
`--window`/`--pid`/`--bundle-id` target's frame origin, so a point measured
inside a window screenshot can be used as-is:

```bash
loki click 14 15 --window <WINDOW_ID> --relative      # 15px down from the window's top-left
loki drag 300 12 350 42 --window <WINDOW_ID> --relative   # both endpoints are relative
loki wheel 300 250 0,600 --window <WINDOW_ID> --relative
```

The command reports the screen coordinates it actually used alongside the input,
so a mis-resolved origin is visible in stdout rather than only in a screenshot:

```
$ loki drag 300 12 350 42 --window 3303 --relative
Dragged from (770, 145) to (820, 175) [relative (300, 12) → (350, 42) from window origin (470, 133)]
```

`-f json` carries both spaces: the top-level coordinates are the resolved screen
point, and a `relative` object holds the origin and the numbers you typed. The
`relative` key is absent without the flag, so absolute-mode output is unchanged.

`--relative` needs an unambiguous frame, because resolving against the wrong
window produces a click that lands somewhere plausible and still exits 0:

- `--window <ID>` names exactly one window and always wins.
- Naming the *app* — `--pid <PID>` or `--bundle-id <ID>` — works only when it
  owns exactly one **on-screen** window. More than one, and the command exits 1
  listing the candidates:

  ```
  $ loki wheel 10 10 0,100 --pid 56373 --relative
  error: input error: --relative: PID 56373 has 2 on-screen windows — name one with --window:
    --window 3303 — "fixture.txt" at 520,163
    --window 3300 — "Untitled" at 470,133
  ```

- Neither flag → exit 1. There is nothing to resolve against.

Offsets larger than the window are not rejected: dragging past an edge is a
legitimate gesture, and the origin is resolved once, before the gesture starts —
so a `drag --relative` that moves the window still measures both endpoints from
where the window was.

### Click a UI element

Click the center of a matched element:

```bash
loki click-element <WINDOW_ID> --title "Save"
loki click-element <WINDOW_ID> --role AXButton --title "OK"
loki click-element <WINDOW_ID> --id "submit-button"
loki click-element <WINDOW_ID> --label "Submit"   # Match any text field (webview-friendly)
```

The `--label` flag (also supported by `find`, `wait-for`, `wait-gone`) matches
against title, value, description, and identifier. See [Find elements](#find-elements)
for matching rules.

**Which match gets clicked.** Unlike `find`, which lists every match in tree
order, `click-element` picks the one element a click should land on:

- An **actionable** role — `AXButton`, `AXMenuItem`, `AXMenuBarItem`,
  `AXMenuButton`, `AXPopUpButton`, `AXCheckBox`, `AXRadioButton`,
  `AXDisclosureTriangle`, `AXLink`, `AXTextField`, `AXTextArea`, `AXComboBox` —
  beats anything else, whatever the tree order. In a save panel `--label Save`
  matches both the "Save As:" caption and the Save button; the button wins.
- **Several actionable matches** → the command refuses, exits 1, and lists the
  candidates instead of clicking one at random. Narrow with `--role`, `--title`
  or `--id`, or pin `--label` with a glob:

  ```
  $ loki click-element 1573 --label Button
  error: ambiguous match: 2 clickable elements match in window 1573 — narrow
  with --role, --title or --id, or pin --label with a glob:
  AXButton "Cancel" id=CancelButton (76x26 at 790,449) [17.0.9]
  AXButton "Save" id=OKButton (76x26 at 872,449) [17.0.10]
  ```

- **No actionable match** → the first match in tree order is clicked, as before.
  Webview content (Tauri/wry, Safari) is entirely `AXStaticText`, and that is the
  case `--label` exists for.

### Scroll (wheel)

```bash
loki wheel 640 400 0,300                  # Scroll down 300px at those screen coords
loki wheel 640 400 0,-300                 # Negative dY scrolls up
loki wheel 640 400 800,0                  # Positive dX scrolls right
loki wheel 640 400 0,500 --window <WINDOW_ID>       # Activate the app first
loki wheel 640 400 0,500 --steps 8 --delay 25       # Split across 8 wheel events
```

`X` and `Y` are absolute screen coordinates, as with `click` and `drag`;
`--window`/`--pid`/`--bundle-id` only activate the target app, they do not
change the coordinate space. To pass window-relative coordinates instead, add `--relative`
(see [Window-relative coordinates](#window-relative-coordinates---relative)).

The delta is a `dX,dY` pair in pixels — the same shape as `khora wheel`, and the
same sign convention as the DOM's `WheelEvent`: **positive `dY` scrolls down,
positive `dX` scrolls right**. (Core Graphics' own wheel axes run the other way;
loki flips them for you.) The pair is required: a bare `300` has no honest
reading, since horizontal and vertical are equally plausible.

Use this rather than `key pagedown` whenever the thing you need to scroll is a
webview container with `overflow-y: auto` and no `tabindex`. Such a pane can
never take focus, so the key is delivered to the document behind it, the pane
does not move, and the screenshot comes back identical — which reads as an app
bug rather than a driving mistake. A wheel event carries its own location, so it
reaches whatever pane sits under `X,Y` regardless of focus.

Raise `--steps` for apps whose momentum or smooth scrolling clamps a single
large jump; the delta is split into whole-pixel increments that still sum to
exactly what you asked for. As with `drag`, a raw wheel event does not activate
the target app, and an inactive app can swallow the scroll without erroring —
so pass `--window`, `--pid` or `--bundle-id`.

### Type text

```bash
loki type "Hello, world"                  # Types into focused app
loki type "Hello" --window <WINDOW_ID>    # Targets specific window's app
loki type "Hello" --pid 12345             # Targets specific process
loki type "Hello" --bundle-id com.apple.TextEdit   # Targets app by bundle ID
```

Uses macOS System Events for reliable cross-process typing.

### Key combos

```bash
loki key cmd+s                            # Cmd+S
loki key cmd+shift+a                      # Cmd+Shift+A
loki key ctrl+c                           # Ctrl+C
loki key return                           # Enter
loki key cmd+s --window <WINDOW_ID>       # Target specific window's app
loki key cmd+s --pid 12345                # Target specific process
loki key cmd+s --bundle-id com.apple.TextEdit   # Target app by bundle ID
```

Modifier names: `cmd`, `shift`, `ctrl`, `alt`/`option`.

## Menu bar

An app's menu bar hangs off the *application* element, not any window, so
`tree`/`find <WINDOW_ID>` can never see it — and a coordinate `click` on an open
menu is swallowed by its modal event loop. These two commands are the only way
in. Both target the frontmost app unless `--pid`, `--bundle-id`, or `--window`
is given, and both split the path on `>` (override with `--separator`).

Path levels match exact-first, then case-insensitively / by substring, ignoring
a trailing ellipsis — so `"Save As"` finds `"Save As…"`. An unmatched level
errors with the available titles at that level.

### Press an item

```bash
loki menu "File>New" --bundle-id com.apple.TextEdit
loki menu "Format>Font>Bold" --pid <PID>
loki menu "Edit>Select All"                # frontmost app
loki menu "File/New" --separator /
```

### Read item state

`menu-state` observes without invoking anything — it prints the item the path
names plus its immediate children, each with its checkmark, enabled state, and
whether it opens a submenu. Separators are omitted.

```bash
loki menu-state "View>Theme"
```

```
Theme (submenu)
  ✓ Light
    Dark
    System (disabled)
```

JSON adds the raw `mark` character, so a radio-style bullet (`•`) stays
distinguishable from a checkmark (`✓`):

```bash
loki -f json menu-state "View>Theme"
```

```json
{
  "title": "Theme",
  "marked": false,
  "enabled": true,
  "has_submenu": true,
  "children": [
    { "title": "Light", "marked": true, "mark": "✓", "enabled": true, "has_submenu": false },
    { "title": "Dark", "marked": false, "enabled": true, "has_submenu": false }
  ]
}
```

Reading a leaf is safe — `menu-state "File>New"` reports the item and creates
no document. Only a container that owns a submenu is ever opened (to populate a
lazily-built one), and it is closed again before the command returns.

## Screenshots

```bash
loki screenshot --window <WINDOW_ID>      # Capture by window ID
loki screenshot --window "Calculator"     # Capture by window title
loki screenshot --screen                  # Capture full screen
loki screenshot --output result.png       # Custom output path
```

The `--window` flag accepts either a numeric window ID or a window title string.
It is the *only* targeting flag `screenshot` takes — `--pid`/`--bundle-id` exit 2
here; resolve the window first with `loki windows --bundle-id <ID>`.

Default output: `loki-screenshot.png` in the current directory.

## Wait commands

All wait commands poll until the condition is met or the timeout expires.
Timeout defaults to the global `--timeout` value (5000ms) but can be overridden
per-command.

### Wait for element

Wait for a UI element to appear:

```bash
loki wait-for <WINDOW_ID> --role AXButton --title "Done"
loki wait-for <WINDOW_ID> --title "Loading..." --timeout 10000
loki wait-for <WINDOW_ID> --label "Ready" --timeout 10000  # Webview-friendly
```

### Wait for element to disappear

```bash
loki wait-gone <WINDOW_ID> --title "Loading..."
loki wait-gone <WINDOW_ID> --role AXProgressIndicator --timeout 15000
loki wait-gone <WINDOW_ID> --label "Spinner"
```

### Wait for window

Wait for a window to appear:

```bash
loki wait-window --title "Document"
loki wait-window --bundle-id com.apple.TextEdit --timeout 10000
```

Matching is identical to `windows --title` (substring, case-insensitive), so a
timeout here is almost always **launch latency, not a bad pattern**. A freshly
built or newly copied `.app` can take 15s+ to open its first window — macOS
scans a new binary on first launch — so give the first `wait-window` after a
rebuild `--timeout 20000` or more. The timeout error reports the glob it
actually matched, how many windows it saw, and any near-miss — a title that
contains what you typed but that your glob's anchoring excluded:

```
error: timed out after 800ms waiting for title glob "ASH-MD*"
  seen: 203 windows (62 titled)
  near-miss (contains "ASH-MD" but the glob above did not match): "the ash-md window"
  hint: a freshly built or newly copied .app can take 15s+ to open its first window …
```

### Wait for title change

Wait for a window's title to match a pattern:

```bash
loki wait-title <WINDOW_ID> "Saved"
loki wait-title <WINDOW_ID> "*.txt" --timeout 5000
```

## Shell completions

Generate completions for your shell:

```bash
loki completions bash > ~/.bash_completion.d/loki
loki completions zsh > ~/.zfunc/_loki
loki completions fish > ~/.config/fish/completions/loki.fish
```

## JSON output

All commands support `--format json`. Set the env var to make it the default:

```bash
export LOKI_FORMAT=json
loki windows --title "Calculator"
```

Example JSON output from `windows`:

```json
[
  {
    "window_id": 1234,
    "title": "Calculator",
    "pid": 5678,
    "bundle_id": "com.apple.Calculator",
    "bounds": { "x": 100, "y": 200, "width": 300, "height": 400 }
  }
]
```

## Scripting patterns

### Wait-then-act

```bash
loki launch com.apple.TextEdit
loki wait-window --bundle-id com.apple.TextEdit
# --require-match so a miss fails *here*, not on the next command with a
# confusing `invalid digit found in string` from $WINDOW being "null".
# Capture before piping: `loki … --require-match | jq` returns *jq's* exit code,
# which is 0, so the failure would be swallowed by the pipeline.
LIST=$(loki windows --bundle-id com.apple.TextEdit -f json --require-match) || exit 1
WINDOW=$(jq -r '.[0].window_id' <<<"$LIST")
loki type "Hello" --window "$WINDOW"
loki key cmd+s --window "$WINDOW"
loki screenshot --window "$WINDOW" --output after-save.png
```

### Verify UI state

```bash
loki wait-for "$WINDOW" --role AXButton --title "Submit"
ELEMENTS=$(loki find "$WINDOW" --role AXStaticText --title "Success" -f json)
if [ "$(echo "$ELEMENTS" | jq length)" -gt 0 ]; then
  echo "PASS: Success message visible"
else
  echo "FAIL: Success message not found"
fi
```

This pattern is why `find` still exits 0 on an empty result: an empty match is
the *answer* here, not an error, and `set -e` would kill the script at the
assignment before the `else` branch ever ran. When a miss really is a failure,
say so explicitly and let the exit code carry it:

```bash
loki find "$WINDOW" --role AXStaticText --title "Success" --require-match
```

### Verify a radio-style menu group

Assert that exactly one item in a submenu is checked, and that it's the right
one — the menu bar is invisible to `find`, so `menu-state` is the only source:

```bash
MARKED=$(loki -f json menu-state "View>Theme" --bundle-id com.example.app \
  | jq -r '[.children[] | select(.marked) | .title] | join(",")')
if [ "$MARKED" = "Dark" ]; then
  echo "PASS: Dark is the only checked theme"
else
  echo "FAIL: expected exactly 'Dark', got '$MARKED'"
fi
```

## Windows

The same commands run on Windows 10+ (built from `loki-windows`). Install from
PowerShell — `loki.exe` goes to `%LOCALAPPDATA%\Programs\loki` and onto the user
`PATH`, no admin needed; re-run to upgrade:

```powershell
irm https://raw.githubusercontent.com/simonspoon/loki/main/scripts/install.ps1 | iex

# pin a version (with or without the leading "v")
$env:LOKI_VERSION = 'v0.6.0'; irm https://raw.githubusercontent.com/simonspoon/loki/main/scripts/install.ps1 | iex
```

Differences from macOS:

**Session.** loki must run in the interactive desktop session. A process
started over plain SSH runs in session 0 with no desktop: `windows` is empty
and `screenshot` fails. Start it from a scheduled task with `/it /ru <user>`.
A disconnected or locked RDP session behaves like a locked screen.

**Permissions.** There is no accessibility permission. `check-permission` and
`request-permission` report granted. SendInput cannot reach windows of an
elevated (higher-integrity) app.

**Windows.** The window id is the HWND (decimal). `frame` is the DWM extended
frame in physical pixels (loki is per-monitor DPI-aware, so this is the same
space `click`, `drag` and `wheel` use). `is_on_screen` means visible, not
DWM-cloaked, and not minimized. Windows has many hidden helper windows: titled
invisible ones are listed with `is_on_screen` false, `--all` adds untitled ones,
and zero-size windows are skipped.

**App targets.** Digits are a pid; a target containing `\`, `/` or `:` matches
the full image path; anything else matches the exe name, with or without
`.exe`, case-insensitively. `bundle_id` is the exe file name (`notepad.exe`) and
`--bundle-id notepad.exe` filters on it; `name` is the exe name without `.exe`.
`launch` spawns the exe (PATH lookup) and falls back to
`cmd /C start "" <target>`; launching by pid is rejected. `kill` posts
`WM_CLOSE` (like SIGTERM — the app may prompt to save); `--force` calls
`TerminateProcess`.

**Roles.** UIA control types map to AX roles so `--role` works unchanged:
Edit → `AXTextField`, Document → `AXTextArea`, Hyperlink → `AXLink`,
Pane/Group/Header → `AXGroup`, Button → `AXButton`, MenuItem → `AXMenuItem`,
unknown or custom → `AXUnknown`. The original UIA control type is in `subrole`.
`title` is Name, `identifier` is AutomationId, `description` is HelpText, and
`value` is the Value pattern or the Toggle state (`"0"`/`"1"`/`"2"`). UIA
bounding rects can differ slightly from the `windows` frame. Without
`--max-depth`, tree walks stop at 20,000 nodes and depth 64; `wait-for` and
`wait-gone` stop a walk at their `--timeout` deadline.

**click-element** uses UIA patterns, not the mouse, trying in order: Invoke,
Toggle, SelectionItem, ExpandCollapse, the LegacyIAccessible default action,
then SetFocus for text inputs. Otherwise it fails with `no UIA action`.

**Menus.** The menu bar is found among the pid's windows. Matching ignores
case, `&`, a trailing `…` or `...`, and `\tShortcut` text; `menu-state` closes
menus afterwards. Checked state comes from Toggle or LegacyIAccessible
`STATE_SYSTEM_CHECKED`. As on macOS, text output does not print the mark on the
named item itself; use `-f json` (`marked`, `mark`) or `menu-state` of the
parent menu.

**Keys.** `cmd`/`command` maps to Ctrl, so `cmd+s` is the platform equivalent
of Save. `super`/`win`/`windows` is the Windows key; `ctrl`/`control`,
`alt`/`option`/`opt` and `shift` work as expected. Named keys: `return`/`enter`,
`tab`, `space`, `delete`/`backspace` (Backspace), `forwarddelete`/`del`,
`escape`/`esc`, arrows, `home`, `end`, `pageup`, `pagedown`, `insert`,
`f1`–`f24`. Single characters go through VkKeyScanW (shifted characters such as
`?` press shift).

**Type.** `type` sends UTF-16 with `KEYEVENTF_UNICODE`, so it is
layout-independent. Newlines (`\n`, `\r\n`, `\r`) press Enter and `\t` presses Tab.

**Mouse and wheel.** `click`, `drag` and `wheel` use SetCursorPos in physical
screen pixels, then button events. For `wheel`, positive `dy` scrolls down, one
notch is about 40 px, and `dx` is the horizontal wheel.

**Foreground.** With `--pid`, `--bundle-id` or `--window`, the app is brought
to the foreground first (SetForegroundWindow, with an AttachThreadInput
fallback); the command fails if it cannot be.

**Screenshots.** A window shot uses PrintWindow (`PW_RENDERFULLCONTENT`) with a
BitBlt fallback, cropped to the window frame. It works on occluded windows and
errors on minimized ones. `--screen` captures the whole virtual desktop (all
monitors) and wins over `--window`, as on macOS. Output is an RGB PNG with no
alpha.
