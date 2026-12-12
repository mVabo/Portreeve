//! User configuration, stored as TOML in `~/.config/portreeve/config.toml`
//! (`%APPDATA%\portreeve\config.toml` on Windows). Override the location with
//! the `PORTREEVE_CONFIG` environment variable.

use crate::engine::{EngineKind, EngineProfile};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub appearance: Appearance,
    pub logs: Logs,
    pub dashboard: Dashboard,
    pub topology: Topology,
    pub notifications: Notifications,
    pub updates: Updates,
    pub tray: Tray,
    /// Engine profiles. The one named by `general.default_engine` is tried first.
    #[serde(rename = "engine")]
    pub engines: Vec<EngineProfile>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// Name of the engine profile to connect to on startup.
    pub default_engine: String,
    /// If the default engine is unreachable, try the other profiles in order.
    pub auto_fallback: bool,
    /// Safety-net polling interval. Live updates come from the engine's event
    /// stream; this only covers changes that emit no event.
    pub refresh_interval_ms: u64,
    /// Ask before removing or pruning things.
    pub confirm_destructive: bool,
    /// Page shown on startup: dashboard, containers, images, volumes, networks.
    pub start_page: String,
    /// Show stopped containers in the container list by default.
    pub show_stopped: bool,
    /// Group containers by Compose project.
    pub group_by_project: bool,
    /// Seconds to wait for a container to stop before it is killed.
    pub stop_timeout_secs: i32,
    /// Stream live CPU / memory statistics for running containers.
    pub live_stats: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// dark, light or system.
    pub theme: String,
    /// orange, violet, blue, cyan, emerald, amber, rose, or a hex colour like "#7c3aed".
    pub accent: String,
    /// Tighter rows in lists.
    /// Translucent "liquid glass" surfaces over a blurred desktop.
    pub glass: bool,
    /// How see-through the window is in glass mode, 0 (solid) to 100.
    pub glass_strength: u8,
    pub compact: bool,
    pub sidebar_collapsed: bool,
    /// Monospace font used for logs and inspect output.
    pub mono_font: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Logs {
    /// Lines of history fetched when a log view opens.
    pub tail: u32,
    /// Lines kept in memory per log view.
    pub max_lines: usize,
    pub timestamps: bool,
    pub follow: bool,
}

/// The icon in the menu bar (macOS) or notification area (Windows).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Tray {
    /// Show the icon, with the number of running containers and the projects.
    pub enabled: bool,
    /// Closing the window leaves Portreeve running behind the icon, so that
    /// notifications keep coming.
    pub keep_running: bool,
}

impl Default for Tray {
    fn default() -> Self {
        Self {
            enabled: true,
            keep_running: false,
        }
    }
}

/// Which troubles Portreeve speaks up about.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Notifications {
    /// A container stopped on its own with an error, or ran out of memory.
    pub exited: bool,
    /// A container's health check started failing.
    pub unhealthy: bool,
    /// A container keeps going down and coming back.
    pub restart_loop: bool,
    /// Also post to the system's notifications while the window is in the background.
    pub system: bool,
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            exited: true,
            unhealthy: true,
            restart_loop: true,
            system: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    /// Ask GitHub once a day whether there is a newer Portreeve.
    pub check: bool,
    /// Ask the registries once a day whether the images here have newer versions.
    pub images: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            check: true,
            images: true,
        }
    }
}

/// Dashboard sections, by key and title, in their default order.
pub const WIDGETS: &[(&str, &str)] = &[
    ("counts", "Overview"),
    ("usage", "System usage"),
    ("running", "Running containers"),
    ("engine", "Engine"),
    ("cleanup", "Clean up"),
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Topology {
    /// Layers left out of the graph: ports, volumes, networks.
    pub hidden: Vec<String>,
    /// Place ports, networks and volumes level with what they connect to,
    /// instead of stacking each column from the top.
    pub align: bool,
    /// Animate a pulse along the connections of running containers.
    pub pulse: bool,
    /// Colour of the pulse: green or blue.
    pub pulse_color: String,
    /// Shape of the pulse: line (a bright stretch) or dot (a small circle).
    pub pulse_shape: String,
    /// Space between the columns, in percent of the automatic spacing (50–300).
    pub spacing: u32,
    /// Thickness of the connection lines, in pixels (1–4).
    pub line_width: f32,
    /// Whether the first-visit walk-through of these options has been completed.
    pub intro_done: bool,
}

impl Default for Topology {
    fn default() -> Self {
        Self {
            hidden: Vec::new(),
            align: true,
            pulse: true,
            pulse_color: "green".into(),
            pulse_shape: "line".into(),
            spacing: 100,
            line_width: 1.5,
            intro_done: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Dashboard {
    /// Sections shown, top to bottom: counts, usage, running, engine, cleanup.
    pub widgets: Vec<String>,
}

impl Default for Dashboard {
    fn default() -> Self {
        Self {
            widgets: WIDGETS.iter().map(|(k, _)| k.to_string()).collect(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            general: General::default(),
            appearance: Appearance::default(),
            logs: Logs::default(),
            dashboard: Dashboard::default(),
            topology: Topology::default(),
            notifications: Notifications::default(),
            updates: Updates::default(),
            tray: Tray::default(),
            engines: default_engines(),
        }
    }
}

impl Default for General {
    fn default() -> Self {
        Self {
            // Colima does not run on Windows.
            default_engine: if cfg!(windows) {
                "Docker Engine"
            } else {
                "Colima"
            }
            .into(),
            auto_fallback: true,
            refresh_interval_ms: 5000,
            confirm_destructive: true,
            start_page: "dashboard".into(),
            show_stopped: true,
            group_by_project: true,
            stop_timeout_secs: 10,
            live_stats: true,
        }
    }
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            accent: "orange".into(),
            glass: true,
            glass_strength: 50,
            compact: false,
            sidebar_collapsed: false,
            mono_font: if cfg!(windows) { "Consolas" } else { "Menlo" }.into(),
        }
    }
}

impl Default for Logs {
    fn default() -> Self {
        Self {
            tail: 500,
            max_lines: 20_000,
            timestamps: false,
            follow: true,
        }
    }
}

pub fn default_engines() -> Vec<EngineProfile> {
    if cfg!(windows) {
        // Docker Desktop and Rancher Desktop serve the same named pipe there,
        // so one profile covers both.
        return vec![EngineProfile {
            name: "Docker Engine".into(),
            kind: EngineKind::Docker,
            host: None,
            cert_path: None,
        }];
    }
    vec![
        EngineProfile {
            name: "Colima".into(),
            kind: EngineKind::Colima,
            host: None,
            cert_path: None,
        },
        EngineProfile {
            name: "Docker Engine".into(),
            kind: EngineKind::Docker,
            host: None,
            cert_path: None,
        },
        EngineProfile {
            name: "Moby".into(),
            kind: EngineKind::Moby,
            host: None,
            cert_path: None,
        },
    ]
}

pub const ACCENTS: &[(&str, u32)] = &[
    ("orange", 0xf97316),
    ("violet", 0x8b5cf6),
    ("blue", 0x3b82f6),
    ("cyan", 0x06b6d4),
    ("emerald", 0x10b981),
    ("amber", 0xf59e0b),
    ("rose", 0xf43f5e),
];

impl Config {
    pub fn path() -> PathBuf {
        if let Some(p) = std::env::var_os("PORTREEVE_CONFIG") {
            return PathBuf::from(p);
        }
        let dir = if cfg!(windows) {
            dirs::config_dir()
        } else {
            dirs::home_dir().map(|home| home.join(".config"))
        };
        dir.unwrap_or_else(|| PathBuf::from("."))
            .join("portreeve")
            .join("config.toml")
    }

    /// Loads the config, writing the defaults on first run. A file that fails
    /// to parse is left untouched and reported, and the defaults are used.
    pub fn load() -> (Self, Option<String>) {
        let path = Self::path();
        match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Config>(&text) {
                Ok(mut cfg) => {
                    cfg.normalize();
                    (cfg, None)
                }
                Err(err) => (
                    Config::default(),
                    Some(format!("{}: {err}", path.display())),
                ),
            },
            Err(_) => {
                let cfg = Config::default();
                let _ = cfg.save();
                (cfg, None)
            }
        }
    }

    fn normalize(&mut self) {
        if self.engines.is_empty() {
            self.engines = default_engines();
        }
        // Configs written before Colima became its own engine lack the profile.
        if !cfg!(windows) && !self.engines.iter().any(|e| e.kind == EngineKind::Colima) {
            self.engines.push(EngineProfile {
                name: "Colima".into(),
                kind: EngineKind::Colima,
                host: None,
                cert_path: None,
            });
        }
        self.general.refresh_interval_ms = self.general.refresh_interval_ms.max(500);
        self.logs.max_lines = self.logs.max_lines.max(100);
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let body = toml::to_string_pretty(self)?;
        let (remote, local) = if cfg!(windows) {
            ("tcp://server:2376", "npipe:////./pipe/name")
        } else {
            (
                "ssh://user@server or tcp://server:2376",
                "unix:///path/to.sock",
            )
        };
        let text = format!(
            "# Portreeve configuration. Edited by the app's Settings page; safe to edit by hand.\n\
             # Engine kinds: \"docker\" (Docker Engine, the default), \"moby\", \"colima\" or \"remote\" (host = {remote}, optional cert_path).\n\
             # Set `host` on an engine ({local} or tcp://host:2375) to skip auto-discovery.\n\n{body}"
        );
        std::fs::write(path, text)?;
        Ok(())
    }

    pub fn accent_rgb(&self) -> u32 {
        let a = self.appearance.accent.trim().to_lowercase();
        if let Some((_, rgb)) = ACCENTS.iter().find(|(n, _)| *n == a) {
            return *rgb;
        }
        let hex = a.trim_start_matches('#');
        if hex.len() == 6 {
            if let Ok(v) = u32::from_str_radix(hex, 16) {
                return v;
            }
        }
        ACCENTS[0].1
    }
}
