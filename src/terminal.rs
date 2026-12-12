//! A shell inside a container: an exec session on the engine, a terminal
//! emulator to interpret what it prints, and the view that draws it.

use crate::app::Pal;
use crate::engine::{RT, StreamHandle};
use anyhow::bail;
use bollard::Docker;
use bollard::exec::{CreateExecOptions, ResizeExecOptions, StartExecOptions, StartExecResults};
use futures_util::StreamExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;
use std::time::Duration;
use tokio::io::AsyncWriteExt as _;

/// Starts bash when the container has it, and plain sh otherwise.
const SHELL: &str = "if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi";
/// Lines kept above the screen.
const SCROLLBACK: usize = 5000;
const FONT_SIZE: f32 = 13.;

pub enum ToShell {
    Data(Vec<u8>),
    Resize { rows: u16, cols: u16 },
}

pub enum FromShell {
    Data(Vec<u8>),
    /// The session is over; the text says why.
    Closed(String),
}

/// Opens a shell in a running container. Dropping the handle ends it.
pub fn open(
    docker: Docker,
    id: String,
    rows: u16,
    cols: u16,
) -> (
    async_channel::Sender<ToShell>,
    async_channel::Receiver<FromShell>,
    StreamHandle,
) {
    let (in_tx, in_rx) = async_channel::unbounded::<ToShell>();
    let (out_tx, out_rx) = async_channel::bounded::<FromShell>(256);
    let task = RT.spawn(async move {
        let session = async {
            let exec = docker
                .create_exec(
                    &id,
                    CreateExecOptions {
                        attach_stdin: Some(true),
                        attach_stdout: Some(true),
                        attach_stderr: Some(true),
                        tty: Some(true),
                        env: Some(vec!["TERM=xterm-256color"]),
                        cmd: Some(vec!["/bin/sh", "-c", SHELL]),
                        ..Default::default()
                    },
                )
                .await?;
            let started = docker
                .start_exec(
                    &exec.id,
                    Some(StartExecOptions {
                        detach: false,
                        tty: true,
                        output_capacity: None,
                    }),
                )
                .await?;
            let StartExecResults::Attached {
                mut output,
                mut input,
            } = started
            else {
                bail!("the engine did not attach to the shell");
            };
            let resize = |rows: u16, cols: u16| {
                let (docker, exec_id) = (docker.clone(), exec.id.clone());
                async move {
                    let _ = docker
                        .resize_exec(
                            &exec_id,
                            ResizeExecOptions {
                                height: rows,
                                width: cols,
                            },
                        )
                        .await;
                }
            };
            resize(rows, cols).await;
            loop {
                tokio::select! {
                    chunk = output.next() => match chunk {
                        Some(Ok(out)) => {
                            let data = FromShell::Data(out.into_bytes().to_vec());
                            if out_tx.send(data).await.is_err() {
                                break;
                            }
                        }
                        Some(Err(err)) => return Err(err.into()),
                        None => break,
                    },
                    message = in_rx.recv() => match message {
                        Ok(ToShell::Data(bytes)) => {
                            input.write_all(&bytes).await?;
                            input.flush().await?;
                        }
                        Ok(ToShell::Resize { rows, cols }) => resize(rows, cols).await,
                        Err(_) => break,
                    },
                }
            }
            let code = docker
                .inspect_exec(&exec.id)
                .await
                .ok()
                .and_then(|e| e.exit_code);
            anyhow::Ok(code)
        };
        let why = match session.await {
            Ok(Some(code)) if code != 0 => format!("The shell exited with code {code}."),
            Ok(_) => "The shell exited.".to_string(),
            Err(err) => format!("{err:#}"),
        };
        let _ = out_tx.send(FromShell::Closed(why)).await;
    });
    (in_tx, out_rx, StreamHandle(task))
}

/// The bytes a terminal sends for a key that is not plain text, if it is one.
/// Text itself arrives through the input handler, so that dead keys, the
/// Option key and input methods all work.
fn key_bytes(key: &Keystroke, application_cursor: bool) -> Option<Vec<u8>> {
    let m = key.modifiers;
    if m.platform {
        return None;
    }
    // xterm's modifier parameter: 1 + shift (1) + alt (2) + control (4).
    let param = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    let csi = |letter: char| {
        if param > 1 {
            format!("\x1b[1;{param}{letter}")
        } else if application_cursor {
            format!("\x1bO{letter}")
        } else {
            format!("\x1b[{letter}")
        }
        .into_bytes()
    };
    let tilde = |number: u8| {
        if param > 1 {
            format!("\x1b[{number};{param}~")
        } else {
            format!("\x1b[{number}~")
        }
        .into_bytes()
    };
    let escaped = |bytes: &[u8]| {
        let mut out = if m.alt { vec![0x1b] } else { Vec::new() };
        out.extend_from_slice(bytes);
        out
    };
    let special = match key.key.as_str() {
        "enter" => Some(escaped(b"\r")),
        "tab" if m.shift => Some(b"\x1b[Z".to_vec()),
        "tab" => Some(b"\t".to_vec()),
        "backspace" if m.control => Some(escaped(&[0x08])),
        "backspace" => Some(escaped(&[0x7f])),
        "escape" => Some(vec![0x1b]),
        "up" => Some(csi('A')),
        "down" => Some(csi('B')),
        "right" => Some(csi('C')),
        "left" => Some(csi('D')),
        "home" => Some(csi('H')),
        "end" => Some(csi('F')),
        "insert" => Some(tilde(2)),
        "delete" => Some(tilde(3)),
        "pageup" => Some(tilde(5)),
        "pagedown" => Some(tilde(6)),
        "f1" => Some(b"\x1bOP".to_vec()),
        "f2" => Some(b"\x1bOQ".to_vec()),
        "f3" => Some(b"\x1bOR".to_vec()),
        "f4" => Some(b"\x1bOS".to_vec()),
        "f5" => Some(tilde(15)),
        "f6" => Some(tilde(17)),
        "f7" => Some(tilde(18)),
        "f8" => Some(tilde(19)),
        "f9" => Some(tilde(20)),
        "f10" => Some(tilde(21)),
        "f11" => Some(tilde(23)),
        "f12" => Some(tilde(24)),
        _ => None,
    };
    if special.is_some() {
        return special;
    }
    // Control with a key: the control characters. With Alt as well it is AltGr
    // on Windows, which types a character instead.
    if m.control && !m.alt {
        let byte = match key.key.as_str() {
            "space" | "@" | "2" => Some(0x00),
            "[" | "3" => Some(0x1b),
            "\\" | "4" => Some(0x1c),
            "]" | "5" => Some(0x1d),
            "^" | "6" => Some(0x1e),
            "_" | "-" | "7" => Some(0x1f),
            "?" | "8" => Some(0x7f),
            k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphabetic() => {
                Some(k.as_bytes()[0].to_ascii_lowercase() & 0x1f)
            }
            _ => None,
        };
        return byte.map(|b| vec![b]);
    }
    // Alt with a key that types nothing by itself is Meta: Escape, then the key.
    // On macOS, Option types characters (| { [ ~ on many layouts), so there
    // the input handler gets it instead.
    if m.alt && !cfg!(target_os = "macos") && key.key.chars().count() == 1 {
        let mut out = vec![0x1b];
        out.extend_from_slice(key.key.as_bytes());
        return Some(out);
    }
    None
}

/// The sixteen named colours, for dark and for light backgrounds.
const DARK: [u32; 16] = [
    0x1d1f21, 0xcc6666, 0xb5bd68, 0xf0c674, 0x81a2be, 0xb294bb, 0x8abeb7, 0xc5c8c6, 0x666666,
    0xd54e53, 0xb9ca4a, 0xe7c547, 0x7aa6da, 0xc397d8, 0x70c0b1, 0xeaeaea,
];
const LIGHT: [u32; 16] = [
    0x1d1f21, 0xc82829, 0x5f7a00, 0xa36b00, 0x3465a4, 0x8959a8, 0x2a8a8f, 0x6e706c, 0x4d4d4c,
    0xe0403c, 0x718c00, 0xb58900, 0x4271ae, 0xa36ac7, 0x3e999f, 0xffffff,
];

fn indexed(index: u8, dark: bool) -> Hsla {
    let value = match index {
        0..=15 => (if dark { DARK } else { LIGHT })[index as usize],
        // A 6×6×6 colour cube, then a ramp of greys.
        16..=231 => {
            let i = index as u32 - 16;
            let level = |v: u32| if v == 0 { 0 } else { 55 + 40 * v };
            (level(i / 36) << 16) | (level(i / 6 % 6) << 8) | level(i % 6)
        }
        _ => {
            let grey = 8 + 10 * (index as u32 - 232);
            (grey << 16) | (grey << 8) | grey
        }
    };
    rgb(value).into()
}

fn color(color: vt100::Color, dark: bool) -> Option<Hsla> {
    match color {
        vt100::Color::Default => None,
        vt100::Color::Idx(i) => Some(indexed(i, dark)),
        vt100::Color::Rgb(r, g, b) => {
            Some(rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32).into())
        }
    }
}

/// A stretch of one row that is drawn in one go: same look, starting at `col`.
struct Run {
    col: u16,
    cells: u16,
    text: String,
    fg: Hsla,
    bg: Option<Hsla>,
    bold: bool,
    italic: bool,
    underline: bool,
}

pub struct TerminalView {
    parser: vt100::Parser,
    pub focus: FocusHandle,
    /// Why the session ended, once it has.
    pub closed: Option<SharedString>,
    pub pal: Pal,
    pub mono: SharedString,
    /// Text an input method is still composing.
    marked: Option<String>,
    /// Size of one character cell, as last drawn.
    cell: Size<Pixels>,
    tx: async_channel::Sender<ToShell>,
    _stream: StreamHandle,
    _task: Task<()>,
}

impl TerminalView {
    pub fn new(
        docker: Docker,
        id: String,
        pal: Pal,
        mono: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        let (rows, cols) = (24, 80);
        let (tx, rx, stream) = open(docker, id, rows, cols);
        let task = cx.spawn(async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                let mut batch = vec![first];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                }
                let alive = this.update(cx, |this, cx| {
                    for message in batch {
                        match message {
                            FromShell::Data(bytes) => this.parser.process(&bytes),
                            FromShell::Closed(why) => this.closed = Some(why.into()),
                        }
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
                // One repaint per frame is plenty, however fast the output comes.
                cx.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
        });
        Self {
            parser: vt100::Parser::new(rows, cols, SCROLLBACK),
            focus: cx.focus_handle(),
            closed: None,
            pal,
            mono,
            marked: None,
            cell: size(px(8.), px(18.)),
            tx,
            _stream: stream,
            _task: task,
        }
    }

    fn send(&mut self, bytes: Vec<u8>) {
        // Typing returns the view to the live screen.
        self.parser.screen_mut().set_scrollback(0);
        let _ = self.tx.try_send(ToShell::Data(bytes));
    }

    /// Types into the shell, as the keyboard would.
    pub fn type_text(&mut self, text: &str) {
        self.send(text.as_bytes().to_vec());
    }

    /// Makes the emulator and the shell agree with the room there is.
    fn fit(&mut self, rows: u16, cols: u16, cx: &mut Context<Self>) {
        if rows < 2 || cols < 10 || self.parser.screen().size() == (rows, cols) {
            return;
        }
        self.parser.screen_mut().set_size(rows, cols);
        let _ = self.tx.try_send(ToShell::Resize { rows, cols });
        cx.notify();
    }

    fn paste_text(&mut self, text: &str) {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bytes = if self.parser.screen().bracketed_paste() {
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        } else {
            text.into_bytes()
        };
        self.send(bytes);
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.closed.is_some() {
            return;
        }
        let key = &event.keystroke;
        let m = key.modifiers;
        let paste = key.key == "v"
            && if cfg!(target_os = "macos") {
                m.platform
            } else {
                m.control && m.shift
            };
        if paste {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.paste_text(&text);
            }
            cx.stop_propagation();
            return;
        }
        let application_cursor = self.parser.screen().application_cursor();
        if let Some(bytes) = key_bytes(key, application_cursor) {
            self.send(bytes);
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let lines = match event.delta {
            ScrollDelta::Lines(l) => l.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / f32::from(self.cell.height),
        };
        let lines = if lines.abs() < 1. {
            lines.signum()
        } else {
            lines.round()
        } as i32;
        if lines == 0 {
            return;
        }
        if self.parser.screen().alternate_screen() {
            // Full-screen programs keep no history; hand them arrow keys instead.
            let arrow: &[u8] = match (lines > 0, self.parser.screen().application_cursor()) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            let bytes = arrow.repeat(lines.unsigned_abs() as usize);
            let _ = self.tx.try_send(ToShell::Data(bytes));
        } else {
            let at = self.parser.screen().scrollback() as i32;
            self.parser
                .screen_mut()
                .set_scrollback((at + lines).max(0) as usize);
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// What is on screen, as stretches that are each drawn in one go.
    fn runs(&self, dark: bool) -> Vec<Vec<Run>> {
        let p = self.pal;
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let mut out = Vec::with_capacity(rows as usize);
        for row in 0..rows {
            let mut line: Vec<Run> = Vec::new();
            for col in 0..cols {
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                let mut fg = color(cell.fgcolor(), dark).unwrap_or(p.text);
                let mut bg = color(cell.bgcolor(), dark);
                if cell.inverse() {
                    (fg, bg) = (bg.unwrap_or(p.bg), Some(fg));
                }
                if cell.dim() {
                    fg = fg.opacity(0.6);
                }
                let text = cell.contents();
                let text = if text.is_empty() { " " } else { text };
                let cells = if cell.is_wide() { 2 } else { 1 };
                // Only plain characters are trusted to be exactly one cell
                // wide; anything else starts afresh at its own column.
                let plain = cells == 1 && text.is_ascii();
                let joins = line.last().is_some_and(|run| {
                    plain
                        && run.text.is_ascii()
                        && run.col + run.cells == col
                        && run.fg == fg
                        && run.bg == bg
                        && run.bold == cell.bold()
                        && run.italic == cell.italic()
                        && run.underline == cell.underline()
                });
                if joins {
                    let run = line.last_mut().expect("checked");
                    run.text.push_str(text);
                    run.cells += 1;
                } else {
                    line.push(Run {
                        col,
                        cells,
                        text: text.to_string(),
                        fg,
                        bg,
                        bold: cell.bold(),
                        italic: cell.italic(),
                        underline: cell.underline(),
                    });
                }
            }
            // Nothing to draw for blank space with no background.
            line.retain(|run| run.bg.is_some() || run.underline || !run.text.trim().is_empty());
            out.push(line);
        }
        out
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|text| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = None;
        if self.closed.is_none() && !text.is_empty() {
            self.send(text.as_bytes().to_vec());
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.marked = Some(new_text.to_string()).filter(|t| !t.is_empty());
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // Where an input method should put its window: at the cursor.
        let (row, col) = self.parser.screen().cursor_position();
        Some(Bounds::new(
            element_bounds.origin
                + point(self.cell.width * col as f32, self.cell.height * row as f32),
            self.cell,
        ))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let dark = p.bg.l < 0.5;
        let font_size = px(FONT_SIZE);
        let base = font(self.mono.clone());
        let font_id = window.text_system().resolve_font(&base);
        let cell = size(
            window
                .text_system()
                .em_advance(font_id, font_size)
                .unwrap_or(px(FONT_SIZE * 0.6)),
            px((FONT_SIZE * 1.4).round()),
        );
        self.cell = cell;

        let rows = self.runs(dark);
        let screen = self.parser.screen();
        let focused = self.focus.is_focused(window);
        let live = self.closed.is_none() && screen.scrollback() == 0;
        let cursor = (live && !screen.hide_cursor()).then(|| screen.cursor_position());
        let scrolled = screen.scrollback();
        let entity = cx.entity();
        let focus = self.focus.clone();
        let cursor_color = p.accent;

        let grid = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                // Keep the emulator the size of the room there is.
                let fit_rows = (bounds.size.height / cell.height).floor() as u16;
                let fit_cols = (bounds.size.width / cell.width).floor() as u16;
                let weak = entity.downgrade();
                window.defer(cx, move |_, cx| {
                    weak.update(cx, |this, cx| this.fit(fit_rows, fit_cols, cx))
                        .ok();
                });

                let at = |row: usize, col: u16| {
                    bounds.origin + point(cell.width * col as f32, cell.height * row as f32)
                };
                for (row, line) in rows.iter().enumerate() {
                    for run in line {
                        let origin = at(row, run.col);
                        if let Some(bg) = run.bg {
                            let area = size(cell.width * run.cells as f32, cell.height);
                            window.paint_quad(fill(Bounds::new(origin, area), bg));
                        }
                        if run.text.trim().is_empty() && !run.underline {
                            continue;
                        }
                        let mut style = base.clone();
                        if run.bold {
                            style = style.bold();
                        }
                        if run.italic {
                            style = style.italic();
                        }
                        let text_run = TextRun {
                            len: run.text.len(),
                            font: style,
                            color: run.fg,
                            background_color: None,
                            underline: run.underline.then(|| UnderlineStyle {
                                thickness: px(1.),
                                color: Some(run.fg),
                                wavy: false,
                            }),
                            strikethrough: None,
                        };
                        let shaped = window.text_system().shape_line(
                            run.text.clone().into(),
                            font_size,
                            &[text_run],
                            None,
                        );
                        let _ =
                            shaped.paint(origin, cell.height, TextAlign::Left, None, window, cx);
                    }
                }
                if let Some((row, col)) = cursor {
                    let area = Bounds::new(at(row as usize, col), cell);
                    if focused {
                        window.paint_quad(fill(area, cursor_color.opacity(0.55)));
                    } else {
                        window.paint_quad(outline(area, cursor_color, BorderStyle::Solid));
                    }
                }
            },
        )
        .size_full();

        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .cursor_text()
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(Self::scroll))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus.focus(window, cx);
                    cx.notify();
                }),
            )
            .child(grid)
            .when(scrolled > 0, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(0.))
                        .right(px(0.))
                        .px(px(8.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .bg(p.card)
                        .border_1()
                        .border_color(p.border)
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(format!("{scrolled} lines up · type to return")),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the UI kit has a `test` macro of its own.
    use super::{FromShell, ToShell, color, indexed, key_bytes, open};
    use crate::engine::RT;
    use gpui_kit::{Hsla, Keystroke};

    fn press(text: &'static str) -> Keystroke {
        Keystroke::parse(text).expect("a keystroke")
    }

    #[test]
    fn keys_become_what_a_terminal_sends() {
        let bytes = |text: &'static str, app: bool| key_bytes(&press(text), app);
        assert_eq!(bytes("enter", false), Some(b"\r".to_vec()));
        assert_eq!(bytes("backspace", false), Some(vec![0x7f]));
        assert_eq!(bytes("ctrl-c", false), Some(vec![0x03]));
        assert_eq!(bytes("ctrl-r", false), Some(vec![0x12]));
        assert_eq!(bytes("ctrl-space", false), Some(vec![0x00]));
        assert_eq!(bytes("up", false), Some(b"\x1b[A".to_vec()));
        assert_eq!(bytes("up", true), Some(b"\x1bOA".to_vec()));
        assert_eq!(bytes("ctrl-right", true), Some(b"\x1b[1;5C".to_vec()));
        assert_eq!(bytes("shift-tab", false), Some(b"\x1b[Z".to_vec()));
        assert_eq!(bytes("pageup", false), Some(b"\x1b[5~".to_vec()));
        assert_eq!(bytes("delete", false), Some(b"\x1b[3~".to_vec()));
        assert_eq!(bytes("f5", false), Some(b"\x1b[15~".to_vec()));
        // Plain text is left to the input handler, and Cmd to the app.
        assert_eq!(bytes("a", false), None);
        assert_eq!(bytes("shift-a", false), None);
        assert_eq!(bytes("cmd-r", false), None);
    }

    #[test]
    fn colours_cover_the_whole_table() {
        let to_rgb = |c: Hsla| {
            let c = c.to_rgb();
            (
                (c.r * 255.).round() as u8,
                (c.g * 255.).round() as u8,
                (c.b * 255.).round() as u8,
            )
        };
        assert_eq!(to_rgb(indexed(16, true)), (0, 0, 0));
        assert_eq!(to_rgb(indexed(231, true)), (255, 255, 255));
        assert_eq!(to_rgb(indexed(196, true)), (255, 0, 0));
        assert_eq!(to_rgb(indexed(232, true)), (8, 8, 8));
        assert_eq!(to_rgb(indexed(255, true)), (238, 238, 238));
        assert!(color(vt100::Color::Default, true).is_none());
    }

    #[test]
    #[ignore = "needs PORTREEVE_TEST_ENGINE"]
    fn a_shell_answers() {
        let docker = crate::engine::test_engine();
        RT.block_on(async {
            let _ = crate::spec::run(
                docker.clone(),
                crate::spec::Spec {
                    image: "alpine:3.20".into(),
                    name: "pt-shell".into(),
                    command: "sleep 600".into(),
                    ..Default::default()
                },
                true,
                None,
            )
            .await;
            let (tx, rx, _handle) = open(docker.clone(), "pt-shell".into(), 24, 80);
            tx.send(ToShell::Data(b"echo marker-$((6*7)); exit 3\r".to_vec()))
                .await
                .unwrap();
            let mut parser = vt100::Parser::new(24, 80, 0);
            let mut ending = String::new();
            while let Ok(message) = rx.recv().await {
                match message {
                    FromShell::Data(bytes) => parser.process(&bytes),
                    FromShell::Closed(why) => {
                        ending = why;
                        break;
                    }
                }
            }
            let _ = docker
                .remove_container(
                    "pt-shell",
                    Some(
                        bollard::query_parameters::RemoveContainerOptionsBuilder::new()
                            .force(true)
                            .build(),
                    ),
                )
                .await;
            let screen = parser.screen().contents();
            assert!(screen.contains("marker-42"), "{screen}");
            assert_eq!(ending, "The shell exited with code 3.");
        });
    }
}
