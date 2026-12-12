//! Application state and behaviour. Rendering lives in `shell.rs` and `pages.rs`.

use crate::config::Config;
use crate::engine::{
    self, CState, Connection, ContainerOp, EngineProfile, PruneKind, RT, Snapshot, StatSample,
    StreamHandle,
};
use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Theme, ThemeMode, WindowExt as _};
use gpui_kit::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

gpui_kit::actions!(
    portreeve,
    [
        GoDashboard,
        GoContainers,
        GoImages,
        GoVolumes,
        GoNetworks,
        GoKubernetes,
        GoTopology,
        GoActivity,
        GoSettings,
        Refresh,
        FocusSearch,
        Back,
        OpenPalette,
        Quit
    ]
);

/// What is being dragged on the topology canvas, and where it started.
pub enum TopoDrag {
    Pan {
        from: Point<Pixels>,
        start: (f32, f32),
    },
    Nodes {
        from: Point<Pixels>,
        starts: Vec<(String, (f32, f32))>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Dashboard,
    Containers,
    Kubernetes,
    Images,
    Volumes,
    Networks,
    Topology,
    Activity,
    Settings,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Dashboard => "Dashboard",
            Page::Containers => "Containers",
            Page::Kubernetes => "Kubernetes",
            Page::Images => "Images",
            Page::Volumes => "Volumes",
            Page::Networks => "Networks",
            Page::Topology => "Topology",
            Page::Activity => "Activity",
            Page::Settings => "Settings",
        }
    }
    fn parse(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "containers" => Page::Containers,
            "kubernetes" => Page::Kubernetes,
            "images" => Page::Images,
            "volumes" => Page::Volumes,
            "networks" => Page::Networks,
            "topology" => Page::Topology,
            "activity" => Page::Activity,
            "settings" => Page::Settings,
            _ => Page::Dashboard,
        }
    }
}

pub enum ConnState {
    Connecting(String),
    Connected(Connection),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CFilter {
    All,
    Running,
    Stopped,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    Overview,
    Logs,
    Shell,
    Files,
    Inspect,
}

pub struct Detail {
    pub id: String,
    pub tab: DetailTab,
    pub logs: VecDeque<(SharedString, bool)>,
    pub follow: bool,
    pub timestamps: bool,
    pub log_scroll: UniformListScrollHandle,
    pub inspect_scroll: UniformListScrollHandle,
    pub log_filter: Entity<InputState>,
    pub inspect: Option<serde_json::Value>,
    pub inspect_lines: Arc<Vec<SharedString>>,
    /// The shell opened in this container, once the Shell tab has been visited.
    pub shell: Option<Entity<crate::terminal::TerminalView>>,
    /// The folder the Files tab is looking at, once it has been visited.
    pub files: Option<crate::files::FilesState>,
    last_state: Option<CState>,
    _shell_sub: Option<Subscription>,
    _log_stream: Option<StreamHandle>,
    _log_task: Option<Task<()>>,
    _filter_sub: Subscription,
}

/// Progress of setting up Docker Engine on this machine.
pub struct Install {
    pub lines: Vec<SharedString>,
    pub running: bool,
    pub error: Option<SharedString>,
}

/// A row of the container list: a Compose project header or a container.
#[derive(Clone)]
pub enum CRow {
    Group {
        project: String,
        total: usize,
        running: usize,
    },
    Item(usize),
}

/// A row of the Kubernetes list.
#[derive(Clone)]
pub enum KRow {
    Namespace {
        name: String,
        pods: usize,
    },
    Pod {
        namespace: String,
        name: String,
        total: usize,
        running: usize,
    },
    Item(usize),
}

/// Something the user asked for that changes engine state.
#[derive(Clone)]
pub enum Act {
    Container {
        id: String,
        name: String,
        op: ContainerOp,
    },
    Project {
        project: String,
        op: ContainerOp,
    },
    RemoveImage {
        reference: String,
        in_use: bool,
    },
    RemoveVolume(String),
    RemoveNetwork {
        id: String,
        name: String,
    },
    Prune(PruneKind),
}

/// Colours for everything Portreeve draws itself.
#[derive(Clone, Copy)]
pub struct Pal {
    pub bg: Hsla,
    pub side: Hsla,
    pub card: Hsla,
    pub hover: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub green: Hsla,
    pub red: Hsla,
    pub amber: Hsla,
    pub blue: Hsla,
    /// Corner radius of cards.
    pub radius: f32,
    pub glass: bool,
}

fn hex(v: u32) -> Hsla {
    rgb(v).into()
}

impl Pal {
    /// `glass` is the window's transparency, 0.0–1.0, or `None` for solid.
    fn new(dark: bool, accent: u32, glass: Option<f32>) -> Self {
        let mut pal = Self::solid(dark, accent);
        if let Some(strength) = glass {
            // The window tint is the only layer that hides the desktop; everything
            // else is a faint pane on top of it.
            let tint = 1.0 - strength.clamp(0.0, 1.0) * 0.9;
            // Surfaces become tinted panes over the blurred desktop: a see-through
            // base, lighter panes on top, and bright hairline edges.
            let white: Hsla = hex(0xffffff);
            let black: Hsla = hex(0x000000);
            if dark {
                pal.bg = hex(0x0c0c12).opacity(tint);
                pal.side = black.opacity(0.18);
                pal.card = white.opacity(0.06);
                pal.hover = white.opacity(0.10);
                pal.border = white.opacity(0.14);
            } else {
                pal.bg = hex(0xf4f4f8).opacity(tint);
                pal.side = white.opacity(0.18);
                pal.card = white.opacity(0.45);
                pal.hover = white.opacity(0.55);
                pal.border = white.opacity(0.7);
            }
            pal.accent_soft = pal.accent.opacity(if dark { 0.26 } else { 0.18 });
            pal.radius = 18.;
            pal.glass = true;
        }
        pal
    }

    fn solid(dark: bool, accent: u32) -> Self {
        let accent = hex(accent);
        if dark {
            Pal {
                bg: hex(0x0a0a0d),
                side: hex(0x0e0e12),
                card: hex(0x131318),
                hover: hex(0x1c1c23),
                border: hex(0x23232c),
                text: hex(0xededf1),
                muted: hex(0x9494a3),
                faint: hex(0x5f5f6e),
                accent,
                accent_soft: accent.opacity(0.16),
                green: hex(0x34d399),
                red: hex(0xf87171),
                amber: hex(0xfbbf24),
                blue: hex(0x60a5fa),
                radius: 12.,
                glass: false,
            }
        } else {
            Pal {
                bg: hex(0xf6f6f8),
                side: hex(0xefeff3),
                card: hex(0xffffff),
                hover: hex(0xeaeaf0),
                border: hex(0xdfdfe6),
                text: hex(0x17171c),
                muted: hex(0x62626f),
                faint: hex(0x9a9aa8),
                accent,
                accent_soft: accent.opacity(0.12),
                green: hex(0x059669),
                red: hex(0xdc2626),
                amber: hex(0xd97706),
                blue: hex(0x2563eb),
                radius: 12.,
                glass: false,
            }
        }
    }
}

/// Runs a future on the I/O runtime and resolves on whichever executor awaits it.
pub fn io<T: Send + 'static>(
    fut: impl Future<Output = T> + Send + 'static,
) -> impl Future<Output = T> {
    let handle = RT.spawn(fut);
    async move { handle.await.expect("I/O task failed") }
}

pub struct Portreeve {
    pub cfg: Config,
    pub pal: Pal,
    pub page: Page,
    pub conn: ConnState,
    pub(crate) conn_epoch: u64,
    connect_inflight: bool,
    pub snap: Arc<Snapshot>,
    pub loaded: bool,
    refreshing: bool,
    refresh_queued: bool,

    pub stats: HashMap<String, StatSample>,
    pub disk: Option<engine::DiskUsage>,
    pub(crate) disk_at: Option<std::time::Instant>,
    stat_streams: HashMap<String, StreamHandle>,
    stats_tx: async_channel::Sender<(String, StatSample)>,
    pub busy: HashSet<String>,

    pub focus: FocusHandle,
    pub search: Entity<InputState>,
    pub pull_input: Entity<InputState>,
    pub host_input: Entity<InputState>,
    pub pulling: Option<SharedString>,
    pub c_filter: CFilter,
    pub collapsed: HashSet<String>,
    pub c_rows: Vec<CRow>,
    pub k_rows: Vec<KRow>,
    pub image_rows: Vec<usize>,
    pub volume_rows: Vec<usize>,
    pub network_rows: Vec<usize>,
    pub list_scroll: UniformListScrollHandle,
    pub detail: Option<Detail>,
    /// The run or edit form, when it is open; it takes the place of the page.
    pub form: Option<crate::form::ContainerForm>,
    /// The command palette, while it is open.
    pub palette: Option<Entity<gpui_kit::component::command::CommandState>>,
    /// A project's logs, when they are open.
    pub plogs: Option<crate::project::ProjectLogs>,
    /// A compose file being brought up or down.
    pub compose: Option<crate::project::ComposeView>,
    /// The node whose connections the topology highlights.
    pub topo_focus: Option<String>,
    pub dash_edit: bool,
    /// Topology canvas: how far it is panned, nodes the user has moved (by key,
    /// in canvas coordinates), and the drag in progress.
    pub topo_pan: (f32, f32),
    pub topo_pos: HashMap<String, (f32, f32)>,
    pub topo_drag: Option<TopoDrag>,
    /// Whether the last press turned into a drag, so it is not also taken as a click.
    pub topo_moved: bool,
    /// Zoom of the topology canvas; `None` fits the whole graph in the window.
    pub topo_zoom: Option<f32>,
    /// Height available to a page's content, below the top bar and toolbar.
    pub main_h: f32,
    /// The topology options walk-through: current step, and whether it was reopened.
    pub topo_tour: usize,
    /// Recent readings and spikes per container, for the Activity page.
    pub history: HashMap<String, crate::activity::History>,
    pub topo_tour_open: bool,
    /// Width of the area right of the sidebar, for dropping columns when narrow.
    pub main_w: f32,
    pub engine_menu: bool,
    pub config_warning: Option<String>,
    pub install: Option<Install>,
    /// Progress of copying another engine's contents into this one.
    pub import: Option<Install>,
    /// Sorts the engine's events into the troubles worth a notification.
    tracker: crate::notify::Tracker,
    /// A newer release, once one has been found.
    pub update: Option<crate::update::Release>,
    /// What the last look for a newer release came to, for the settings page.
    pub update_note: Option<SharedString>,
    pub update_checking: bool,
    /// Image references the registry has a newer version of.
    pub outdated: HashSet<String>,
    pub image_checking: bool,
    image_checked: Option<std::time::Instant>,

    _incidents: Option<Task<()>>,
    _update: Option<Task<()>>,
    _events: Option<(StreamHandle, Task<()>)>,
    _poll: Option<Task<()>>,
    _stats_task: Task<()>,
    _subs: Vec<Subscription>,
}

impl Portreeve {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (cfg, config_warning) = Config::load();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search…"));
        let pull_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Pull image, e.g. nginx:alpine"));
        let host_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if cfg!(windows) {
                "npipe:////./pipe/name or tcp://host:2375"
            } else {
                "unix:///path/docker.sock or tcp://host:2375"
            })
        });

        let mut subs = vec![
            cx.subscribe_in(&search, window, |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &pull_input,
                window,
                |this, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. }) {
                        this.pull(window, cx);
                    }
                },
            ),
        ];
        subs.push(cx.observe_window_appearance(window, |this, window, cx| {
            this.apply_theme(window, cx);
        }));

        let (stats_tx, stats_rx) = async_channel::bounded::<(String, StatSample)>(1024);
        let stats_task = cx.spawn(async move |this, cx| {
            while let Ok(first) = stats_rx.recv().await {
                // Samples for all containers arrive within the same moment; apply them together.
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let mut batch = vec![first];
                while let Ok(next) = stats_rx.try_recv() {
                    batch.push(next);
                }
                let alive = this.update(cx, |this, cx| {
                    batch.retain(|(id, _)| this.stat_streams.contains_key(id));
                    this.record_stats(&batch, cx);
                    for (id, sample) in batch {
                        if this.stat_streams.contains_key(&id) {
                            this.stats.insert(id, sample);
                        }
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        });

        let page = Page::parse(&cfg.general.start_page);
        let c_filter = if cfg.general.show_stopped {
            CFilter::All
        } else {
            CFilter::Running
        };
        let mut this = Self {
            pal: Pal::new(true, cfg.accent_rgb(), None),
            cfg,
            page,
            conn: ConnState::Connecting(String::new()),
            conn_epoch: 0,
            connect_inflight: false,
            snap: Arc::new(Snapshot::default()),
            loaded: false,
            refreshing: false,
            refresh_queued: false,
            stats: HashMap::new(),
            disk: None,
            disk_at: None,
            stat_streams: HashMap::new(),
            stats_tx,
            busy: HashSet::new(),
            focus: cx.focus_handle(),
            search,
            pull_input,
            host_input,
            pulling: None,
            c_filter,
            collapsed: HashSet::new(),
            c_rows: Vec::new(),
            k_rows: Vec::new(),
            image_rows: Vec::new(),
            volume_rows: Vec::new(),
            network_rows: Vec::new(),
            list_scroll: UniformListScrollHandle::new(),
            detail: None,
            form: None,
            palette: None,
            plogs: None,
            compose: None,
            topo_focus: None,
            dash_edit: false,
            topo_pan: (0., 0.),
            topo_pos: HashMap::new(),
            topo_drag: None,
            topo_moved: false,
            topo_zoom: None,
            main_h: 650.,
            topo_tour: 0,
            history: HashMap::new(),
            topo_tour_open: false,
            main_w: 1000.,
            engine_menu: false,
            config_warning,
            install: None,
            import: None,
            tracker: Default::default(),
            update: None,
            update_note: None,
            update_checking: false,
            outdated: HashSet::new(),
            image_checking: false,
            image_checked: None,
            _incidents: None,
            _update: None,
            _events: None,
            _poll: None,
            _stats_task: stats_task,
            _subs: subs,
        };
        cx.set_global(crate::tray::AppHandle {
            app: cx.entity().downgrade(),
            window: window.window_handle(),
        });
        if this.cfg.tray.enabled && crate::shots::DIR.get().is_none() {
            crate::tray::install(cx);
        }
        // With the icon to come back through, closing the window can leave
        // the app running.
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let keep = weak
                .read_with(cx, |this, _| {
                    this.cfg.tray.enabled && this.cfg.tray.keep_running
                })
                .unwrap_or(false);
            if !keep || !crate::tray::SUPPORTED {
                return true;
            }
            if cfg!(target_os = "macos") {
                cx.hide();
            } else {
                window.minimize_window();
            }
            false
        });
        this.apply_theme(window, cx);
        this.start_poll(window, cx);
        this.watch_for_updates(window, cx);
        this.connect(None, true, window, cx);
        this.focus.focus(window, cx);
        this
    }

    // -- theme & config ----------------------------------------------------

    pub fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = match self.cfg.appearance.theme.to_lowercase().as_str() {
            "light" => false,
            "system" => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            _ => true,
        };
        let glass = self.cfg.appearance.glass;
        let strength = self.cfg.appearance.glass_strength.min(100) as f32 / 100.0;
        let pal = Pal::new(dark, self.cfg.accent_rgb(), glass.then_some(strength));
        window.set_background_appearance(if glass {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Opaque
        });
        // Dialogs, menus and tooltips stay solid so their text is always readable.
        let solid = Pal::solid(dark, self.cfg.accent_rgb());
        self.pal = pal;
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, None, cx);
        let lift = |c: Hsla, by: f32| Hsla {
            l: (c.l + by).clamp(0.0, 1.0),
            ..c
        };
        let mono = self.cfg.appearance.mono_font.clone();
        Theme::update(cx, |t| {
            t.background = pal.bg;
            t.foreground = pal.text;
            t.border = pal.border;
            t.input = pal.border;
            t.muted = pal.hover;
            t.muted_foreground = pal.muted;
            // Nearly solid even in glass mode: a hint of the backdrop, never at the text's expense.
            t.popover = solid.card.opacity(if glass { 0.93 } else { 1.0 });
            t.popover_foreground = pal.text;
            t.secondary = pal.hover;
            t.secondary_hover = lift(pal.hover, if dark { 0.04 } else { -0.04 });
            t.secondary_active = lift(pal.hover, if dark { 0.07 } else { -0.07 });
            t.secondary_foreground = pal.text;
            t.primary = pal.accent;
            t.primary_hover = lift(pal.accent, 0.05);
            t.primary_active = lift(pal.accent, -0.05);
            t.primary_foreground = hex(0xffffff);
            t.button_primary = pal.accent;
            t.button_primary_hover = lift(pal.accent, 0.05);
            t.button_primary_active = lift(pal.accent, -0.05);
            t.button_primary_foreground = hex(0xffffff);
            t.ring = pal.accent;
            t.switch = pal.border;
            t.radius = px(if glass { 10. } else { 8. });
            t.radius_lg = px(pal.radius);
            if !mono.trim().is_empty() {
                t.mono_font_family = mono.into();
            }
        });
        cx.notify();
    }

    /// Changes the configuration, persists it and applies whatever it affects.
    pub fn set_cfg(
        &mut self,
        edit: impl FnOnce(&mut Config),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.cfg.clone();
        edit(&mut self.cfg);
        if let Err(err) = self.cfg.save() {
            window.push_notification(
                Notification::error(format!("Could not save settings: {err}")),
                cx,
            );
        }
        self.config_changed(&before, window, cx);
    }

    fn config_changed(&mut self, before: &Config, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_theme(window, cx);
        if before.general.refresh_interval_ms != self.cfg.general.refresh_interval_ms {
            self.start_poll(window, cx);
        }
        if before.general.live_stats != self.cfg.general.live_stats {
            self.sync_stat_streams();
        }
        cx.notify();
    }

    pub fn reload_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.cfg.clone();
        let (cfg, warning) = Config::load();
        self.cfg = cfg;
        self.config_warning = warning.clone();
        self.config_changed(&before, window, cx);
        let note = match warning {
            Some(w) => Notification::error(format!("Config not loaded: {w}")),
            None => Notification::success("Configuration reloaded"),
        };
        window.push_notification(note, cx);
    }

    // -- connection --------------------------------------------------------

    pub fn docker(&self) -> Option<bollard::Docker> {
        match &self.conn {
            ConnState::Connected(c) => Some(c.docker.clone()),
            _ => None,
        }
    }

    pub fn connected_profile(&self) -> Option<&str> {
        match &self.conn {
            ConnState::Connected(c) => Some(c.info.profile.as_str()),
            _ => None,
        }
    }

    /// Connects to `name` (the default engine when `None`). With `fallback`
    /// the remaining profiles are tried in order if that one is unreachable.
    pub fn connect(
        &mut self,
        name: Option<String>,
        fallback: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let wanted = name.unwrap_or_else(|| self.cfg.general.default_engine.clone());
        let mut profiles: Vec<EngineProfile> = self
            .cfg
            .engines
            .iter()
            .filter(|p| p.name == wanted)
            .cloned()
            .collect();
        if fallback || profiles.is_empty() {
            // Never drift onto another machine on our own.
            profiles.extend(
                self.cfg
                    .engines
                    .iter()
                    .filter(|p| p.name != wanted && p.kind != engine::EngineKind::Remote)
                    .cloned(),
            );
        }
        self.engine_menu = false;
        self.conn_epoch += 1;
        let epoch = self.conn_epoch;
        self.connect_inflight = true;
        let silent = matches!(self.conn, ConnState::Failed(_)) && fallback;
        if !silent {
            self.conn = ConnState::Connecting(wanted.clone());
        }
        self.reset_engine_state();
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let result = io(async move {
                let mut errors = Vec::new();
                for profile in profiles {
                    let name = profile.name.clone();
                    match engine::connect(profile).await {
                        Ok(conn) => return Ok(conn),
                        Err(err) => errors.push(format!("{name}: {err:#}")),
                    }
                }
                Err(errors.join("\n"))
            })
            .await;
            this.update_in(cx, |this, window, cx| {
                if this.conn_epoch != epoch {
                    return;
                }
                this.connect_inflight = false;
                match result {
                    Ok(conn) => {
                        if conn.info.profile != wanted {
                            window.push_notification(
                                Notification::info(format!(
                                    "{wanted} is not reachable — connected to {} instead",
                                    conn.info.profile
                                )),
                                cx,
                            );
                        }
                        this.on_connected(conn, window, cx);
                    }
                    Err(err) => {
                        this.conn = ConnState::Failed(err);
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn reset_engine_state(&mut self) {
        self._events = None;
        self._incidents = None;
        self.stat_streams.clear();
        self.stats.clear();
        self.history.clear();
        self.disk = None;
        self.disk_at = None;
        self.busy.clear();
        self.detail = None;
        self.form = None;
        self.plogs = None;
        self.compose = None;
        self.outdated.clear();
        self.image_checked = None;
        self.image_checking = false;
        self.snap = Arc::new(Snapshot::default());
        self.loaded = false;
        self.refreshing = false;
        self.refresh_queued = false;
        self.pulling = None;
    }

    fn on_connected(&mut self, conn: Connection, window: &mut Window, cx: &mut Context<Self>) {
        let (rx, happenings, handle) = engine::watch_events(conn.docker.clone());
        self.tracker = Default::default();
        self._incidents = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(happening) = happenings.recv().await {
                let alive = this.update_in(cx, |this, window, cx| {
                    if let Some(incident) = this.tracker.observe(&happening) {
                        this.report(&happening, incident, window, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        }));
        let task = cx.spawn_in(window, async move |this, cx| {
            while rx.recv().await.is_ok() {
                // Operations emit bursts of events; one refresh covers them.
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                while rx.try_recv().is_ok() {}
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
        });
        self._events = Some((handle, task));
        self.conn = ConnState::Connected(conn);
        self.refresh(cx);
        cx.notify();
    }

    /// What the tray icon should say right now.
    pub fn tray_summary(&self) -> crate::tray::Summary {
        let mut summary = crate::tray::Summary::default();
        match &self.conn {
            ConnState::Connected(conn) => {
                summary.engine = conn.info.profile.clone();
                summary.connected = true;
            }
            ConnState::Connecting(_) => summary.engine = "Connecting…".into(),
            ConnState::Failed(_) => summary.engine = "No engine connected".into(),
        }
        for c in self.snap.plain() {
            summary.total += 1;
            let running = c.state.is_active();
            summary.running += running as usize;
            if let Some(project) = &c.project {
                match summary.projects.iter_mut().find(|p| p.0 == *project) {
                    Some(entry) => {
                        entry.1 += running as usize;
                        entry.2 += 1;
                    }
                    None => summary
                        .projects
                        .push((project.clone(), running as usize, 1)),
                }
            }
        }
        summary.projects.sort();
        summary
    }

    /// Tells the user about a container that went wrong on its own.
    fn report(
        &mut self,
        happening: &crate::notify::Happening,
        incident: crate::notify::Incident,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::notify::Incident;
        let wanted = &self.cfg.notifications;
        let on = match incident {
            Incident::Exited(_) | Incident::OutOfMemory => wanted.exited,
            Incident::Unhealthy => wanted.unhealthy,
            Incident::RestartLoop(_) => wanted.restart_loop,
        };
        // Helpers of our own come and go without anyone needing to know.
        if !on || happening.name.is_empty() {
            return;
        }
        let name = happening.name.trim_start_matches('/');
        let (title, body) = (incident.title(name), incident.body());
        let id = happening.id.clone();
        let weak = cx.entity().downgrade();
        window.push_notification(
            Notification::warning(body.clone())
                .title(title.clone())
                .on_click(move |_, window, cx| {
                    let id = id.clone();
                    weak.update(cx, |this, cx| {
                        if this.snap.containers.iter().any(|c| c.id == id) {
                            this.form = None;
                            this.open_detail(id, DetailTab::Logs, window, cx);
                        }
                    })
                    .ok();
                }),
            cx,
        );
        if wanted.system && !window.is_window_active() {
            cx.show_system_notification(SystemNotification {
                tag: format!("portreeve-{}", happening.id).into(),
                title: title.into(),
                body: body.into(),
                actions: Vec::new(),
            });
        }
    }

    /// Looks for a newer release now, and once a day from then on.
    pub fn watch_for_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._update = None;
        if !self.cfg.updates.check || crate::shots::DIR.get().is_some() {
            return;
        }
        self._update = Some(cx.spawn_in(window, async move |this, cx| {
            // Not in the way of starting up.
            cx.background_executor().timer(Duration::from_secs(8)).await;
            loop {
                if this
                    .update_in(cx, |this, window, cx| {
                        this.check_for_update(false, window, cx)
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_secs(24 * 60 * 60))
                    .await;
            }
        }));
    }

    /// Asks whether there is a newer release. `asked` is when the user pressed
    /// the button, and so wants to hear the answer either way.
    pub fn check_for_update(&mut self, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = io(crate::update::check()).await;
            this.update_in(cx, |this, window, cx| {
                this.update_checking = false;
                match result {
                    Ok(Some(release)) => {
                        let first = this.update.as_ref() != Some(&release);
                        this.update_note =
                            Some(format!("Version {} is out.", release.version).into());
                        if first {
                            let url = release.url.clone();
                            window.push_notification(
                                Notification::info(format!(
                                    "Portreeve {} is out. Click to see what is new.",
                                    release.version
                                ))
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                                cx,
                            );
                        }
                        this.update = Some(release);
                    }
                    Ok(None) => {
                        this.update = None;
                        this.update_note = Some(
                            format!("{} is the latest version.", crate::update::CURRENT).into(),
                        );
                    }
                    Err(err) if asked => {
                        this.update_note = Some(format!("Could not check: {err:#}").into());
                    }
                    Err(_) => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn start_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let interval = Duration::from_millis(self.cfg.general.refresh_interval_ms.max(500));
        self._poll = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                let alive = this.update_in(cx, |this, window, cx| match this.conn {
                    ConnState::Connected(_) => this.refresh(cx),
                    // Keep trying so the app recovers when the engine comes back.
                    ConnState::Failed(_) if !this.connect_inflight => {
                        this.connect(None, true, window, cx)
                    }
                    _ => {}
                });
                if alive.is_err() {
                    break;
                }
            }
        }));
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        if self.refreshing {
            self.refresh_queued = true;
            return;
        }
        self.refreshing = true;
        if self
            .disk_at
            .is_none_or(|at| at.elapsed() > Duration::from_secs(30))
        {
            self.refresh_disk(cx);
        }
        let epoch = self.conn_epoch;
        cx.spawn(async move |this, cx| {
            let result = io(engine::snapshot(docker)).await;
            this.update(cx, |this, cx| {
                if this.conn_epoch != epoch {
                    return;
                }
                this.refreshing = false;
                match result {
                    Ok(snap) => this.apply_snapshot(snap, cx),
                    Err(err) => {
                        this.reset_engine_state();
                        this.conn = ConnState::Failed(format!("Lost connection: {err:#}"));
                    }
                }
                if std::mem::take(&mut this.refresh_queued) {
                    this.refresh(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn refresh_disk(&mut self, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        self.disk_at = Some(std::time::Instant::now());
        let epoch = self.conn_epoch;
        cx.spawn(async move |this, cx| {
            let result = io(engine::disk_usage(docker)).await;
            this.update(cx, |this, cx| {
                if this.conn_epoch == epoch {
                    if let Ok(disk) = result {
                        this.disk = Some(disk);
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn apply_snapshot(&mut self, snap: Snapshot, cx: &mut Context<Self>) {
        self.snap = Arc::new(snap);
        self.loaded = true;
        self.sync_stat_streams();

        let mut close = false;
        let mut reattach = false;
        if let Some(detail) = &mut self.detail {
            match self.snap.containers.iter().find(|c| c.id == detail.id) {
                None => close = true,
                Some(c) => {
                    // A log stream ends when its container stops; pick it up again on start.
                    if detail.last_state != Some(c.state) {
                        reattach = c.state == CState::Running
                            && detail.last_state.is_some_and(|s| s != CState::Paused);
                        detail.last_state = Some(c.state);
                        self.load_inspect(cx);
                    }
                }
            }
        }
        if close {
            self.detail = None;
        } else if reattach {
            self.start_logs(false, cx);
        }
        let due = self
            .image_checked
            .is_none_or(|at| at.elapsed() > Duration::from_secs(24 * 60 * 60));
        if due && self.cfg.updates.images && crate::shots::DIR.get().is_none() {
            self.check_images(cx);
        }
    }

    /// Asks the registries whether the images here have newer versions.
    pub fn check_images(&mut self, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        if self.image_checking {
            return;
        }
        self.image_checking = true;
        self.image_checked = Some(std::time::Instant::now());
        let mut references: Vec<String> = self
            .snap
            .images
            .iter()
            .filter(|im| !im.dangling)
            .map(|im| im.reference())
            .collect();
        references.dedup();
        let epoch = self.conn_epoch;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outdated = io(engine::outdated_images(docker, references)).await;
            this.update(cx, |this, cx| {
                if this.conn_epoch == epoch {
                    this.outdated = outdated;
                    this.image_checking = false;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Pulls a container's image afresh and replaces the container with one
    /// made from it, keeping its settings and volumes.
    pub fn update_container(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        let Some(c) = self.snap.containers.iter().find(|c| c.id == id) else {
            return;
        };
        let (name, image) = (c.display_name().to_string(), c.image.clone());
        if !self.busy.insert(id.clone()) {
            return;
        }
        let timeout = self.cfg.general.stop_timeout_secs;
        let epoch = self.conn_epoch;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let snapshot_from = docker.clone();
            let result = io(crate::spec::recreate(
                docker,
                id.clone(),
                None,
                true,
                timeout,
                None,
            ))
            .await;
            let snap = match &result {
                Ok(_) => io(engine::snapshot(snapshot_from)).await.ok(),
                Err(_) => None,
            };
            this.update_in(cx, |this, window, cx| {
                if this.conn_epoch != epoch {
                    return;
                }
                this.busy.remove(&id);
                match result {
                    Ok(new_id) => {
                        this.outdated.remove(&image);
                        window.push_notification(
                            Notification::success(format!("Updated {name} to the latest {image}")),
                            cx,
                        );
                        let showing = this.detail.as_ref().is_some_and(|d| d.id == id);
                        match snap {
                            Some(snap) => {
                                this.apply_snapshot(snap, cx);
                                if showing {
                                    this.open_detail(new_id, DetailTab::Overview, window, cx);
                                }
                            }
                            None => this.refresh(cx),
                        }
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("Could not update {name}: {err:#}")),
                            cx,
                        );
                        this.refresh(cx);
                    }
                }
                this.disk_at = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn sync_stat_streams(&mut self) {
        let Some(docker) = self.docker() else { return };
        if !self.cfg.general.live_stats {
            self.stat_streams.clear();
            self.stats.clear();
            return;
        }
        let running: HashSet<&str> = self
            .snap
            .containers
            .iter()
            .filter(|c| c.state == CState::Running)
            .map(|c| c.id.as_str())
            .collect();
        self.stat_streams
            .retain(|id, _| running.contains(id.as_str()));
        self.stats.retain(|id, _| running.contains(id.as_str()));
        for id in running {
            if !self.stat_streams.contains_key(id) {
                let handle =
                    engine::watch_stats(docker.clone(), id.to_string(), self.stats_tx.clone());
                self.stat_streams.insert(id.to_string(), handle);
            }
        }
    }

    // -- navigation --------------------------------------------------------

    pub fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let overlay = self.form.is_some() || self.plogs.is_some() || self.compose.is_some();
        if self.page != page || self.detail.is_some() || overlay {
            self.page = page;
            self.detail = None;
            self.form = None;
            self.plogs = None;
            self.compose = None;
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
            self.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    /// Recomputes which rows each list shows from the snapshot, search and filters.
    pub fn rebuild_rows(&mut self, cx: &App) {
        let q = self.query(cx);
        let snap = self.snap.clone();
        let hit =
            |fields: &[&str]| q.is_empty() || fields.iter().any(|f| f.to_lowercase().contains(&q));

        let visible: Vec<usize> = snap
            .containers
            .iter()
            .enumerate()
            .filter(|(_, c)| c.k8s.is_none())
            .filter(|(_, c)| match self.c_filter {
                CFilter::All => true,
                CFilter::Running => c.state.is_active(),
                CFilter::Stopped => !c.state.is_active(),
            })
            .filter(|(_, c)| {
                hit(&[
                    &c.name,
                    &c.image,
                    &c.id,
                    c.project.as_deref().unwrap_or(""),
                    &c.ports_label(),
                ])
            })
            .map(|(i, _)| i)
            .collect();

        self.c_rows.clear();
        if self.cfg.general.group_by_project {
            let mut projects: Vec<&str> = visible
                .iter()
                .filter_map(|&i| snap.containers[i].project.as_deref())
                .collect();
            projects.sort_unstable();
            projects.dedup();
            for project in projects {
                let members: Vec<usize> = visible
                    .iter()
                    .copied()
                    .filter(|&i| snap.containers[i].project.as_deref() == Some(project))
                    .collect();
                self.c_rows.push(CRow::Group {
                    project: project.to_string(),
                    total: members.len(),
                    running: members
                        .iter()
                        .filter(|&&i| snap.containers[i].state == CState::Running)
                        .count(),
                });
                // Searching should always show its matches.
                if q.is_empty() && self.collapsed.contains(project) {
                    continue;
                }
                self.c_rows.extend(members.into_iter().map(CRow::Item));
            }
            self.c_rows.extend(
                visible
                    .iter()
                    .copied()
                    .filter(|&i| snap.containers[i].project.is_none())
                    .map(CRow::Item),
            );
        } else {
            self.c_rows.extend(visible.into_iter().map(CRow::Item));
        }

        // Kubernetes: namespace > pod > containers, pause containers left out.
        self.k_rows.clear();
        let mut kube: Vec<(usize, &engine::K8s)> = snap
            .containers
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.k8s.as_ref().filter(|k| !k.sandbox).map(|k| (i, k)))
            .filter(|(i, _)| match self.c_filter {
                CFilter::All => true,
                CFilter::Running => snap.containers[*i].state.is_active(),
                CFilter::Stopped => !snap.containers[*i].state.is_active(),
            })
            .filter(|(i, k)| {
                hit(&[
                    &k.namespace,
                    &k.pod,
                    &k.container,
                    &snap.containers[*i].image,
                ])
            })
            .collect();
        kube.sort_by(|a, b| {
            (&a.1.namespace, &a.1.pod, &a.1.container).cmp(&(
                &b.1.namespace,
                &b.1.pod,
                &b.1.container,
            ))
        });
        let mut at = 0;
        while at < kube.len() {
            let ns = &kube[at].1.namespace;
            let ns_end = at
                + kube[at..]
                    .iter()
                    .take_while(|(_, k)| &k.namespace == ns)
                    .count();
            let mut pods = 0;
            let header = self.k_rows.len();
            self.k_rows.push(KRow::Namespace {
                name: ns.clone(),
                pods: 0,
            });
            let ns_open = !q.is_empty() || !self.collapsed.contains(&format!("ns:{ns}"));
            while at < ns_end {
                let pod = &kube[at].1.pod;
                let pod_end = at
                    + kube[at..ns_end]
                        .iter()
                        .take_while(|(_, k)| &k.pod == pod)
                        .count();
                pods += 1;
                if ns_open {
                    let members = &kube[at..pod_end];
                    self.k_rows.push(KRow::Pod {
                        namespace: ns.clone(),
                        name: pod.clone(),
                        total: members.len(),
                        running: members
                            .iter()
                            .filter(|(i, _)| snap.containers[*i].state == CState::Running)
                            .count(),
                    });
                    if !q.is_empty() || !self.collapsed.contains(&format!("pod:{ns}/{pod}")) {
                        self.k_rows
                            .extend(members.iter().map(|(i, _)| KRow::Item(*i)));
                    }
                }
                at = pod_end;
            }
            if let KRow::Namespace { pods: n, .. } = &mut self.k_rows[header] {
                *n = pods;
            }
        }

        self.image_rows = (0..snap.images.len())
            .filter(|&i| {
                let im = &snap.images[i];
                hit(&[&im.name, &im.tag, &im.id])
            })
            .collect();
        self.volume_rows = (0..snap.volumes.len())
            .filter(|&i| {
                let v = &snap.volumes[i];
                hit(&[&v.name, &v.driver])
            })
            .collect();
        self.network_rows = (0..snap.networks.len())
            .filter(|&i| {
                let n = &snap.networks[i];
                hit(&[&n.name, &n.driver, &n.subnet])
            })
            .collect();
    }

    // -- actions -----------------------------------------------------------

    /// Runs `act`, asking first when it destroys something and the user wants to be asked.
    pub fn request(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let question: Option<(String, String, &str)> = match &act {
            Act::Container {
                name,
                op: ContainerOp::Remove,
                ..
            } => Some((
                format!("Remove {name}?"),
                "The container and its writable layer are deleted. Named volumes are kept.".into(),
                "Remove",
            )),
            Act::Container {
                name,
                op: ContainerOp::Kill,
                ..
            } => Some((
                format!("Kill {name}?"),
                "The container is stopped immediately without a graceful shutdown.".into(),
                "Kill",
            )),
            Act::Project {
                project,
                op: ContainerOp::Remove,
            } => Some((
                format!("Remove project {project}?"),
                "Every container in this Compose project is stopped and deleted. Volumes are kept."
                    .into(),
                "Remove all",
            )),
            Act::RemoveImage { reference, in_use } => Some((
                format!("Remove image {reference}?"),
                if *in_use {
                    "Containers are using this image, so it is removed by force.".into()
                } else {
                    "The image is deleted from this engine.".into()
                },
                "Remove",
            )),
            Act::RemoveVolume(name) => Some((
                format!("Remove volume {name}?"),
                "All data stored in this volume is permanently deleted.".into(),
                "Remove",
            )),
            Act::RemoveNetwork { name, .. } => Some((
                format!("Remove network {name}?"),
                "The network is deleted from this engine.".into(),
                "Remove",
            )),
            Act::Prune(kind) => Some((
                format!("Remove all {}?", kind.noun()),
                match kind {
                    PruneKind::Volumes => {
                        "Every volume not used by a container is deleted, including its data."
                            .into()
                    }
                    PruneKind::Images => "Every image not used by a container is deleted.".into(),
                    _ => "This cannot be undone.".into(),
                },
                "Clean up",
            )),
            _ => None,
        };
        let Some((title, description, ok)) =
            question.filter(|_| self.cfg.general.confirm_destructive)
        else {
            self.perform(act, window, cx);
            return;
        };
        let weak = cx.entity().downgrade();
        let title = SharedString::from(title);
        let description = SharedString::from(description);
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let weak = weak.clone();
            let act = act.clone();
            alert
                .bg(cx.theme().popover)
                .title(title.clone())
                .description(description.clone())
                .show_cancel(true)
                .ok_text(ok)
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    weak.update(cx, |this, cx| this.perform(act.clone(), window, cx))
                        .ok();
                    true
                })
        });
    }

    fn perform(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        let timeout = self.cfg.general.stop_timeout_secs;
        let (keys, fut): (Vec<String>, BoxFuture<'static, anyhow::Result<String>>) = match act {
            Act::Container { id, name, op } => (
                vec![id.clone()],
                async move {
                    engine::container_op(docker, id, op, timeout).await?;
                    Ok(format!("{} {name}", op.past()))
                }
                .boxed(),
            ),
            Act::Project { project, op } => {
                let ids: Vec<String> = self
                    .snap
                    .containers
                    .iter()
                    .filter(|c| c.project.as_deref() == Some(project.as_str()))
                    .filter(|c| match op {
                        ContainerOp::Start => !c.state.is_active(),
                        ContainerOp::Stop => c.state.is_active(),
                        _ => true,
                    })
                    .map(|c| c.id.clone())
                    .collect();
                let run_ids = ids.clone();
                (
                    ids,
                    async move {
                        // Compose projects start in dependency order and stop in reverse.
                        let _ = run_ids;
                        let n = engine::project_op(docker, project.clone(), op, timeout).await?;
                        Ok(format!(
                            "{} {n} container{} in {project}",
                            op.past(),
                            if n == 1 { "" } else { "s" }
                        ))
                    }
                    .boxed(),
                )
            }
            Act::RemoveImage { reference, in_use } => (
                vec![reference.clone()],
                async move {
                    engine::remove_image(docker, reference.clone(), in_use).await?;
                    Ok(format!("Removed {reference}"))
                }
                .boxed(),
            ),
            Act::RemoveVolume(name) => (
                vec![name.clone()],
                async move {
                    engine::remove_volume(docker, name.clone()).await?;
                    Ok(format!("Removed volume {name}"))
                }
                .boxed(),
            ),
            Act::RemoveNetwork { id, name } => (
                vec![id.clone()],
                async move {
                    engine::remove_network(docker, id).await?;
                    Ok(format!("Removed network {name}"))
                }
                .boxed(),
            ),
            Act::Prune(kind) => (
                vec![format!("prune:{kind:?}")],
                engine::prune(docker, kind).boxed(),
            ),
        };
        self.busy.extend(keys.iter().cloned());
        cx.notify();
        let epoch = self.conn_epoch;
        cx.spawn_in(window, async move |this, cx| {
            let result = io(fut).await;
            this.update_in(cx, |this, window, cx| {
                if this.conn_epoch != epoch {
                    return;
                }
                for key in &keys {
                    this.busy.remove(key);
                }
                let note = match result {
                    Ok(message) => Notification::success(message),
                    Err(err) => Notification::error(format!("{err:#}")),
                };
                window.push_notification(note, cx);
                this.disk_at = None;
                this.refresh(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reference = self.pull_input.read(cx).value().trim().to_string();
        self.pull_reference(reference, window, cx);
    }

    pub fn pull_reference(
        &mut self,
        reference: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(docker) = self.docker() else { return };
        if reference.is_empty() || self.pulling.is_some() {
            return;
        }
        self.pulling = Some(format!("Pulling {reference}…").into());
        cx.notify();
        let (tx, rx) = async_channel::bounded::<String>(256);
        let epoch = self.conn_epoch;
        cx.spawn_in(window, async move |this, cx| {
            let pull = io(engine::pull_image(docker, reference.clone(), tx));
            let progress = async {
                while let Ok(mut line) = rx.recv().await {
                    while let Ok(newer) = rx.try_recv() {
                        line = newer;
                    }
                    let ok = this.update(cx, |this, cx| {
                        if this.pulling.is_some() {
                            this.pulling = Some(line.into());
                            cx.notify();
                        }
                    });
                    if ok.is_err() {
                        break;
                    }
                }
            };
            // The progress channel closes when the pull finishes.
            let (result, _) = futures_util::future::join(pull, progress).await;
            this.update_in(cx, |this, window, cx| {
                if this.conn_epoch != epoch {
                    return;
                }
                this.pulling = None;
                let note = match result {
                    Ok(()) => {
                        this.outdated.remove(&reference);
                        if this.pull_input.read(cx).value().trim() == reference {
                            this.pull_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        Notification::success(format!("Pulled {reference}"))
                    }
                    Err(err) => Notification::error(format!("Pull failed: {err:#}")),
                };
                window.push_notification(note, cx);
                this.disk_at = None;
                this.refresh(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // -- container detail --------------------------------------------------

    pub fn open_detail(
        &mut self,
        id: String,
        tab: DetailTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let log_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter logs…"));
        let sub = cx.subscribe_in(&log_filter, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        });
        let last_state = self
            .snap
            .containers
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.state);
        // Stay on the list the container was opened from; elsewhere pick its home.
        if !matches!(
            self.page,
            Page::Containers | Page::Kubernetes | Page::Topology
        ) {
            let kube = self
                .snap
                .containers
                .iter()
                .any(|c| c.id == id && c.k8s.is_some());
            self.page = if kube {
                Page::Kubernetes
            } else {
                Page::Containers
            };
        }
        self.detail = Some(Detail {
            id,
            tab,
            logs: VecDeque::new(),
            follow: self.cfg.logs.follow,
            timestamps: self.cfg.logs.timestamps,
            log_scroll: UniformListScrollHandle::new(),
            inspect_scroll: UniformListScrollHandle::new(),
            log_filter,
            inspect: None,
            inspect_lines: Arc::new(Vec::new()),
            shell: None,
            files: None,
            last_state,
            _shell_sub: None,
            _log_stream: None,
            _log_task: None,
            _filter_sub: sub,
        });
        self.start_logs(true, cx);
        self.load_inspect(cx);
        cx.notify();
    }

    /// Shows the Shell tab, opening a shell if there is none (or a new one,
    /// with `fresh`).
    pub fn open_shell(&mut self, fresh: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        let pal = self.pal;
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        let Some(detail) = &mut self.detail else {
            return;
        };
        let running = self
            .snap
            .containers
            .iter()
            .any(|c| c.id == detail.id && c.state == CState::Running);
        detail.tab = DetailTab::Shell;
        if fresh {
            detail.shell = None;
        }
        if detail.shell.is_none() && running {
            let id = detail.id.clone();
            let shell = cx.new(|cx| crate::terminal::TerminalView::new(docker, id, pal, mono, cx));
            // The tab shows when the shell has ended.
            detail._shell_sub = Some(cx.observe(&shell, |_, _, cx| cx.notify()));
            detail.shell = Some(shell);
        }
        if let Some(shell) = &detail.shell {
            let focus = shell.read(cx).focus.clone();
            focus.focus(window, cx);
        }
        cx.notify();
    }

    /// (Re)attaches the log stream. `history` refetches the configured tail;
    /// without it only new output is appended to what is already shown.
    pub fn start_logs(&mut self, history: bool, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        let tail = if history { self.cfg.logs.tail } else { 0 };
        let Some(detail) = &mut self.detail else {
            return;
        };
        if history {
            detail.logs.clear();
        }
        let id = detail.id.clone();
        let (rx, handle) = engine::watch_logs(docker, id.clone(), tail, detail.timestamps);
        let max_lines = self.cfg.logs.max_lines;
        let task = cx.spawn(async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                let mut batch = vec![first];
                while batch.len() < 5000 {
                    match rx.try_recv() {
                        Ok(line) => batch.push(line),
                        Err(_) => break,
                    }
                }
                let alive = this.update(cx, |this, cx| {
                    let Some(detail) = this.detail.as_mut().filter(|d| d.id == id) else {
                        return false;
                    };
                    for line in batch {
                        detail.logs.push_back((line.text.into(), line.stderr));
                    }
                    while detail.logs.len() > max_lines {
                        detail.logs.pop_front();
                    }
                    if detail.follow {
                        detail.log_scroll.scroll_to_bottom();
                    }
                    cx.notify();
                    true
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
                // One repaint per frame is plenty, however fast a container logs.
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
        });
        detail._log_stream = Some(handle);
        detail._log_task = Some(task);
    }

    fn load_inspect(&mut self, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        let Some(id) = self.detail.as_ref().map(|d| d.id.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = io(engine::inspect_container(docker, id.clone())).await;
            this.update(cx, |this, cx| {
                let Some(detail) = this.detail.as_mut().filter(|d| d.id == id) else {
                    return;
                };
                if let Ok(value) = result {
                    let pretty = serde_json::to_string_pretty(&value).unwrap_or_default();
                    detail.inspect_lines = Arc::new(
                        pretty
                            .lines()
                            .map(|l| SharedString::from(l.to_string()))
                            .collect(),
                    );
                    detail.inspect = Some(value);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Offers to install or start Docker Engine, showing exactly what will run.
    pub fn request_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::install::{self, Plan};
        if self.install.as_ref().is_some_and(|i| i.running) {
            return;
        }
        let plan = install::plan();
        if let Some(reason) = install::blocker(plan) {
            // Something only the user can do; say what, and show it in Settings too.
            if plan == Plan::NeedsHomebrew {
                cx.open_url("https://brew.sh");
            }
            self.install = Some(Install {
                lines: Vec::new(),
                running: false,
                error: Some(reason.clone().into()),
            });
            window.push_notification(Notification::info(reason), cx);
            cx.notify();
            return;
        }
        let commands = install::commands(plan).join("  ·  ");
        let (title, description, ok) = match plan {
            Plan::Install | Plan::InstallBinaries => (
                "Install Colima?",
                format!(
                    "Colima runs Docker Engine in a small Linux virtual machine, separate from your other engines. \
                     This downloads a few hundred MB and can take several minutes. It runs: {commands}"
                ),
                "Install",
            ),
            _ => (
                "Start Colima?",
                format!(
                    "This starts the Colima virtual machine and its Docker Engine. It runs: {commands}"
                ),
                "Start",
            ),
        };
        let weak = cx.entity().downgrade();
        let description = SharedString::from(description);
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let weak = weak.clone();
            alert
                .bg(cx.theme().popover)
                .title(title)
                .description(description.clone())
                .show_cancel(true)
                .ok_text(ok)
                .on_ok(move |_, window, cx| {
                    weak.update(cx, |this, cx| this.run_install(plan, window, cx))
                        .ok();
                    true
                })
        });
    }

    fn run_install(
        &mut self,
        plan: crate::install::Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.install = Some(Install {
            lines: Vec::new(),
            running: true,
            error: None,
        });
        cx.notify();
        let (tx, rx) = async_channel::bounded::<String>(1024);
        cx.spawn_in(window, async move |this, cx| {
            let job = io(crate::install::run(plan, tx));
            let progress = async {
                while let Ok(line) = rx.recv().await {
                    let ok = this.update(cx, |this, cx| {
                        if let Some(install) = &mut this.install {
                            install.lines.push(line.into());
                            let extra = install.lines.len().saturating_sub(200);
                            install.lines.drain(..extra);
                        }
                        cx.notify();
                    });
                    if ok.is_err() {
                        break;
                    }
                }
            };
            let (result, _) = futures_util::future::join(job, progress).await;
            this.update_in(cx, |this, window, cx| {
                let Some(install) = &mut this.install else {
                    return;
                };
                install.running = false;
                match result {
                    Ok(()) => {
                        window.push_notification(Notification::success("Colima is running"), cx);
                        let docker = this
                            .cfg
                            .engines
                            .iter()
                            .find(|e| e.kind == engine::EngineKind::Colima && e.host.is_none())
                            .map(|e| e.name.clone());
                        this.connect(docker, false, window, cx);
                    }
                    Err(err) => {
                        install.error = Some(format!("{err:#}").into());
                        window.push_notification(
                            Notification::error("Colima setup failed — see Settings for details"),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Moves a dashboard section up (-1) or down (+1).
    pub fn move_widget(
        &mut self,
        key: &'static str,
        by: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_cfg(
            |c| {
                let w = &mut c.dashboard.widgets;
                if let Some(at) = w.iter().position(|k| k == key) {
                    let to = at as isize + by;
                    if to >= 0 && (to as usize) < w.len() {
                        w.swap(at, to as usize);
                    }
                }
            },
            window,
            cx,
        );
    }

    /// Puts the dragged dashboard section where `target` is.
    pub fn drop_widget(
        &mut self,
        dragged: &'static str,
        target: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dragged == target {
            return;
        }
        self.set_cfg(
            |c| {
                let w = &mut c.dashboard.widgets;
                let (Some(from), Some(to)) = (
                    w.iter().position(|k| k == dragged),
                    w.iter().position(|k| k == target),
                ) else {
                    return;
                };
                let item = w.remove(from);
                w.insert(to, item);
            },
            window,
            cx,
        );
    }

    /// Shows or hides a dashboard section.
    pub fn toggle_widget(
        &mut self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_cfg(
            |c| {
                let w = &mut c.dashboard.widgets;
                match w.iter().position(|k| k == key) {
                    Some(at) => {
                        w.remove(at);
                    }
                    None => w.push(key.to_string()),
                }
            },
            window,
            cx,
        );
    }

    /// Offers to copy everything from the engine profile `from` into the connected one.
    pub fn request_import(&mut self, from: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.import.as_ref().is_some_and(|i| i.running) {
            return;
        }
        let Some(into) = self.connected_profile().map(str::to_string) else {
            return;
        };
        let weak = cx.entity().downgrade();
        let title = SharedString::from(format!("Import everything from {from}?"));
        let description = SharedString::from(format!(
            "Images, volumes with their data, networks and containers are copied from {from} into {into}. \
             Anything that already exists in {into} is left as it is, and nothing is removed from {from}. \
             Containers arrive stopped. Large images and volumes can take a while; for a consistent copy \
             of a database volume, stop its container in {from} first."
        ));
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let weak = weak.clone();
            let from = from.clone();
            alert
                .bg(cx.theme().popover)
                .title(title.clone())
                .description(description.clone())
                .show_cancel(true)
                .ok_text("Import")
                .on_ok(move |_, window, cx| {
                    weak.update(cx, |this, cx| this.run_import(from.clone(), window, cx))
                        .ok();
                    true
                })
        });
    }

    fn run_import(&mut self, from: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dst) = self.docker() else { return };
        let Some(profile) = self.cfg.engines.iter().find(|e| e.name == from).cloned() else {
            return;
        };
        self.import = Some(Install {
            lines: Vec::new(),
            running: true,
            error: None,
        });
        cx.notify();
        let (tx, rx) = async_channel::bounded::<String>(1024);
        let epoch = self.conn_epoch;
        cx.spawn_in(window, async move |this, cx| {
            let job = io(async move {
                let src = engine::connect(profile).await?;
                crate::migrate::import_all(src.docker.clone(), dst, None, tx).await
            });
            let progress = async {
                while let Ok(line) = rx.recv().await {
                    let ok = this.update(cx, |this, cx| {
                        if let Some(import) = &mut this.import {
                            import.lines.push(line.into());
                            let extra = import.lines.len().saturating_sub(400);
                            import.lines.drain(..extra);
                        }
                        cx.notify();
                    });
                    if ok.is_err() {
                        break;
                    }
                }
            };
            let (result, _) = futures_util::future::join(job, progress).await;
            this.update_in(cx, |this, window, cx| {
                let Some(import) = &mut this.import else {
                    return;
                };
                import.running = false;
                let note = match result {
                    Ok(summary) if summary.failed == 0 => Notification::success(summary.describe()),
                    Ok(summary) => {
                        import.error = Some(
                            "Some items could not be copied — scroll up for the lines in red."
                                .into(),
                        );
                        Notification::warning(summary.describe())
                    }
                    Err(err) => {
                        import.error = Some(format!("{err:#}").into());
                        Notification::error(format!("Import failed: {err:#}"))
                    }
                };
                window.push_notification(note, cx);
                if this.conn_epoch == epoch {
                    this.disk_at = None;
                    this.refresh(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn copy(
        &self,
        text: impl Into<String>,
        what: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        window.push_notification(Notification::info(format!("Copied {what}")), cx);
    }
}
