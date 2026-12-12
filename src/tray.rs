//! The icon in the menu bar (macOS) or notification area (Windows): how many
//! containers are running, and starting or stopping a project without opening
//! the window. Linux has no single way to show one without GTK, so it has none.

use crate::app::{Act, Portreeve};
use crate::engine::ContainerOp;
use gpui_kit::*;

/// What the icon and its menu show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// The engine's name, or why there is none.
    pub engine: String,
    pub connected: bool,
    pub running: usize,
    pub total: usize,
    /// Compose projects: name, running, total.
    pub projects: Vec<(String, usize, usize)>,
}

impl Summary {
    pub fn status(&self) -> String {
        if !self.connected {
            return self.engine.clone();
        }
        format!(
            "{} · {} of {} running",
            self.engine, self.running, self.total
        )
    }
}

/// What a line of the menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Open,
    Quit,
    Project(String, ContainerOp),
}

impl Pick {
    pub fn id(&self) -> String {
        match self {
            Pick::Open => "open".into(),
            Pick::Quit => "quit".into(),
            Pick::Project(name, op) => {
                let verb = match op {
                    ContainerOp::Start => "start",
                    ContainerOp::Stop => "stop",
                    _ => "restart",
                };
                format!("{verb}:{name}")
            }
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "open" => return Some(Pick::Open),
            "quit" => return Some(Pick::Quit),
            _ => {}
        }
        let (verb, name) = id.split_once(':')?;
        let op = match verb {
            "start" => ContainerOp::Start,
            "stop" => ContainerOp::Stop,
            "restart" => ContainerOp::Restart,
            _ => return None,
        };
        Some(Pick::Project(name.to_string(), op))
    }
}

/// Where the tray finds the app when a menu line is picked.
pub struct AppHandle {
    pub app: WeakEntity<Portreeve>,
    pub window: AnyWindowHandle,
}

impl Global for AppHandle {}

#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn act(pick: Pick, cx: &mut App) {
    match pick {
        Pick::Quit => cx.quit(),
        Pick::Open => {
            cx.activate(true);
            if let Some(handle) = cx.try_global::<AppHandle>() {
                let window = handle.window;
                window
                    .update(cx, |_, window, _| window.activate_window())
                    .ok();
            }
        }
        Pick::Project(project, op) => {
            let Some(handle) = cx.try_global::<AppHandle>() else {
                return;
            };
            let (app, window) = (handle.app.clone(), handle.window);
            window
                .update(cx, |_, window, cx| {
                    app.update(cx, |this, cx| {
                        this.request(Act::Project { project, op }, window, cx)
                    })
                    .ok();
                })
                .ok();
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
mod imp {
    use super::*;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    pub struct Tray {
        icon: TrayIcon,
        shown: Option<Summary>,
    }

    impl Global for Tray {}

    /// A shipping container drawn in code: an outline with ribs. macOS tints
    /// it to suit the menu bar; elsewhere it is drawn in the accent colour.
    fn glyph() -> Icon {
        const SIZE: usize = 44;
        let mut rgba = vec![0u8; SIZE * SIZE * 4];
        let (left, right, top, bottom) = (5, 38, 11, 32);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let inside = (left..=right).contains(&x) && (top..=bottom).contains(&y);
                let edge =
                    inside && (x < left + 3 || x > right - 3 || y < top + 3 || y > bottom - 3);
                let corner = (x < left + 2 || x > right - 2) && (y < top + 2 || y > bottom - 2);
                let rib = inside
                    && (top + 6..=bottom - 6).contains(&y)
                    && [12, 13, 19, 20, 26, 27, 33, 34].contains(&(x - left + 5));
                if (edge || rib) && !corner {
                    let at = (y * SIZE + x) * 4;
                    let color = if cfg!(target_os = "macos") {
                        [0, 0, 0, 255]
                    } else {
                        [0xf9, 0x73, 0x16, 255]
                    };
                    rgba[at..at + 4].copy_from_slice(&color);
                }
            }
        }
        Icon::from_rgba(rgba, SIZE as u32, SIZE as u32).expect("a square of pixels")
    }

    fn menu(summary: &Summary) -> Option<Menu> {
        let menu = Menu::new();
        let line = |pick: Pick, text: &str| MenuItem::with_id(pick.id(), text, true, None);
        menu.append(&MenuItem::new(summary.status(), false, None))
            .ok()?;
        menu.append(&line(Pick::Open, "Open Portreeve")).ok()?;
        if !summary.projects.is_empty() {
            menu.append(&PredefinedMenuItem::separator()).ok()?;
        }
        for (name, running, total) in &summary.projects {
            let project = Submenu::new(format!("{name}  ({running}/{total})"), true);
            for (op, text) in [
                (ContainerOp::Start, "Start"),
                (ContainerOp::Stop, "Stop"),
                (ContainerOp::Restart, "Restart"),
            ] {
                project
                    .append(&line(Pick::Project(name.clone(), op), text))
                    .ok()?;
            }
            menu.append(&project).ok()?;
        }
        menu.append(&PredefinedMenuItem::separator()).ok()?;
        menu.append(&line(Pick::Quit, "Quit Portreeve")).ok()?;
        Some(menu)
    }

    /// Puts the icon up and starts listening to its menu.
    pub fn install(cx: &mut App) {
        if cx.has_global::<Tray>() {
            return;
        }
        let built = TrayIconBuilder::new()
            .with_icon(glyph())
            .with_icon_as_template(true)
            .with_tooltip("Portreeve")
            .build();
        let Ok(icon) = built else {
            return;
        };
        cx.set_global(Tray { icon, shown: None });
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                while let Ok(event) = MenuEvent::receiver().try_recv() {
                    let Some(pick) = Pick::parse(event.id.as_ref()) else {
                        continue;
                    };
                    cx.update(|cx| act(pick, cx));
                }
            }
        })
        .detach();
    }

    pub fn remove(cx: &mut App) {
        if cx.has_global::<Tray>() {
            cx.remove_global::<Tray>();
        }
    }

    pub fn update(summary: Summary, cx: &mut App) {
        let Some(tray) = cx.try_global::<Tray>() else {
            return;
        };
        if tray.shown.as_ref() == Some(&summary) {
            return;
        }
        if let Some(menu) = menu(&summary) {
            tray.icon.set_menu(Some(Box::new(menu)));
        }
        let _ = tray
            .icon
            .set_tooltip(Some(format!("Portreeve — {}", summary.status())));
        // The menu bar has room for the count next to the icon.
        if cfg!(target_os = "macos") {
            let count =
                (summary.connected && summary.running > 0).then(|| summary.running.to_string());
            tray.icon.set_title(count);
        }
        cx.global_mut::<Tray>().shown = Some(summary);
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::*;
    pub fn install(_: &mut App) {}
    pub fn remove(_: &mut App) {}
    pub fn update(_: Summary, _: &mut App) {}
}

pub use imp::{install, remove, update};

/// Whether this system gets a tray icon at all.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

#[cfg(test)]
mod tests {
    use super::{Pick, Summary};
    use crate::engine::ContainerOp;

    #[test]
    fn menu_lines_find_their_way_back() {
        for pick in [
            Pick::Open,
            Pick::Quit,
            Pick::Project("shop:eu".into(), ContainerOp::Stop),
            Pick::Project("blog".into(), ContainerOp::Restart),
        ] {
            assert_eq!(Pick::parse(&pick.id()), Some(pick));
        }
        assert_eq!(Pick::parse("dance:blog"), None);
    }

    #[test]
    fn says_how_things_stand() {
        let mut summary = Summary {
            engine: "Colima".into(),
            connected: true,
            running: 3,
            total: 5,
            projects: Vec::new(),
        };
        assert_eq!(summary.status(), "Colima · 3 of 5 running");
        summary.connected = false;
        summary.engine = "Not connected".into();
        assert_eq!(summary.status(), "Not connected");
    }
}
