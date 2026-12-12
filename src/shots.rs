//! `portreeve --shots <dir>`: walks through the pages and saves a picture of
//! each, for the README. Meant to be run against the demo engine
//! (`scripts/demo-engine.sh`), not someone's real containers.
//!
//! The app photographs its own window, which macOS allows without the
//! screen-recording permission.

use crate::app::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// Where pictures go; set when the app is started with `--shots`.
pub static DIR: OnceLock<PathBuf> = OnceLock::new();
/// An image to put behind the window in the pictures (`--backdrop`).
pub static BACKDROP: OnceLock<PathBuf> = OnceLock::new();
pub static BACKDROP_BLUR: OnceLock<PathBuf> = OnceLock::new();
/// Pictures of single features to take in place of the whole walk-through
/// (`--scenes run-form,shell`).
pub static SCENES: OnceLock<Vec<String>> = OnceLock::new();
/// How much of the backdrop shows around the window, in points (about 1 cm).
pub const MARGIN: f32 = 40.;

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CString, c_char, c_void};
    use std::path::Path;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(array: *const c_void) -> isize;
        fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
        fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
        fn CFNumberGetValue(number: *const c_void, kind: isize, out: *mut c_void) -> bool;
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            s: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFURLCreateFromFileSystemRepresentation(
            alloc: *const c_void,
            path: *const u8,
            len: isize,
            is_dir: bool,
        ) -> *const c_void;
        fn CFRelease(object: *const c_void);
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static kCGWindowOwnerPID: *const c_void;
        static kCGWindowNumber: *const c_void;
        static kCGWindowLayer: *const c_void;
        static kCGWindowBounds: *const c_void;
        fn CGRectMakeWithDictionaryRepresentation(dict: *const c_void, rect: *mut CGRect) -> bool;
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *const c_void;
        fn CGWindowListCreateImage(
            bounds: CGRect,
            option: u32,
            window: u32,
            image: u32,
        ) -> *const c_void;
        fn CGImageRelease(image: *const c_void);
    }

    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        fn CGImageDestinationCreateWithURL(
            url: *const c_void,
            kind: *const c_void,
            count: usize,
            options: *const c_void,
        ) -> *const c_void;
        fn CGImageDestinationAddImage(
            dest: *const c_void,
            image: *const c_void,
            properties: *const c_void,
        );
        fn CGImageDestinationFinalize(dest: *const c_void) -> bool;
    }

    const CF_NUMBER_INT: isize = 9; // kCFNumberIntType
    const UTF8: u32 = 0x0800_0100;

    unsafe fn int(dict: *const c_void, key: *const c_void) -> Option<i32> {
        let value = unsafe { CFDictionaryGetValue(dict, key) };
        let mut out: i32 = 0;
        (!value.is_null()
            && unsafe { CFNumberGetValue(value, CF_NUMBER_INT, (&raw mut out).cast()) })
        .then_some(out)
    }

    /// The window-server number and frame of this process's frontmost window.
    fn own_window() -> Option<(u32, CGRect)> {
        unsafe {
            // On-screen windows, front to back, without desktop elements.
            let list = CGWindowListCopyWindowInfo(1 | 16, 0);
            if list.is_null() {
                return None;
            }
            let pid = std::process::id() as i32;
            let mut found = None;
            for i in 0..CFArrayGetCount(list) {
                let dict = CFArrayGetValueAtIndex(list, i);
                if int(dict, kCGWindowOwnerPID) == Some(pid) && int(dict, kCGWindowLayer) == Some(0)
                {
                    let mut frame = CGRect {
                        x: 0.,
                        y: 0.,
                        w: 0.,
                        h: 0.,
                    };
                    let bounds = CFDictionaryGetValue(dict, kCGWindowBounds);
                    if !bounds.is_null()
                        && CGRectMakeWithDictionaryRepresentation(bounds, &raw mut frame)
                    {
                        found = int(dict, kCGWindowNumber).map(|n| (n as u32, frame));
                    }
                    break;
                }
            }
            CFRelease(list);
            found
        }
    }

    /// Saves a picture of the app's window. With `backdrop`, whatever of this
    /// app lies behind it is included, so a translucent window shows through.
    pub fn capture(path: &Path, backdrop: bool) -> bool {
        let Some((window, frame)) = own_window() else {
            return false;
        };
        let Ok(kind) = CString::new("public.png") else {
            return false;
        };
        let bytes = path.as_os_str().as_encoded_bytes();
        unsafe {
            let image = if backdrop {
                // This window and what is below it (4 | 8), with a margin around its frame.
                let m = super::MARGIN as f64;
                let area = CGRect {
                    x: frame.x - m,
                    y: frame.y - m,
                    w: frame.w + 2. * m,
                    h: frame.h + 2. * m,
                };
                // One pixel per point (16), so every picture has the same size.
                CGWindowListCreateImage(area, 4 | 8, window, 16)
            } else {
                // A "null" rectangle means the window's own bounds; only this
                // window (8), without its shadow (1), at full resolution (8).
                let null = CGRect {
                    x: f64::INFINITY,
                    y: f64::INFINITY,
                    w: 0.,
                    h: 0.,
                };
                CGWindowListCreateImage(null, 8, window, 1 | 8)
            };
            if image.is_null() {
                return false;
            }
            let url = CFURLCreateFromFileSystemRepresentation(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                false,
            );
            let kind = CFStringCreateWithCString(std::ptr::null(), kind.as_ptr(), UTF8);
            let dest = CGImageDestinationCreateWithURL(url, kind, 1, std::ptr::null());
            let ok = !dest.is_null() && {
                CGImageDestinationAddImage(dest, image, std::ptr::null());
                CGImageDestinationFinalize(dest)
            };
            if !dest.is_null() {
                CFRelease(dest);
            }
            CFRelease(kind);
            CFRelease(url);
            CGImageRelease(image);
            ok
        }
    }
}

/// A window showing the backdrop image, placed right behind the main window.
///
/// A picture of the window does not include the blur macOS applies behind a
/// translucent window, so a blurred copy of the image (`--backdrop-blur`) can
/// be laid exactly where the main window sits, to show what is seen on screen.
pub struct Backdrop {
    pub image: PathBuf,
    pub blurred: Option<PathBuf>,
    /// How far the main window is inset from this one's edges, and its size.
    pub inset: f32,
    pub main: (f32, f32),
}

impl Render for Backdrop {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (w, h) = (self.main.0 + self.inset * 2., self.main.1 + self.inset * 2.);
        let layer = |path: &PathBuf| {
            img(path.clone())
                .w(px(w))
                .h(px(h))
                .object_fit(ObjectFit::Cover)
        };
        div()
            .size_full()
            .relative()
            .child(layer(&self.image))
            .when_some(self.blurred.as_ref(), |d, blurred| {
                d.child(
                    div()
                        .absolute()
                        .left(px(self.inset))
                        .top(px(self.inset))
                        .w(px(self.main.0))
                        .h(px(self.main.1))
                        .rounded(px(10.))
                        .overflow_hidden()
                        // The same picture at the same place, so the two line up.
                        .child(
                            layer(blurred)
                                .absolute()
                                .left(px(-self.inset))
                                .top(px(-self.inset)),
                        ),
                )
            })
    }
}

fn capture(path: &Path, backdrop: bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        mac::capture(path, backdrop)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, backdrop);
        false
    }
}

impl Portreeve {
    /// Starts the walk-through if the app was launched with `--shots`.
    pub fn start_shots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = DIR.get().cloned() else {
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        // Glass only differs in its look, so two pages are enough to show it.
        let glass = self.cfg.appearance.glass;
        let backdrop = BACKDROP.get().is_some();
        cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let pause = |ms: u64| executor.timer(Duration::from_millis(ms));
            let shoot = |name: &str| {
                let path = dir.join(format!("{name}.png"));
                println!(
                    "{} {}",
                    if capture(&path, backdrop) {
                        "saved"
                    } else {
                        "FAILED"
                    },
                    path.display()
                );
            };
            // Wait for the engine and the first readings. A window hidden behind
            // other apps is not redrawn, so keep bringing this one to the front.
            for _ in 0..120 {
                cx.update(|_, cx| cx.activate(true)).ok();
                pause(500).await;
                let ready = this
                    .update(cx, |this, _| this.loaded && !this.stats.is_empty())
                    .unwrap_or(false);
                if ready {
                    break;
                }
            }
            if let Some(scenes) = SCENES.get() {
                pause(1000).await;
                // The container most worth showing: one that publishes a port.
                let pick = this
                    .update(cx, |this, _| {
                        let running =
                            || this.snap.containers.iter().filter(|c| c.state.is_active());
                        running()
                            .find(|c| !c.ports.is_empty())
                            .or_else(|| running().next())
                            .map(|c| (c.id.clone(), c.display_name().to_string()))
                    })
                    .ok()
                    .flatten();
                for scene in scenes {
                    let pick = pick.clone();
                    let mut wait = 1500;
                    this.update_in(cx, |this, window, cx| {
                        this.go(Page::Containers, window, cx);
                        match (scene.as_str(), pick) {
                            ("run-form", _) => {
                                this.open_run_form(Some("nginx:alpine".into()), window, cx)
                            }
                            ("run-form-more", _) => {
                                this.open_run_form(Some("nginx:alpine".into()), window, cx);
                                if let Some(form) = &mut this.form {
                                    form.extended = true;
                                }
                            }
                            ("edit-form", Some((id, name))) => {
                                this.open_edit_form(id, name, window, cx)
                            }
                            ("shell", Some((id, _))) => {
                                this.open_detail(id, DetailTab::Overview, window, cx);
                                this.open_shell(true, window, cx);
                                let shell = this.detail.as_ref().and_then(|d| d.shell.clone());
                                if let Some(shell) = shell {
                                    shell.update(cx, |term, _| {
                                        term.type_text("ls -la / && echo \"\\033[32mgreen\\033[0m and \\033[1;34mbold blue\\033[0m\"\r")
                                    });
                                }
                                wait = 3000;
                            }
                            ("project-logs", _) => {
                                let project = this
                                    .snap
                                    .containers
                                    .iter()
                                    .find_map(|c| c.project.clone());
                                if let Some(project) = project {
                                    this.open_project_logs(project, window, cx);
                                }
                                wait = 3500;
                            }
                            ("compose", _) => {
                                let found = this.snap.containers.iter().find_map(|c| {
                                    Some((c.compose_file.clone()?, c.project.clone()?))
                                });
                                if let Some((file, project)) = found {
                                    this.open_compose(file.into(), Some(project), window, cx);
                                    this.run_compose(
                                        crate::project::ComposeAction::Up,
                                        window,
                                        cx,
                                    );
                                }
                                wait = 6000;
                            }
                            ("files", Some((id, _))) => {
                                this.open_detail(id, DetailTab::Overview, window, cx);
                                this.open_files(window, cx);
                                this.browse("/etc/nginx".into(), cx);
                            }
                            ("palette", _) => {
                                this.toggle_palette(window, cx);
                                if let Some(palette) = this.palette.clone() {
                                    palette.update(cx, |state, cx| {
                                        state.set_query("web", window, cx)
                                    });
                                }
                            }
                            ("volumes", _) => this.go(Page::Volumes, window, cx),
                            ("images", _) => this.go(Page::Images, window, cx),
                            ("containers", _) => {}
                            ("settings", _) => this.go(Page::Settings, window, cx),
                            _ => println!("unknown scene {scene}"),
                        }
                    })
                    .ok();
                    cx.update(|_, cx| cx.activate(true)).ok();
                    pause(wait).await;
                    shoot(scene);
                }
                cx.update(|_, cx| cx.quit()).ok();
                return;
            }
            pause(4000).await;
            let started = std::time::Instant::now();

            let pages = [
                (Page::Dashboard, "dashboard"),
                (Page::Containers, "containers"),
                (Page::Images, "images"),
                (Page::Volumes, "volumes"),
                (Page::Networks, "networks"),
                (Page::Topology, "topology"),
            ];
            for (page, name) in pages {
                if glass && !matches!(page, Page::Dashboard | Page::Topology) {
                    continue;
                }
                this.update_in(cx, |this, window, cx| this.go(page, window, cx))
                    .ok();
                cx.update(|_, cx| cx.activate(true)).ok();
                // Long enough for a topology pulse to be mid-flight.
                pause(1400).await;
                shoot(name);
            }

            if glass {
                cx.update(|_, cx| cx.quit()).ok();
                return;
            }

            // One node traced, to show how a selection lights up its path.
            this.update_in(cx, |this, _, cx| {
                let pick = this
                    .snap
                    .containers
                    .iter()
                    .find(|c| c.state.is_active() && !c.volumes.is_empty() && !c.ports.is_empty())
                    .map(|c| format!("c:{}", c.id));
                this.topo_focus = pick;
                cx.notify();
            })
            .ok();
            cx.update(|_, cx| cx.activate(true)).ok();
            pause(1400).await;
            shoot("topology-trace");
            this.update(cx, |this, _| this.topo_focus = None).ok();

            // A container's detail pages.
            // A database has the most to show: mounts, environment, a health check, logs.
            let busiest = this
                .update(cx, |this, _| {
                    let running = || this.snap.containers.iter().filter(|c| c.state.is_active());
                    running()
                        .find(|c| c.name.contains("-db-"))
                        .or_else(|| running().next())
                        .map(|c| c.id.clone())
                })
                .ok()
                .flatten();
            if let Some(id) = busiest {
                for (tab, name) in [
                    (DetailTab::Overview, "container"),
                    (DetailTab::Logs, "logs"),
                ] {
                    let id = id.clone();
                    this.update_in(cx, |this, window, cx| {
                        this.page = Page::Containers;
                        this.open_detail(id, tab, window, cx)
                    })
                    .ok();
                    cx.update(|_, cx| cx.activate(true)).ok();
                    pause(2500).await;
                    shoot(name);
                }
            }

            this.update_in(cx, |this, window, cx| this.go(Page::Settings, window, cx))
                .ok();
            cx.update(|_, cx| cx.activate(true)).ok();
            pause(1200).await;
            shoot("settings");

            // Activity needs a while of history before spikes can be told apart.
            this.update_in(cx, |this, window, cx| this.go(Page::Activity, window, cx))
                .ok();
            while started.elapsed() < Duration::from_secs(150) {
                pause(1000).await;
            }
            cx.update(|_, cx| cx.activate(true)).ok();
            pause(1500).await;
            shoot("activity");
            cx.update(|_, cx| cx.quit()).ok();
        })
        .detach();
    }
}
