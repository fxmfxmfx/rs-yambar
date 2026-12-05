use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{self, Write},
    os::fd::AsRawFd,
    os::unix::process::CommandExt,
    process::{Child, Command},
    time::Instant,
};

use anyhow::Context;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer as WlrLayer, LayerShell, LayerShellHandler,
            LayerSurface, LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{
        slot::{Buffer, SlotPool},
        Shm, ShmHandler,
    },
};
use wayland_client::{
    event_created_child,
    globals::registry_queue_init,
    protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{
        self, State as ForeignToplevelState, ZwlrForeignToplevelHandleV1,
    },
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
};

use crate::{
    config::{Config, Layer, Position},
    layout::BarLayout,
    modules::ModuleGroups,
    render::Renderer,
    template::substitute_command,
};

pub fn run(config: Config) -> anyhow::Result<()> {
    debug_log(format_args!("startup pid={}", std::process::id()));
    let conn = Connection::connect_to_env().context("connect to Wayland compositor")?;
    let (globals, mut event_queue) =
        registry_queue_init(&conn).context("initialize Wayland registry")?;
    let qh = event_queue.handle();
    let compositor =
        CompositorState::bind(&globals, &qh).context("wl_compositor is unavailable")?;
    let layer_shell = LayerShell::bind(&globals, &qh).context("wlr layer-shell is unavailable")?;
    let shm = Shm::bind(&globals, &qh).context("wl_shm is unavailable")?;

    let surface = compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(
        &qh,
        surface,
        map_layer(&config.bar.layer),
        Some("rs-yambar"),
        None,
    );
    layer.set_anchor(match config.bar.position {
        Position::Top => Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        Position::Bottom => Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
    });
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    layer.set_exclusive_zone(config.bar.height as i32);
    layer.set_size(0, config.bar.height);
    layer.commit();

    let has_hover_styles = config
        .left
        .iter()
        .chain(&config.center)
        .chain(&config.right)
        .any(|module| {
            let style = module.style();
            !style.hover.is_empty() || style.hover_active.is_some_and(|hover| !hover.is_empty())
        });
    let modules = ModuleGroups::start(&config.left, &config.center, &config.right);
    let foreign_toplevel_manager = globals
        .bind::<ZwlrForeignToplevelManagerV1, _, _>(&qh, 1..=3, ())
        .ok();

    let pool =
        SlotPool::new(1024 * config.bar.height as usize * 4, &shm).context("create shm pool")?;
    let renderer = Renderer::new(&config.bar);

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        shm,
        pool,
        width: 1024,
        height: config.bar.height,
        first_configure: true,
        dirty: true,
        exit: false,
        layer,
        pointer: None,
        pointer_pos: (0, 0),
        pointer_inside: false,
        has_hover_styles,
        hovered_module: None,
        pointer_children: Vec::new(),
        foreign_toplevel_manager,
        foreign_toplevels: HashMap::new(),
        active_toplevel: None,
        active_toplevel_key: None,
        active_toplevel_since: Instant::now(),
        buffer: None,
        buffer_size: (0, 0),
        config,
        renderer,
        modules,
        layout: BarLayout::default(),
    };

    while app.first_configure && !app.exit {
        if let Err(err) = event_queue.blocking_dispatch(&mut app) {
            debug_log(format_args!("wayland initial dispatch error: {err}"));
            return Err(err).context("wait for initial layer configure");
        }
    }

    while !app.exit {
        dispatch_wayland_events(&mut event_queue, &mut app, 0)
            .context("dispatch Wayland events")?;
        reap_pointer_actions(&mut app.pointer_children);
        let mut dirty = false;
        while let Ok(update) = app.modules.receiver.try_recv() {
            app.modules.apply_update(update);
            dirty = true;
        }
        let fade_dirty = app.update_foreign_toplevel_fade();
        if should_draw(app.first_configure, dirty || fade_dirty || app.dirty) {
            app.draw();
            app.dirty = false;
        }
        if let Err(err) = event_queue.flush() {
            debug_log(format_args!("wayland flush error: {err}"));
            if let Err(dispatch_err) = event_queue.dispatch_pending(&mut app) {
                debug_log(format_args!("dispatch after flush error: {dispatch_err}"));
            }
            return Err(err).context("flush Wayland connection");
        }
        dispatch_wayland_events(&mut event_queue, &mut app, 30).context("read Wayland events")?;
    }

    debug_log(format_args!("exit"));
    Ok(())
}

fn dispatch_wayland_events(
    event_queue: &mut wayland_client::EventQueue<App>,
    app: &mut App,
    timeout_ms: i32,
) -> anyhow::Result<()> {
    loop {
        let dispatched = event_queue.dispatch_pending(app)?;
        if dispatched == 0 {
            break;
        }
    }

    let Some(read_guard) = event_queue.prepare_read() else {
        event_queue.dispatch_pending(app)?;
        return Ok(());
    };

    let mut fd = libc::pollfd {
        fd: read_guard.connection_fd().as_raw_fd(),
        events: libc::POLLIN | libc::POLLERR | libc::POLLHUP,
        revents: 0,
    };
    let ready = loop {
        let result = unsafe { libc::poll(&mut fd, 1, timeout_ms) };
        if result >= 0 {
            break result;
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            drop(read_guard);
            return Err(err).context("poll Wayland fd");
        }
    };

    if ready > 0 {
        read_guard.read()?;
        event_queue.dispatch_pending(app)?;
    } else {
        drop(read_guard);
    }

    Ok(())
}

struct App {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    width: u32,
    height: u32,
    first_configure: bool,
    dirty: bool,
    exit: bool,
    layer: LayerSurface,
    pointer: Option<wl_pointer::WlPointer>,
    pointer_pos: (i32, i32),
    pointer_inside: bool,
    has_hover_styles: bool,
    hovered_module: Option<usize>,
    pointer_children: Vec<Child>,
    foreign_toplevel_manager: Option<ZwlrForeignToplevelManagerV1>,
    foreign_toplevels: HashMap<ZwlrForeignToplevelHandleV1, ForeignToplevelInfo>,
    active_toplevel: Option<ZwlrForeignToplevelHandleV1>,
    active_toplevel_key: Option<String>,
    active_toplevel_since: Instant,
    buffer: Option<Buffer>,
    buffer_size: (u32, u32),
    config: Config,
    renderer: Renderer,
    modules: ModuleGroups,
    layout: BarLayout,
}

#[derive(Default)]
struct ForeignToplevelInfo {
    title: String,
    app_id: String,
    activated: bool,
}

impl App {
    fn draw(&mut self) {
        debug_log_if_verbose(format_args!(
            "draw width={} height={}",
            self.width, self.height
        ));
        let stride = self.width as i32 * 4;
        if self.buffer_size != (self.width, self.height) {
            self.buffer = None;
            self.buffer_size = (self.width, self.height);
        }
        if self.buffer.is_none() {
            let Ok((buffer, _)) = self.pool.create_buffer(
                self.width as i32,
                self.height as i32,
                stride,
                wl_shm::Format::Argb8888,
            ) else {
                debug_log(format_args!("draw create_buffer failed"));
                return;
            };
            self.buffer = Some(buffer);
        }
        let Some(buffer) = self.buffer.as_mut() else {
            return;
        };
        let canvas = match self.pool.canvas(&*buffer) {
            Some(canvas) => canvas,
            None => {
                let Ok((second_buffer, canvas)) = self.pool.create_buffer(
                    self.width as i32,
                    self.height as i32,
                    stride,
                    wl_shm::Format::Argb8888,
                ) else {
                    debug_log(format_args!("draw create second_buffer failed"));
                    return;
                };
                *buffer = second_buffer;
                canvas
            }
        };
        self.layout = self.renderer.layout(
            &self.modules.left,
            &self.modules.center,
            &self.modules.right,
            self.width as i32,
            &self.config.bar,
        );
        let hover = if self.has_hover_styles && self.pointer_inside {
            self.layout
                .hit_test(self.pointer_pos.0, self.pointer_pos.1)
                .and_then(|id| self.modules.hover_style(id).map(|style| (id, style)))
        } else {
            None
        };
        self.renderer.draw_with_hover(
            canvas,
            self.width,
            self.height,
            &self.config.bar,
            &self.layout,
            hover,
        );
        self.layer
            .wl_surface()
            .damage(0, 0, self.width as i32, self.height as i32);
        match buffer.attach_to(self.layer.wl_surface()) {
            Ok(()) => {
                self.layer.commit();
                if self.pointer_inside {
                    self.update_hover();
                }
            }
            Err(err) => debug_log(format_args!("buffer attach failed: {err}")),
        }
    }

    fn run_pointer_action(&mut self, action: PointerAction) {
        let id = self.layout.hit_test(self.pointer_pos.0, self.pointer_pos.1);
        self.run_module_action(id, action);
    }

    fn run_module_action(&mut self, id: Option<usize>, action: PointerAction) {
        let command = id.and_then(|id| {
            self.modules
                .left
                .iter()
                .chain(&self.modules.center)
                .chain(&self.modules.right)
                .find(|module| module.id == id)
                .and_then(|module| {
                    action_template(&module.actions, action)
                        .map(|template| (module.id, substitute_command(template, &module.tags)))
                })
        });

        if std::env::var_os("RS_YAMBAR_DEBUG_CLICK").is_some() {
            debug_log(format_args!(
                "click {} x={} y={} items={}",
                describe_click_outcome(id, command.is_some()),
                self.pointer_pos.0,
                self.pointer_pos.1,
                self.layout.items.len()
            ));
        }

        if let Some((module_id, command)) = command {
            match command {
                Ok(command) => {
                    if std::env::var_os("RS_YAMBAR_DEBUG_CLICK").is_some() {
                        debug_log(format_args!("click module={module_id} command={command}"));
                    }
                    let supervised =
                        std::env::var_os("RS_YAMBAR_WATCH_CHILD").is_some_and(|value| value == "1");
                    match pointer_command(&command, supervised).spawn() {
                        Ok(child) => self.pointer_children.push(child),
                        Err(err) => debug_log(format_args!(
                            "failed to spawn pointer command '{command}': {err}"
                        )),
                    }
                }
                Err(err) => {
                    debug_log(format_args!(
                        "failed to render pointer command for module {module_id}: {err}"
                    ));
                }
            }
        }
    }

    fn update_hover(&mut self) {
        let id = self.layout.hit_test(self.pointer_pos.0, self.pointer_pos.1);
        self.set_hovered_module(id);
    }

    fn set_hovered_module(&mut self, id: Option<usize>) {
        if self.has_hover_styles
            && self.hovered_module != id
            && (self
                .hovered_module
                .and_then(|id| self.modules.hover_style(id))
                .is_some()
                || id.and_then(|id| self.modules.hover_style(id)).is_some())
        {
            self.dirty = true;
        }
        for (module, action) in hover_transition(&mut self.hovered_module, id)
            .into_iter()
            .flatten()
        {
            self.run_module_action(Some(module), action);
        }
    }

    fn publish_active_toplevel(&mut self) {
        let active = self
            .active_toplevel
            .as_ref()
            .and_then(|handle| self.foreign_toplevels.get(handle))
            .and_then(|info| {
                crate::modules::foreign_toplevel_tags(&info.title, &info.app_id)
                    .map(|tags| (format!("{}\u{0}{}", info.title, info.app_id), tags))
            });
        let (key, tags) = active
            .map(|(key, tags)| (Some(key), tags))
            .unwrap_or_else(|| (None, Default::default()));
        if key != self.active_toplevel_key {
            self.active_toplevel_key = key;
            self.active_toplevel_since = Instant::now();
            let _ = self.modules.apply_foreign_toplevel_alpha(1.0);
        }
        self.modules.apply_foreign_toplevel_tags(tags);
        self.dirty = true;
    }

    fn update_foreign_toplevel_fade(&mut self) -> bool {
        if self.active_toplevel_key.is_none() {
            return self.modules.apply_foreign_toplevel_alpha(1.0);
        }
        let (hide_after_ms, fade_ms) = foreign_toplevel_fade_config(&self.config);
        let elapsed_ms = self.active_toplevel_since.elapsed().as_millis() as u64;
        let alpha = foreign_toplevel_fade_alpha(elapsed_ms, hide_after_ms, fade_ms);
        self.modules.apply_foreign_toplevel_alpha(alpha)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PointerAction {
    Left,
    Hover,
    Leave,
    WheelUp,
    WheelDown,
}

fn hover_transition(
    current: &mut Option<usize>,
    next: Option<usize>,
) -> [Option<(usize, PointerAction)>; 2] {
    if *current == next {
        return [None, None];
    }
    let previous = std::mem::replace(current, next);
    [
        previous.map(|id| (id, PointerAction::Leave)),
        next.map(|id| (id, PointerAction::Hover)),
    ]
}

fn pointer_command(command: &str, supervised: bool) -> Command {
    let mut child = Command::new("/bin/sh");
    child.arg("-c").arg(command);
    if supervised {
        // The watch supervisor terminates the bar's process group on reload.
        // Keep user-launched apps outside that group.
        child.process_group(0);
    }
    child
}

fn reap_pointer_actions(children: &mut Vec<Child>) {
    if children.is_empty() {
        return;
    }
    children.retain_mut(|child| match child.try_wait() {
        Ok(Some(_)) => false,
        Ok(None) => true,
        Err(err) if err.kind() == io::ErrorKind::Interrupted => true,
        Err(err) => {
            debug_log(format_args!("failed to reap pointer command: {err}"));
            false
        }
    });
}

fn action_template(
    actions: &crate::config::PointerActionsConfig,
    action: PointerAction,
) -> Option<&String> {
    match action {
        PointerAction::Left => actions.left.as_ref(),
        PointerAction::Hover => actions.on_hover.as_ref(),
        PointerAction::Leave => actions.on_leave.as_ref(),
        PointerAction::WheelUp => actions.wheel_up.as_ref(),
        PointerAction::WheelDown => actions.wheel_down.as_ref(),
    }
}

fn vertical_wheel_action(discrete: i32, absolute: f64) -> Option<PointerAction> {
    if discrete < 0 || (discrete == 0 && absolute < 0.0) {
        Some(PointerAction::WheelUp)
    } else if discrete > 0 || (discrete == 0 && absolute > 0.0) {
        Some(PointerAction::WheelDown)
    } else {
        None
    }
}

fn describe_click_outcome(module_id: Option<usize>, has_command: bool) -> String {
    match (module_id, has_command) {
        (None, _) => "miss".to_string(),
        (Some(id), false) => format!("module={id} no-command"),
        (Some(id), true) => format!("module={id} command"),
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        debug_log(format_args!("layer closed"));
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _qh: &QueueHandle<Self>,
        _: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        self.width = if configure.new_size.0 == 0 {
            self.width
        } else {
            configure.new_size.0
        };
        self.height = if configure.new_size.1 == 0 {
            self.config.bar.height
        } else {
            configure.new_size.1
        };
        debug_log(format_args!(
            "configure width={} height={} first={}",
            self.width, self.height, self.first_configure
        ));
        if self.first_configure {
            self.first_configure = false;
            self.draw();
            self.dirty = false;
        } else {
            self.dirty = true;
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        debug_log(format_args!("seat capability {capability:?}"));
        if capability == Capability::Pointer && self.pointer.is_none() {
            if let Ok(pointer) = self.seat_state.get_pointer(qh, &seat) {
                debug_log(format_args!("pointer acquired"));
                self.pointer = Some(pointer);
            } else {
                debug_log(format_args!("pointer acquire failed"));
            }
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        debug_log(format_args!("seat capability removed {capability:?}"));
        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                self.pointer_inside = false;
                self.set_hovered_module(None);
                pointer.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if &event.surface != self.layer.wl_surface() {
                continue;
            }
            if should_log_pointer_event(&event.kind) {
                debug_log(format_args!(
                    "pointer {} x={} y={}",
                    pointer_event_label(&event.kind),
                    event.position.0 as i32,
                    event.position.1 as i32
                ));
            }
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.pointer_pos = (event.position.0 as i32, event.position.1 as i32);
                    self.pointer_inside = true;
                    self.update_hover();
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_pos = (event.position.0 as i32, event.position.1 as i32);
                    self.pointer_inside = false;
                    self.set_hovered_module(None);
                }
                PointerEventKind::Press { button: 0x110, .. } => {
                    self.pointer_pos = (event.position.0 as i32, event.position.1 as i32);
                }
                PointerEventKind::Release { button: 0x110, .. } => {
                    self.pointer_pos = (event.position.0 as i32, event.position.1 as i32);
                    self.run_pointer_action(PointerAction::Left);
                }
                PointerEventKind::Axis { vertical, .. } => {
                    self.pointer_pos = (event.position.0 as i32, event.position.1 as i32);
                    if let Some(action) =
                        vertical_wheel_action(vertical.discrete, vertical.absolute)
                    {
                        self.run_pointer_action(action);
                    }
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for App {
    fn event(
        state: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } => {
                state
                    .foreign_toplevels
                    .entry(toplevel)
                    .or_insert_with(ForeignToplevelInfo::default);
            }
            zwlr_foreign_toplevel_manager_v1::Event::Finished => {
                state.foreign_toplevel_manager = None;
                state.foreign_toplevels.clear();
                state.active_toplevel = None;
                state.publish_active_toplevel();
            }
            _ => {}
        }
    }

    event_created_child!(App, ZwlrForeignToplevelManagerV1, [
        0 => (ZwlrForeignToplevelHandleV1, ())
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for App {
    fn event(
        state: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let info = state
            .foreign_toplevels
            .entry(handle.clone())
            .or_insert_with(ForeignToplevelInfo::default);
        match event {
            zwlr_foreign_toplevel_handle_v1::Event::Title { title } => {
                info.title = title;
            }
            zwlr_foreign_toplevel_handle_v1::Event::AppId { app_id } => {
                info.app_id = app_id;
            }
            zwlr_foreign_toplevel_handle_v1::Event::State { state: states } => {
                info.activated = foreign_toplevel_state_activated(&states);
                if info.activated {
                    state.active_toplevel = Some(handle.clone());
                } else if state.active_toplevel.as_ref() == Some(handle) {
                    state.active_toplevel = None;
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::Done => {
                state.publish_active_toplevel();
            }
            zwlr_foreign_toplevel_handle_v1::Event::Closed => {
                state.foreign_toplevels.remove(handle);
                if state.active_toplevel.as_ref() == Some(handle) {
                    state.active_toplevel = None;
                    state.publish_active_toplevel();
                }
            }
            _ => {}
        }
    }
}

fn foreign_toplevel_state_activated(states: &[u8]) -> bool {
    states.chunks_exact(4).any(|chunk| {
        u32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
            == ForeignToplevelState::Activated as u32
    })
}

fn foreign_toplevel_fade_config(config: &Config) -> (u64, u64) {
    config
        .left
        .iter()
        .chain(&config.center)
        .chain(&config.right)
        .find_map(|module| match module {
            crate::config::ModuleConfig::ForeignToplevel {
                hide_after_ms,
                fade_ms,
                ..
            } => Some((*hide_after_ms, *fade_ms)),
            _ => None,
        })
        .unwrap_or((0, 0))
}

fn foreign_toplevel_fade_alpha(elapsed_ms: u64, hide_after_ms: u64, fade_ms: u64) -> f32 {
    if hide_after_ms == 0 {
        return 1.0;
    }
    if elapsed_ms < hide_after_ms {
        return 1.0;
    }
    if fade_ms == 0 {
        return 0.0;
    }
    let fade_elapsed = elapsed_ms.saturating_sub(hide_after_ms);
    if fade_elapsed >= fade_ms {
        0.0
    } else {
        1.0 - fade_elapsed as f32 / fade_ms as f32
    }
}

fn should_log_pointer_event(kind: &PointerEventKind) -> bool {
    matches!(
        kind,
        PointerEventKind::Enter { .. }
            | PointerEventKind::Leave { .. }
            | PointerEventKind::Press { .. }
            | PointerEventKind::Release { .. }
    ) || std::env::var_os("RS_YAMBAR_DEBUG_CLICK").is_some()
}

fn debug_log_if_verbose(args: std::fmt::Arguments<'_>) {
    if std::env::var_os("RS_YAMBAR_DEBUG_CLICK").is_some() {
        debug_log(args);
    }
}

fn debug_log(args: std::fmt::Arguments<'_>) {
    let message = args.to_string();
    let _ = writeln!(io::stderr(), "{message}");
    let _ = io::stderr().flush();
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open("/tmp/rs-yambar.log")
    {
        let _ = writeln!(file, "{message}");
    }
}

fn pointer_event_label(kind: &PointerEventKind) -> &'static str {
    match kind {
        PointerEventKind::Enter { .. } => "enter",
        PointerEventKind::Leave { .. } => "leave",
        PointerEventKind::Motion { .. } => "motion",
        PointerEventKind::Press { .. } => "press",
        PointerEventKind::Release { .. } => "release",
        PointerEventKind::Axis { .. } => "axis",
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

fn map_layer(layer: &Layer) -> WlrLayer {
    match layer {
        Layer::Overlay => WlrLayer::Overlay,
        Layer::Top => WlrLayer::Top,
        Layer::Bottom => WlrLayer::Bottom,
        Layer::Background => WlrLayer::Background,
    }
}

fn should_draw(waiting_for_initial_configure: bool, dirty: bool) -> bool {
    dirty && !waiting_for_initial_configure
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_layer!(App);
delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_transitions_leave_previous_module_before_entering_next() {
        let mut current = None;
        assert_eq!(
            hover_transition(&mut current, Some(1)),
            [None, Some((1, PointerAction::Hover))]
        );
        assert_eq!(current, Some(1));
        assert_eq!(hover_transition(&mut current, Some(1)), [None, None]);
        assert_eq!(
            hover_transition(&mut current, Some(2)),
            [
                Some((1, PointerAction::Leave)),
                Some((2, PointerAction::Hover))
            ]
        );
        assert_eq!(current, Some(2));
        assert_eq!(
            hover_transition(&mut current, None),
            [Some((2, PointerAction::Leave)), None]
        );
        assert_eq!(current, None);
        assert_eq!(hover_transition(&mut current, None), [None, None]);
        assert_eq!(
            hover_transition(&mut current, Some(2)),
            [None, Some((2, PointerAction::Hover))]
        );
    }

    #[test]
    fn selects_distinct_hover_and_leave_commands() {
        let actions = crate::config::PointerActionsConfig {
            on_hover: Some("show".into()),
            on_leave: Some("hide".into()),
            ..Default::default()
        };
        assert_eq!(
            action_template(&actions, PointerAction::Hover).map(String::as_str),
            Some("show")
        );
        assert_eq!(
            action_template(&actions, PointerAction::Leave).map(String::as_str),
            Some("hide")
        );
        assert!(action_template(&Default::default(), PointerAction::Leave).is_none());
    }

    #[test]
    fn pointer_commands_leave_the_bar_process_group_only_when_supervised() {
        let parent_group = unsafe { libc::getpgid(0) };
        for supervised in [false, true] {
            let mut child = pointer_command("read -r line", supervised)
                .stdin(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let pid = child.id() as libc::pid_t;
            let group = unsafe { libc::getpgid(pid) };
            drop(child.stdin.take());
            child.wait().unwrap();
            assert_eq!(group, if supervised { pid } else { parent_group });
        }
    }

    #[test]
    fn reaps_completed_pointer_children_without_waiting_for_running_ones() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "read -r line"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut children = vec![child];
        reap_pointer_actions(&mut children);
        assert_eq!(children.len(), 1);
        drop(stdin);
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while !children.is_empty() && Instant::now() < deadline {
            reap_pointer_actions(&mut children);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(children.is_empty());
    }

    #[test]
    fn does_not_draw_before_initial_layer_configure() {
        assert!(!should_draw(true, true));
    }

    #[test]
    fn draws_dirty_frames_after_initial_configure() {
        assert!(should_draw(false, true));
        assert!(!should_draw(false, false));
    }

    #[test]
    fn describes_click_outcome_for_debug_logs() {
        assert_eq!(describe_click_outcome(None, false), "miss");
        assert_eq!(
            describe_click_outcome(Some(7), false),
            "module=7 no-command"
        );
        assert_eq!(describe_click_outcome(Some(7), true), "module=7 command");
    }

    #[test]
    fn maps_vertical_scroll_to_wheel_actions() {
        assert!(matches!(
            vertical_wheel_action(-1, 0.0),
            Some(PointerAction::WheelUp)
        ));
        assert!(matches!(
            vertical_wheel_action(1, 0.0),
            Some(PointerAction::WheelDown)
        ));
        assert!(matches!(
            vertical_wheel_action(0, -8.0),
            Some(PointerAction::WheelUp)
        ));
        assert!(matches!(vertical_wheel_action(0, 0.0), None));
    }

    #[test]
    fn detects_activated_foreign_toplevel_state() {
        let mut states = Vec::new();
        states.extend_from_slice(&(ForeignToplevelState::Maximized as u32).to_ne_bytes());
        states.extend_from_slice(&(ForeignToplevelState::Activated as u32).to_ne_bytes());
        assert!(foreign_toplevel_state_activated(&states));
        assert!(!foreign_toplevel_state_activated(
            &(ForeignToplevelState::Minimized as u32).to_ne_bytes()
        ));
    }

    #[test]
    fn foreign_toplevel_fade_alpha_is_disabled_with_zero_delay() {
        assert_eq!(foreign_toplevel_fade_alpha(30_000, 0, 600), 1.0);
    }

    #[test]
    fn foreign_toplevel_fade_alpha_stays_visible_until_delay() {
        assert_eq!(foreign_toplevel_fade_alpha(6_999, 7_000, 600), 1.0);
    }

    #[test]
    fn foreign_toplevel_fade_alpha_fades_linearly_after_delay() {
        assert_eq!(foreign_toplevel_fade_alpha(7_300, 7_000, 600), 0.5);
    }

    #[test]
    fn foreign_toplevel_fade_alpha_reaches_zero_after_fade() {
        assert_eq!(foreign_toplevel_fade_alpha(7_600, 7_000, 600), 0.0);
        assert_eq!(foreign_toplevel_fade_alpha(7_001, 7_000, 0), 0.0);
    }
}
