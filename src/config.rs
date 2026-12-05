use std::{fs, path::Path};

use serde::Deserialize;

use crate::error::{BarError, Result};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub bar: BarConfig,
    #[serde(default)]
    pub left: Vec<ModuleConfig>,
    #[serde(default)]
    pub center: Vec<ModuleConfig>,
    #[serde(default)]
    pub right: Vec<ModuleConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BarConfig {
    pub height: u32,
    pub position: Position,
    pub layer: Layer,
    pub background: Color,
    pub foreground: Color,
    #[serde(deserialize_with = "deserialize_font_stack")]
    pub font: Vec<String>,
    pub spacing: i32,
    pub left_spacing: Option<i32>,
    pub center_spacing: Option<i32>,
    pub right_spacing: Option<i32>,
    pub margin: i32,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    #[default]
    Top,
    Bottom,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    Overlay,
    Top,
    #[default]
    Bottom,
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ModuleConfig {
    Clock {
        #[serde(default = "default_clock_format")]
        format: String,
        #[serde(default = "default_time_format")]
        time_format: String,
        #[serde(default = "default_date_format")]
        date_format: String,
        #[serde(default)]
        utc: bool,
        #[serde(default)]
        style: StyleConfig,
        #[serde(default)]
        segments: Vec<SegmentConfig>,
    },
    Cpu {
        #[serde(default = "default_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_cpu_format")]
        format: String,
        #[serde(default)]
        style: StyleConfig,
        #[serde(default)]
        segments: Vec<SegmentConfig>,
    },
    Memory {
        #[serde(default = "default_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_memory_format")]
        format: String,
        #[serde(default)]
        style: StyleConfig,
        #[serde(default)]
        segments: Vec<SegmentConfig>,
    },
    Network {
        #[serde(default = "default_auto")]
        interface: String,
        #[serde(default = "default_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_network_format")]
        format: String,
        #[serde(default)]
        style: StyleConfig,
        #[serde(default)]
        segments: Vec<SegmentConfig>,
    },
    Battery {
        #[serde(default = "default_auto")]
        device: String,
        #[serde(default = "default_battery_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_text_format")]
        format: String,
        #[serde(default)]
        style: StyleConfig,
        #[serde(default)]
        segments: Vec<SegmentConfig>,
    },
    Mpris {
        #[serde(default = "default_auto")]
        player: String,
        #[serde(default = "default_mpris_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_text_format")]
        format: String,
        #[serde(default)]
        style: StyleConfig,
        #[serde(default)]
        segments: Vec<SegmentConfig>,
    },
    MangoWorkspaces {
        #[serde(default = "default_mango_output")]
        output: String,
        #[serde(default = "default_tag_count")]
        tag_count: usize,
        #[serde(default = "default_workspace_labels")]
        labels: Vec<String>,
        #[serde(default = "default_interval_ms")]
        interval_ms: u64,
        #[serde(default)]
        item_spacing: Option<i32>,
        #[serde(default)]
        item_width: Option<i32>,
        #[serde(default)]
        underline_size: Option<i32>,
        #[serde(default)]
        underline_inset: Option<i32>,
        #[serde(default = "default_active_color")]
        active_foreground: Color,
        #[serde(default)]
        active_background: Option<Color>,
        #[serde(default = "default_occupied_color")]
        occupied_foreground: Color,
        #[serde(default)]
        occupied_underline: Option<Color>,
        #[serde(default = "default_empty_color")]
        empty_foreground: Color,
        #[serde(default)]
        show_empty: bool,
        #[serde(default = "default_view_tag_command")]
        on_click: String,
        #[serde(default)]
        style: StyleConfig,
    },
    Pulse {
        #[serde(default = "default_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_pulse_format")]
        format: String,
        #[serde(default = "default_mute_text")]
        muted_text: String,
        #[serde(default = "default_pulse_click")]
        on_click: String,
        #[serde(default = "default_dim_color")]
        foreground: Color,
        #[serde(default)]
        style: StyleConfig,
    },
    Pipewire {
        #[serde(default = "default_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_pipewire_format")]
        format: String,
        #[serde(default = "default_mute_text")]
        muted_text: String,
        #[serde(default = "default_pipewire_actions")]
        actions: PointerActionsConfig,
        #[serde(default)]
        style: StyleConfig,
        #[serde(default)]
        segments: Vec<SegmentConfig>,
    },
    ForeignToplevel {
        #[serde(default = "default_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_foreign_toplevel_format")]
        format: String,
        #[serde(default)]
        hide_after_ms: u64,
        #[serde(default)]
        fade_ms: u64,
        #[serde(default)]
        style: StyleConfig,
        #[serde(default)]
        segments: Vec<SegmentConfig>,
    },
    Script {
        name: Option<String>,
        command: Vec<String>,
        #[serde(default)]
        protocol: ScriptProtocol,
        #[serde(default = "default_script_mode")]
        mode: ScriptMode,
        #[serde(default = "default_script_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_text_format")]
        format: String,
        #[serde(default)]
        style: StyleConfig,
        #[serde(default)]
        segments: Vec<SegmentConfig>,
    },
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScriptMode {
    Poll,
    Continuous,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ScriptProtocol {
    #[default]
    JsonLines,
    Yambar,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StyleConfig {
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    pub padding: Option<i32>,
    pub radius: Option<f32>,
    pub underline: Option<Color>,
    pub on_click: Option<String>,
    pub on_hover: Option<String>,
    pub on_leave: Option<String>,
    pub hover: HoverStyle,
    pub hover_active: Option<HoverStyle>,
}

/// Visual overrides only: hovering never changes module geometry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HoverStyle {
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    pub underline: Option<Color>,
    pub lighten: u8,
}

impl HoverStyle {
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct PointerActionsConfig {
    pub left: Option<String>,
    pub wheel_up: Option<String>,
    pub wheel_down: Option<String>,
    pub on_hover: Option<String>,
    pub on_leave: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct SegmentConfig {
    pub format: String,
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    pub underline: Option<Color>,
    pub max_chars: Option<usize>,
    pub width: Option<i32>,
    pub scale_x: Option<f32>,
    pub underline_size: Option<i32>,
    pub underline_inset: Option<i32>,
    pub actions: PointerActionsConfig,
}

impl Default for SegmentConfig {
    fn default() -> Self {
        Self {
            format: default_text_format(),
            foreground: None,
            background: None,
            underline: None,
            max_chars: None,
            width: None,
            scale_x: None,
            underline_size: None,
            underline_inset: None,
            actions: PointerActionsConfig::default(),
        }
    }
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            height: 26,
            position: Position::Top,
            layer: Layer::Bottom,
            background: Color::parse("#14161acc").expect("static color is valid"),
            foreground: Color::parse("#f2f2f2ff").expect("static color is valid"),
            font: vec![
                "sans-serif:size=12".to_string(),
                "Symbols Nerd Font:size=12".to_string(),
            ],
            spacing: 6,
            left_spacing: None,
            center_spacing: None,
            right_spacing: None,
            margin: 8,
        }
    }
}

impl ModuleConfig {
    pub fn style(&self) -> &StyleConfig {
        match self {
            Self::Clock { style, .. }
            | Self::Cpu { style, .. }
            | Self::Memory { style, .. }
            | Self::Network { style, .. }
            | Self::Battery { style, .. }
            | Self::Mpris { style, .. }
            | Self::Pulse { style, .. }
            | Self::Pipewire { style, .. }
            | Self::ForeignToplevel { style, .. }
            | Self::Script { style, .. }
            | Self::MangoWorkspaces { style, .. } => style,
        }
    }
}

impl Config {
    pub fn from_path(path: &Path) -> Result<Self> {
        let source = fs::read_to_string(path)
            .map_err(|err| BarError::Config(format!("failed to read {}: {err}", path.display())))?;
        Self::from_toml_str(&source)
    }

    pub fn from_toml_str(source: &str) -> Result<Self> {
        let config: Self =
            toml::from_str(source).map_err(|err| BarError::Config(err.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<()> {
        if self.bar.height == 0 {
            return Err(BarError::Config(
                "bar.height must be greater than zero".to_string(),
            ));
        }
        for module in self.left.iter().chain(&self.center).chain(&self.right) {
            let style = module.style();
            if style.hover.lighten > 100
                || style.hover_active.is_some_and(|hover| hover.lighten > 100)
            {
                return Err(BarError::Config(
                    "hover.lighten must be between 0 and 100".into(),
                ));
            }
            if style.hover_active.is_some()
                && !matches!(module, ModuleConfig::MangoWorkspaces { .. })
            {
                return Err(BarError::Config(
                    "style.hover_active is only supported by mango-workspaces".into(),
                ));
            }
            if style
                .padding
                .is_some_and(|padding| !(0..=16_384).contains(&padding))
            {
                return Err(BarError::Config(
                    "style.padding must be between 0 and 16384".into(),
                ));
            }
            if style
                .radius
                .is_some_and(|radius| !radius.is_finite() || radius < 0.0)
            {
                return Err(BarError::Config(
                    "style.radius must be finite and non-negative".into(),
                ));
            }
            match module {
                ModuleConfig::Script { command, .. } if command.is_empty() => {
                    return Err(BarError::Config(
                        "script.command must contain at least one argument".to_string(),
                    ));
                }
                ModuleConfig::Cpu { interval_ms, .. }
                | ModuleConfig::Memory { interval_ms, .. }
                | ModuleConfig::Network { interval_ms, .. }
                | ModuleConfig::Battery { interval_ms, .. }
                | ModuleConfig::Mpris { interval_ms, .. }
                | ModuleConfig::MangoWorkspaces { interval_ms, .. }
                | ModuleConfig::Pulse { interval_ms, .. }
                | ModuleConfig::Pipewire { interval_ms, .. }
                | ModuleConfig::ForeignToplevel { interval_ms, .. }
                    if *interval_ms == 0 =>
                {
                    return Err(BarError::Config(
                        "module interval_ms must be greater than zero".to_string(),
                    ));
                }
                ModuleConfig::Script {
                    interval_ms,
                    mode: ScriptMode::Poll,
                    ..
                } if *interval_ms == 0 => {
                    return Err(BarError::Config(
                        "polled script interval_ms must be greater than zero".to_string(),
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl Color {
    pub fn parse(input: &str) -> Result<Self> {
        let hex = input.strip_prefix('#').unwrap_or(input);
        if hex.len() != 8 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(BarError::Config(format!(
                "invalid color '{input}', expected #rrggbbaa"
            )));
        }
        let byte = |range: std::ops::Range<usize>| {
            u8::from_str_radix(&hex[range], 16).map_err(|err| BarError::Config(err.to_string()))
        };
        Ok(Self {
            r: byte(0..2)?,
            g: byte(2..4)?,
            b: byte(4..6)?,
            a: byte(6..8)?,
        })
    }

    /// Mix toward white by a percentage, preserving alpha.
    pub fn lighten(self, percent: u8) -> Self {
        let percent = u16::from(percent.min(100));
        let channel = |value: u8| {
            let value = u16::from(value);
            (value + ((255 - value) * percent + 50) / 100) as u8
        };
        Self {
            r: channel(self.r),
            g: channel(self.g),
            b: channel(self.b),
            ..self
        }
    }

    pub fn to_argb_u32(self) -> u32 {
        ((self.a as u32) << 24) | ((self.r as u32) << 16) | ((self.g as u32) << 8) | self.b as u32
    }

    pub fn with_alpha_factor(self, factor: f32) -> Self {
        let factor = factor.clamp(0.0, 1.0);
        Self {
            a: ((self.a as f32) * factor).round().clamp(0.0, 255.0) as u8,
            ..self
        }
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Color::parse(&value).map_err(serde::de::Error::custom)
    }
}

fn deserialize_font_stack<'de, D>(deserializer: D) -> std::result::Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum FontStack {
        One(String),
        Many(Vec<String>),
    }

    Ok(match FontStack::deserialize(deserializer)? {
        FontStack::One(value) => split_font_stack(&value),
        FontStack::Many(values) => values,
    })
}

fn split_font_stack(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn example_config() -> &'static str {
    r##"[bar]
height = 26
position = "top"
layer = "bottom"
background = "#14161acc"
foreground = "#f2f2f2ff"
font = ["sans-serif:size=12", "Symbols Nerd Font:size=12"]
spacing = 6
margin = 8

[[left]]
type = "script"
name = "hello"
command = ["sh", "-c", "printf '{\"text\":\"hello\"}\\n'"]
mode = "poll"
protocol = "json-lines"
interval_ms = 5000
format = "{text}"

[[right]]
type = "cpu"
interval_ms = 1000
format = "CPU {usage:.0}%"

[[right]]
type = "memory"
interval_ms = 2000
format = "MEM {used_percent:.0}%"

[[right]]
type = "network"
interface = "auto"
interval_ms = 1000
format = "{name} {rx_rate}/s {tx_rate}/s"

[[right]]
type = "clock"
format = "{time}"
time_format = "%H:%M"
"##
}

fn default_clock_format() -> String {
    "{time}".to_string()
}
fn default_time_format() -> String {
    "%H:%M".to_string()
}
fn default_date_format() -> String {
    "%d.%m".to_string()
}
fn default_interval_ms() -> u64 {
    1000
}
fn default_battery_interval_ms() -> u64 {
    30_000
}
fn default_mpris_interval_ms() -> u64 {
    2_000
}
fn default_script_interval_ms() -> u64 {
    5000
}
fn default_cpu_format() -> String {
    "CPU {usage:.0}%".to_string()
}
fn default_memory_format() -> String {
    "MEM {used_percent:.0}%".to_string()
}
fn default_network_format() -> String {
    "{name} {rx_rate}/s {tx_rate}/s".to_string()
}
fn default_text_format() -> String {
    "{text}".to_string()
}
fn default_auto() -> String {
    "auto".to_string()
}
fn default_mango_output() -> String {
    "DP-1".to_string()
}
fn default_tag_count() -> usize {
    9
}
fn default_workspace_labels() -> Vec<String> {
    ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX"]
        .into_iter()
        .map(str::to_string)
        .collect()
}
fn default_active_color() -> Color {
    Color::parse("#ffffffff").expect("static color is valid")
}
fn default_occupied_color() -> Color {
    Color::parse("#555555ff").expect("static color is valid")
}
fn default_empty_color() -> Color {
    Color::parse("#00000000").expect("static color is valid")
}
fn default_view_tag_command() -> String {
    "/home/trqwenyy/.config/yambar/scripts/view-tag.sh {index} {output}".to_string()
}
fn default_pulse_format() -> String {
    "{text}".to_string()
}
fn default_pipewire_format() -> String {
    "{icon}{text}".to_string()
}
fn default_foreign_toplevel_format() -> String {
    "{text}".to_string()
}
fn default_mute_text() -> String {
    "mute".to_string()
}
fn default_pulse_click() -> String {
    "pavucontrol".to_string()
}
fn default_dim_color() -> Color {
    Color::parse("#888888ff").expect("static color is valid")
}
fn default_script_mode() -> ScriptMode {
    ScriptMode::Poll
}
fn default_pipewire_actions() -> PointerActionsConfig {
    PointerActionsConfig {
        left: Some("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle".to_string()),
        wheel_up: Some("wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+".to_string()),
        wheel_down: Some("wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-".to_string()),
        on_hover: None,
        on_leave: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_example_config() {
        let config = Config::from_toml_str(example_config()).unwrap();
        assert_eq!(config.bar.height, 26);
        assert_eq!(config.left.len(), 1);
        assert_eq!(config.right.len(), 4);
    }

    #[test]
    fn rejects_empty_script_command() {
        let err = Config::from_toml_str(
            r#"[[left]]
type = "script"
command = []
"#,
        )
        .unwrap_err();
        assert!(err.to_string().contains("script.command"));
    }

    #[test]
    fn rejects_unknown_top_level_field() {
        let err = Config::from_toml_str("unexpected = true\n").unwrap_err();
        assert!(err.to_string().contains("unknown field"));
    }

    #[test]
    fn relative_hover_lightens_rgb_and_preserves_alpha() {
        let base = Color::parse("#28282880").unwrap();
        assert_eq!(base.lighten(12), Color::parse("#42424280").unwrap());
        assert_eq!(
            Color::parse("#fabd2fff").unwrap().lighten(18),
            Color::parse("#fbc954ff").unwrap()
        );
        assert_eq!(base.lighten(0), base);
        assert_eq!(base.lighten(100), Color::parse("#ffffff80").unwrap());
        assert!(Config::from_toml_str(
            "[[right]]\ntype = \"clock\"\nstyle = { hover = { lighten = 101 } }\n"
        )
        .is_err());
    }

    #[test]
    fn parses_rgba_color() {
        assert_eq!(
            Color::parse("#11223344").unwrap(),
            Color {
                r: 0x11,
                g: 0x22,
                b: 0x33,
                a: 0x44
            }
        );
    }

    #[test]
    fn parses_module_segments() {
        let config = Config::from_toml_str(
            r##"[[right]]
type = "clock"
format = "{time}"

[[right.segments]]
format = " "
foreground = "#94a1e6ff"

[[right.segments]]
format = "{date} {time}"
max-chars = 12
"##,
        )
        .unwrap();
        let ModuleConfig::Clock { segments, .. } = &config.right[0] else {
            panic!("expected clock module");
        };
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[1].max_chars, Some(12));
    }

    #[test]
    fn parses_segment_scale_x() {
        let config = Config::from_toml_str(
            r##"
[[center]]
type = "foreign-toplevel"

[[center.segments]]
format = "{text}"
scale-x = 0.88
"##,
        )
        .unwrap();

        let ModuleConfig::ForeignToplevel { segments, .. } = &config.center[0] else {
            panic!("expected foreign-toplevel module");
        };
        assert_eq!(segments[0].scale_x, Some(0.88));
    }

    #[test]
    fn parses_new_modules_with_conservative_defaults() {
        let config = Config::from_toml_str(
            r#"[[right]]
type = "battery"
[[right]]
type = "mpris"
"#,
        )
        .unwrap();
        assert!(
            matches!(&config.right[0], ModuleConfig::Battery { device, interval_ms: 30_000, .. } if device == "auto")
        );
        assert!(
            matches!(&config.right[1], ModuleConfig::Mpris { player, interval_ms: 2_000, .. } if player == "auto")
        );
        for kind in ["battery", "mpris"] {
            assert!(Config::from_toml_str(&format!(
                "[[right]]\ntype = \"{kind}\"\ninterval_ms = 0\n"
            ))
            .is_err());
        }
    }

    #[test]
    fn rejects_invalid_style_geometry() {
        for value in [
            "padding = -1",
            "padding = 16385",
            "radius = -1.0",
            "radius = nan",
        ] {
            let source = format!("[[right]]\ntype = \"clock\"\n[right.style]\n{value}\n");
            assert!(Config::from_toml_str(&source).is_err(), "{value}");
        }
    }

    #[test]
    fn parses_current_yambar_example_config() {
        let config =
            Config::from_toml_str(include_str!("../examples/current-yambar.toml")).unwrap();
        assert_eq!(config.bar.height, 28);
        assert_eq!(config.left.len(), 1);
        assert_eq!(config.center.len(), 1);
        assert_eq!(config.right.len(), 5);
    }

    #[test]
    fn parses_group_spacing() {
        let config = Config::from_toml_str(
            r#"[bar]
spacing = 6
left_spacing = 1
center_spacing = 2
right_spacing = 3
"#,
        )
        .unwrap();
        assert_eq!(config.bar.left_spacing, Some(1));
        assert_eq!(config.bar.center_spacing, Some(2));
        assert_eq!(config.bar.right_spacing, Some(3));
    }

    #[test]
    fn parses_yambar_style_font_string() {
        let config = Config::from_toml_str(
            r#"[bar]
font = "JetBrainsMono Nerd Font:pixelsize=13, Symbols Nerd Font:pixelsize=13"
"#,
        )
        .unwrap();
        assert_eq!(
            config.bar.font,
            vec![
                "JetBrainsMono Nerd Font:pixelsize=13".to_string(),
                "Symbols Nerd Font:pixelsize=13".to_string()
            ]
        );
    }

    #[test]
    fn parses_mango_workspace_geometry() {
        let config = Config::from_toml_str(
            r#"[[left]]
type = "mango-workspaces"
item_spacing = 1
item_width = 24
underline_size = 2
underline_inset = 3
"#,
        )
        .unwrap();
        let ModuleConfig::MangoWorkspaces {
            item_spacing,
            item_width,
            underline_size,
            underline_inset,
            ..
        } = &config.left[0]
        else {
            panic!("expected mango-workspaces");
        };
        assert_eq!(*item_spacing, Some(1));
        assert_eq!(*item_width, Some(24));
        assert_eq!(*underline_size, Some(2));
        assert_eq!(*underline_inset, Some(3));
    }

    #[test]
    fn parses_foreign_toplevel_fade_settings() {
        let config = Config::from_toml_str(
            r#"[[center]]
type = "foreign-toplevel"
hide_after_ms = 7000
fade_ms = 600
"#,
        )
        .unwrap();
        let ModuleConfig::ForeignToplevel {
            hide_after_ms,
            fade_ms,
            ..
        } = &config.center[0]
        else {
            panic!("expected foreign-toplevel");
        };
        assert_eq!(*hide_after_ms, 7000);
        assert_eq!(*fade_ms, 600);
    }
}
