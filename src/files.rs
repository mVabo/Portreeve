//! Looking around inside a running container, copying files in and out of it,
//! and saving a volume's contents to a file and putting them back.

use crate::app::*;
use crate::engine::CState;
use crate::migrate::{HELPER_DIR, drop_helper, helper};
use crate::shell::*;
use anyhow::{Context as _, Result, anyhow, bail};
use bollard::Docker;
use bollard::exec::{CreateExecOptions, StartExecOptions, StartExecResults};
use bollard::query_parameters::{
    DownloadFromContainerOptionsBuilder, ListImagesOptions, UploadToContainerOptionsBuilder,
};
use futures_util::{StreamExt as _, TryStreamExt as _};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    Link,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: String,
    pub mode: String,
    /// Where a link points.
    pub target: Option<String>,
}

/// Reads one line of `ls -lA`.
fn parse_line(line: &str) -> Option<Entry> {
    let mode = line.split_whitespace().next()?;
    let kind = match mode.chars().next()? {
        'd' => Kind::Dir,
        '-' => Kind::File,
        'l' => Kind::Link,
        'c' | 'b' | 'p' | 's' => Kind::Other,
        _ => return None,
    };
    if mode.len() < 10 {
        return None;
    }
    // Devices show "major, minor" where others show a size.
    let device = matches!(mode.chars().next(), Some('c' | 'b'));
    let before_name = if device { 9 } else { 8 };
    // Walk past the leading fields, keeping the name's own spaces.
    let mut rest = line;
    let mut fields = Vec::new();
    for _ in 0..before_name {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace)?;
        fields.push(&rest[..end]);
        rest = &rest[end..];
    }
    let name = rest.strip_prefix(' ').unwrap_or(rest);
    let (name, target) = match (kind, name.split_once(" -> ")) {
        (Kind::Link, Some((name, target))) => (name, Some(target.to_string())),
        _ => (name, None),
    };
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let date = &fields[before_name - 3..];
    Some(Entry {
        name: name.to_string(),
        kind,
        size: if device { 0 } else { fields[4].parse().ok()? },
        modified: date.join(" "),
        mode: mode.to_string(),
        target,
    })
}

/// Reads what `ls -lA` printed: folders first, then by name.
pub fn parse_listing(output: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = output.lines().filter_map(parse_line).collect();
    entries.sort_by(|a, b| {
        (a.kind != Kind::Dir, a.name.to_lowercase())
            .cmp(&(b.kind != Kind::Dir, b.name.to_lowercase()))
    });
    entries
}

/// `/var/log` + `nginx` → `/var/log/nginx`.
pub fn join(dir: &str, name: &str) -> String {
    format!("{}/{name}", dir.trim_end_matches('/'))
}

/// `/var/log/nginx` → `/var/log`; the root stays the root.
pub fn parent(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rsplit_once('/') {
        Some(("", _)) | None => "/".into(),
        Some((up, _)) => up.to_string(),
    }
}

/// Runs a command in a container and returns what it printed and its exit code.
async fn exec_output(docker: &Docker, id: &str, cmd: Vec<&str>) -> Result<(String, String, i64)> {
    let exec = docker
        .create_exec(
            id,
            CreateExecOptions {
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                env: Some(vec!["LC_ALL=C"]),
                cmd: Some(cmd),
                ..Default::default()
            },
        )
        .await?;
    let started = docker
        .start_exec(&exec.id, None::<StartExecOptions>)
        .await?;
    let StartExecResults::Attached { mut output, .. } = started else {
        bail!("the engine did not attach to the command");
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    while let Some(chunk) = output.next().await {
        match chunk? {
            bollard::container::LogOutput::StdErr { message } => err.extend_from_slice(&message),
            other => out.extend_from_slice(&other.into_bytes()),
        }
    }
    let code = docker
        .inspect_exec(&exec.id)
        .await?
        .exit_code
        .unwrap_or_default();
    Ok((
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
        code,
    ))
}

/// What is in a folder of a running container.
pub async fn list(docker: Docker, id: String, path: String) -> Result<Vec<Entry>> {
    // The trailing slash makes `ls` look inside a link to a folder.
    let dir = format!("{}/", path.trim_end_matches('/'));
    let (out, err, code) = exec_output(&docker, &id, vec!["ls", "-lA", &dir])
        .await
        .context("this container has no `ls` to look around with")?;
    if code != 0 {
        bail!("{}", err.trim().trim_start_matches("ls: "));
    }
    Ok(parse_listing(&out))
}

/// Writes a stream of an archive to a file.
async fn save_stream(
    stream: impl futures_util::Stream<Item = Result<bytes::Bytes, bollard::errors::Error>>,
    to: &Path,
) -> Result<()> {
    let mut file = tokio::fs::File::create(to).await?;
    futures_util::pin_mut!(stream);
    while let Some(chunk) = stream.try_next().await? {
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

/// A file's contents as the stream an upload wants.
fn file_stream(
    file: tokio::fs::File,
) -> impl futures_util::Stream<Item = std::io::Result<bytes::Bytes>> + Send + 'static {
    futures_util::stream::try_unfold(file, |mut file| async move {
        let mut buffer = vec![0u8; 256 * 1024];
        let n = file.read(&mut buffer).await?;
        buffer.truncate(n);
        Ok((n > 0).then(|| (bytes::Bytes::from(buffer), file)))
    })
}

/// Where a download is kept until it is whole.
fn partial(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

/// Copies a file out of a container to `dest`, or a folder as a `.tar` archive.
pub async fn download(
    docker: Docker,
    id: String,
    path: String,
    dest: PathBuf,
    folder: bool,
) -> Result<()> {
    let options = DownloadFromContainerOptionsBuilder::new()
        .path(&path)
        .build();
    let part = partial(&dest);
    let saved = save_stream(docker.download_from_container(&id, Some(options)), &part).await;
    if let Err(err) = saved {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(err);
    }
    if folder {
        tokio::fs::rename(&part, &dest).await?;
        return Ok(());
    }
    // The engine hands a single file over wrapped in an archive.
    let result = tokio::task::spawn_blocking({
        let (part, dest) = (part.clone(), dest.clone());
        move || -> Result<()> {
            let mut archive = tar::Archive::new(std::fs::File::open(&part)?);
            for entry in archive.entries()? {
                let mut entry = entry?;
                if entry.header().entry_type().is_file() {
                    let mut out = std::fs::File::create(&dest)?;
                    std::io::copy(&mut entry, &mut out)?;
                    return Ok(());
                }
            }
            Err(anyhow!("that is not a regular file"))
        }
    })
    .await?;
    let _ = tokio::fs::remove_file(&part).await;
    result
}

/// Copies files and folders from this machine into a folder of a container.
pub async fn upload(docker: Docker, id: String, dir: String, sources: Vec<PathBuf>) -> Result<()> {
    let packed = tokio::task::spawn_blocking(move || -> Result<std::fs::File> {
        let mut builder = tar::Builder::new(tempfile()?);
        builder.follow_symlinks(false);
        for source in &sources {
            let name = source
                .file_name()
                .ok_or_else(|| anyhow!("{} has no name", source.display()))?;
            if source.is_dir() {
                builder.append_dir_all(name, source)?;
            } else {
                builder.append_path_with_name(source, name)?;
            }
        }
        let mut file = builder.into_inner()?;
        std::io::Seek::rewind(&mut file)?;
        Ok(file)
    })
    .await??;
    let options = UploadToContainerOptionsBuilder::new().path(&dir).build();
    docker
        .upload_to_container(
            &id,
            Some(options),
            bollard::body_try_stream(file_stream(tokio::fs::File::from_std(packed))),
        )
        .await?;
    Ok(())
}

/// A file that is gone as soon as it is closed.
fn tempfile() -> std::io::Result<std::fs::File> {
    let path = std::env::temp_dir().join(format!(
        "portreeve-{}-{}.tar",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
    ));
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    // Unlinked while open: the space is freed when the handle closes. Where
    // an open file cannot be removed, it is left for the system to clear.
    let _ = std::fs::remove_file(&path);
    Ok(file)
}

/// Any image will do for a container that is never started.
async fn helper_image(docker: &Docker) -> Result<String> {
    docker
        .list_images(None::<ListImagesOptions>)
        .await?
        .into_iter()
        .find_map(|image| {
            image
                .repo_tags
                .into_iter()
                .find(|tag| !tag.contains("<none>"))
        })
        .ok_or_else(|| {
            anyhow!("the engine needs at least one image for this; pull any, such as alpine")
        })
}

/// Saves everything in a volume to a `.tar` file.
pub async fn backup_volume(docker: Docker, volume: String, dest: PathBuf) -> Result<()> {
    let image = helper_image(&docker).await?;
    let holder = helper(&docker, &image, &volume, true).await?;
    let options = DownloadFromContainerOptionsBuilder::new()
        .path(&format!("{HELPER_DIR}/."))
        .build();
    let part = partial(&dest);
    let saved = save_stream(
        docker.download_from_container(&holder, Some(options)),
        &part,
    )
    .await;
    drop_helper(&docker, &holder).await;
    match saved {
        Ok(()) => Ok(tokio::fs::rename(&part, &dest).await?),
        Err(err) => {
            let _ = tokio::fs::remove_file(&part).await;
            Err(err)
        }
    }
}

/// Unpacks a `.tar` file into a volume, over what is there.
pub async fn restore_volume(docker: Docker, volume: String, source: PathBuf) -> Result<()> {
    let file = tokio::fs::File::open(&source).await?;
    let image = helper_image(&docker).await?;
    let holder = helper(&docker, &image, &volume, false).await?;
    let options = UploadToContainerOptionsBuilder::new()
        .path(HELPER_DIR)
        .build();
    let result = docker
        .upload_to_container(
            &holder,
            Some(options),
            bollard::body_try_stream(file_stream(file)),
        )
        .await;
    drop_helper(&docker, &holder).await;
    result.context("the file may not be a tar archive")
}

// -- the Files tab ------------------------------------------------------------

pub struct FilesState {
    pub path: String,
    pub entries: Vec<Entry>,
    pub loading: bool,
    pub error: Option<SharedString>,
    /// What is being copied right now, if anything.
    pub busy: Option<SharedString>,
}

/// More than this many entries are not all drawn.
const SHOWN: usize = 1500;

impl Portreeve {
    /// Shows the Files tab, starting where the container's program starts.
    pub fn open_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(detail) = &mut self.detail else {
            return;
        };
        detail.tab = DetailTab::Files;
        self.focus.focus(window, cx);
        if detail.files.is_none() {
            let start = detail
                .inspect
                .as_ref()
                .and_then(|v| v.pointer("/Config/WorkingDir"))
                .and_then(|v| v.as_str())
                .filter(|dir| dir.starts_with('/'))
                .unwrap_or("/")
                .to_string();
            self.browse(start, cx);
        }
        cx.notify();
    }

    /// Lists `path` in the container whose detail is open.
    pub fn browse(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        let Some(detail) = &mut self.detail else {
            return;
        };
        let id = detail.id.clone();
        let files = detail.files.get_or_insert_with(|| FilesState {
            path: path.clone(),
            entries: Vec::new(),
            loading: false,
            error: None,
            busy: None,
        });
        files.path = path.clone();
        files.loading = true;
        files.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let listed = io(list(docker, id.clone(), path.clone())).await;
            this.update(cx, |this, cx| {
                let Some(detail) = this.detail.as_mut().filter(|d| d.id == id) else {
                    return;
                };
                let Some(files) = detail.files.as_mut().filter(|f| f.path == path) else {
                    return;
                };
                files.loading = false;
                match listed {
                    Ok(entries) => files.entries = entries,
                    Err(err) => {
                        files.entries.clear();
                        files.error = Some(format!("{err:#}").into());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Runs a copy in the background, saying how it went.
    fn copy_job(
        &mut self,
        what: String,
        done: String,
        work: impl Future<Output = Result<()>> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(files) = self.detail.as_mut().and_then(|d| d.files.as_mut()) {
            files.busy = Some(what.into());
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = io(work).await;
            this.update_in(cx, |this, window, cx| {
                let note = match result {
                    Ok(()) => Notification::success(done),
                    Err(err) => Notification::error(format!("{err:#}")),
                };
                window.push_notification(note, cx);
                if let Some(files) = this.detail.as_mut().and_then(|d| d.files.as_mut()) {
                    files.busy = None;
                    let path = files.path.clone();
                    this.browse(path, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn download_entry(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        let Some(detail) = &self.detail else { return };
        let Some(files) = &detail.files else { return };
        let (id, from) = (detail.id.clone(), join(&files.path, &entry.name));
        let folder = entry.kind == Kind::Dir;
        let suggested = if folder {
            format!("{}.tar", entry.name)
        } else {
            entry.name.clone()
        };
        let start = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&start, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(dest))) = chosen.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let done = format!("Saved {}", dest.display());
                this.copy_job(
                    format!("Copying {} out…", entry.name),
                    done,
                    download(docker, id, from, dest, folder),
                    window,
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    fn upload_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        let Some(detail) = &self.detail else { return };
        let Some(files) = &detail.files else { return };
        let (id, dir) = (detail.id.clone(), files.path.clone());
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Copy in".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(sources))) = chosen.await else {
                return;
            };
            if sources.is_empty() {
                return;
            }
            this.update_in(cx, |this, window, cx| {
                let count = sources.len();
                let done = if count == 1 {
                    format!("Copied 1 item into {dir}")
                } else {
                    format!("Copied {count} items into {dir}")
                };
                this.copy_job(
                    "Copying in…".into(),
                    done,
                    upload(docker, id, dir.clone(), sources),
                    window,
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    /// Saves a volume to a file the user picks.
    pub fn backup_volume(&mut self, volume: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        let start = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&start, Some(&format!("{volume}.tar")));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(dest))) = chosen.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let done = format!("Saved {volume} to {}", dest.display());
                this.volume_job(
                    volume.clone(),
                    done,
                    backup_volume(docker, volume, dest),
                    window,
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    /// Unpacks a file the user picks into a volume, after asking.
    pub fn restore_volume(&mut self, volume: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(docker) = self.docker() else { return };
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Restore".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(source) = paths.into_iter().next() else {
                return;
            };
            let weak = this.clone();
            cx.update(|window, cx| {
                let title = SharedString::from(format!("Restore {volume} from this file?"));
                let description = SharedString::from(format!(
                    "The contents of {} are unpacked into {volume}. Files of the same name are replaced; other files in the volume stay. Stop containers that use the volume first if they write to it.",
                    source.display()
                ));
                window.open_alert_dialog(cx, move |alert, _, cx| {
                    let (weak, docker) = (weak.clone(), docker.clone());
                    let (volume, source) = (volume.clone(), source.clone());
                    alert
                        .bg(gpui_kit::component::ActiveTheme::theme(cx).popover)
                        .title(title.clone())
                        .description(description.clone())
                        .show_cancel(true)
                        .ok_text("Restore")
                        .on_ok(move |_, window, cx| {
                            let (docker, volume, source) =
                                (docker.clone(), volume.clone(), source.clone());
                            weak.update(cx, |this, cx| {
                                let done = format!("Restored {volume}");
                                this.volume_job(
                                    volume.clone(),
                                    done,
                                    restore_volume(docker, volume, source),
                                    window,
                                    cx,
                                );
                            })
                            .ok();
                            true
                        })
                });
            })
            .ok();
        })
        .detach();
    }

    fn volume_job(
        &mut self,
        volume: String,
        done: String,
        work: impl Future<Output = Result<()>> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.busy.insert(volume.clone()) {
            return;
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = io(work).await;
            this.update_in(cx, |this, window, cx| {
                this.busy.remove(&volume);
                let note = match result {
                    Ok(()) => Notification::success(done),
                    Err(err) => Notification::error(format!("{volume}: {err:#}")),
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

    pub fn detail_files(&mut self, state: CState, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        let Some(files) = self.detail.as_ref().and_then(|d| d.files.as_ref()) else {
            return div().into_any_element();
        };
        if state != CState::Running {
            return empty_state(
                &p,
                IconName::Folder,
                "The container is not running",
                "Start it to look around inside.",
            )
            .into_any_element();
        }
        let path = files.path.clone();
        let busy = files.busy.clone();

        // The path, each part a way back up.
        let mut crumbs: Vec<(String, String)> = vec![("/".into(), "/".into())];
        let mut so_far = String::new();
        for part in path.split('/').filter(|part| !part.is_empty()) {
            so_far = format!("{so_far}/{part}");
            crumbs.push((part.to_string(), so_far.clone()));
        }
        let last = crumbs.len() - 1;
        let up = parent(&path);
        let refresh = path.clone();

        let toolbar = h_flex()
            .flex_none()
            .h(px(50.))
            .px(px(20.))
            .gap(px(8.))
            .child(
                icon_button("files-up", IconName::ArrowUp, "Up one folder")
                    .disabled(path == "/")
                    .on_click(cx.listener(move |this, _, _, cx| this.browse(up.clone(), cx))),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .gap(px(2.))
                    .font_family(mono.clone())
                    .text_size(px(12.5))
                    .children(crumbs.into_iter().enumerate().map(|(ix, (label, target))| {
                        h_flex()
                            .id(("crumb", ix))
                            .flex_none()
                            .px(px(5.))
                            .h(px(24.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_color(if ix == last { p.text } else { p.muted })
                            .hover(|s| s.bg(p.hover).text_color(p.text))
                            .child(if ix > 1 { format!("/{label}") } else { label })
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.browse(target.clone(), cx)),
                            )
                    })),
            )
            .when_some(busy.clone(), |d, what| {
                d.child(div().text_size(px(12.)).text_color(p.muted).child(what))
            })
            .child(
                icon_button("files-refresh", IconName::RefreshCw, "Refresh")
                    .on_click(cx.listener(move |this, _, _, cx| this.browse(refresh.clone(), cx))),
            )
            .child(
                Button::new("files-upload")
                    .small()
                    .icon(Icon::new(IconName::Upload))
                    .label("Copy in")
                    .tooltip("Copy files or folders from this machine into this folder")
                    .disabled(busy.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.upload_here(window, cx))),
            );

        let body: AnyElement = if let Some(err) = files.error.clone() {
            empty_state(
                &p,
                IconName::TriangleAlert,
                "Could not open this folder",
                &err,
            )
            .into_any_element()
        } else if files.loading && files.entries.is_empty() {
            div()
                .p(px(20.))
                .text_color(p.muted)
                .child("Looking…")
                .into_any_element()
        } else if files.entries.is_empty() {
            empty_state(
                &p,
                IconName::Folder,
                "This folder is empty",
                "Copy something in with the button above.",
            )
            .into_any_element()
        } else {
            let hidden = files.entries.len().saturating_sub(SHOWN);
            v_flex()
                .id("files-list")
                .size_full()
                .overflow_y_scroll()
                .children(
                    files
                        .entries
                        .iter()
                        .take(SHOWN)
                        .enumerate()
                        .map(|(ix, entry)| {
                            let enter = matches!(entry.kind, Kind::Dir | Kind::Link);
                            let target = join(&path, &entry.name);
                            let can_save = matches!(entry.kind, Kind::Dir | Kind::File);
                            let saved = entry.clone();
                            h_flex()
                                .id(("file", ix))
                                .flex_none()
                                .h(px(30.))
                                .px(px(14.))
                                .gap(px(10.))
                                .border_b_1()
                                .border_color(p.border.opacity(0.4))
                                .hover(|s| s.bg(p.hover.opacity(0.6)))
                                .when(enter, |d| {
                                    d.cursor_pointer().on_click(cx.listener(
                                        move |this, _, _, cx| this.browse(target.clone(), cx),
                                    ))
                                })
                                .child(icon(
                                    match entry.kind {
                                        Kind::Dir => IconName::Folder,
                                        Kind::Link => IconName::ExternalLink,
                                        _ => IconName::File,
                                    },
                                    14.,
                                    if entry.kind == Kind::Dir {
                                        p.accent
                                    } else {
                                        p.muted
                                    },
                                ))
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(8.))
                                        .child(div().truncate().child(entry.name.clone()))
                                        .when_some(entry.target.clone(), |d, to| {
                                            d.child(
                                                div()
                                                    .truncate()
                                                    .text_color(p.faint)
                                                    .child(format!("→ {to}")),
                                            )
                                        }),
                                )
                                .child(div().flex_none().w(px(80.)).text_color(p.muted).child(
                                    if entry.kind == Kind::File {
                                        crate::util::bytes(entry.size as i64)
                                    } else {
                                        String::new()
                                    },
                                ))
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(110.))
                                        .text_color(p.faint)
                                        .child(entry.modified.clone()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(90.))
                                        .text_color(p.faint)
                                        .child(entry.mode.clone()),
                                )
                                .child(div().flex_none().w(px(30.)).when(can_save, |d| {
                                    d.child(
                                        icon_button(
                                            ("file-save", ix),
                                            IconName::Download,
                                            if entry.kind == Kind::Dir {
                                                "Save as a .tar archive"
                                            } else {
                                                "Save to this machine"
                                            },
                                        )
                                        .disabled(busy.is_some())
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.download_entry(saved.clone(), window, cx)
                                            }),
                                        ),
                                    )
                                }))
                        }),
                )
                .when(hidden > 0, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .p(px(14.))
                            .text_color(p.faint)
                            .child(format!(
                                "…and {hidden} more. Use the shell for folders this large."
                            )),
                    )
                })
                .into_any_element()
        };

        v_flex()
            .flex_1()
            .min_h_0()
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
                    .child(body),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, Kind, join, parent, parse_listing};

    #[test]
    fn reads_a_listing() {
        let listing = "total 84\n\
            drwxr-xr-x    2 root     root          4096 Nov  5 09:19 bin\n\
            -rw-r--r--    1 root     root           612 Dec  9 21:23 my notes.txt\n\
            lrwxrwxrwx    1 root     root            12 Dec  9  2024 latest -> releases/v2\n\
            crw-rw-rw-    1 root     root        1,   3 Dec 12 07:34 null\n\
            -rwxr-xr-x    1 1000     1000       1048576 Dec 12 07:34 App\n\
            drwxr-xr-x    1 root     root          4096 Dec 12 07:34 .\n\
            ls: something odd\n";
        let entries = parse_listing(listing);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["bin", "App", "latest", "my notes.txt", "null"]);
        assert_eq!(
            entries[2],
            Entry {
                name: "latest".into(),
                kind: Kind::Link,
                size: 12,
                modified: "Dec 9 2024".into(),
                mode: "lrwxrwxrwx".into(),
                target: Some("releases/v2".into()),
            }
        );
        assert_eq!(entries[1].size, 1_048_576);
        assert_eq!(entries[4].kind, Kind::Other);
    }

    #[test]
    fn walks_paths() {
        assert_eq!(join("/", "etc"), "/etc");
        assert_eq!(join("/var/log/", "nginx"), "/var/log/nginx");
        assert_eq!(parent("/var/log/nginx"), "/var/log");
        assert_eq!(parent("/var"), "/");
        assert_eq!(parent("/"), "/");
    }

    #[test]
    #[ignore = "needs PORTREEVE_TEST_ENGINE"]
    fn copies_files_and_volumes_in_and_out() {
        use super::{backup_volume, download, list, restore_volume, upload};
        use crate::spec::{Spec, run};
        let docker = crate::engine::test_engine();
        let dir = std::env::temp_dir().join(format!("portreeve-files-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("site/img")).unwrap();
        std::fs::write(dir.join("notes.txt"), "hello from outside\n").unwrap();
        std::fs::write(dir.join("site/index.html"), "<h1>hi</h1>").unwrap();
        std::fs::write(dir.join("site/img/dot.bin"), [0u8, 1, 2, 3]).unwrap();
        crate::engine::RT.block_on(async {
            let remove = |name: &'static str| {
                let docker = docker.clone();
                async move {
                    let force = bollard::query_parameters::RemoveContainerOptionsBuilder::new()
                        .force(true)
                        .build();
                    let _ = docker.remove_container(name, Some(force)).await;
                }
            };
            let drop_volume = |name: &'static str| {
                let docker = docker.clone();
                async move {
                    let _ = docker
                        .remove_volume(name, None::<bollard::query_parameters::RemoveVolumeOptions>)
                        .await;
                }
            };
            let boxed = |name: &str, volume: &str| Spec {
                image: "alpine:3.20".into(),
                name: name.into(),
                command: "sleep 600".into(),
                volumes: vec![format!("{volume}:/data")],
                ..Default::default()
            };
            remove("pt-files").await;
            remove("pt-files2").await;
            drop_volume("pt-files-a").await;
            drop_volume("pt-files-b").await;
            let id = run(docker.clone(), boxed("pt-files", "pt-files-a"), true, None)
                .await
                .unwrap();

            // In: a file and a folder. Then they show in the listing.
            upload(
                docker.clone(),
                id.clone(),
                "/data".into(),
                vec![dir.join("notes.txt"), dir.join("site")],
            )
            .await
            .unwrap();
            let entries = list(docker.clone(), id.clone(), "/data".into())
                .await
                .unwrap();
            let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, ["site", "notes.txt"]);
            assert_eq!(entries[1].size, 19);
            assert!(
                list(docker.clone(), id.clone(), "/nowhere".into())
                    .await
                    .is_err()
            );

            // Out: a file comes back as it was, a folder as an archive.
            let back = dir.join("back.txt");
            download(
                docker.clone(),
                id.clone(),
                "/data/notes.txt".into(),
                back.clone(),
                false,
            )
            .await
            .unwrap();
            assert_eq!(
                std::fs::read_to_string(&back).unwrap(),
                "hello from outside\n"
            );
            let archive = dir.join("site.tar");
            download(
                docker.clone(),
                id.clone(),
                "/data/site".into(),
                archive.clone(),
                true,
            )
            .await
            .unwrap();
            let mut listed: Vec<String> = tar::Archive::new(std::fs::File::open(&archive).unwrap())
                .entries()
                .unwrap()
                .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
                .collect();
            listed.sort();
            assert!(
                listed.contains(&"site/img/dot.bin".to_string()),
                "{listed:?}"
            );

            // A volume saved to a file and unpacked into another holds the same.
            let saved = dir.join("volume.tar");
            backup_volume(docker.clone(), "pt-files-a".into(), saved.clone())
                .await
                .unwrap();
            restore_volume(docker.clone(), "pt-files-b".into(), saved)
                .await
                .unwrap();
            let other = run(docker.clone(), boxed("pt-files2", "pt-files-b"), true, None)
                .await
                .unwrap();
            let copied = list(docker.clone(), other, "/data/site/img".into())
                .await
                .unwrap();
            assert_eq!(copied.len(), 1);
            assert_eq!(copied[0].size, 4);

            remove("pt-files").await;
            remove("pt-files2").await;
            drop_volume("pt-files-a").await;
            drop_volume("pt-files-b").await;
        });
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
