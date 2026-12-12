//! Compose projects as a whole: their logs side by side, and bringing a
//! project up, up to date or down from its compose file.

use crate::app::*;
use crate::engine::{self, RT, StreamHandle};
use crate::shell::*;
use anyhow::{Context as _, Result, bail};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::VecDeque;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;
use tokio::io::{AsyncBufReadExt as _, BufReader};

// -- logs ---------------------------------------------------------------------

pub struct PLine {
    /// When the engine recorded it, as it writes it: sorts as text.
    pub stamp: String,
    pub service: usize,
    pub text: SharedString,
    pub stderr: bool,
}

pub struct Service {
    pub name: SharedString,
    pub shown: bool,
}

pub struct ProjectLogs {
    pub project: String,
    pub services: Vec<Service>,
    pub lines: VecDeque<PLine>,
    pub follow: bool,
    pub timestamps: bool,
    pub scroll: UniformListScrollHandle,
    pub filter: Entity<InputState>,
    _streams: Vec<StreamHandle>,
    _task: Task<()>,
    _sub: Subscription,
}

/// Splits the engine's timestamp off the front of a log line.
pub fn split_stamp(line: &str) -> (&str, &str) {
    match line.split_once(' ') {
        Some((stamp, rest))
            if stamp.len() >= 20 && stamp.as_bytes()[4] == b'-' && stamp.contains('T') =>
        {
            (stamp, rest)
        }
        _ => ("", line),
    }
}

/// Puts a line where its time says it belongs. Lines mostly arrive in order,
/// so the search starts at the end.
pub fn insert(lines: &mut VecDeque<PLine>, line: PLine) {
    let mut at = lines.len();
    if !line.stamp.is_empty() {
        while at > 0 && lines[at - 1].stamp.as_str() > line.stamp.as_str() {
            at -= 1;
        }
    }
    lines.insert(at, line);
}

/// `2026-12-12T07:34:01.123456789Z` → `07:34:01`.
fn clock(stamp: &str) -> &str {
    stamp.get(11..19).unwrap_or("")
}

/// One colour per service, readable on dark and on light.
fn service_color(index: usize, dark: bool) -> Hsla {
    const DARK: [u32; 8] = [
        0x60a5fa, 0x34d399, 0xfbbf24, 0xf472b6, 0xa78bfa, 0x22d3ee, 0xfb923c, 0xa3e635,
    ];
    const LIGHT: [u32; 8] = [
        0x2563eb, 0x059669, 0xb45309, 0xdb2777, 0x7c3aed, 0x0891b2, 0xc2410c, 0x4d7c0f,
    ];
    rgb((if dark { DARK } else { LIGHT })[index % 8]).into()
}

// -- compose --------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComposeAction {
    /// Create and start what is missing or changed.
    Up,
    /// Pull newer images first, then recreate what uses them.
    Update,
    /// Stop and remove the project's containers and networks.
    Down,
}

impl ComposeAction {
    fn done(self) -> &'static str {
        match self {
            ComposeAction::Up => "is up",
            ComposeAction::Update => "is up to date",
            ComposeAction::Down => "is down",
        }
    }
}

pub struct ComposeView {
    pub file: PathBuf,
    pub name: Entity<InputState>,
    pub job: Option<Install>,
    pub last: Option<ComposeAction>,
}

/// The name Compose would give a project in this folder, or the one the file
/// sets itself.
pub fn project_name(file: &Path, contents: &str) -> String {
    let own = contents.lines().find_map(|line| {
        let value = line.strip_prefix("name:")?.trim();
        let value = value.split(" #").next().unwrap_or(value).trim();
        let value = value.trim_matches(['"', '\'']);
        (!value.is_empty()).then(|| value.to_string())
    });
    let folder = || {
        file.parent()
            .and_then(|dir| dir.file_name())
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    let raw = own.unwrap_or_else(folder);
    let name: String = raw
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
        .collect();
    let name = name.trim_start_matches(['-', '_']).to_string();
    if name.is_empty() {
        "project".into()
    } else {
        name
    }
}

/// What the `docker` command needs in its environment to talk to the engine
/// Portreeve is connected to.
pub fn engine_env(endpoint: &str, cert_path: Option<&str>) -> Vec<(&'static str, String)> {
    let mut env = vec![("DOCKER_HOST", endpoint.to_string())];
    match cert_path.map(str::trim).filter(|c| !c.is_empty()) {
        Some(certs) => {
            env.push(("DOCKER_TLS_VERIFY", "1".into()));
            env.push(("DOCKER_CERT_PATH", certs.to_string()));
        }
        // Whatever the shell had set was meant for another engine.
        None => env.push(("DOCKER_TLS_VERIFY", String::new())),
    }
    env.push(("DOCKER_CONTEXT", String::new()));
    env
}

/// The `docker compose` invocations an action takes, without the program.
pub fn compose_args(file: &Path, project: &str, action: ComposeAction) -> Vec<Vec<String>> {
    let base = |rest: &[&str]| {
        let mut args: Vec<String> = ["compose", "--ansi", "never", "--progress", "plain", "-f"]
            .map(String::from)
            .to_vec();
        args.push(file.to_string_lossy().into_owned());
        args.extend(["-p".to_string(), project.to_string()]);
        args.extend(rest.iter().map(|s| s.to_string()));
        args
    };
    match action {
        ComposeAction::Up => vec![base(&["up", "-d", "--remove-orphans"])],
        ComposeAction::Update => vec![base(&["pull"]), base(&["up", "-d", "--remove-orphans"])],
        ComposeAction::Down => vec![base(&["down", "--remove-orphans"])],
    }
}

/// Runs the action with the `docker` command, streaming what it prints.
pub async fn compose(
    endpoint: String,
    cert_path: Option<String>,
    file: PathBuf,
    project: String,
    action: ComposeAction,
    out: async_channel::Sender<String>,
) -> Result<()> {
    let name = if cfg!(windows) {
        "docker.exe"
    } else {
        "docker"
    };
    let Some(docker) = crate::install::find(name) else {
        bail!(
            "The docker command was not found. Compose files are run by `docker compose`, which comes with Docker Desktop, or as the docker-compose-plugin package (Linux) or `brew install docker docker-compose` (macOS)."
        );
    };
    for args in compose_args(&file, &project, action) {
        let _ = out.send(format!("$ docker {}", args.join(" "))).await;
        let mut command = tokio::process::Command::new(&docker);
        command
            .args(&args)
            .env("PATH", crate::install::path_env())
            .envs(engine_env(&endpoint, cert_path.as_deref()))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(dir) = file.parent() {
            command.current_dir(dir);
        }
        #[cfg(windows)]
        command.creation_flags(0x0800_0000);
        let mut child = command.spawn().context("starting docker compose")?;
        let pump = |reader: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>| {
            let out = out.clone();
            async move {
                let Some(reader) = reader else { return };
                let mut lines = BufReader::new(reader).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let line = crate::util::clean_line(&line);
                    if !line.trim().is_empty() {
                        let _ = out.send(line).await;
                    }
                }
            }
        };
        let stdout = child.stdout.take().map(|s| Box::new(s) as _);
        let stderr = child.stderr.take().map(|s| Box::new(s) as _);
        let (_, _, status) = tokio::join!(pump(stdout), pump(stderr), child.wait());
        let status = status?;
        if !status.success() {
            bail!("docker compose failed ({status})");
        }
    }
    Ok(())
}

impl Portreeve {
    // -- project logs -----------------------------------------------------------

    pub fn open_project_logs(
        &mut self,
        project: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(docker) = self.docker() else { return };
        let mut members: Vec<(String, String)> = self
            .snap
            .containers
            .iter()
            .filter(|c| c.project.as_deref() == Some(project.as_str()))
            .map(|c| {
                let service = c.service.clone().unwrap_or_else(|| c.display_name());
                (c.id.clone(), service)
            })
            .collect();
        members.sort_by(|a, b| a.1.cmp(&b.1));
        // Replicas of one service share its name and colour.
        let mut services: Vec<Service> = Vec::new();
        let (tx, rx) = async_channel::bounded::<(usize, engine::LogLine)>(4096);
        let mut streams = Vec::new();
        let tail = self.cfg.logs.tail;
        for (id, name) in members {
            let index = match services.iter().position(|s| s.name.as_ref() == name) {
                Some(index) => index,
                None => {
                    services.push(Service {
                        name: name.into(),
                        shown: true,
                    });
                    services.len() - 1
                }
            };
            let (lines, handle) = engine::watch_logs(docker.clone(), id, tail, true);
            let tx = tx.clone();
            streams.push(handle);
            streams.push(StreamHandle(RT.spawn(async move {
                while let Ok(line) = lines.recv().await {
                    if tx.send((index, line)).await.is_err() {
                        break;
                    }
                }
            })));
        }
        let max = self.cfg.logs.max_lines;
        let task = cx.spawn(async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                let mut batch = vec![first];
                while batch.len() < 2000 {
                    match rx.try_recv() {
                        Ok(more) => batch.push(more),
                        Err(_) => break,
                    }
                }
                let alive = this.update(cx, |this, cx| {
                    let Some(logs) = &mut this.plogs else { return };
                    for (service, line) in batch {
                        let (stamp, text) = split_stamp(&line.text);
                        insert(
                            &mut logs.lines,
                            PLine {
                                stamp: stamp.to_string(),
                                service,
                                text: text.to_string().into(),
                                stderr: line.stderr,
                            },
                        );
                    }
                    while logs.lines.len() > max {
                        logs.lines.pop_front();
                    }
                    if logs.follow {
                        logs.scroll.scroll_to_bottom();
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(30))
                    .await;
            }
        });
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter logs…"));
        let sub = cx.subscribe_in(&filter, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        });
        self.form = None;
        self.compose = None;
        self.detail = None;
        self.plogs = Some(ProjectLogs {
            project,
            services,
            lines: VecDeque::new(),
            follow: self.cfg.logs.follow,
            timestamps: self.cfg.logs.timestamps,
            scroll: UniformListScrollHandle::new(),
            filter,
            _streams: streams,
            _task: task,
            _sub: sub,
        });
        cx.notify();
    }

    /// The lines on show, written out as text.
    fn project_log_text(&self, cx: &App) -> String {
        let Some(logs) = &self.plogs else {
            return String::new();
        };
        let needle = logs.filter.read(cx).value().trim().to_lowercase();
        let width = logs
            .services
            .iter()
            .map(|s| s.name.len())
            .max()
            .unwrap_or(0);
        let mut out = String::new();
        for line in &logs.lines {
            let service = &logs.services[line.service];
            if !service.shown || (!needle.is_empty() && !line.text.to_lowercase().contains(&needle))
            {
                continue;
            }
            out.push_str(&format!(
                "{} {:width$} | {}\n",
                line.stamp, service.name, line.text
            ));
        }
        out
    }

    fn save_project_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(logs) = &self.plogs else { return };
        let text = self.project_log_text(cx);
        let folder = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let suggested = format!("{}-logs.log", logs.project);
        let chosen = cx.prompt_for_new_path(&folder, Some(&suggested));
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let result = std::fs::write(&path, text);
            cx.update(|window, cx| {
                let note = match result {
                    Ok(()) => Notification::success(format!("Saved {}", path.display())),
                    Err(err) => Notification::error(format!("Could not save: {err}")),
                };
                window.push_notification(note, cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn project_logs_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let dark = p.bg.l < 0.5;
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        let Some(logs) = &self.plogs else {
            return div().into_any_element();
        };
        let needle = logs.filter.read(cx).value().trim().to_lowercase();
        let all_shown = logs.services.iter().all(|s| s.shown);
        // Indices of the lines on show; `None` when that is all of them.
        let matches: Option<Rc<Vec<usize>>> = (!needle.is_empty() || !all_shown).then(|| {
            Rc::new(
                logs.lines
                    .iter()
                    .enumerate()
                    .filter(|(_, line)| {
                        logs.services[line.service].shown
                            && (needle.is_empty() || line.text.to_lowercase().contains(&needle))
                    })
                    .map(|(i, _)| i)
                    .collect(),
            )
        });
        let total = logs.lines.len();
        let shown = matches.as_ref().map_or(total, |m| m.len());
        let name_w = logs
            .services
            .iter()
            .map(|s| s.name.chars().count())
            .max()
            .unwrap_or(4)
            .min(24) as f32
            * 7.4
            + 14.;
        let timestamps = logs.timestamps;

        let header = h_flex()
            .flex_none()
            .px(px(20.))
            .pt(px(14.))
            .gap(px(12.))
            .child(
                icon_button("plogs-back", IconName::ArrowLeft, "Back").on_click(cx.listener(
                    |this, _, window, cx| {
                        let page = this.page;
                        this.go(page, window, cx)
                    },
                )),
            )
            .child(icon(IconName::Layers, 17., p.accent))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{} · logs", logs.project)),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.faint)
                    .child(if matches.is_some() {
                        format!("{shown} of {total} lines")
                    } else {
                        format!("{total} lines")
                    }),
            )
            .child(
                icon_button("plogs-copy", IconName::Copy, "Copy shown lines").on_click(
                    cx.listener(|this, _, window, cx| {
                        let text = this.project_log_text(cx);
                        this.copy(text, "logs", window, cx);
                    }),
                ),
            )
            .child(
                Button::new("plogs-save")
                    .small()
                    .icon(Icon::new(IconName::Download))
                    .label("Save to file")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.save_project_logs(window, cx)),
                    ),
            );

        let toolbar = h_flex()
            .flex_none()
            .min_h(px(50.))
            .py(px(8.))
            .px(px(20.))
            .gap(px(8.))
            .flex_wrap()
            .child(div().w(px(240.)).child(Input::new(&logs.filter).small()))
            .children(logs.services.iter().enumerate().map(|(ix, service)| {
                let color = service_color(ix, dark);
                h_flex()
                    .id(("plogs-svc", ix))
                    .h(px(28.))
                    .px(px(10.))
                    .gap(px(7.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(p.border)
                    .when(!service.shown, |d| d.opacity(0.45))
                    .hover(|s| s.bg(p.hover))
                    .child(div().size(px(8.)).rounded_full().bg(color))
                    .child(service.name.clone())
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if let Some(logs) = &mut this.plogs {
                            // A plain click toggles one; with Alt, shows only that one.
                            if ev.modifiers().alt {
                                let only = logs
                                    .services
                                    .iter()
                                    .enumerate()
                                    .all(|(i, s)| s.shown == (i == ix));
                                for (i, s) in logs.services.iter_mut().enumerate() {
                                    s.shown = only || i == ix;
                                }
                            } else {
                                logs.services[ix].shown = !logs.services[ix].shown;
                            }
                        }
                        cx.notify();
                    }))
            }))
            .child(div().flex_1())
            .child(
                Switch::new("plogs-ts")
                    .small()
                    .checked(timestamps)
                    .label("Timestamps")
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        if let Some(logs) = &mut this.plogs {
                            logs.timestamps = *on;
                        }
                        cx.notify();
                    })),
            )
            .child(
                Switch::new("plogs-follow")
                    .small()
                    .checked(logs.follow)
                    .label("Follow")
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        if let Some(logs) = &mut this.plogs {
                            logs.follow = *on;
                            if *on {
                                logs.scroll.scroll_to_bottom();
                            }
                        }
                        cx.notify();
                    })),
            );

        let list: AnyElement = if shown == 0 {
            empty_state(
                &p,
                IconName::ScrollText,
                if total == 0 {
                    "No log output yet"
                } else {
                    "No matching lines"
                },
                if total == 0 {
                    "Output appears here as the project's containers write it."
                } else {
                    "Try a different filter, or show more services."
                },
            )
            .into_any_element()
        } else {
            let list_matches = matches.clone();
            uniform_list(
                "plogs",
                shown,
                cx.processor(move |this, range: Range<usize>, _, _| {
                    let pal = this.pal;
                    let Some(logs) = &this.plogs else {
                        return Vec::new();
                    };
                    range
                        .filter_map(|ix| {
                            let line = match &list_matches {
                                Some(m) => logs.lines.get(*m.get(ix)?)?,
                                None => logs.lines.get(ix)?,
                            };
                            let color = service_color(line.service, dark);
                            Some(
                                h_flex()
                                    .h(px(19.))
                                    .px(px(14.))
                                    .gap(px(10.))
                                    .whitespace_nowrap()
                                    .when(timestamps, |d| {
                                        d.child(
                                            div()
                                                .flex_none()
                                                .text_color(pal.faint)
                                                .child(clock(&line.stamp).to_string()),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_none()
                                            .w(px(name_w))
                                            .truncate()
                                            .text_color(color)
                                            .child(logs.services[line.service].name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_color(if line.stderr {
                                                pal.amber
                                            } else {
                                                pal.text
                                            })
                                            .child(line.text.clone()),
                                    ),
                            )
                        })
                        .collect()
                }),
            )
            .track_scroll(&logs.scroll)
            .size_full()
            .py(px(8.))
            .into_any_element()
        };

        v_flex()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .mx(px(20.))
                    .mb(px(20.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .overflow_hidden()
                    .font_family(mono)
                    .text_size(px(12.))
                    .child(list),
            )
            .into_any_element()
    }

    // -- compose ------------------------------------------------------------------

    /// Asks for a compose file and opens it.
    pub fn pick_compose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open compose file".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(file) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.open_compose(file, None, window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Opens the page for a compose file; `project` is its name when the
    /// project is already known to the engine.
    pub fn open_compose(
        &mut self,
        file: PathBuf,
        project: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let contents = std::fs::read_to_string(&file).unwrap_or_default();
        let name = project.unwrap_or_else(|| project_name(&file, &contents));
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Project name"));
        input.update(cx, |s, cx| s.set_value(name, window, cx));
        self.form = None;
        self.plogs = None;
        self.detail = None;
        self.compose = Some(ComposeView {
            file,
            name: input,
            job: None,
            last: None,
        });
        cx.notify();
    }

    pub fn run_compose(
        &mut self,
        action: ComposeAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ConnState::Connected(conn) = &self.conn else {
            return;
        };
        let endpoint = conn.info.endpoint.clone();
        let profile = conn.info.profile.clone();
        let cert_path = self
            .cfg
            .engines
            .iter()
            .find(|e| e.name == profile)
            .and_then(|e| e.cert_path.clone());
        let Some(view) = &mut self.compose else {
            return;
        };
        if view.job.as_ref().is_some_and(|j| j.running) {
            return;
        }
        let project = view.name.read(cx).value().trim().to_string();
        if project.is_empty() {
            return;
        }
        view.job = Some(Install {
            lines: Vec::new(),
            running: true,
            error: None,
        });
        view.last = Some(action);
        let file = view.file.clone();
        cx.notify();
        let (tx, rx) = async_channel::bounded::<String>(512);
        let epoch = self.conn_epoch;
        cx.spawn_in(window, async move |this, cx| {
            let shown = project.clone();
            let work = io(compose(endpoint, cert_path, file, project, action, tx));
            let progress = async {
                while let Ok(line) = rx.recv().await {
                    let ok = this.update(cx, |this, cx| {
                        if let Some(job) = this.compose.as_mut().and_then(|v| v.job.as_mut()) {
                            job.lines.push(line.into());
                            cx.notify();
                        }
                    });
                    if ok.is_err() {
                        break;
                    }
                }
            };
            let (result, _) = futures_util::future::join(work, progress).await;
            this.update_in(cx, |this, window, cx| {
                if this.conn_epoch != epoch {
                    return;
                }
                let note = match &result {
                    Ok(()) => Notification::success(format!("{shown} {}", action.done())),
                    Err(err) => Notification::error(format!("{shown}: {err:#}")),
                };
                window.push_notification(note, cx);
                if let Some(job) = this.compose.as_mut().and_then(|v| v.job.as_mut()) {
                    job.running = false;
                    job.error = result.err().map(|err| format!("{err:#}").into());
                }
                this.disk_at = None;
                this.refresh(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn compose_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        let Some(view) = &self.compose else {
            return div().into_any_element();
        };
        let running = view.job.as_ref().is_some_and(|j| j.running);
        let name = view.name.read(cx).value().trim().to_string();
        let exists = self
            .snap
            .containers
            .iter()
            .any(|c| c.project.as_deref() == Some(name.as_str()));
        let missing = !view.file.exists();
        let action = |id: &'static str,
                      icon_name: IconName,
                      label: &'static str,
                      action: ComposeAction,
                      cx: &mut Context<Self>| {
            Button::new(id)
                .small()
                .icon(Icon::new(icon_name))
                .label(label)
                .disabled(running || missing || name.is_empty())
                .loading(running && view.last == Some(action))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.run_compose(action, window, cx)),
                )
        };
        let logs_name = name.clone();

        let header = h_flex()
            .flex_none()
            .px(px(20.))
            .py(px(14.))
            .gap(px(12.))
            .child(
                icon_button("compose-back", IconName::ArrowLeft, "Back").on_click(cx.listener(
                    |this, _, window, cx| {
                        let page = this.page;
                        this.go(page, window, cx)
                    },
                )),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Compose project"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child("Runs the file with docker compose against the engine you are connected to."),
                    ),
            )
            .when(exists, |d| {
                d.child(
                    Button::new("compose-logs")
                        .small()
                        .icon(Icon::new(IconName::ScrollText))
                        .label("Logs")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_project_logs(logs_name.clone(), window, cx)
                        })),
                )
            });

        let row = |title: &'static str, control: AnyElement| {
            h_flex()
                .py(px(8.))
                .gap(px(16.))
                .child(div().flex_none().w(px(140.)).child(title))
                .child(div().flex_1().min_w_0().child(control))
        };
        let details = card(&p)
            .px(px(18.))
            .py(px(12.))
            .child(row(
                "File",
                div()
                    .font_family(mono.clone())
                    .text_size(px(12.))
                    .text_color(if missing { p.red } else { p.muted })
                    .child(if missing {
                        format!("{} is not on this machine", view.file.display())
                    } else {
                        view.file.display().to_string()
                    })
                    .into_any_element(),
            ))
            .child(row(
                "Project name",
                div()
                    .max_w(px(320.))
                    .child(Input::new(&view.name).disabled(running))
                    .into_any_element(),
            ))
            .child(
                h_flex()
                    .pt(px(10.))
                    .gap(px(8.))
                    .child(
                        action("compose-up", IconName::Play, "Up", ComposeAction::Up, cx).primary(),
                    )
                    .child(action(
                        "compose-update",
                        IconName::Download,
                        "Pull and recreate",
                        ComposeAction::Update,
                        cx,
                    ))
                    .child(action(
                        "compose-down",
                        IconName::Square,
                        "Down",
                        ComposeAction::Down,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.faint)
                            .child(if exists {
                                "This project has containers on the engine."
                            } else {
                                "Nothing by this name is on the engine yet."
                            }),
                    ),
            );

        let output = view.job.as_ref().map(|job| {
            let lines = job.lines.clone();
            let error = job.error.clone();
            card(&p).flex_1().min_h(px(120.)).overflow_hidden().child(
                v_flex()
                    .id("compose-out")
                    .size_full()
                    .overflow_y_scroll()
                    .p(px(12.))
                    .gap(px(2.))
                    .font_family(mono.clone())
                    .text_size(px(11.5))
                    .text_color(p.muted)
                    .children(lines.into_iter().map(|l| {
                        let command = l.starts_with("$ ");
                        div()
                            .flex_none()
                            .when(command, |d| d.text_color(p.text))
                            .child(l)
                    }))
                    .when(job.running && job.lines.is_empty(), |d| {
                        d.child("Starting…")
                    })
                    .when_some(error, |d, err| {
                        d.child(div().flex_none().pt(px(6.)).text_color(p.red).child(err))
                    }),
            )
        });

        v_flex()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .px(px(20.))
                    .pb(px(20.))
                    .gap(px(14.))
                    .max_w(px(980.))
                    .child(details)
                    .when_some(output, |d, output| d.child(output)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ComposeAction, PLine, clock, compose_args, engine_env, insert, project_name, split_stamp,
    };
    use std::collections::VecDeque;
    use std::path::Path;

    #[test]
    fn splits_the_time_off_a_log_line() {
        let (stamp, text) = split_stamp("2026-12-12T07:34:01.123456789Z ready to accept");
        assert_eq!(stamp, "2026-12-12T07:34:01.123456789Z");
        assert_eq!(text, "ready to accept");
        assert_eq!(clock(stamp), "07:34:01");
        assert_eq!(split_stamp("no time here"), ("", "no time here"));
    }

    #[test]
    fn lines_from_several_services_interleave_by_time() {
        let mut lines = VecDeque::new();
        let line = |stamp: &str, service: usize| PLine {
            stamp: stamp.into(),
            service,
            text: stamp.to_string().into(),
            stderr: false,
        };
        for (stamp, service) in [
            ("2026-12-12T07:00:01.0Z", 0),
            ("2026-12-12T07:00:03.0Z", 0),
            ("2026-12-12T07:00:02.0Z", 1),
            ("2026-12-12T07:00:04.0Z", 1),
            ("", 1),
        ] {
            insert(&mut lines, line(stamp, service));
        }
        let order: Vec<usize> = lines.iter().map(|l| l.service).collect();
        assert_eq!(order, [0, 1, 0, 1, 1]);
    }

    #[test]
    fn names_a_project_like_compose_does() {
        let file = Path::new("/home/me/My Shop.v2/compose.yaml");
        assert_eq!(project_name(file, "services:\n  web: {}\n"), "myshopv2");
        assert_eq!(
            project_name(file, "name: \"shop\" # ours\nservices: {}\n"),
            "shop"
        );
        // Only a top-level `name:` counts.
        assert_eq!(project_name(file, "services:\n  name: x\n"), "myshopv2");
    }

    #[test]
    fn builds_compose_commands() {
        let file = Path::new("/srv/shop/compose.yaml");
        let update = compose_args(file, "shop", ComposeAction::Update);
        assert_eq!(update.len(), 2);
        assert_eq!(
            update[0].join(" "),
            "compose --ansi never --progress plain -f /srv/shop/compose.yaml -p shop pull"
        );
        assert!(update[1].join(" ").ends_with("up -d --remove-orphans"));
        let env = engine_env("tcp://10.0.0.5:2376", Some("/certs"));
        assert!(env.contains(&("DOCKER_HOST", "tcp://10.0.0.5:2376".to_string())));
        assert!(env.contains(&("DOCKER_CERT_PATH", "/certs".to_string())));
        let plain = engine_env("unix:///var/run/docker.sock", None);
        assert!(plain.contains(&("DOCKER_TLS_VERIFY", String::new())));
    }

    #[test]
    #[ignore = "needs PORTREEVE_TEST_ENGINE and PORTREEVE_TEST_COMPOSE"]
    fn brings_a_project_up_and_down() {
        use super::compose;
        let endpoint = std::env::var("PORTREEVE_TEST_ENGINE").unwrap();
        let file = std::path::PathBuf::from(std::env::var("PORTREEVE_TEST_COMPOSE").unwrap());
        let docker = crate::engine::test_engine();
        crate::engine::RT.block_on(async {
            let members = || async {
                crate::engine::snapshot(docker.clone())
                    .await
                    .unwrap()
                    .containers
                    .into_iter()
                    .filter(|c| c.project.as_deref() == Some("pt-shop"))
                    .collect::<Vec<_>>()
            };
            let run = |action| {
                let (tx, rx) = async_channel::unbounded();
                let (endpoint, file) = (endpoint.clone(), file.clone());
                async move {
                    let result = compose(endpoint, None, file, "pt-shop".into(), action, tx).await;
                    let mut lines = Vec::new();
                    while let Ok(line) = rx.try_recv() {
                        lines.push(line);
                    }
                    (result, lines)
                }
            };
            let (result, lines) = run(ComposeAction::Update).await;
            assert!(result.is_ok(), "{result:?}\n{}", lines.join("\n"));
            assert!(lines[0].starts_with("$ docker compose"));
            let up = members().await;
            assert_eq!(up.len(), 3);
            assert!(
                up.iter()
                    .all(|c| c.service.is_some() && c.compose_file.is_some())
            );
            let (result, _) = run(ComposeAction::Down).await;
            assert!(result.is_ok());
            assert!(members().await.is_empty());
        });
    }
}
