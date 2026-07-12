# rs-yambar

<img width="1915" height="38" alt="image" src="https://github.com/user-attachments/assets/2479a492-a8c5-4ff6-a195-9127a2089b4f" />
<img width="616" height="84" alt="image" src="https://github.com/user-attachments/assets/0d79a77e-9125-4003-970b-a2e27a3392a1" />

`rs-yambar` is a lightweight configurable Wayland status bar written in Rust.
It takes inspiration from yambar, but uses a stricter TOML config and a smaller
Rust codebase.

## Status

Current features:

- Wayland layer-shell bar via `smithay-client-toolkit`
- shared-memory CPU rendering
- `cosmic-text` text shaping and glyph rasterization
- strict TOML config parsing and validation
- `clock`, `cpu`, `memory`, `network`, `mango-workspaces`, `foreign-toplevel`,
  `pipewire`, `pulse`, and `script` modules
- left / center / right layout groups
- clickable modules with tag-based command substitution and wheel actions
- segment-based module rendering for separately colored icons and text

Current limits:

- no tray
- no battery / MPRIS / plugin ABI yet
- no full yambar YAML compatibility
- no general yambar `content` / `map` / `conditions` interpreter
- `style` and segment fields render foreground, background, and underline; radius is
  parsed for config compatibility but is not rendered yet

## Build

```sh
cargo build --release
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

Run the config that mirrors the current yambar setup:

```sh
./target/release/rs-yambar -c examples/current-yambar.toml
```

## CLI

```sh
rs-yambar [-c <path>] [--validate] [--print-example-config]
```

Options:

- `-c, --config <path>`: config path
- `--validate`: validate config and exit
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

### Template syntax

Templates are used in module `format` strings and click commands.

- `{name}` inserts a tag value
- `{value:.0}` formats numeric values with precision
- missing tags render as empty strings

### Click commands

Click commands are shell snippets.
`rs-yambar` substitutes tags before launching `/bin/sh -c ...`.

Examples:

- `"{name} {usage:.0}%"`
- `"/home/me/bin/view-tag.sh {index} {output}"`

### Style fields

Most modules accept an optional `style` table and/or `segments`.

Recognized keys:

- `foreground`
- `background`
- `padding`
- `radius`
- `underline`
- `on_click`

Rendering uses `foreground`, `background`, `underline`, and click actions.
`radius` is parsed and kept for compatibility, but is not applied yet.

Segment example:

```toml
[[right]]
type = "clock"
format = "{date} {time}"
time_format = "%H:%M"
date_format = "%d.%m"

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

This module renders one item per tag.
Only non-empty tags are shown.

Click substitution:

- `{index}`: 1-based tag index
- `{output}`: output name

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

- `examples/config.toml`: small generic sample
- `examples/mango.toml`: current workspace / clock / layout setup

## Debugging

Useful env vars:

- `RS_YAMBAR_TEXT_BACKEND=pango`: use the Pango/Cairo text backend instead of `cosmic-text`
- `RS_YAMBAR_DEBUG_CLICK=1`: log pointer and click events to stderr and `/tmp/rs-yambar.log`
- `WAYLAND_DEBUG=1`: print Wayland protocol traffic to stderr

If the bar exits with `Broken pipe`, check `/tmp/rs-yambar.log` and, if needed,
run with `WAYLAND_DEBUG=1` to see the compositor-side protocol error.

## Notes

- The default config path is `~/.config/rs-yambar/config.toml`
- `font` uses the first entry as the primary font and the rest as fallback families
- `style.background`, `style.padding`, `style.radius`, and `style.underline` are parsed but not rendered yet
