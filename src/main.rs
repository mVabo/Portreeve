// A release build is a windowed program on Windows: no console opens beside it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod activity;
mod app;
mod config;
mod engine;
mod files;
mod form;
mod install;
mod migrate;
mod notify;
mod pages;
mod palette;
mod project;
mod shell;
mod shots;
mod spec;
mod terminal;
mod topology;
mod tray;
mod update;
mod util;

use app::*;
use gpui_kit::component::TitleBar;
use gpui_kit::*;

/// `portreeve --probe`: print what each configured engine reports, without a window.
fn probe() -> anyhow::Result<()> {
    let (cfg, warning) = config::Config::load();
    if let Some(w) = warning {
        eprintln!("config warning: {w}");
    }
    engine::RT.block_on(async {
        for profile in cfg.engines.clone() {
            let default = if profile.name == cfg.general.default_engine {
                " (default)"
            } else {
                ""
            };
            match engine::connect(profile.clone()).await {
                Ok(conn) => {
                    let i = &conn.info;
                    println!(
                        "{}{default}: {} {} (API {}) at {}",
                        profile.name, i.flavor, i.version, i.api_version, i.endpoint
                    );
                    let s = engine::snapshot(conn.docker.clone()).await?;
                    println!(
                        "  {} containers ({} running), {} images ({}), {} volumes, {} networks",
                        s.containers.len(),
                        s.running(),
                        s.images.len(),
                        util::bytes(s.image_bytes()),
                        s.volumes.len(),
                        s.networks.len()
                    );
                }
                Err(err) => println!("{}{default}: unavailable — {err:#}", profile.name),
            }
        }
        Ok(())
    })
}

/// `portreeve --import <from> <into> [--only <text>]`: copy one engine's images,
/// networks, volumes and containers into another, without a window.
fn import(args: &[String]) -> anyhow::Result<()> {
    let (cfg, _) = config::Config::load();
    let profile = |name: &str| {
        cfg.engines
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("no engine named {name:?} in the configuration"))
    };
    let (Some(from), Some(into)) = (args.first(), args.get(1)) else {
        anyhow::bail!("usage: portreeve --import <from> <into> [--only <text>]");
    };
    let only = args
        .iter()
        .position(|a| a == "--only")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let (from, into) = (profile(from)?, profile(into)?);
    engine::RT.block_on(async {
        let src = engine::connect(from).await?;
        let dst = engine::connect(into).await?;
        println!("{} → {}", src.info.endpoint, dst.info.endpoint);
        let (tx, rx) = async_channel::unbounded::<String>();
        let printer = tokio::spawn(async move {
            while let Ok(line) = rx.recv().await {
                println!("{line}");
            }
        });
        let result = migrate::import_all(src.docker.clone(), dst.docker.clone(), only, tx).await;
        let _ = printer.await;
        result.map(|_| ())
    })
}

/// A shortcut with the platform's main modifier: Cmd on macOS, Ctrl elsewhere.
#[cfg(target_os = "macos")]
macro_rules! key {
    ($k:literal) => {
        concat!("cmd-", $k)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! key {
    ($k:literal) => {
        concat!("ctrl-", $k)
    };
}

/// A windowed program starts without a console. Borrow the one of the terminal
/// it was started from, if any, so that `--probe` and `--import` can print.
#[cfg(windows)]
fn attach_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    attach_console();
    let args: Vec<String> = std::env::args().collect();
    if let Some(dir) = args
        .iter()
        .position(|a| a == "--shots")
        .and_then(|at| args.get(at + 1))
    {
        let _ = shots::DIR.set(dir.into());
        if let Some(scenes) = args
            .iter()
            .position(|a| a == "--scenes")
            .and_then(|at| args.get(at + 1))
        {
            let _ = shots::SCENES.set(scenes.split(',').map(str::to_string).collect());
        }
        if let Some(image) = args
            .iter()
            .position(|a| a == "--backdrop")
            .and_then(|at| args.get(at + 1))
        {
            let _ = shots::BACKDROP.set(image.into());
        }
        if let Some(image) = args
            .iter()
            .position(|a| a == "--backdrop-blur")
            .and_then(|at| args.get(at + 1))
        {
            let _ = shots::BACKDROP_BLUR.set(image.into());
        }
    }
    if let Some(at) = args.iter().position(|a| a == "--import") {
        return import(&args[at + 1..]);
    }
    if std::env::args().any(|a| a == "--probe") {
        return probe();
    }

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            cx.bind_keys([
                KeyBinding::new(key!("1"), GoDashboard, None),
                KeyBinding::new(key!("2"), GoContainers, None),
                KeyBinding::new(key!("3"), GoImages, None),
                KeyBinding::new(key!("4"), GoVolumes, None),
                KeyBinding::new(key!("5"), GoNetworks, None),
                KeyBinding::new(key!("6"), GoKubernetes, None),
                KeyBinding::new(key!("7"), GoTopology, None),
                KeyBinding::new(key!("8"), GoActivity, None),
                KeyBinding::new(key!(","), GoSettings, None),
                KeyBinding::new(key!("r"), Refresh, None),
                KeyBinding::new(key!("f"), FocusSearch, None),
                KeyBinding::new(key!("["), Back, None),
                KeyBinding::new(key!("q"), Quit, None),
                KeyBinding::new(key!("k"), OpenPalette, None),
            ]);
            // Where Control is the shortcut key, a shell needs these for itself.
            #[cfg(not(target_os = "macos"))]
            cx.bind_keys(
                ["ctrl-r", "ctrl-f", "ctrl-[", "ctrl-q", "ctrl-k"]
                    .map(|key| KeyBinding::new(key, NoAction {}, Some("Terminal"))),
            );
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    // Pictures for the README get a little more room.
                    if shots::DIR.get().is_some() {
                        size(px(1440.), px(900.))
                    } else {
                        size(px(1280.), px(800.))
                    },
                    cx,
                ))),
                window_min_size: Some(size(px(960.), px(560.))),
                ..TitleBar::window_options()
            };
            // Pictures show the window on a backdrop (`--backdrop <image>`, e.g.
            // the desktop wallpaper), with a margin around it.
            if let Some(image) = shots::BACKDROP.get() {
                // A little larger than the pictured area, so its own edge never shows.
                let margin = px(shots::MARGIN * 2. + 60.);
                let backdrop = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(1440.) + margin, px(900.) + margin),
                        cx,
                    ))),
                    titlebar: None,
                    ..Default::default()
                };
                let image = image.clone();
                gpui_kit::open_window(backdrop, cx, |_, cx| {
                    cx.new(|_| shots::Backdrop {
                        image,
                        blurred: shots::BACKDROP_BLUR.get().cloned(),
                        inset: shots::MARGIN + 30.,
                        main: (1440., 900.),
                    })
                })
                .detach_and_log_err(cx);
            }
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| {
                    let mut app = Portreeve::new(window, cx);
                    app.start_shots(window, cx);
                    app
                })
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
