# rs-yambar

<img width="1915" height="38" alt="image" src="https://github.com/user-attachments/assets/2479a492-a8c5-4ff6-a195-9127a2089b4f" />
<img width="616" height="84" alt="image" src="https://github.com/user-attachments/assets/0d79a77e-9125-4003-970b-a2e27a3392a1" />

`rs-yambar` is a lightweight configurable Wayland status bar written in Rust.
It takes inspiration from yambar, but uses a stricter TOML config and a smaller
Rust codebase.

Low idle resource usage is a design constraint. New modules should reuse the
existing scheduler where possible; optional features must not start extra
workers or services when disabled. Check resident memory and thread counts
with the same configuration before and after changes.

## Status

Current features:

- Wayland layer-shell bar via `smithay-client-toolkit`
- shared-memory CPU rendering
- Pango/Cairo text rendering by default, with an optional `cosmic-text` backend
- strict TOML config parsing and validation
- `clock`, `cpu`, `memory`, `network`, `mango-workspaces`, `foreign-toplevel`,
  `pipewire`, `pulse`, `battery`, `mpris`, and `script` modules
- left / center / right layout groups
- module click, wheel, hover and leave actions with tag-based command substitution
- module-wide styling and segments for separately colored icons and text
- opt-in config watching with validation before restart

Current limits:

- no tray
- no plugin ABI yet
- no full yambar YAML compatibility
- no general yambar `content` / `map` / `conditions` interpreter

## Build

Install Rust stable and the native Cairo, Pango, Wayland and XKB development
libraries. On Debian/Ubuntu:

```sh
sudo apt-get install pkg-config libcairo2-dev libpango1.0-dev libwayland-dev libxkbcommon-dev
cargo build --release --locked
```

At runtime, Mango workspaces use `mmsg`, PipeWire uses `wpctl`, PulseAudio
uses `pactl`, and MPRIS uses `playerctl`. Only install the tools needed
by your configured modules.

Run the tests without a Wayland session (install `fonts-dejavu-core` for the
rendering tests):

```sh
cargo test --locked
```

## Run

Default config path:

```sh
~/.config/rs-yambar/config.toml
```

Run with the default config:

```sh
./target/release/rs-yambar
```

Run with an explicit config:

```sh
./target/release/rs-yambar -c examples/mango.toml
```

Run the 28px yambar-style example with Mango workspaces, a window title, and five status modules:

```sh
./target/release/rs-yambar -c examples/current-yambar.toml
```

Adjust the output name and workspace click command for your compositor.

During config editing, you can opt in to watching the config file:

```sh
./target/release/rs-yambar --watch -c examples/current-yambar.toml
```

The supervisor polls config file metadata every 500 ms, including detection
of atomic saves. When metadata changes, it reads and validates the file.
If its contents differ from the active config and validate, the supervisor
stops the old bar and starts a fresh child using the exact validated snapshot.
After startup, invalid or missing configs leave the current bar running;
unchanged contents do not restart it. Reloading may briefly interrupt the
display. The supervisor also stops the old bar's module subprocesses, while
user-launched pointer action commands run in separate process groups and
can survive the restart.

Regular runs without `--watch` have no config watcher or supervisor process.

## CLI

```sh
rs-yambar [-c <path>] [--validate] [--watch] [--print-example-config]
```

Options:

- `-c, --config <path>`: config path
- `--validate`: validate config and exit
- `--watch`: restart the bar when a changed config validates
- `--print-example-config`: print a minimal example config
- `-h, --help`: print help
- `-V, --version`: print version

## Config

Top-level sections:

- `[bar]`: bar appearance and font settings
- `[[left]]`, `[[center]]`, `[[right]]`: modules in each group

### `[bar]`

- `height`: bar height in pixels
- `position`: `top` or `bottom`
- `layer`: `overlay`, `top`, `bottom`, or `background`
- `background`: `#rrggbbaa`
- `foreground`: `#rrggbbaa`
- `font`: font stack
- `spacing`: spacing between items
- `margin`: outer horizontal margin

Font stack format:

```toml
font = ["Liberation Sans:size=12", "Symbols Nerd Font:size=12"]
```

The first entry sets the primary font family and size.
Later entries are used as fallback families.

Validation rules:

- `bar.height` must be greater than zero
- every `interval_ms` used by polling modules must be greater than zero
- `script.command` must contain at least one argument
- `style.padding` must be between 0 and 16384 pixels; `style.radius` must be finite and non-negative

### Template syntax

Templates are used in module `format` strings and pointer action commands.

- `{name}` inserts a tag value
- `{value:.0}` formats numeric values with precision
- missing tags render as empty strings

### Pointer actions

Pointer actions are shell snippets. `rs-yambar` substitutes module tags before
launching `/bin/sh -c ...`. Tag values are substituted as raw text; avoid
interpolating untrusted text such as window titles into shell commands.

All modules accept `on_click`, `on_hover`, and
`on_leave` (snake_case). For example, with your own popup helper:

```toml
[[right]]
type = "clock"
format = "{time}"
[right.style]
on_hover = "my-popup show"
on_leave = "my-popup hide"
```

Hover runs once when the pointer enters a module. Moving within the module,
including across its segments, does not repeat the action. Leave runs when
the pointer exits the module, moves into a gap, or leaves the bar. When moving
directly between modules, the old module's leave command is launched before
the new module's hover command. Layout changes under a stationary pointer
also update the hovered module.

These actions use existing Wayland pointer events and layout updates, without
a separate polling loop or thread. Commands are only launched on configured
actions; leave and hover commands are asynchronous, so launch order does not
guarantee completion order.

PipeWire also supports its `actions` table with kebab-case keys: `left`,
`wheel-up`, `wheel-down`, `on-hover`, and `on-leave`. Style actions override
the corresponding PipeWire action when set, so using only `[right.style]`
preserves the default PipeWire click and wheel commands. If you supply a
custom `actions` table, include any click and wheel commands you want to keep.
PulseAudio retains its legacy `on_click` and `foreground` fields; their
corresponding style values override them when set.
For Mango workspaces, `style.on_click` overrides the legacy top-level
`on_click`. Each workspace item has its own pointer actions, and
`on_click`, `on_hover`, and `on_leave` all substitute `{index}` and
`{output}`. Other modules apply actions to the entire module.

### Style fields

All modules accept an optional `style` table. Most
also accept `segments` for separately styled portions of the module.

- `foreground`: default text color for the module
- `background`: module background color
- `padding`: horizontal padding in pixels, applied once to each end of the module
- `radius`: radius in pixels for the module's background corners
- `underline`: underline color
- `on_click`, `on_hover`, `on_leave`: pointer commands

Segments inherit the module's colors unless a segment overrides them. Padding
and corner radius apply to the entire visible module, not to each segment.
Padding is included in the module's clickable and hoverable area.

Use `style.hover` for native visual feedback without running any command:

```toml
[[right]]
type = "clock"
style = { hover = { background = "#504945ff", underline = "#fabd2fff" } }
```

The optional `foreground`, `background` and `underline` colors override the
corresponding colors across the hovered module, including its segments.
Use `lighten = 12` instead of a fixed background to mix the current background
12% toward white (0–100), preserving alpha. If no module background is set,
the bar background is used. This follows palette changes and also works with
`style.hover_active`; explicit background colors, if present, are lightened
instead. Foreground and underline remain unchanged unless explicitly overridden.
The original colors return on leave; module geometry never changes.
Visual hover uses the existing pointer events and only requests a redraw
when crossing a styled module boundary, with no additional workers.
For Mango workspaces, padding and corner radius apply to each workspace
item. Dynamic workspace foreground, background, and underline colors
take precedence over style defaults; the existing workspace geometry
fields still apply. Use `style.hover_active` to override `style.hover` for
an active Mango tag; if omitted, the normal hover style is used. It follows
workspace updates even while the pointer remains stationary.

Style and segment example:

```toml
[[right]]
type = "clock"
format = "{date} {time}"
time_format = "%H:%M"
date_format = "%d.%m"

[right.style]
background = "#242636ff"
padding = 6
radius = 4

[[right.segments]]
format = " "
foreground = "#94a1e6ff"

[[right.segments]]
format = "{date} {time}"
```

## Modules

### `clock`

```toml
type = "clock"
format = "{time}"
time_format = "%H:%M"
date_format = "%d.%m"
utc = false
```

Tags:

- `time`
- `date`

### `cpu`

```toml
type = "cpu"
interval_ms = 1000
format = "CPU {usage:.0}%"
```

Tags:

- `usage`
- `cpu`

### `memory`

```toml
type = "memory"
interval_ms = 2000
format = "MEM {used_percent:.0}%"
```

Tags:

- `total`
- `available`
- `used`
- `used_percent`
- `used_mb`

### `network`

```toml
type = "network"
interface = "auto"
interval_ms = 1000
format = "{name} {rx_rate}/s {tx_rate}/s"
```

Tags:

- `name`
- `rx_bytes`
- `tx_bytes`
- `rx_rate`
- `tx_rate`

### `battery`

```toml
type = "battery"
device = "auto"
interval_ms = 30000
format = "{text}"
```

Reads Linux power-supply data from `/sys/class/power_supply` using the existing
polling scheduler. Use `device = "BAT0"` to select a specific battery; `auto`
selects the first readable, present system battery. No additional program is
required. If no suitable battery is present, the module's tags are empty.

Tags: `name`, `capacity`, `percent`, `status`, `charging`, and `text`.
Capacity and percent represent the charge percentage.

### `mpris`

```toml
type = "mpris"
player = "auto"
interval_ms = 2000
format = "{text}"
```

Uses one `playerctl metadata` request per poll to read the selected media
player. Install `playerctl` if you configure this module. Use a player name
such as `spotify` to select a particular player; `auto` uses playerctl's
default selection. Tags are empty when the player is unavailable.

Tags: `player`, `status`, `playing`, `artist`, `title`, `album`, and
`text` (artist and title).

Both modules use the existing polling scheduler only when configured.

### `mango-workspaces`

```toml
type = "mango-workspaces"
output = "DP-1"
tag_count = 9
labels = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX"]
interval_ms = 100
active_foreground = "#ffffffff"
active_background = "#94a1e6ff"
occupied_foreground = "#555555ff"
occupied_underline = "#94a1e6ff"
empty_foreground = "#7b81a3ff"
show_empty = true
on_click = "/home/me/.config/yambar/scripts/view-tag.sh {index} {output}"
```

This module renders one item per tag. Empty tags are shown when
`show_empty = true`. The workspace-specific `item_spacing`, `item_width`,
`underline_size`, and `underline_inset` fields can be combined with
`style.padding` and `style.radius`. A workspace's dynamic colors override
the style defaults where set.

For example, within a `[[left]]` Mango workspace module:

```toml
[left.style]
padding = 3
radius = 4
on_hover = "my-workspace-popup show {index} {output}"
on_leave = "my-workspace-popup hide {index} {output}"
```

All workspace pointer commands support these substitutions:

- `{index}`: 1-based tag index
- `{output}`: output name

If set, `style.on_click` overrides the module's top-level `on_click`.

### `pulse`

```toml
type = "pulse"
interval_ms = 1000
format = "{text}"
muted_text = "mute"
on_click = "pavucontrol"
foreground = "#888888ff"
```

Tags:

- `text`
- `sink_muted`
- `sink_percent`

### `pipewire`

```toml
type = "pipewire"
interval_ms = 1000
format = "{icon}{text}"
muted_text = "muted"
```

Default actions:

- left: `wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle`
- wheel up: `wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+`
- wheel down: `wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-`

Tags:

- `icon`
- `text`
- `muted`
- `linear_volume`

### `foreign-toplevel`

```toml
type = "foreign-toplevel"
interval_ms = 500
format = "{text}"
```

Tags:

- `icon`
- `title`
- `app_id`
- `app-id`
- `text`
- `activated`

### `script`

```toml
type = "script"
command = ["sh", "-c", "printf '{\"text\":\"hello\"}\\n'"]
mode = "poll"
protocol = "json-lines"
interval_ms = 5000
format = "{text}"
```

Modes:

- `poll`: run the script every `interval_ms`
- `continuous`: keep the process alive and stream updates

Protocols:

- `json-lines`: each line is a JSON object with string / number / bool fields
- `yambar`: `name|kind|value` transactions, separated by blank lines

`name` is an optional label for the module instance.

## Example configs

- `examples/config_small.toml`: small generic sample
- `examples/config.toml`: customized Mango layout and scripts
- `examples/current-yambar.toml`: 28px Mango layout with CPU, memory, network, volume and clock
- `examples/mango.toml`: workspace / clock / layout sample

Four standalone themes:

- `examples/theme-minimal.toml`: 23px monochrome, native modules only
- `examples/theme-pastel.toml`: 34px pastel workspace chips and rounded modules
- `examples/theme-terminal.toml`: 27px green terminal-style bottom bar
- `examples/theme-paper.toml`: 30px light editorial bar

The Mango themes default to `DP-1`; adjust `output` to your monitor.

For a manual regression check, use `examples/feature-test.toml`:

```sh
./target/release/rs-yambar --watch -c examples/feature-test.toml
```

In another terminal, inspect the harmless pointer-action log:

```sh
touch "$XDG_RUNTIME_DIR/rs-yambar-feature-test.log"
tail -f "$XDG_RUNTIME_DIR/rs-yambar-feature-test.log"
```

Move across A, B (including its two segments), an empty gap and the bar's
edge. Each boundary should produce one enter/leave action; clicking A logs
one click. Padding is part of the hit area. Test reload by changing `height`
in a copy of the config: valid edits restart the bar, invalid edits keep it
running. Battery and MPRIS text appears only when their data source is
available; MPRIS requires `playerctl`. The volume module retains its normal
click and wheel actions.

## Debugging

Useful env vars:

- `RS_YAMBAR_TEXT_BACKEND=cosmic`: use `cosmic-text` instead of the default Pango/Cairo text backend
- `RS_YAMBAR_DEBUG_CLICK=1`: log pointer and click events to stderr and `/tmp/rs-yambar.log`
- `WAYLAND_DEBUG=1`: print Wayland protocol traffic to stderr

If the bar exits with `Broken pipe`, check `/tmp/rs-yambar.log` and, if needed,
run with `WAYLAND_DEBUG=1` to see the compositor-side protocol error.

## Notes

- The default config path is `~/.config/rs-yambar/config.toml`
- `font` uses the first entry as the primary font and the rest as fallback families
