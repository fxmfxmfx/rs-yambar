use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use crate::{
    config::{
        Color, HoverStyle, ModuleConfig, PointerActionsConfig, ScriptMode, ScriptProtocol,
        SegmentConfig,
    },
    template::Template,
};

use serde_json::Value;

pub mod battery;
pub mod mpris;
pub mod procfs;
pub mod script;

pub type TagMap = HashMap<String, TagValue>;

#[derive(Debug, Clone, PartialEq)]
pub enum TagValue {
    String(String),
    Number(f64),
    Bool(bool),
}

#[derive(Debug, Clone)]
pub struct ModuleUpdate {
    pub id: usize,
    pub tags: TagMap,
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    pub underline: Option<Color>,
    pub clear_background: bool,
    pub clear_underline: bool,
    pub workspace_active: bool,
}

#[derive(Debug, Clone)]
pub struct RenderModule {
    pub id: usize,
    pub segments: Vec<RenderSegment>,
    pub tags: TagMap,
    pub actions: PointerActionsConfig,
    pub is_foreign_toplevel: bool,
    pub spacing_after: Option<i32>,
    pub alpha: f32,
    pub background: Option<Color>,
    pub underline: Option<Color>,
    pub padding: Option<i32>,
    pub radius: Option<f32>,
    pub hover: HoverStyle,
    pub hover_active: Option<HoverStyle>,
    pub workspace_active: bool,
}

impl RenderModule {
    pub fn hover_style(&self) -> HoverStyle {
        if self.workspace_active {
            self.hover_active.unwrap_or(self.hover)
        } else {
            self.hover
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderSegment {
    pub template: Template,
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    pub underline: Option<Color>,
    pub max_chars: Option<usize>,
    pub width: Option<i32>,
    pub scale_x: Option<f32>,
    pub underline_size: Option<i32>,
    pub underline_inset: Option<i32>,
}

pub struct ModuleRuntime {
    pub modules: Vec<RenderModule>,
    pub receiver: Receiver<ModuleUpdate>,
}

pub struct ModuleGroups {
    pub left: Vec<RenderModule>,
    pub center: Vec<RenderModule>,
    pub right: Vec<RenderModule>,
    pub receiver: Receiver<ModuleUpdate>,
}

impl ModuleRuntime {
    pub fn start(configs: &[ModuleConfig]) -> Self {
        Self::start_with_offset(configs, 0)
    }

    pub fn start_with_offset(configs: &[ModuleConfig], offset: usize) -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut jobs = Vec::new();
        let (modules, _) = build_section(configs, offset, &mut jobs);
        spawn_modules(jobs, sender);
        Self { modules, receiver }
    }

    pub fn apply_update(&mut self, update: ModuleUpdate) {
        if let Some(module) = self
            .modules
            .iter_mut()
            .find(|module| module.id == update.id)
        {
            module.tags = update.tags;
            module.workspace_active = update.workspace_active;
            if let Some(foreground) = update.foreground {
                if let Some(segment) = module.segments.first_mut() {
                    segment.foreground = Some(foreground);
                }
            }
            if let Some(background) = update.background {
                if let Some(segment) = module.segments.first_mut() {
                    segment.background = Some(background);
                }
            } else if update.clear_background {
                if let Some(segment) = module.segments.first_mut() {
                    segment.background = None;
                }
            }
            if let Some(underline) = update.underline {
                if let Some(segment) = module.segments.first_mut() {
                    segment.underline = Some(underline);
                }
            } else if update.clear_underline {
                if let Some(segment) = module.segments.first_mut() {
                    segment.underline = None;
                }
            }
        }
    }

    pub fn apply_foreign_toplevel_tags(&mut self, tags: TagMap) {
        for module in &mut self.modules {
            if module.is_foreign_toplevel {
                module.tags = tags.clone();
            }
        }
    }

    pub fn apply_foreign_toplevel_alpha(&mut self, alpha: f32) -> bool {
        let alpha = alpha.clamp(0.0, 1.0);
        let mut changed = false;
        for module in &mut self.modules {
            if module.is_foreign_toplevel && (module.alpha - alpha).abs() > 0.01 {
                module.alpha = alpha;
                changed = true;
            }
        }
        changed
    }
}

impl ModuleGroups {
    pub fn hover_style(&self, id: usize) -> Option<HoverStyle> {
        self.left
            .iter()
            .chain(&self.center)
            .chain(&self.right)
            .find(|module| module.id == id)
            .map(RenderModule::hover_style)
            .filter(|style| !style.is_empty())
    }

    pub fn start(left: &[ModuleConfig], center: &[ModuleConfig], right: &[ModuleConfig]) -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut jobs = Vec::new();

        let (left_modules, next_id) = build_section(left, 0, &mut jobs);
        let (center_modules, next_id) = build_section(center, next_id, &mut jobs);
        let (right_modules, _) = build_section(right, next_id, &mut jobs);
        spawn_modules(jobs, sender);

        Self {
            left: left_modules,
            center: center_modules,
            right: right_modules,
            receiver,
        }
    }

    pub fn apply_update(&mut self, update: ModuleUpdate) {
        for module in self
            .left
            .iter_mut()
            .chain(&mut self.center)
            .chain(&mut self.right)
        {
            if module.id == update.id {
                module.tags = update.tags;
                module.workspace_active = update.workspace_active;
                if let Some(foreground) = update.foreground {
                    if let Some(segment) = module.segments.first_mut() {
                        segment.foreground = Some(foreground);
                    }
                }
                if let Some(background) = update.background {
                    if let Some(segment) = module.segments.first_mut() {
                        segment.background = Some(background);
                    }
                } else if update.clear_background {
                    if let Some(segment) = module.segments.first_mut() {
                        segment.background = None;
                    }
                }
                if let Some(underline) = update.underline {
                    if let Some(segment) = module.segments.first_mut() {
                        segment.underline = Some(underline);
                    }
                } else if update.clear_underline {
                    if let Some(segment) = module.segments.first_mut() {
                        segment.underline = None;
                    }
                }
                return;
            }
        }
    }

    pub fn apply_foreign_toplevel_tags(&mut self, tags: TagMap) {
        for module in self
            .left
            .iter_mut()
            .chain(&mut self.center)
            .chain(&mut self.right)
        {
            if module.is_foreign_toplevel {
                module.tags = tags.clone();
            }
        }
    }

    pub fn apply_foreign_toplevel_alpha(&mut self, alpha: f32) -> bool {
        let alpha = alpha.clamp(0.0, 1.0);
        let mut changed = false;
        for module in self
            .left
            .iter_mut()
            .chain(&mut self.center)
            .chain(&mut self.right)
        {
            if module.is_foreign_toplevel && (module.alpha - alpha).abs() > 0.01 {
                module.alpha = alpha;
                changed = true;
            }
        }
        changed
    }
}

fn build_section(
    configs: &[ModuleConfig],
    mut next_id: usize,
    jobs: &mut Vec<(usize, ModuleConfig)>,
) -> (Vec<RenderModule>, usize) {
    let mut modules = Vec::new();
    for config in configs {
        match config {
            ModuleConfig::MangoWorkspaces {
                output,
                tag_count,
                on_click,
                item_spacing,
                item_width,
                underline_size,
                underline_inset,
                style,
                ..
            } => {
                let base_id = next_id;
                for index in 1..=*tag_count {
                    let expand = |command: &str| {
                        command
                            .replace("{index}", &index.to_string())
                            .replace("{output}", output)
                    };
                    modules.push(RenderModule {
                        id: next_id,
                        segments: vec![RenderSegment {
                            template: Template::parse("{text}").expect("static template is valid"),
                            foreground: None,
                            background: None,
                            underline: None,
                            max_chars: None,
                            width: *item_width,
                            scale_x: None,
                            underline_size: *underline_size,
                            underline_inset: *underline_inset,
                        }],
                        tags: TagMap::new(),
                        actions: PointerActionsConfig {
                            left: Some(expand(style.on_click.as_deref().unwrap_or(on_click))),
                            on_hover: style.on_hover.as_deref().map(expand),
                            on_leave: style.on_leave.as_deref().map(expand),
                            ..PointerActionsConfig::default()
                        },
                        is_foreign_toplevel: false,
                        spacing_after: *item_spacing,
                        alpha: 1.0,
                        background: style.background,
                        underline: style.underline,
                        padding: style.padding,
                        radius: style.radius,
                        hover: style.hover,
                        hover_active: style.hover_active,
                        workspace_active: false,
                    });
                    next_id += 1;
                }
                jobs.push((base_id, config.clone()));
            }
            _ => {
                let (format, actions, foreground, segments) = format_click_foreground(config);
                let style = config.style();
                modules.push(RenderModule {
                    id: next_id,
                    segments: render_segments(&format, foreground, &segments),
                    tags: TagMap::new(),
                    actions,
                    is_foreign_toplevel: matches!(config, ModuleConfig::ForeignToplevel { .. }),
                    spacing_after: None,
                    alpha: 1.0,
                    background: style.background,
                    underline: style.underline,
                    padding: style.padding,
                    radius: style.radius,
                    hover: style.hover,
                    hover_active: style.hover_active,
                    workspace_active: false,
                });
                jobs.push((next_id, config.clone()));
                next_id += 1;
            }
        }
    }
    (modules, next_id)
}

fn format_click_foreground(
    config: &ModuleConfig,
) -> (
    String,
    PointerActionsConfig,
    Option<Color>,
    Vec<SegmentConfig>,
) {
    match config {
        ModuleConfig::Clock {
            format,
            style,
            segments,
            ..
        }
        | ModuleConfig::Cpu {
            format,
            style,
            segments,
            ..
        }
        | ModuleConfig::Memory {
            format,
            style,
            segments,
            ..
        }
        | ModuleConfig::Battery {
            format,
            style,
            segments,
            ..
        }
        | ModuleConfig::Mpris {
            format,
            style,
            segments,
            ..
        }
        | ModuleConfig::ForeignToplevel {
            format,
            style,
            segments,
            ..
        }
        | ModuleConfig::Script {
            format,
            style,
            segments,
            ..
        }
        | ModuleConfig::Network {
            format,
            style,
            segments,
            ..
        } => (
            format.clone(),
            PointerActionsConfig {
                left: style.on_click.clone(),
                on_hover: style.on_hover.clone(),
                on_leave: style.on_leave.clone(),
                ..PointerActionsConfig::default()
            },
            style.foreground,
            segments.clone(),
        ),
        ModuleConfig::Pulse {
            format,
            on_click,
            foreground,
            style,
            ..
        } => (
            format.clone(),
            PointerActionsConfig {
                left: style.on_click.clone().or_else(|| Some(on_click.clone())),
                on_hover: style.on_hover.clone(),
                on_leave: style.on_leave.clone(),
                ..PointerActionsConfig::default()
            },
            style.foreground.or(Some(*foreground)),
            Vec::new(),
        ),
        ModuleConfig::Pipewire {
            format,
            actions,
            style,
            segments,
            ..
        } => {
            let mut actions = actions.clone();
            if style.on_click.is_some() {
                actions.left = style.on_click.clone();
            }
            if style.on_hover.is_some() {
                actions.on_hover = style.on_hover.clone();
            }
            if style.on_leave.is_some() {
                actions.on_leave = style.on_leave.clone();
            }
            (format.clone(), actions, style.foreground, segments.clone())
        }
        ModuleConfig::MangoWorkspaces { .. } => unreachable!("handled by build_section"),
    }
}

fn render_segments(
    format: &str,
    foreground: Option<Color>,
    segments: &[SegmentConfig],
) -> Vec<RenderSegment> {
    if segments.is_empty() {
        return vec![RenderSegment {
            template: Template::parse(format)
                .unwrap_or_else(|_| Template::parse("").expect("empty template")),
            foreground,
            background: None,
            underline: None,
            max_chars: None,
            width: None,
            scale_x: None,
            underline_size: None,
            underline_inset: None,
        }];
    }

    segments
        .iter()
        .map(|segment| RenderSegment {
            template: Template::parse(&segment.format)
                .unwrap_or_else(|_| Template::parse("").expect("empty template")),
            foreground: segment.foreground.or(foreground),
            background: segment.background,
            underline: segment.underline,
            max_chars: segment.max_chars,
            width: segment.width,
            scale_x: segment.scale_x,
            underline_size: segment.underline_size,
            underline_inset: segment.underline_inset,
        })
        .collect()
}

fn spawn_modules(
    configs: impl IntoIterator<Item = (usize, ModuleConfig)>,
    sender: Sender<ModuleUpdate>,
) {
    let mut jobs = Vec::new();
    for (id, config) in configs {
        match config {
            ModuleConfig::Clock {
                time_format,
                date_format,
                utc,
                ..
            } => jobs.push(PollJob::new(
                id,
                clock_interval(&time_format),
                PollKind::Clock {
                    time_format,
                    date_format,
                    utc,
                },
            )),
            ModuleConfig::Cpu { interval_ms, .. } => {
                jobs.push(PollJob::new(
                    id,
                    Duration::from_millis(interval_ms),
                    PollKind::Cpu {
                        previous: procfs::read_cpu_sample().ok(),
                    },
                ));
            }
            ModuleConfig::Memory { interval_ms, .. } => {
                jobs.push(PollJob::new(
                    id,
                    Duration::from_millis(interval_ms),
                    PollKind::Memory,
                ));
            }
            ModuleConfig::Network {
                interface,
                interval_ms,
                ..
            } => {
                let previous = procfs::read_network_sample(&interface).ok();
                jobs.push(PollJob::new(
                    id,
                    Duration::from_millis(interval_ms),
                    PollKind::Network {
                        interface,
                        previous,
                    },
                ));
            }
            ModuleConfig::Battery {
                device,
                interval_ms,
                ..
            } => {
                jobs.push(PollJob::new(
                    id,
                    Duration::from_millis(interval_ms),
                    PollKind::Battery { device },
                ));
            }
            ModuleConfig::Mpris {
                player,
                interval_ms,
                ..
            } => {
                jobs.push(PollJob::new(
                    id,
                    Duration::from_millis(interval_ms),
                    PollKind::Mpris { player },
                ));
            }
            ModuleConfig::MangoWorkspaces {
                output,
                tag_count,
                labels,
                interval_ms,
                active_foreground,
                active_background,
                occupied_foreground,
                occupied_underline,
                empty_foreground,
                show_empty,
                ..
            } => {
                let style = WorkspaceStyle {
                    active_foreground,
                    active_background,
                    occupied_foreground,
                    occupied_underline,
                    empty_foreground,
                    show_empty,
                };
                let sender = sender.clone();
                thread::spawn(move || {
                    run_mango_workspace_watcher(MangoWorkspaceWatch {
                        base_id: id,
                        output,
                        tag_count,
                        labels,
                        style,
                        fallback_interval: Duration::from_millis(interval_ms),
                        sender,
                    });
                });
            }
            ModuleConfig::Pulse {
                interval_ms,
                muted_text,
                ..
            } => {
                jobs.push(PollJob::new(
                    id,
                    Duration::from_millis(interval_ms),
                    PollKind::Pulse { muted_text },
                ));
            }
            ModuleConfig::Pipewire {
                interval_ms,
                muted_text,
                ..
            } => {
                jobs.push(PollJob::new(
                    id,
                    Duration::from_millis(interval_ms),
                    PollKind::Pipewire { muted_text },
                ));
            }
            ModuleConfig::ForeignToplevel { interval_ms, .. } => {
                jobs.push(PollJob::new(
                    id,
                    Duration::from_millis(interval_ms),
                    PollKind::ForeignToplevel,
                ));
            }
            ModuleConfig::Script {
                command,
                protocol,
                mode,
                interval_ms,
                ..
            } => match mode {
                ScriptMode::Poll => jobs.push(PollJob::new(
                    id,
                    Duration::from_millis(interval_ms),
                    PollKind::Script { command, protocol },
                )),
                ScriptMode::Continuous => {
                    let sender = sender.clone();
                    thread::spawn(move || script::run_continuous(id, command, protocol, sender));
                }
            },
        }
    }

    if !jobs.is_empty() {
        thread::spawn(move || run_polling_jobs(jobs, sender));
    }
}

struct PollJob {
    id: usize,
    interval: Duration,
    next_run: Instant,
    kind: PollKind,
}

enum PollKind {
    Clock {
        time_format: String,
        date_format: String,
        utc: bool,
    },
    Cpu {
        previous: Option<procfs::CpuSample>,
    },
    Memory,
    Network {
        interface: String,
        previous: Option<procfs::NetworkSample>,
    },
    Battery {
        device: String,
    },
    Mpris {
        player: String,
    },
    Pulse {
        muted_text: String,
    },
    Pipewire {
        muted_text: String,
    },
    ForeignToplevel,
    Script {
        command: Vec<String>,
        protocol: ScriptProtocol,
    },
}

impl PollJob {
    fn new(id: usize, interval: Duration, kind: PollKind) -> Self {
        Self {
            id,
            interval,
            next_run: Instant::now(),
            kind,
        }
    }
}

fn run_polling_jobs(mut jobs: Vec<PollJob>, sender: Sender<ModuleUpdate>) {
    loop {
        let now = Instant::now();
        for job in &mut jobs {
            if now >= job.next_run {
                for update in poll_job(job) {
                    let _ = sender.send(update);
                }
                job.next_run = now + job.interval;
            }
        }

        let sleep_for = jobs
            .iter()
            .map(|job| job.next_run.saturating_duration_since(Instant::now()))
            .min()
            .unwrap_or_else(|| Duration::from_secs(1));
        thread::sleep(sleep_for.min(Duration::from_secs(1)));
    }
}

fn poll_job(job: &mut PollJob) -> Vec<ModuleUpdate> {
    let single = |id, tags| {
        vec![ModuleUpdate {
            id,
            tags,
            foreground: None,
            background: None,
            underline: None,
            clear_background: false,
            clear_underline: false,
            workspace_active: false,
        }]
    };

    match &mut job.kind {
        PollKind::Clock {
            time_format,
            date_format,
            utc,
        } => single(job.id, procfs::clock_tags(time_format, date_format, *utc)),
        PollKind::Cpu { previous } => {
            let Ok(current) = procfs::read_cpu_sample() else {
                return Vec::new();
            };
            let tags = previous.map(|prev| {
                let usage = procfs::cpu_usage(prev, current);
                TagMap::from([
                    ("usage".to_string(), TagValue::Number(usage)),
                    ("cpu".to_string(), TagValue::Number(usage)),
                ])
            });
            *previous = Some(current);
            tags.map_or_else(Vec::new, |tags| single(job.id, tags))
        }
        PollKind::Memory => procfs::read_memory_tags()
            .ok()
            .map_or_else(Vec::new, |tags| single(job.id, tags)),
        PollKind::Network {
            interface,
            previous,
        } => {
            let Ok(current) = procfs::read_network_sample(interface) else {
                return Vec::new();
            };
            let mut tags = procfs::network_tags(&current);
            if let Some(prev) = previous.as_ref() {
                let seconds = job.interval.as_secs_f64();
                tags.insert(
                    "rx_rate".to_string(),
                    TagValue::String(procfs::format_bytes_per_second(
                        current.rx_bytes.saturating_sub(prev.rx_bytes),
                        seconds,
                    )),
                );
                tags.insert(
                    "tx_rate".to_string(),
                    TagValue::String(procfs::format_bytes_per_second(
                        current.tx_bytes.saturating_sub(prev.tx_bytes),
                        seconds,
                    )),
                );
            }
            *previous = Some(current);
            single(job.id, tags)
        }
        PollKind::Battery { device } => single(job.id, battery::read_tags(device)),
        PollKind::Mpris { player } => single(job.id, mpris::read_tags(player)),
        PollKind::Pulse { muted_text } => {
            read_pulse_tags(muted_text).map_or_else(Vec::new, |tags| single(job.id, tags))
        }
        PollKind::Pipewire { muted_text } => {
            read_pipewire_tags(muted_text).map_or_else(Vec::new, |tags| single(job.id, tags))
        }
        PollKind::ForeignToplevel => {
            read_foreign_toplevel_tags().map_or_else(Vec::new, |tags| single(job.id, tags))
        }
        PollKind::Script { command, protocol } => script::run_once(command, protocol.clone())
            .map_or_else(Vec::new, |tags| single(job.id, tags)),
    }
}

fn clock_interval(_: &str) -> Duration {
    Duration::from_secs(1)
}

struct MangoWorkspaceWatch {
    base_id: usize,
    output: String,
    tag_count: usize,
    labels: Vec<String>,
    style: WorkspaceStyle,
    fallback_interval: Duration,
    sender: Sender<ModuleUpdate>,
}

#[derive(Clone, Copy)]
struct WorkspaceStyle {
    active_foreground: Color,
    active_background: Option<Color>,
    occupied_foreground: Color,
    occupied_underline: Option<Color>,
    empty_foreground: Color,
    show_empty: bool,
}

fn run_mango_workspace_watcher(watch: MangoWorkspaceWatch) {
    loop {
        send_updates(
            &watch.sender,
            mango_workspace_updates(
                watch.base_id,
                &watch.output,
                watch.tag_count,
                &watch.labels,
                watch.style,
            ),
        );

        if run_mango_watch_once(&watch.output, |event| {
            let updates = parse_mango_workspace_states_json(event.as_bytes(), watch.tag_count)
                .map(|states| {
                    mango_workspace_updates_from_states(
                        watch.base_id,
                        &states,
                        watch.tag_count,
                        &watch.labels,
                        watch.style,
                    )
                })
                .unwrap_or_else(|| {
                    mango_workspace_updates(
                        watch.base_id,
                        &watch.output,
                        watch.tag_count,
                        &watch.labels,
                        watch.style,
                    )
                });
            send_updates(&watch.sender, updates);
        }) {
            continue;
        }

        thread::sleep(watch.fallback_interval.max(Duration::from_millis(250)));
    }
}

fn send_updates(sender: &Sender<ModuleUpdate>, updates: Vec<ModuleUpdate>) {
    for update in updates {
        let _ = sender.send(update);
    }
}

fn run_mango_watch_once(output: &str, mut on_event: impl FnMut(&str)) -> bool {
    for command in mango_watch_commands(output) {
        let Some((program, args)) = command.split_first() else {
            continue;
        };
        let Ok(mut child) = Command::new(program)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.wait();
            continue;
        };

        let mut saw_event = false;
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else {
                break;
            };
            saw_event = true;
            on_event(&line);
        }
        let _ = child.wait();
        if saw_event {
            return true;
        }
    }
    false
}

fn mango_watch_commands(output: &str) -> Vec<Vec<String>> {
    vec![
        vec![
            "mmsg".to_string(),
            "watch".to_string(),
            "tags".to_string(),
            output.to_string(),
        ],
        vec![
            "mmsg".to_string(),
            "-o".to_string(),
            output.to_string(),
            "-w".to_string(),
            "-t".to_string(),
        ],
    ]
}

fn mango_workspace_updates(
    base_id: usize,
    output: &str,
    tag_count: usize,
    labels: &[String],
    style: WorkspaceStyle,
) -> Vec<ModuleUpdate> {
    let states = read_mango_workspace_states(output, tag_count);
    mango_workspace_updates_from_states(base_id, &states, tag_count, labels, style)
}

fn mango_workspace_updates_from_states(
    base_id: usize,
    states: &[WorkspaceState],
    tag_count: usize,
    labels: &[String],
    style: WorkspaceStyle,
) -> Vec<ModuleUpdate> {
    (1..=tag_count)
        .map(|index| {
            let state = states
                .get(index - 1)
                .copied()
                .unwrap_or(WorkspaceState::Empty);
            let text = match state {
                WorkspaceState::Empty if style.show_empty => labels
                    .get(index - 1)
                    .cloned()
                    .unwrap_or_else(|| index.to_string()),
                WorkspaceState::Empty => String::new(),
                WorkspaceState::Active | WorkspaceState::Occupied => labels
                    .get(index - 1)
                    .cloned()
                    .unwrap_or_else(|| index.to_string()),
            };
            let foreground = match state {
                WorkspaceState::Active => Some(style.active_foreground),
                WorkspaceState::Occupied => Some(style.occupied_foreground),
                WorkspaceState::Empty if style.show_empty => Some(style.empty_foreground),
                WorkspaceState::Empty => None,
            };
            let background = match state {
                WorkspaceState::Active => style.active_background,
                WorkspaceState::Occupied | WorkspaceState::Empty => None,
            };
            let underline = match state {
                WorkspaceState::Occupied => style.occupied_underline,
                WorkspaceState::Active | WorkspaceState::Empty => None,
            };
            ModuleUpdate {
                id: base_id + index - 1,
                tags: TagMap::from([("text".to_string(), TagValue::String(text))]),
                foreground,
                background,
                underline,
                clear_background: true,
                clear_underline: true,
                workspace_active: state == WorkspaceState::Active,
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceState {
    Empty,
    Occupied,
    Active,
}

fn read_mango_workspace_states(output: &str, tag_count: usize) -> Vec<WorkspaceState> {
    if let Some(states) = read_mango_workspace_states_json(output, tag_count) {
        return states;
    }
    read_mango_workspace_states_legacy(output, tag_count)
}

fn read_mango_workspace_states_json(output: &str, tag_count: usize) -> Option<Vec<WorkspaceState>> {
    let output = Command::new("mmsg")
        .args(["get", "tags", output])
        .output()
        .ok()?;
    parse_mango_workspace_states_json(&output.stdout, tag_count)
}

fn parse_mango_workspace_states_json(json: &[u8], tag_count: usize) -> Option<Vec<WorkspaceState>> {
    let value: Value = serde_json::from_slice(json).ok()?;
    let tags = find_tag_array(&value)?;
    let mut states = vec![WorkspaceState::Empty; tag_count];
    let mut seen = false;
    for tag in tags {
        let index = tag
            .get("tag_index")
            .or_else(|| tag.get("index"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        if !(1..=tag_count).contains(&index) {
            continue;
        }
        seen = true;
        let active = tag
            .get("is_active")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let urgent = tag
            .get("is_urgent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let clients = tag.get("client_count").and_then(Value::as_u64).unwrap_or(0);
        states[index - 1] = if active {
            WorkspaceState::Active
        } else if urgent || clients > 0 {
            WorkspaceState::Occupied
        } else {
            WorkspaceState::Empty
        };
    }
    seen.then_some(states)
}

fn find_tag_array(value: &Value) -> Option<&Vec<Value>> {
    if let Value::Array(items) = value {
        if items.iter().any(is_tag_object) {
            return Some(items);
        }
    }
    if let Value::Object(object) = value {
        for key in ["all_tags", "tags"] {
            if let Some(Value::Array(items)) = object.get(key) {
                if items.iter().any(is_tag_object) {
                    return Some(items);
                }
            }
        }
        for child in object.values() {
            if let Some(items) = find_tag_array(child) {
                return Some(items);
            }
        }
    }
    None
}

fn is_tag_object(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.contains_key("tag_index") || object.contains_key("index"))
}

fn read_mango_workspace_states_legacy(output: &str, tag_count: usize) -> Vec<WorkspaceState> {
    let mut states = vec![WorkspaceState::Empty; tag_count];
    let Ok(output) = Command::new("mmsg")
        .args(["-o", output, "-g", "-t"])
        .output()
    else {
        return states;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let fields = line.split_whitespace().collect::<Vec<_>>();
        for window in fields.windows(4) {
            if window[0] == "tag" {
                if let (Ok(tag), Ok(state), Ok(clients)) = (
                    window[1].parse::<usize>(),
                    window[2].parse::<u32>(),
                    window[3].parse::<u32>(),
                ) {
                    if (1..=tag_count).contains(&tag) {
                        states[tag - 1] = if state == 1 {
                            WorkspaceState::Active
                        } else if clients > 0 || state != 0 {
                            WorkspaceState::Occupied
                        } else {
                            WorkspaceState::Empty
                        };
                    }
                }
            }
        }
        if fields.len() >= 3 {
            if let (Ok(occupied), Ok(active), Ok(_urgent)) = (
                fields[fields.len() - 3].parse::<u64>(),
                fields[fields.len() - 2].parse::<u64>(),
                fields[fields.len() - 1].parse::<u64>(),
            ) {
                for tag in 1..=tag_count {
                    if mask_has(active, tag) {
                        states[tag - 1] = WorkspaceState::Active;
                    } else if mask_has(occupied, tag) && states[tag - 1] == WorkspaceState::Empty {
                        states[tag - 1] = WorkspaceState::Occupied;
                    }
                }
            }
        }
    }
    states
}

fn mask_has(mask: u64, tag: usize) -> bool {
    mask & (1 << (tag - 1)) != 0
}

fn read_pulse_tags(muted_text: &str) -> Option<TagMap> {
    let mute_output = Command::new("pactl")
        .args(["get-sink-mute", "@DEFAULT_SINK@"])
        .output()
        .ok()?;
    let muted = String::from_utf8_lossy(&mute_output.stdout)
        .to_ascii_lowercase()
        .contains("yes");

    let volume_output = Command::new("pactl")
        .args(["get-sink-volume", "@DEFAULT_SINK@"])
        .output()
        .ok()?;
    let volume = parse_pactl_volume_percent(&String::from_utf8_lossy(&volume_output.stdout))?;
    let text = if muted {
        muted_text.to_string()
    } else {
        volume.to_string()
    };
    Some(TagMap::from([
        ("text".to_string(), TagValue::String(text)),
        ("sink_muted".to_string(), TagValue::Bool(muted)),
        ("sink_percent".to_string(), TagValue::Number(volume as f64)),
    ]))
}

fn parse_pactl_volume_percent(output: &str) -> Option<u32> {
    output
        .split_whitespace()
        .find_map(|part| part.strip_suffix('%')?.parse::<u32>().ok())
}

fn read_pipewire_tags(muted_text: &str) -> Option<TagMap> {
    let output = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()?;
    pipewire_tags_from_wpctl(&String::from_utf8_lossy(&output.stdout), muted_text)
}

fn pipewire_tags_from_wpctl(output: &str, muted_text: &str) -> Option<TagMap> {
    let mut words = output.split_whitespace();
    let volume = words.find_map(|word| word.parse::<f64>().ok())?;
    let percent = (volume * 100.0).round().clamp(0.0, 999.0);
    let muted = output.to_ascii_lowercase().contains("muted");
    let icon = if percent < 34.0 {
        " "
    } else if percent < 67.0 {
        " "
    } else {
        " "
    };
    let text = if muted {
        format!("{muted_text} ")
    } else {
        format!("{percent:.0}% ")
    };
    Some(TagMap::from([
        ("icon".to_string(), TagValue::String(icon.to_string())),
        ("text".to_string(), TagValue::String(text)),
        ("muted".to_string(), TagValue::Bool(muted)),
        ("linear_volume".to_string(), TagValue::Number(percent)),
    ]))
}

fn read_foreign_toplevel_tags() -> Option<TagMap> {
    for args in [
        &["get", "activewindow"][..],
        &["get", "active-window"][..],
        &["get", "focused"][..],
    ] {
        let Ok(output) = Command::new("mmsg").args(args).output() else {
            continue;
        };
        if let Some(tags) = foreign_toplevel_tags_from_json(&output.stdout) {
            return Some(tags);
        }
    }
    None
}

fn foreign_toplevel_tags_from_json(json: &[u8]) -> Option<TagMap> {
    let value: Value = serde_json::from_slice(json).ok()?;
    let object = find_window_object(&value)?;
    let title = string_field(object, &["title", "name"]).unwrap_or_default();
    let app_id =
        string_field(object, &["app_id", "app-id", "app_id_string", "class"]).unwrap_or_default();
    foreign_toplevel_tags(&title, &app_id)
}

pub fn foreign_toplevel_tags(title: &str, app_id: &str) -> Option<TagMap> {
    if title.is_empty() && app_id.is_empty() {
        return None;
    }
    let text = if title.is_empty() {
        app_id.to_string()
    } else {
        title.to_string()
    };
    Some(TagMap::from([
        ("title".to_string(), TagValue::String(title.to_string())),
        ("app_id".to_string(), TagValue::String(app_id.to_string())),
        ("app-id".to_string(), TagValue::String(app_id.to_string())),
        ("text".to_string(), TagValue::String(text)),
        ("icon".to_string(), TagValue::String(" ".to_string())),
        ("activated".to_string(), TagValue::Bool(true)),
    ]))
}

fn find_window_object(value: &Value) -> Option<&serde_json::Map<String, Value>> {
    if let Value::Object(object) = value {
        if object.contains_key("title")
            || object.contains_key("app_id")
            || object.contains_key("app-id")
            || object.contains_key("class")
        {
            return Some(object);
        }
        for child in object.values() {
            if let Some(object) = find_window_object(child) {
                return Some(object);
            }
        }
    }
    if let Value::Array(items) = value {
        for item in items {
            if let Some(object) = find_window_object(item) {
                return Some(object);
            }
        }
    }
    None
}

fn string_field(object: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| object.get(*key)?.as_str().map(str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::StyleConfig;

    #[test]
    fn assigns_ids_from_offset() {
        let mut jobs = Vec::new();
        let (modules, _) = build_section(
            &[ModuleConfig::Clock {
                format: "{time}".to_string(),
                time_format: "%H:%M".to_string(),
                date_format: "%d.%m".to_string(),
                utc: false,
                style: StyleConfig::default(),
                segments: Vec::new(),
            }],
            7,
            &mut jobs,
        );
        assert_eq!(modules[0].id, 7);
    }

    #[test]
    fn configured_style_and_pointer_actions_reach_runtime() {
        let config = crate::config::Config::from_toml_str(
            r##"[[right]]
type = "clock"
style = { padding = 4, radius = 3.0, background = "#112233ff", on_hover = "show", on_leave = "hide" }
[[right]]
type = "pipewire"
style = { on_hover = "show-volume" }
[[right]]
type = "mango-workspaces"
output = "DP-1"
tag_count = 2
item_width = 24
underline_size = 3
underline_inset = 2
style = { padding = 2, radius = 4.0, on_hover = "show {index} {output}", on_leave = "hide {index}" }
"##,
        ).unwrap();
        let mut jobs = Vec::new();
        let (modules, next_id) = build_section(&config.right, 10, &mut jobs);
        assert_eq!(next_id, 14);
        assert_eq!(modules[0].padding, Some(4));
        assert_eq!(modules[0].radius, Some(3.0));
        assert_eq!(
            modules[0].background,
            Some(Color::parse("#112233ff").unwrap())
        );
        assert_eq!(modules[0].actions.on_hover.as_deref(), Some("show"));
        assert_eq!(modules[0].actions.on_leave.as_deref(), Some("hide"));
        assert_eq!(modules[1].actions.on_hover.as_deref(), Some("show-volume"));
        assert!(modules[1].actions.left.is_some());
        assert!(modules[1].actions.wheel_up.is_some());
        for (i, module) in modules[2..].iter().enumerate() {
            assert_eq!(module.padding, Some(2));
            assert_eq!(module.radius, Some(4.0));
            assert_eq!(module.segments[0].width, Some(24));
            assert_eq!(module.segments[0].underline_size, Some(3));
            assert_eq!(module.segments[0].underline_inset, Some(2));
            assert_eq!(
                module.actions.on_hover,
                Some(format!("show {} DP-1", i + 1))
            );
            assert_eq!(module.actions.on_leave, Some(format!("hide {}", i + 1)));
        }
    }

    #[test]
    fn grouped_modules_keep_unique_ids_across_sections() {
        let clock = ModuleConfig::Clock {
            format: "{time}".to_string(),
            time_format: "%H:%M".to_string(),
            date_format: "%d.%m".to_string(),
            utc: false,
            style: StyleConfig::default(),
            segments: Vec::new(),
        };
        let mut jobs = Vec::new();
        let (left, next_id) = build_section(std::slice::from_ref(&clock), 0, &mut jobs);
        let (center, next_id) = build_section(std::slice::from_ref(&clock), next_id, &mut jobs);
        let (right, _) = build_section(std::slice::from_ref(&clock), next_id, &mut jobs);
        assert_eq!(left[0].id, 0);
        assert_eq!(center[0].id, 1);
        assert_eq!(right[0].id, 2);
    }

    #[test]
    fn parses_nested_mango_json_tags() {
        let value: Value = serde_json::from_str(
            r#"{"all_tags":[{"tag_index":1,"is_active":true,"client_count":0},{"tag_index":3,"is_active":false,"client_count":2}]}"#,
        )
        .unwrap();
        let tags = find_tag_array(&value).unwrap();
        assert_eq!(tags.len(), 2);
        assert!(is_tag_object(&tags[0]));
    }

    #[test]
    fn parses_mango_json_states_without_extra_query() {
        let states = parse_mango_workspace_states_json(
            br#"{"tags":[{"tag_index":1,"is_active":false,"client_count":1},{"tag_index":2,"is_active":true,"client_count":0}]}"#,
            3,
        )
        .unwrap();
        assert_eq!(
            states,
            vec![
                WorkspaceState::Occupied,
                WorkspaceState::Active,
                WorkspaceState::Empty
            ]
        );
    }

    #[test]
    fn parses_pactl_volume_percent() {
        assert_eq!(
            parse_pactl_volume_percent("Volume: front-left: 65536 / 100% / 0.00 dB"),
            Some(100)
        );
    }

    #[test]
    fn parses_wpctl_pipewire_volume() {
        let tags = pipewire_tags_from_wpctl("Volume: 0.52\n", "muted").unwrap();
        assert_eq!(tags.get("linear_volume"), Some(&TagValue::Number(52.0)));
        assert_eq!(tags.get("muted"), Some(&TagValue::Bool(false)));
        assert_eq!(tags.get("icon"), Some(&TagValue::String(" ".to_string())));
        assert_eq!(
            tags.get("text"),
            Some(&TagValue::String("52% ".to_string()))
        );
    }

    #[test]
    fn parses_wpctl_pipewire_muted_volume() {
        let tags = pipewire_tags_from_wpctl("Volume: 0.80 [MUTED]\n", "muted").unwrap();
        assert_eq!(tags.get("linear_volume"), Some(&TagValue::Number(80.0)));
        assert_eq!(tags.get("muted"), Some(&TagValue::Bool(true)));
        assert_eq!(tags.get("icon"), Some(&TagValue::String(" ".to_string())));
        assert_eq!(
            tags.get("text"),
            Some(&TagValue::String("muted ".to_string()))
        );
    }

    #[test]
    fn parses_foreign_toplevel_title() {
        let tags =
            foreign_toplevel_tags_from_json(br#"{"window":{"title":"Terminal","app_id":"foot"}}"#)
                .unwrap();
        assert_eq!(
            tags.get("title"),
            Some(&TagValue::String("Terminal".to_string()))
        );
        assert_eq!(
            tags.get("text"),
            Some(&TagValue::String("Terminal".to_string()))
        );
        assert_eq!(
            tags.get("app-id"),
            Some(&TagValue::String("foot".to_string()))
        );
    }

    #[test]
    fn builds_foreign_toplevel_tags_from_wayland_fields() {
        let tags = foreign_toplevel_tags("Terminal", "foot").unwrap();
        assert_eq!(tags.get("icon"), Some(&TagValue::String(" ".to_string())));
        assert_eq!(
            tags.get("text"),
            Some(&TagValue::String("Terminal".to_string()))
        );
        assert_eq!(
            tags.get("app-id"),
            Some(&TagValue::String("foot".to_string()))
        );
    }

    #[test]
    fn foreign_toplevel_falls_back_to_app_id() {
        let tags = foreign_toplevel_tags_from_json(br#"{"app-id":"firefox"}"#).unwrap();
        assert_eq!(
            tags.get("text"),
            Some(&TagValue::String("firefox".to_string()))
        );
    }

    #[test]
    fn active_workspace_hover_tracks_workspace_updates() {
        let config = crate::config::Config::from_toml_str(
            r##"
[[left]]
type = "mango-workspaces"
tag_count = 2
show_empty = true
style = { hover = { background = "#504945ff" }, hover_active = { background = "#fe8019ff" } }
"##,
        )
        .unwrap();
        let mut jobs = Vec::new();
        let (left, _) = build_section(&config.left, 0, &mut jobs);
        let (_, receiver) = mpsc::channel();
        let mut groups = ModuleGroups {
            left,
            center: Vec::new(),
            right: Vec::new(),
            receiver,
        };
        let normal = Color::parse("#504945ff").unwrap();
        let active = Color::parse("#fe8019ff").unwrap();
        let style = WorkspaceStyle {
            active_foreground: normal,
            active_background: None,
            occupied_foreground: normal,
            occupied_underline: None,
            empty_foreground: normal,
            show_empty: true,
        };
        for (states, expected) in [
            (
                [WorkspaceState::Active, WorkspaceState::Empty],
                [active, normal],
            ),
            (
                [WorkspaceState::Occupied, WorkspaceState::Active],
                [normal, active],
            ),
        ] {
            for update in mango_workspace_updates_from_states(0, &states, 2, &[], style) {
                groups.apply_update(update);
            }
            for (id, color) in expected.into_iter().enumerate() {
                assert_eq!(groups.hover_style(id).unwrap().background, Some(color));
            }
        }
        groups.left[1].hover_active = None;
        assert_eq!(groups.hover_style(1).unwrap().background, Some(normal));
    }

    #[test]
    fn workspace_updates_include_visible_empty_and_decorations() {
        let accent = Color::parse("#94a1e6ff").unwrap();
        let fg = Color::parse("#dcdde5ff").unwrap();
        let muted = Color::parse("#7b81a3ff").unwrap();
        let bg = Color::parse("#0d0f16ff").unwrap();
        let updates = mango_workspace_updates_from_states(
            10,
            &[
                WorkspaceState::Active,
                WorkspaceState::Occupied,
                WorkspaceState::Empty,
            ],
            3,
            &[" 1 ".to_string(), " 2 ".to_string(), " 3 ".to_string()],
            WorkspaceStyle {
                active_foreground: bg,
                active_background: Some(accent),
                occupied_foreground: fg,
                occupied_underline: Some(accent),
                empty_foreground: muted,
                show_empty: true,
            },
        );
        assert_eq!(updates[0].id, 10);
        assert_eq!(
            updates[0].tags.get("text"),
            Some(&TagValue::String(" 1 ".to_string()))
        );
        assert_eq!(updates[0].foreground, Some(bg));
        assert_eq!(updates[0].background, Some(accent));
        assert_eq!(updates[1].foreground, Some(fg));
        assert_eq!(updates[1].underline, Some(accent));
        assert_eq!(updates[2].foreground, Some(muted));
    }

    #[test]
    fn clock_polls_every_second_even_without_seconds_in_format() {
        assert_eq!(clock_interval("%H:%M"), Duration::from_secs(1));
    }

    #[test]
    fn mango_watch_commands_prefer_event_stream_before_legacy_stream() {
        let commands = mango_watch_commands("DP-1");
        assert_eq!(
            commands,
            vec![
                vec!["mmsg", "watch", "tags", "DP-1"],
                vec!["mmsg", "-o", "DP-1", "-w", "-t"],
            ]
        );
    }
}
