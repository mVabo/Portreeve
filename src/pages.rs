//! The pages shown in the main area.

use crate::app::*;
use crate::config::{ACCENTS, Config, WIDGETS};
use crate::engine::{CState, ContainerOp, ContainerRow, EngineKind, EngineProfile, PruneKind};
use crate::shell::*;
use crate::util;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;
use std::ops::Range;
use std::rc::Rc;

/// A dashboard section being dragged to a new position.
struct DragWidget(&'static str);

/// What follows the pointer while a section is dragged.
struct DragChip {
    title: &'static str,
    bg: Hsla,
}

impl Render for DragChip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .h(px(30.))
            .px(px(12.))
            .rounded(px(8.))
            .bg(self.bg)
            .text_color(gpui_kit::white())
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .child(self.title)
    }
}

fn eid(prefix: &str, key: &str) -> ElementId {
    ElementId::Name(format!("{prefix}-{key}").into())
}

fn th(label: &'static str, width: Option<f32>) -> Div {
    let d = div().child(label);
    match width {
        Some(w) => d.flex_none().w(px(w)),
        None => d.flex_1().min_w_0(),
    }
}

fn cell(width: f32) -> Div {
    div().flex_none().w(px(width)).truncate()
}

pub(crate) fn section_title(title: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

fn bar(fraction: f64, color: Hsla, p: &Pal) -> Div {
    div().h(px(5.)).w_full().rounded_full().bg(p.border).child(
        div()
            .h_full()
            .rounded_full()
            .bg(color)
            .w(relative(fraction.clamp(0.0, 1.0) as f32)),
    )
}

pub(crate) fn chip(id: &'static str, label: String, active: bool, p: &Pal) -> Stateful<Div> {
    let p = *p;
    h_flex()
        .id(id)
        .h(px(28.))
        .px(px(10.))
        .rounded(px(8.))
        .cursor_pointer()
        .border_1()
        .map(|d| {
            if active {
                d.bg(p.accent_soft)
                    .border_color(p.accent.opacity(0.4))
                    .text_color(p.text)
            } else {
                d.border_color(p.border)
                    .text_color(p.muted)
                    .hover(|s| s.bg(p.hover).text_color(p.text))
            }
        })
        .child(label)
}

fn kv(label: &'static str, value: impl IntoElement, p: &Pal) -> Div {
    h_flex()
        .items_start()
        .gap(px(12.))
        .py(px(5.))
        .child(
            div()
                .flex_none()
                .w(px(110.))
                .text_color(p.muted)
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(value))
}

fn jstr<'a>(v: &'a Value, pointer: &str) -> &'a str {
    v.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

impl Portreeve {
    /// Whether there is room for the secondary columns (image, ID, mount point).
    /// When there is not, they are dropped so names are not squeezed.
    fn wide(&self) -> bool {
        self.main_w >= 1180.
    }

    fn row_h(&self) -> f32 {
        if self.cfg.appearance.compact {
            36.
        } else {
            46.
        }
    }

    fn list_header(&self, columns: Vec<Div>) -> Div {
        let p = self.pal;
        h_flex()
            .flex_none()
            .h(px(34.))
            .px(px(20.))
            .gap(px(12.))
            .border_b_1()
            .border_color(p.border)
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.faint)
            .children(columns)
    }

    fn list_row(&self, id: ElementId) -> Stateful<Div> {
        let p = self.pal;
        h_flex()
            .id(id)
            .w_full()
            .h(px(self.row_h()))
            .px(px(20.))
            .gap(px(12.))
            .border_b_1()
            .border_color(p.border.opacity(0.55))
            .hover(|s| s.bg(p.hover.opacity(0.6)))
    }

    fn prune_button(&self, kind: PruneKind, label: &'static str, cx: &mut Context<Self>) -> Button {
        Button::new(eid("prune", kind.noun()))
            .small()
            .icon(Icon::new(IconName::Eraser))
            .label(label)
            .loading(self.busy.contains(&format!("prune:{kind:?}")))
            .on_click(
                cx.listener(move |this, _, window, cx| this.request(Act::Prune(kind), window, cx)),
            )
    }

    // -- dashboard ---------------------------------------------------------

    fn stat_card(
        &self,
        page: Page,
        name: IconName,
        value: String,
        sub: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.pal;
        card(&p)
            .id(eid("stat", page.title()))
            .flex_1()
            .min_w(px(170.))
            .p(px(16.))
            .gap(px(12.))
            .cursor_pointer()
            .hover(|s| s.border_color(p.accent.opacity(0.5)))
            .on_click(cx.listener(move |this, _, window, cx| this.go(page, window, cx)))
            .child(
                h_flex()
                    .gap(px(10.))
                    .child(
                        div()
                            .size(px(32.))
                            .rounded(px(9.))
                            .bg(p.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(name, 16., p.accent)),
                    )
                    .child(div().text_color(p.muted).child(page.title())),
            )
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(value),
                    )
                    .child(div().text_size(px(12.)).text_color(p.faint).child(sub)),
            )
    }

    pub fn dashboard_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let snap = self.snap.clone();
        let ConnState::Connected(conn) = &self.conn else {
            return div().into_any_element();
        };
        let info = conn.info.clone();
        let unused_images = snap.images.iter().filter(|i| i.in_use == 0).count();
        let unused_volumes = snap.volumes.iter().filter(|v| v.in_use == 0).count();

        // An empty float sum is -0.0, which would print as "-0.0%".
        let total_cpu: f64 = self.stats.values().map(|s| s.cpu).sum::<f64>().max(0.0) + 0.0;
        let total_mem: u64 = self.stats.values().map(|s| s.mem).sum();
        let cpu_capacity = (info.cpus.max(1) as f64) * 100.0;

        let mut active: Vec<&ContainerRow> = snap
            .containers
            .iter()
            .filter(|c| c.state == CState::Running)
            .collect();
        active.sort_by(|a, b| {
            let cpu = |c: &ContainerRow| self.stats.get(&c.id).map(|s| s.cpu).unwrap_or(0.0);
            cpu(b)
                .partial_cmp(&cpu(a))
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let running_list = card(&p)
            .flex_1()
            .min_w(px(380.))
            .child(
                h_flex()
                    .px(px(16.))
                    .h(px(46.))
                    .border_b_1()
                    .border_color(p.border)
                    .child(section_title("Running containers"))
                    .child(div().flex_1())
                    .child(div().text_size(px(12.)).text_color(p.faint).child(format!(
                        "{total_cpu:.1}% CPU · {}",
                        util::bytes(total_mem as i64)
                    ))),
            )
            .map(|d| {
                if active.is_empty() {
                    d.child(
                        div()
                            .p(px(24.))
                            .text_color(p.muted)
                            .child("Nothing is running right now."),
                    )
                } else {
                    d.children(active.iter().take(8).map(|c| {
                        let stat = self.stats.get(&c.id).copied();
                        let id = c.id.clone();
                        h_flex()
                            .id(eid("dash", &c.id))
                            .px(px(16.))
                            .h(px(48.))
                            .gap(px(14.))
                            .border_b_1()
                            .border_color(p.border.opacity(0.5))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.hover.opacity(0.6)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_detail(id.clone(), DetailTab::Overview, window, cx)
                            }))
                            .child(div().flex_none().size(px(7.)).rounded_full().bg(p.green))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(c.display_name()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.))
                                            .text_color(p.faint)
                                            .child(c.image.clone()),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_none()
                                    .w(px(120.))
                                    .gap(px(4.))
                                    .child(div().text_size(px(11.)).text_color(p.muted).child(
                                        match stat {
                                            Some(s) => format!("CPU {:.1}%", s.cpu),
                                            None => "CPU —".into(),
                                        },
                                    ))
                                    .child(bar(
                                        stat.map(|s| s.cpu / cpu_capacity).unwrap_or(0.0),
                                        p.accent,
                                        &p,
                                    )),
                            )
                            .child(
                                v_flex()
                                    .flex_none()
                                    .w(px(120.))
                                    .gap(px(4.))
                                    .child(div().text_size(px(11.)).text_color(p.muted).child(
                                        match stat {
                                            Some(s) => {
                                                format!("Mem {}", util::bytes(s.mem as i64))
                                            }
                                            None => "Mem —".into(),
                                        },
                                    ))
                                    .child(bar(
                                        stat.filter(|s| s.mem_limit > 0)
                                            .map(|s| s.mem as f64 / s.mem_limit as f64)
                                            .unwrap_or(0.0),
                                        p.accent,
                                        &p,
                                    )),
                            )
                    }))
                }
            });

        // Compact, equal-height meters: one line of text over one bar.
        let meter =
            |name: IconName, title: &'static str, value: String, sub: String, gauge: Div| {
                card(&p)
                    .flex_1()
                    .min_w(px(220.))
                    .h(px(64.))
                    .px(px(14.))
                    .justify_center()
                    .gap(px(10.))
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(icon(name, 14., p.muted))
                            .child(div().text_color(p.muted).child(title))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(value))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(p.faint)
                                    .child(sub),
                            ),
                    )
                    .child(gauge)
            };
        let cpu_fraction = total_cpu / cpu_capacity;
        let mem_fraction = if info.mem_total > 0 {
            total_mem as f64 / info.mem_total as f64
        } else {
            0.0
        };
        let load_color = |f: f64| {
            if f > 0.9 {
                p.red
            } else if f > 0.7 {
                p.amber
            } else {
                p.accent
            }
        };
        let cpu_meter = meter(
            IconName::Cpu,
            "CPU",
            format!("{:.1}%", cpu_fraction * 100.0),
            format!("{} CPUs", info.cpus),
            bar(cpu_fraction, load_color(cpu_fraction), &p),
        );
        let mem_meter = meter(
            IconName::MemoryStick,
            "Memory",
            util::bytes(total_mem as i64),
            format!("of {}", util::bytes(info.mem_total)),
            bar(mem_fraction, load_color(mem_fraction), &p),
        );
        let disk_meter = match self.disk {
            None => meter(
                IconName::HardDrive,
                "Disk",
                "—".into(),
                "Measuring…".into(),
                bar(0.0, p.accent, &p),
            ),
            Some(disk) => {
                let total = disk.total().max(1) as f32;
                let parts = [
                    (disk.images, p.accent),
                    (disk.containers, p.blue),
                    (disk.volumes, p.green),
                    (disk.build_cache, p.amber),
                ];
                meter(
                    IconName::HardDrive,
                    "Disk",
                    util::bytes(disk.total()),
                    format!(
                        "images {} · cache {} · {} reclaimable",
                        util::bytes(disk.images),
                        util::bytes(disk.build_cache),
                        util::bytes(disk.reclaimable)
                    ),
                    h_flex()
                        .h(px(5.))
                        .w_full()
                        .gap(px(2.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(p.border)
                        .children(parts.iter().filter(|(size, _)| *size > 0).map(
                            |(size, color)| {
                                div().h_full().bg(*color).w(relative(*size as f32 / total))
                            },
                        )),
                )
            }
        };
        let usage = h_flex()
            .gap(px(16.))
            .flex_wrap()
            .child(cpu_meter)
            .child(mem_meter)
            .child(disk_meter);

        let engine_card = card(&p)
            .flex_none()
            .w(px(340.))
            .p(px(16.))
            .gap(px(2.))
            .child(
                h_flex()
                    .pb(px(8.))
                    .gap(px(8.))
                    .child(section_title("Engine"))
                    .child(div().flex_1())
                    .child(pill("Connected", p.green)),
            )
            .child(kv("Profile", info.profile.clone(), &p))
            .child(kv("Engine", info.flavor.clone(), &p))
            .child(kv(
                "Version",
                format!("{} (API {})", info.version, info.api_version),
                &p,
            ))
            .child(kv(
                "Host",
                format!("{} · {}/{}", info.operating_system, info.os, info.arch),
                &p,
            ))
            .child(kv(
                "Resources",
                format!("{} CPUs · {}", info.cpus, util::bytes(info.mem_total)),
                &p,
            ))
            .child(kv("Storage", info.storage_driver.clone(), &p))
            .child(kv(
                "Endpoint",
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(info.endpoint.clone()),
                &p,
            ));

        let cleanup = card(&p)
            .p(px(16.))
            .gap(px(12.))
            .child(h_flex().gap(px(8.)).child(section_title("Clean up")).child(
                div().text_color(p.faint).text_size(px(12.)).child(format!(
                    "{unused_images} unused images · {unused_volumes} unused volumes"
                )),
            ))
            .child(
                h_flex()
                    .gap(px(8.))
                    .flex_wrap()
                    .child(self.prune_button(PruneKind::Containers, "Stopped containers", cx))
                    .child(self.prune_button(PruneKind::Images, "Unused images", cx))
                    .child(self.prune_button(PruneKind::Volumes, "Unused volumes", cx))
                    .child(self.prune_button(PruneKind::Networks, "Unused networks", cx)),
            );

        let counts = h_flex()
            .gap(px(16.))
            .flex_wrap()
            .child(self.stat_card(
                Page::Containers,
                IconName::Container,
                snap.plain().count().to_string(),
                {
                    let up = snap.plain().filter(|c| c.state == CState::Running).count();
                    format!("{up} running · {} stopped", snap.plain().count() - up)
                },
                cx,
            ))
            .child(self.stat_card(
                Page::Images,
                IconName::Layers,
                snap.images.len().to_string(),
                format!("{} on disk", util::bytes(snap.image_bytes())),
                cx,
            ))
            .child(self.stat_card(
                Page::Volumes,
                IconName::HardDrive,
                snap.volumes.len().to_string(),
                format!("{} in use", snap.volumes.len() - unused_volumes),
                cx,
            ))
            .child(self.stat_card(
                Page::Networks,
                IconName::Network,
                snap.networks.len().to_string(),
                format!(
                    "{} user-defined",
                    snap.networks.iter().filter(|n| !n.builtin).count()
                ),
                cx,
            ));

        // Sections are shown in the order, and only if, the config lists them.
        let edit = self.dash_edit;
        let side_by_side = |children: Vec<AnyElement>| {
            h_flex()
                .items_start()
                .gap(px(16.))
                .flex_wrap()
                .children(children)
                .into_any_element()
        };
        let mut parts: Vec<(&'static str, AnyElement)> = vec![
            ("counts", counts.into_any_element()),
            ("usage", usage.into_any_element()),
            ("running", running_list.into_any_element()),
            ("engine", engine_card.into_any_element()),
            ("cleanup", cleanup.into_any_element()),
        ];
        let mut order: Vec<&'static str> = Vec::new();
        for w in &self.cfg.dashboard.widgets {
            if let Some((key, _)) = WIDGETS.iter().find(|(k, _)| k == w) {
                if !order.contains(key) {
                    order.push(key);
                }
            }
        }
        let title_of = |key: &str| {
            WIDGETS
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, t)| *t)
                .unwrap_or("")
        };
        let mut take = |key: &str| {
            let at = parts.iter().position(|(k, _)| *k == key)?;
            Some(parts.remove(at).1)
        };

        let mut sections: Vec<AnyElement> = Vec::new();
        let mut at = 0;
        while at < order.len() {
            let key = order[at];
            let next = order.get(at + 1).copied();
            let pair = matches!(
                (key, next),
                ("running", Some("engine")) | ("engine", Some("running"))
            );
            if !edit && pair {
                // The list and the engine card share a row when they are neighbours.
                let both: Vec<AnyElement> = [key, next.unwrap()]
                    .iter()
                    .filter_map(|k| take(k))
                    .collect();
                sections.push(side_by_side(both));
                at += 2;
                continue;
            }
            at += 1;
            let Some(element) = take(key) else { continue };
            let element = if matches!(key, "running" | "engine") {
                side_by_side(vec![element])
            } else {
                element
            };
            if !edit {
                sections.push(element);
                continue;
            }
            let first = at == 1;
            let last = at == order.len();
            let title = title_of(key);
            sections.push(
                v_flex()
                    .id(eid("widget", key))
                    .p(px(8.))
                    .gap(px(8.))
                    .rounded(px(p.radius + 6.))
                    .border_1()
                    .border_color(p.accent.opacity(0.35))
                    // Drag a section onto another to take its place.
                    .on_drag(DragWidget(key), move |_, _, _, cx| {
                        cx.new(|_| DragChip {
                            title,
                            bg: p.accent,
                        })
                    })
                    .drag_over::<DragWidget>(move |style, _, _, _| {
                        style.border_color(p.accent).bg(p.accent_soft)
                    })
                    .on_drop(cx.listener(move |this, dragged: &DragWidget, window, cx| {
                        this.drop_widget(dragged.0, key, window, cx)
                    }))
                    .child(
                        h_flex()
                            .px(px(6.))
                            .gap(px(4.))
                            .cursor(CursorStyle::OpenHand)
                            .child(icon(IconName::GripVertical, 14., p.faint))
                            .child(div().flex_1().text_color(p.muted).child(title_of(key)))
                            .child(
                                icon_button(eid("w-up", key), IconName::ArrowUp, "Move up")
                                    .disabled(first)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.move_widget(key, -1, window, cx)
                                    })),
                            )
                            .child(
                                icon_button(eid("w-down", key), IconName::ArrowDown, "Move down")
                                    .disabled(last)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.move_widget(key, 1, window, cx)
                                    })),
                            )
                            .child(
                                icon_button(eid("w-hide", key), IconName::EyeOff, "Hide").on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.toggle_widget(key, window, cx)
                                    }),
                                ),
                            ),
                    )
                    .child(element)
                    .into_any_element(),
            );
        }
        let hidden: Vec<&'static str> = WIDGETS
            .iter()
            .map(|(k, _)| *k)
            .filter(|k| !order.contains(k))
            .collect();

        let toolbar = h_flex()
            .gap(px(8.))
            .when(edit, |d| {
                d.child(div().text_color(p.muted).child(if hidden.is_empty() {
                    "Drag sections to reorder them, or hide the ones you don't need."
                } else {
                    "Hidden:"
                }))
                .children(hidden.iter().map(|&key| {
                    Button::new(eid("w-show", key))
                        .small()
                        .icon(Icon::new(IconName::Plus))
                        .label(title_of(key))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_widget(key, window, cx)
                        }))
                }))
            })
            .child(div().flex_1())
            .when(edit, |d| {
                d.child(
                    Button::new("dash-reset")
                        .small()
                        .ghost()
                        .label("Reset")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_cfg(|c| c.dashboard = Default::default(), window, cx)
                        })),
                )
            })
            .child(
                Button::new("dash-edit")
                    .small()
                    .map(|b| if edit { b.primary() } else { b.ghost() })
                    .icon(Icon::new(if edit {
                        IconName::Check
                    } else {
                        IconName::Settings2
                    }))
                    .label(if edit { "Done" } else { "Customize" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.dash_edit = !this.dash_edit;
                        cx.notify();
                    })),
            );

        div()
            .id("dashboard")
            .flex_1()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .px(px(20.))
                    .pt(px(10.))
                    .pb(px(20.))
                    .gap(px(14.))
                    .child(toolbar)
                    .children(sections),
            )
            .into_any_element()
    }

    // -- containers --------------------------------------------------------

    fn container_actions(
        &self,
        c: &ContainerRow,
        labels: bool,
        cx: &mut Context<Self>,
    ) -> Vec<Button> {
        if c.k8s.is_some() {
            // The kubelet owns these; stopping one here only makes it come back.
            return Vec::new();
        }
        let busy = self.busy.contains(&c.id);
        let mk = |key: &str,
                  name: IconName,
                  tip: &'static str,
                  op: ContainerOp,
                  cx: &mut Context<Self>| {
            let id = c.id.clone();
            let cname = c.name.clone();
            let b = Button::new(eid(key, &c.id))
                .small()
                .icon(Icon::new(name))
                .disabled(busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.request(
                        Act::Container {
                            id: id.clone(),
                            name: cname.clone(),
                            op,
                        },
                        window,
                        cx,
                    )
                }));
            if labels {
                b.label(tip)
            } else {
                b.ghost().tooltip(tip)
            }
        };
        let mut out = Vec::new();
        match c.state {
            CState::Running | CState::Restarting => {
                out.push(mk("stop", IconName::Square, "Stop", ContainerOp::Stop, cx).loading(busy));
                out.push(mk(
                    "restart",
                    IconName::RotateCw,
                    "Restart",
                    ContainerOp::Restart,
                    cx,
                ));
                if labels {
                    out.push(mk(
                        "pause",
                        IconName::Pause,
                        "Pause",
                        ContainerOp::Pause,
                        cx,
                    ));
                    out.push(mk("kill", IconName::Zap, "Kill", ContainerOp::Kill, cx));
                }
            }
            CState::Paused => {
                out.push(
                    mk("resume", IconName::Play, "Resume", ContainerOp::Unpause, cx).loading(busy),
                );
                out.push(mk("stop", IconName::Square, "Stop", ContainerOp::Stop, cx));
            }
            _ => {
                out.push(
                    mk("start", IconName::Play, "Start", ContainerOp::Start, cx).loading(busy),
                );
            }
        }
        out.push(mk(
            "remove",
            IconName::Trash,
            "Remove",
            ContainerOp::Remove,
            cx,
        ));
        out
    }

    fn container_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.pal;
        let snap = self.snap.clone();
        let grouped = self.cfg.general.group_by_project;
        let wide = self.wide();
        let rows: Vec<CRow> = self.c_rows[range].to_vec();
        rows.into_iter()
            .map(|row| match row {
                CRow::Group {
                    project,
                    total,
                    running,
                } => {
                    let open = !self.collapsed.contains(&project);
                    let toggle = project.clone();
                    let logs_project = project.clone();
                    // The file the project came from, when it is on this machine.
                    let compose_file = snap
                        .containers
                        .iter()
                        .filter(|c| c.project.as_deref() == Some(project.as_str()))
                        .find_map(|c| c.compose_file.clone())
                        .map(std::path::PathBuf::from)
                        .filter(|file| file.exists());
                    let compose_project = project.clone();
                    let group_btn = |key: &str,
                                     name: IconName,
                                     tip: &'static str,
                                     op: ContainerOp,
                                     cx: &mut Context<Self>| {
                        let project = project.clone();
                        Button::new(eid(key, &project))
                            .ghost()
                            .small()
                            .icon(Icon::new(name))
                            .tooltip(tip)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.request(
                                    Act::Project {
                                        project: project.clone(),
                                        op,
                                    },
                                    window,
                                    cx,
                                )
                            }))
                    };
                    self.list_row(eid("group", &project))
                        .cursor_pointer()
                        .bg(p.card.opacity(0.6))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.collapsed.remove(&toggle) {
                                this.collapsed.insert(toggle.clone());
                            }
                            cx.notify();
                        }))
                        .child(icon(
                            if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            },
                            14.,
                            p.muted,
                        ))
                        .child(icon(IconName::Layers, 15., p.accent))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(project.clone()),
                        )
                        .child(tag(format!("{running}/{total} running"), &p))
                        .child(div().flex_1())
                        .child(
                            h_flex()
                                .gap(px(2.))
                                .child(
                                    icon_button(
                                        eid("glogs", &project),
                                        IconName::ScrollText,
                                        "Logs of the whole project",
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_project_logs(logs_project.clone(), window, cx)
                                        },
                                    )),
                                )
                                .when_some(compose_file, |d, file| {
                                    d.child(
                                        icon_button(
                                            eid("gcompose", &project),
                                            IconName::FileCode,
                                            "Compose file: update, up or down",
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.open_compose(
                                                    file.clone(),
                                                    Some(compose_project.clone()),
                                                    window,
                                                    cx,
                                                )
                                            }),
                                        ),
                                    )
                                })
                                .child(group_btn(
                                    "gstart",
                                    IconName::Play,
                                    "Start all",
                                    ContainerOp::Start,
                                    cx,
                                ))
                                .child(group_btn(
                                    "gstop",
                                    IconName::Square,
                                    "Stop all",
                                    ContainerOp::Stop,
                                    cx,
                                ))
                                .child(group_btn(
                                    "grestart",
                                    IconName::RotateCw,
                                    "Restart all",
                                    ContainerOp::Restart,
                                    cx,
                                ))
                                .child(group_btn(
                                    "gremove",
                                    IconName::Trash,
                                    "Remove all",
                                    ContainerOp::Remove,
                                    cx,
                                )),
                        )
                        .into_any_element()
                }
                CRow::Item(i) => {
                    let c = &snap.containers[i];
                    let stat = self.stats.get(&c.id);
                    let id = c.id.clone();
                    let log_id = c.id.clone();
                    let color = state_color(c.state, &p);
                    let indent = grouped && c.project.is_some();
                    self.list_row(eid("c", &c.id))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_detail(id.clone(), DetailTab::Overview, window, cx)
                        }))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .when(indent, |d| d.pl(px(26.)))
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(c.name.clone()),
                                )
                                .when(!self.cfg.appearance.compact, |d| {
                                    d.child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.))
                                            .text_color(p.faint)
                                            // Without an image column, the image goes here.
                                            .child(if wide {
                                                c.short_id().to_string()
                                            } else {
                                                c.image.clone()
                                            }),
                                    )
                                }),
                        )
                        .when(wide, |d| {
                            d.child(
                                cell(230.).text_color(p.muted).child(
                                    h_flex()
                                        .gap(px(6.))
                                        .child(div().truncate().child(c.image.clone()))
                                        .when(self.outdated.contains(&c.image), |d| {
                                            d.child(icon(IconName::CircleArrowUp, 13., p.accent))
                                        }),
                                ),
                            )
                        })
                        .child(
                            div()
                                .flex_none()
                                .w(px(104.))
                                .child(h_flex().child(pill(c.state.label(), color))),
                        )
                        .child(cell(100.).text_color(p.muted).child(c.ports_label()))
                        .child(cell(56.).text_color(p.muted).child(match stat {
                            Some(s) => format!("{:.1}%", s.cpu),
                            None => "—".into(),
                        }))
                        .child(cell(74.).text_color(p.muted).child(match stat {
                            Some(s) => util::bytes(s.mem as i64),
                            None => "—".into(),
                        }))
                        .child(cell(180.).text_color(p.faint).child(c.status.clone()))
                        .child(
                            h_flex()
                                .flex_none()
                                .w(px(124.))
                                .justify_end()
                                .gap(px(2.))
                                .children(self.container_actions(c, false, cx))
                                .child(
                                    icon_button(eid("logs", &c.id), IconName::ScrollText, "Logs")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_detail(
                                                log_id.clone(),
                                                DetailTab::Logs,
                                                window,
                                                cx,
                                            )
                                        })),
                                ),
                        )
                        .into_any_element()
                }
            })
            .collect()
    }

    pub fn containers_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.detail.is_some() {
            return self.detail_page(window, cx).into_any_element();
        }
        let p = self.pal;
        let snap = self.snap.clone();
        let all = snap.plain().count();
        let active = snap.plain().filter(|c| c.state.is_active()).count();
        let filter_chip =
            |id: &'static str, label: String, f: CFilter, this: &Self, cx: &mut Context<Self>| {
                chip(id, label, this.c_filter == f, &p).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.c_filter = f;
                        this.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    },
                ))
            };
        let grouped = self.cfg.general.group_by_project;

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(50.))
                    .px(px(20.))
                    .gap(px(8.))
                    .child(filter_chip(
                        "f-all",
                        format!("All  {all}"),
                        CFilter::All,
                        self,
                        cx,
                    ))
                    .child(filter_chip(
                        "f-run",
                        format!("Running  {active}"),
                        CFilter::Running,
                        self,
                        cx,
                    ))
                    .child(filter_chip(
                        "f-stop",
                        format!("Stopped  {}", all - active),
                        CFilter::Stopped,
                        self,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(
                        chip("f-group", "Group by project".into(), grouped, &p).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.set_cfg(
                                    |c| c.general.group_by_project = !c.general.group_by_project,
                                    window,
                                    cx,
                                )
                            }),
                        ),
                    )
                    .child(self.prune_button(PruneKind::Containers, "Remove stopped", cx))
                    .child(
                        Button::new("open-compose")
                            .small()
                            .icon(Icon::new(IconName::FileCode))
                            .label("Compose")
                            .tooltip("Bring up a project from a compose file")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_compose_file(window, cx)
                            })),
                    )
                    .child(
                        Button::new("new-container")
                            .small()
                            .primary()
                            .icon(Icon::new(IconName::Plus))
                            .label("Run")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_run_form(None, window, cx)
                            })),
                    ),
            )
            .child(
                self.list_header(
                    [
                        Some(th("NAME", None)),
                        self.wide().then(|| th("IMAGE", Some(230.))),
                        Some(th("STATE", Some(104.))),
                        Some(th("PORTS", Some(100.))),
                        Some(th("CPU", Some(56.))),
                        Some(th("MEMORY", Some(74.))),
                        Some(th("STATUS", Some(180.))),
                        Some(th("", Some(124.))),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                ),
            )
            .map(|d| {
                if self.c_rows.is_empty() {
                    d.child(empty_state(
                        &p,
                        IconName::Container,
                        "No containers",
                        if all == 0 {
                            "Containers you create will show up here."
                        } else {
                            "Nothing matches the current filter."
                        },
                    ))
                } else {
                    d.child(
                        uniform_list(
                            "containers",
                            self.c_rows.len(),
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                this.container_rows(range, cx)
                            }),
                        )
                        .track_scroll(&self.list_scroll)
                        .flex_1(),
                    )
                }
            })
            .into_any_element()
    }

    // -- kubernetes ---------------------------------------------------------

    fn kube_rows_el(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.pal;
        let snap = self.snap.clone();
        let wide = self.wide();
        let rows: Vec<KRow> = self.k_rows[range].to_vec();
        rows.into_iter()
            .map(|row| {
                let chevron = |open: bool| {
                    icon(
                        if open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        },
                        14.,
                        p.muted,
                    )
                };
                match row {
                    KRow::Namespace { name, pods } => {
                        let key = format!("ns:{name}");
                        let open = !self.collapsed.contains(&key);
                        self.list_row(eid("kns", &name))
                            .cursor_pointer()
                            .bg(p.card.opacity(0.6))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.collapsed.remove(&key) {
                                    this.collapsed.insert(key.clone());
                                }
                                cx.notify();
                            }))
                            .child(chevron(open))
                            .child(icon(IconName::ShipWheel, 15., p.accent))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                            .child(tag("namespace", &p))
                            .child(div().flex_1())
                            .child(
                                div().text_color(p.faint).text_size(px(12.)).child(format!(
                                    "{pods} pod{}",
                                    if pods == 1 { "" } else { "s" }
                                )),
                            )
                            .into_any_element()
                    }
                    KRow::Pod {
                        namespace,
                        name,
                        total,
                        running,
                    } => {
                        let key = format!("pod:{namespace}/{name}");
                        let open = !self.collapsed.contains(&key);
                        let (label, color) = if running == total {
                            ("Running", p.green)
                        } else if running == 0 {
                            ("Stopped", p.faint)
                        } else {
                            ("Degraded", p.amber)
                        };
                        self.list_row(eid("kpod", &key))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.collapsed.remove(&key) {
                                    this.collapsed.insert(key.clone());
                                }
                                cx.notify();
                            }))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .pl(px(26.))
                                    .gap(px(10.))
                                    .child(chevron(open))
                                    .child(icon(IconName::Boxes, 15., p.muted))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(name.clone()),
                                    )
                                    .child(tag(format!("{running}/{total} ready"), &p))
                                    .child(div().flex_1()),
                            )
                            // No image cell: a pod's name may run across that column.
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(104.))
                                    .child(h_flex().child(pill(label, color))),
                            )
                            .child(cell(56.))
                            .child(cell(74.))
                            .child(cell(180.))
                            .child(cell(40.))
                            .into_any_element()
                    }
                    KRow::Item(i) => {
                        let c = &snap.containers[i];
                        let stat = self.stats.get(&c.id);
                        let id = c.id.clone();
                        let log_id = c.id.clone();
                        let name = c
                            .k8s
                            .as_ref()
                            .map(|k| k.container.clone())
                            .unwrap_or_default();
                        self.list_row(eid("kc", &c.id))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_detail(id.clone(), DetailTab::Overview, window, cx)
                            }))
                            .child(div().flex_1().min_w_0().pl(px(77.)).truncate().child(name))
                            .when(wide, |d| {
                                d.child(cell(232.).text_color(p.muted).child(c.image.clone()))
                            })
                            .child(div().flex_none().w(px(104.)).child(
                                h_flex().child(pill(c.state.label(), state_color(c.state, &p))),
                            ))
                            .child(cell(56.).text_color(p.muted).child(match stat {
                                Some(s) => format!("{:.1}%", s.cpu),
                                None => "—".into(),
                            }))
                            .child(cell(74.).text_color(p.muted).child(match stat {
                                Some(s) => util::bytes(s.mem as i64),
                                None => "—".into(),
                            }))
                            .child(cell(180.).text_color(p.faint).child(c.status.clone()))
                            .child(
                                h_flex().flex_none().w(px(40.)).justify_end().child(
                                    icon_button(eid("klogs", &c.id), IconName::ScrollText, "Logs")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_detail(
                                                log_id.clone(),
                                                DetailTab::Logs,
                                                window,
                                                cx,
                                            )
                                        })),
                                ),
                            )
                            .into_any_element()
                    }
                }
            })
            .collect()
    }

    pub fn kubernetes_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let snap = self.snap.clone();
        let all = snap.kube().count();
        let active = snap.kube().filter(|c| c.state.is_active()).count();
        let filter_chip =
            |id: &'static str, label: String, f: CFilter, this: &Self, cx: &mut Context<Self>| {
                chip(id, label, this.c_filter == f, &p).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.c_filter = f;
                        this.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    },
                ))
            };
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(50.))
                    .px(px(20.))
                    .gap(px(8.))
                    .child(filter_chip(
                        "k-all",
                        format!("All  {all}"),
                        CFilter::All,
                        self,
                        cx,
                    ))
                    .child(filter_chip(
                        "k-run",
                        format!("Running  {active}"),
                        CFilter::Running,
                        self,
                        cx,
                    ))
                    .child(filter_chip(
                        "k-stop",
                        format!("Stopped  {}", all - active),
                        CFilter::Stopped,
                        self,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(
                        div().text_size(px(12.)).text_color(p.faint).child(
                            "Pods running on this engine. Kubernetes manages their lifecycle.",
                        ),
                    ),
            )
            .child(
                self.list_header(
                    [
                        Some(th("NAMESPACE / POD / CONTAINER", None)),
                        self.wide().then(|| th("IMAGE", Some(232.))),
                        Some(th("STATE", Some(104.))),
                        Some(th("CPU", Some(56.))),
                        Some(th("MEMORY", Some(74.))),
                        Some(th("STATUS", Some(180.))),
                        Some(th("", Some(40.))),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                ),
            )
            .map(|d| {
                if self.k_rows.is_empty() {
                    d.child(empty_state(
                        &p,
                        IconName::ShipWheel,
                        "No pods",
                        if all == 0 {
                            "No Kubernetes containers on this engine."
                        } else {
                            "Nothing matches the current filter."
                        },
                    ))
                } else {
                    d.child(
                        uniform_list(
                            "kube",
                            self.k_rows.len(),
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                this.kube_rows_el(range, cx)
                            }),
                        )
                        .track_scroll(&self.list_scroll)
                        .flex_1(),
                    )
                }
            })
    }

    // -- container detail --------------------------------------------------

    pub fn detail_page(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.pal;
        let snap = self.snap.clone();
        let Some(detail) = &self.detail else {
            return div().into_any_element();
        };
        let Some(c) = snap.containers.iter().find(|c| c.id == detail.id) else {
            return div().into_any_element();
        };
        let tab = detail.tab;
        let tab_button = |id: &'static str,
                          label: &'static str,
                          name: IconName,
                          t: DetailTab,
                          cx: &mut Context<Self>| {
            let active = tab == t;
            h_flex()
                .id(id)
                .h(px(36.))
                .px(px(12.))
                .gap(px(7.))
                .cursor_pointer()
                .border_b_2()
                .map(|d| {
                    if active {
                        d.border_color(p.accent)
                            .text_color(p.text)
                            .font_weight(FontWeight::MEDIUM)
                    } else {
                        d.border_color(gpui_kit::transparent_black())
                            .text_color(p.muted)
                            .hover(|s| s.text_color(p.text))
                    }
                })
                .child(icon(name, 14., if active { p.accent } else { p.muted }))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if t == DetailTab::Shell {
                        return this.open_shell(false, window, cx);
                    }
                    if t == DetailTab::Files {
                        return this.open_files(window, cx);
                    }
                    if let Some(d) = &mut this.detail {
                        d.tab = t;
                        if t == DetailTab::Logs && d.follow {
                            d.log_scroll.scroll_to_bottom();
                        }
                    }
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
        };

        let copy_id = c.id.clone();
        let (edit_id, edit_name) = (c.id.clone(), c.display_name().to_string());
        let editable = c.k8s.is_none();
        let header = h_flex()
            .flex_none()
            .px(px(20.))
            .py(px(14.))
            .gap(px(12.))
            .child(
                div()
                    .size(px(38.))
                    .flex_none()
                    .rounded(px(10.))
                    .bg(p.accent_soft)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(IconName::Container, 19., p.accent)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        h_flex()
                            .gap(px(10.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(c.display_name()),
                            )
                            .child(pill(c.state.label(), state_color(c.state, &p)))
                            .when_some(c.k8s.as_ref(), |d, k| {
                                d.child(tag(format!("Kubernetes · {}", k.namespace), &p))
                            }),
                    )
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(div().truncate().child(c.image.clone()))
                            .child(div().text_color(p.faint).child("·"))
                            .child(
                                div()
                                    .id("copy-id")
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(p.text))
                                    .child(c.short_id().to_string())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.copy(copy_id.clone(), "container ID", window, cx)
                                    })),
                            )
                            .child(div().text_color(p.faint).child("·"))
                            .child(c.status.clone()),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(6.))
                    .when(editable && self.outdated.contains(&c.image), |d| {
                        let id = c.id.clone();
                        d.child(
                            Button::new("detail-update")
                                .small()
                                .primary()
                                .icon(Icon::new(IconName::CircleArrowUp))
                                .label("Update")
                                .tooltip("Pull the newer image and replace this container with one made from it")
                                .loading(self.busy.contains(&c.id))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.update_container(id.clone(), window, cx)
                                })),
                        )
                    })
                    .when(editable, |d| {
                        d.child(
                            Button::new("detail-edit")
                                .small()
                                .icon(Icon::new(IconName::Pencil))
                                .label("Edit")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_edit_form(
                                        edit_id.clone(),
                                        edit_name.clone(),
                                        window,
                                        cx,
                                    )
                                })),
                        )
                    })
                    .children(self.container_actions(c, true, cx)),
            );

        let tabs = h_flex()
            .flex_none()
            .px(px(12.))
            .border_b_1()
            .border_color(p.border)
            .child(tab_button(
                "tab-overview",
                "Overview",
                IconName::Info,
                DetailTab::Overview,
                cx,
            ))
            .child(tab_button(
                "tab-logs",
                "Logs",
                IconName::ScrollText,
                DetailTab::Logs,
                cx,
            ))
            .child(tab_button(
                "tab-shell",
                "Shell",
                IconName::SquareTerminal,
                DetailTab::Shell,
                cx,
            ))
            .child(tab_button(
                "tab-files",
                "Files",
                IconName::Folder,
                DetailTab::Files,
                cx,
            ))
            .child(tab_button(
                "tab-inspect",
                "Inspect",
                IconName::Braces,
                DetailTab::Inspect,
                cx,
            ));

        let body = match tab {
            DetailTab::Overview => self.detail_overview(c, cx).into_any_element(),
            DetailTab::Logs => self.detail_logs(cx).into_any_element(),
            DetailTab::Shell => self.detail_shell(c, cx).into_any_element(),
            DetailTab::Files => self.detail_files(c.state, cx).into_any_element(),
            DetailTab::Inspect => self.detail_inspect(cx).into_any_element(),
        };

        v_flex()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(tabs)
            .child(body)
            .into_any_element()
    }

    fn detail_shell(&mut self, c: &ContainerRow, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        let Some(detail) = &self.detail else {
            return div().into_any_element();
        };
        let running = c.state == CState::Running;
        let open = |label: &'static str, cx: &mut Context<Self>| {
            Button::new("shell-open")
                .small()
                .icon(Icon::new(IconName::SquareTerminal))
                .label(label)
                .on_click(cx.listener(|this, _, window, cx| this.open_shell(true, window, cx)))
        };
        let Some(shell) = detail.shell.clone() else {
            let hint = if running {
                "Opens bash in the container, or sh where there is no bash."
            } else {
                "Start the container to open a shell in it."
            };
            return empty_state(&p, IconName::SquareTerminal, "No shell open", hint)
                .when(running, |d| d.child(open("Open a shell", cx)))
                .into_any_element();
        };
        // Follow the theme and the font if they change while the shell is open.
        shell.update(cx, |term, _| {
            term.pal = p;
            term.mono = mono;
        });
        let closed = shell.read(cx).closed.clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(div().flex_1().min_h_0().p(px(12.)).child(shell))
            .when_some(closed, |d, why| {
                d.child(
                    h_flex()
                        .flex_none()
                        .px(px(16.))
                        .py(px(10.))
                        .gap(px(12.))
                        .border_t_1()
                        .border_color(p.border)
                        .text_color(p.muted)
                        .child(div().flex_1().min_w_0().truncate().child(why))
                        .when(running, |d| d.child(open("New shell", cx))),
                )
            })
            .into_any_element()
    }

    fn detail_overview(&self, c: &ContainerRow, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        let Some(detail) = &self.detail else {
            return div().into_any_element();
        };
        let empty = Value::Null;
        let v = detail.inspect.as_ref().unwrap_or(&empty);
        let panel = |title: &'static str| {
            card(&p)
                .flex_1()
                .min_w(px(360.))
                .p(px(16.))
                .gap(px(2.))
                .child(div().pb(px(8.)).child(section_title(title)))
        };
        let none = |text: &'static str| div().py(px(4.)).text_color(p.faint).child(text);

        let command = {
            let mut parts: Vec<String> = Vec::new();
            let path = jstr(v, "/Path");
            if !path.is_empty() {
                parts.push(path.to_string());
            }
            if let Some(args) = v.pointer("/Args").and_then(Value::as_array) {
                parts.extend(args.iter().filter_map(|a| a.as_str().map(str::to_string)));
            }
            parts.join(" ")
        };
        let restart = jstr(v, "/HostConfig/RestartPolicy/Name");

        let details = panel("Details")
            .child(kv("Image", c.image.clone(), &p))
            .child(kv(
                "Command",
                div()
                    .font_family(mono.clone())
                    .text_size(px(12.))
                    .child(command),
                &p,
            ))
            .child(kv("Created", util::ago(c.created), &p))
            .child(kv("Status", c.status.clone(), &p))
            .child(kv(
                "Restart policy",
                if restart.is_empty() {
                    "no".to_string()
                } else {
                    restart.to_string()
                },
                &p,
            ))
            .when_some(c.project.clone(), |d, project| {
                d.child(kv("Project", project, &p))
            })
            .child(kv("Platform", jstr(v, "/Platform").to_string(), &p));

        let stat = self.stats.get(&c.id).copied();
        let cpus = match &self.conn {
            ConnState::Connected(conn) => conn.info.cpus.max(1) as f64,
            _ => 1.0,
        };
        let resources = panel("Resources").map(|d| match stat {
            None => d.child(none(if c.state == CState::Running {
                "Waiting for the first sample…"
            } else {
                "Statistics are available while the container runs."
            })),
            Some(s) => d
                .child(
                    v_flex()
                        .gap(px(6.))
                        .py(px(4.))
                        .child(
                            h_flex()
                                .child(div().flex_1().text_color(p.muted).child("CPU"))
                                .child(format!("{:.1}%", s.cpu)),
                        )
                        .child(bar(s.cpu / (cpus * 100.0), p.accent, &p)),
                )
                .child(
                    v_flex()
                        .gap(px(6.))
                        .py(px(8.))
                        .child(
                            h_flex()
                                .child(div().flex_1().text_color(p.muted).child("Memory"))
                                .child(format!(
                                    "{} / {}",
                                    util::bytes(s.mem as i64),
                                    util::bytes(s.mem_limit as i64)
                                )),
                        )
                        .child(bar(
                            if s.mem_limit > 0 {
                                s.mem as f64 / s.mem_limit as f64
                            } else {
                                0.0
                            },
                            p.accent,
                            &p,
                        )),
                )
                .child(kv(
                    "Network",
                    format!(
                        "↓ {}   ↑ {}",
                        util::bytes(s.rx as i64),
                        util::bytes(s.tx as i64)
                    ),
                    &p,
                )),
        });

        let ports = panel("Ports").map(|d| {
            if c.ports.is_empty() {
                return d.child(none("No ports exposed."));
            }
            let mut seen = std::collections::HashSet::new();
            d.children(
                c.ports
                    .iter()
                    .filter(|pm| seen.insert((pm.host, pm.container, pm.proto.clone())))
                    .map(|pm| {
                        let target = format!("{}/{}", pm.container, pm.proto);
                        h_flex()
                            .py(px(3.))
                            .gap(px(8.))
                            .child(match pm.host {
                                Some(h) => {
                                    div().flex_1().child(format!("localhost:{h}  →  {target}"))
                                }
                                None => div()
                                    .flex_1()
                                    .text_color(p.muted)
                                    .child(format!("{target}  (not published)")),
                            })
                            .when_some(pm.host, |d, h| {
                                d.child(
                                    icon_button(
                                        ("open-port", h as usize),
                                        IconName::ExternalLink,
                                        "Open in browser",
                                    )
                                    .on_click(
                                        move |_, _, cx| {
                                            cx.open_url(&format!("http://localhost:{h}"))
                                        },
                                    ),
                                )
                            })
                    }),
            )
        });

        let mounts = panel("Mounts").map(|d| {
            let list = v.pointer("/Mounts").and_then(Value::as_array);
            match list.filter(|l| !l.is_empty()) {
                None => d.child(none("No mounts.")),
                Some(list) => d.children(list.iter().map(|m| {
                    let source = match jstr(m, "/Name") {
                        "" => jstr(m, "/Source"),
                        name => name,
                    };
                    v_flex()
                        .py(px(4.))
                        .child(
                            h_flex()
                                .gap(px(8.))
                                .child(tag(jstr(m, "/Type").to_string(), &p))
                                .child(div().truncate().child(jstr(m, "/Destination").to_string())),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(p.faint)
                                .child(source.to_string()),
                        )
                })),
            }
        });

        let networks = panel("Networks").map(|d| {
            let nets = v
                .pointer("/NetworkSettings/Networks")
                .and_then(Value::as_object);
            match nets.filter(|n| !n.is_empty()) {
                None => d.child(none("Not attached to a network.")),
                Some(nets) => d.children(nets.iter().map(|(name, n)| {
                    h_flex()
                        .py(px(4.))
                        .gap(px(8.))
                        .child(div().flex_1().truncate().child(name.clone()))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(jstr(n, "/IPAddress").to_string()),
                        )
                })),
            }
        });

        let env = panel("Environment").map(|d| {
            let vars = v.pointer("/Config/Env").and_then(Value::as_array);
            match vars.filter(|l| !l.is_empty()) {
                None => d.child(none("No environment variables.")),
                Some(vars) => d.child(
                    v_flex()
                        .font_family(mono.clone())
                        .text_size(px(12.))
                        .gap(px(3.))
                        .children(vars.iter().filter_map(Value::as_str).map(|e| {
                            let (k, val) = e.split_once('=').unwrap_or((e, ""));
                            h_flex()
                                .items_start()
                                .gap(px(6.))
                                .child(div().flex_none().text_color(p.accent).child(k.to_string()))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(p.muted)
                                        .child(val.to_string()),
                                )
                        })),
                ),
            }
        });

        let _ = cx;
        div()
            .id("overview")
            .flex_1()
            .overflow_y_scroll()
            .child(
                h_flex()
                    .items_start()
                    .flex_wrap()
                    .p(px(20.))
                    .gap(px(16.))
                    .child(details)
                    .child(resources)
                    .child(ports)
                    .child(networks)
                    .child(mounts)
                    .child(env),
            )
            .into_any_element()
    }

    fn detail_logs(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        let Some(detail) = &self.detail else {
            return div().into_any_element();
        };
        let needle = detail.log_filter.read(cx).value().trim().to_lowercase();
        // `None` shows every line; otherwise the indices of the matching ones.
        let matches: Option<Rc<Vec<usize>>> = (!needle.is_empty()).then(|| {
            Rc::new(
                detail
                    .logs
                    .iter()
                    .enumerate()
                    .filter(|(_, (text, _))| text.to_lowercase().contains(&needle))
                    .map(|(i, _)| i)
                    .collect(),
            )
        });
        let total = detail.logs.len();
        let shown = matches.as_ref().map(|m| m.len()).unwrap_or(total);
        let list_matches = matches.clone();

        let toolbar = h_flex()
            .flex_none()
            .h(px(50.))
            .px(px(20.))
            .gap(px(14.))
            .child(
                div().w(px(280.)).child(
                    Input::new(&detail.log_filter)
                        .small()
                        .cleanable(true)
                        .prefix(icon(IconName::ListFilter, 14., p.faint)),
                ),
            )
            .child(
                Switch::new("follow")
                    .small()
                    .checked(detail.follow)
                    .label("Follow")
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        if let Some(d) = &mut this.detail {
                            d.follow = *on;
                            if *on {
                                d.log_scroll.scroll_to_bottom();
                            }
                        }
                        cx.notify();
                    })),
            )
            .child(
                Switch::new("timestamps")
                    .small()
                    .checked(detail.timestamps)
                    .label("Timestamps")
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        if let Some(d) = &mut this.detail {
                            d.timestamps = *on;
                        }
                        this.start_logs(true, cx);
                        cx.notify();
                    })),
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
                icon_button("copy-logs", IconName::Copy, "Copy shown lines").on_click(cx.listener(
                    move |this, _, window, cx| {
                        let Some(d) = &this.detail else { return };
                        let text: Vec<&str> = match &matches {
                            Some(m) => m
                                .iter()
                                .filter_map(|&i| d.logs.get(i))
                                .map(|l| l.0.as_ref())
                                .collect(),
                            None => d.logs.iter().map(|l| l.0.as_ref()).collect(),
                        };
                        let text = text.join("\n");
                        this.copy(text, "logs", window, cx);
                    },
                )),
            )
            .child(
                icon_button("clear-logs", IconName::Eraser, "Clear view").on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(d) = &mut this.detail {
                            d.logs.clear();
                        }
                        cx.notify();
                    },
                )),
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
                    "Output appears here as the container writes it."
                } else {
                    "Try a different filter."
                },
            )
            .into_any_element()
        } else {
            uniform_list(
                "logs",
                shown,
                cx.processor(move |this, range: Range<usize>, _, _| {
                    let pal = this.pal;
                    let Some(d) = &this.detail else {
                        return Vec::new();
                    };
                    range
                        .filter_map(|ix| {
                            let line = match &list_matches {
                                Some(m) => d.logs.get(*m.get(ix)?)?,
                                None => d.logs.get(ix)?,
                            };
                            Some(
                                div()
                                    .h(px(19.))
                                    .px(px(14.))
                                    .whitespace_nowrap()
                                    .text_color(if line.1 { pal.amber } else { pal.text })
                                    .child(line.0.clone()),
                            )
                        })
                        .collect()
                }),
            )
            .track_scroll(&detail.log_scroll)
            .size_full()
            .py(px(8.))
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
                    .child(list),
            )
            .into_any_element()
    }

    fn detail_inspect(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        let Some(detail) = &self.detail else {
            return div().into_any_element();
        };
        let lines = detail.inspect_lines.clone();
        let copy_lines = lines.clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(50.))
                    .px(px(20.))
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(p.muted)
                            .child("Raw inspect data as reported by the engine."),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("copy-inspect")
                            .small()
                            .icon(Icon::new(IconName::Copy))
                            .label("Copy JSON")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let text = copy_lines
                                    .iter()
                                    .map(|l| l.as_ref())
                                    .collect::<Vec<&str>>()
                                    .join("\n");
                                this.copy(text, "inspect JSON", window, cx);
                            })),
                    ),
            )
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
                    .child(
                        uniform_list("inspect", lines.len(), move |range: Range<usize>, _, _| {
                            range
                                .map(|ix| {
                                    div()
                                        .h(px(19.))
                                        .px(px(14.))
                                        .whitespace_nowrap()
                                        .child(lines[ix].clone())
                                })
                                .collect()
                        })
                        .track_scroll(&detail.inspect_scroll)
                        .size_full()
                        .py(px(8.)),
                    ),
            )
            .into_any_element()
    }

    // -- images ------------------------------------------------------------

    fn image_rows_el(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.pal;
        let snap = self.snap.clone();
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        let wide = self.wide();
        self.image_rows[range]
            .to_vec()
            .into_iter()
            .map(|i| {
                let im = &snap.images[i];
                let reference = im.reference();
                let key = format!("{}-{}", im.id, im.tag);
                let busy = self.busy.contains(&reference);
                let copy_ref = reference.clone();
                let run_ref = reference.clone();
                let pull_ref = reference.clone();
                let outdated = self.outdated.contains(&reference);
                let in_use = im.in_use > 0;
                self.list_row(eid("img", &key))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .when(im.dangling, |d| d.text_color(p.muted))
                            .child(im.name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(150.))
                            .child(h_flex().child(tag(im.tag.clone(), &p))),
                    )
                    .when(wide, |d| {
                        d.child(
                            cell(110.)
                                .font_family(mono.clone())
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(im.short_id().to_string()),
                        )
                    })
                    .child(cell(80.).text_color(p.muted).child(util::bytes(im.size)))
                    .child(cell(120.).text_color(p.faint).child(util::ago(im.created)))
                    .child(
                        div()
                            .flex_none()
                            .w(px(90.))
                            .child(h_flex().child(if outdated {
                                pill("Update", p.accent)
                            } else if in_use {
                                pill("In use", p.green)
                            } else {
                                pill("Unused", p.faint)
                            })),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .w(px(120.))
                            .justify_end()
                            .gap(px(2.))
                            .when(outdated, |d| {
                                d.child(
                                    icon_button(
                                        eid("img-update", &key),
                                        IconName::CircleArrowUp,
                                        "Pull the newer version",
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.pull_reference(pull_ref.clone(), window, cx)
                                        },
                                    )),
                                )
                            })
                            .child(
                                icon_button(
                                    eid("img-run", &key),
                                    IconName::Play,
                                    "Run a container",
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.open_run_form(Some(run_ref.clone()), window, cx)
                                    },
                                )),
                            )
                            .child(
                                icon_button(
                                    eid("img-copy", &key),
                                    IconName::Copy,
                                    "Copy reference",
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.copy(copy_ref.clone(), "image reference", window, cx)
                                    },
                                )),
                            )
                            .child(
                                icon_button(eid("img-rm", &key), IconName::Trash, "Remove")
                                    .loading(busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.request(
                                            Act::RemoveImage {
                                                reference: reference.clone(),
                                                in_use,
                                            },
                                            window,
                                            cx,
                                        )
                                    })),
                            ),
                    )
                    .into_any_element()
            })
            .collect()
    }

    pub fn images_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let pulling = self.pulling.clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(50.))
                    .px(px(20.))
                    .gap(px(8.))
                    .child(div().w(px(320.)).child(
                        Input::new(&self.pull_input).small().prefix(icon(
                            IconName::Download,
                            14.,
                            p.faint,
                        )),
                    ))
                    .child(
                        Button::new("pull")
                            .small()
                            .primary()
                            .label("Pull")
                            .loading(pulling.is_some())
                            .on_click(cx.listener(|this, _, window, cx| this.pull(window, cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .when_some(pulling, |d, line| d.child(line)),
                    )
                    .child(
                        Button::new("check-images")
                            .small()
                            .icon(Icon::new(IconName::RefreshCw))
                            .label("Check for updates")
                            .tooltip("Ask the registries whether these images have newer versions")
                            .loading(self.image_checking)
                            .on_click(cx.listener(|this, _, _, cx| this.check_images(cx))),
                    )
                    .child(self.prune_button(PruneKind::Images, "Remove unused", cx)),
            )
            .child(
                self.list_header(
                    [
                        Some(th("REPOSITORY", None)),
                        Some(th("TAG", Some(150.))),
                        self.wide().then(|| th("ID", Some(110.))),
                        Some(th("SIZE", Some(80.))),
                        Some(th("CREATED", Some(120.))),
                        Some(th("STATUS", Some(90.))),
                        Some(th("", Some(120.))),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                ),
            )
            .map(|d| {
                if self.image_rows.is_empty() {
                    d.child(empty_state(
                        &p,
                        IconName::Layers,
                        "No images",
                        "Pull an image above to get started.",
                    ))
                } else {
                    d.child(
                        uniform_list(
                            "images",
                            self.image_rows.len(),
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                this.image_rows_el(range, cx)
                            }),
                        )
                        .track_scroll(&self.list_scroll)
                        .flex_1(),
                    )
                }
            })
    }

    // -- volumes -----------------------------------------------------------

    fn volume_rows_el(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.pal;
        let snap = self.snap.clone();
        let wide = self.wide();
        self.volume_rows[range]
            .to_vec()
            .into_iter()
            .map(|i| {
                let v = &snap.volumes[i];
                let name = v.name.clone();
                let in_use = v.in_use > 0;
                self.list_row(eid("vol", &v.name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(v.name.clone()),
                    )
                    .child(cell(90.).text_color(p.muted).child(v.driver.clone()))
                    .when(wide, |d| {
                        d.child(cell(320.).text_color(p.faint).child(v.mountpoint.clone()))
                    })
                    .child(
                        div()
                            .flex_none()
                            .w(px(110.))
                            .child(h_flex().child(if in_use {
                                pill(format!("In use · {}", v.in_use), p.green)
                            } else {
                                pill("Unused", p.faint)
                            })),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .w(px(96.))
                            .justify_end()
                            .gap(px(2.))
                            .child(
                                icon_button(
                                    eid("vol-save", &v.name),
                                    IconName::HardDriveDownload,
                                    "Back up to a .tar file",
                                )
                                .disabled(self.busy.contains(&v.name))
                                .on_click(cx.listener({
                                    let name = v.name.clone();
                                    move |this, _, window, cx| {
                                        this.backup_volume(name.clone(), window, cx)
                                    }
                                })),
                            )
                            .child(
                                icon_button(
                                    eid("vol-load", &v.name),
                                    IconName::HardDriveUpload,
                                    "Restore from a .tar file",
                                )
                                .disabled(self.busy.contains(&v.name))
                                .on_click(cx.listener({
                                    let name = v.name.clone();
                                    move |this, _, window, cx| {
                                        this.restore_volume(name.clone(), window, cx)
                                    }
                                })),
                            )
                            .child(
                                icon_button(
                                    eid("vol-rm", &v.name),
                                    IconName::Trash,
                                    if in_use {
                                        "In use by a container"
                                    } else {
                                        "Remove"
                                    },
                                )
                                .disabled(in_use)
                                .loading(self.busy.contains(&v.name))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.request(Act::RemoveVolume(name.clone()), window, cx)
                                    },
                                )),
                            ),
                    )
                    .into_any_element()
            })
            .collect()
    }

    pub fn volumes_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let unused = self.snap.volumes.iter().filter(|v| v.in_use == 0).count();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(50.))
                    .px(px(20.))
                    .gap(px(8.))
                    .child(div().flex_1().text_color(p.muted).child(format!(
                        "{} volumes · {unused} unused",
                        self.snap.volumes.len()
                    )))
                    .child(self.prune_button(PruneKind::Volumes, "Remove unused", cx)),
            )
            .child(
                self.list_header(
                    [
                        Some(th("NAME", None)),
                        Some(th("DRIVER", Some(90.))),
                        self.wide().then(|| th("MOUNT POINT", Some(320.))),
                        Some(th("STATUS", Some(110.))),
                        Some(th("", Some(96.))),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                ),
            )
            .map(|d| {
                if self.volume_rows.is_empty() {
                    d.child(empty_state(
                        &p,
                        IconName::HardDrive,
                        "No volumes",
                        "Named volumes show up here.",
                    ))
                } else {
                    d.child(
                        uniform_list(
                            "volumes",
                            self.volume_rows.len(),
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                this.volume_rows_el(range, cx)
                            }),
                        )
                        .track_scroll(&self.list_scroll)
                        .flex_1(),
                    )
                }
            })
    }

    // -- networks ----------------------------------------------------------

    fn network_rows_el(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.pal;
        let snap = self.snap.clone();
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        self.network_rows[range]
            .to_vec()
            .into_iter()
            .map(|i| {
                let n = &snap.networks[i];
                let id = n.id.clone();
                let name = n.name.clone();
                let locked = n.builtin || n.in_use > 0;
                self.list_row(eid("net", &n.id))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(n.name.clone()),
                            )
                            .when(n.builtin, |d| d.child(tag("built-in", &p))),
                    )
                    .child(cell(100.).text_color(p.muted).child(n.driver.clone()))
                    .child(cell(80.).text_color(p.muted).child(n.scope.clone()))
                    .child(
                        cell(160.)
                            .font_family(mono.clone())
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(n.subnet.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(110.))
                            .child(h_flex().child(if n.in_use > 0 {
                                pill(format!("In use · {}", n.in_use), p.green)
                            } else {
                                pill("Unused", p.faint)
                            })),
                    )
                    .child(
                        h_flex().flex_none().w(px(40.)).justify_end().child(
                            icon_button(
                                eid("net-rm", &n.id),
                                IconName::Trash,
                                if n.builtin {
                                    "Built-in networks cannot be removed"
                                } else if n.in_use > 0 {
                                    "In use by a container"
                                } else {
                                    "Remove"
                                },
                            )
                            .disabled(locked)
                            .loading(self.busy.contains(&n.id))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.request(
                                        Act::RemoveNetwork {
                                            id: id.clone(),
                                            name: name.clone(),
                                        },
                                        window,
                                        cx,
                                    )
                                },
                            )),
                        ),
                    )
                    .into_any_element()
            })
            .collect()
    }

    pub fn networks_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(50.))
                    .px(px(20.))
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_color(p.muted)
                            .child(format!("{} networks", self.snap.networks.len())),
                    )
                    .child(self.prune_button(PruneKind::Networks, "Remove unused", cx)),
            )
            .child(self.list_header(vec![
                th("NAME", None),
                th("DRIVER", Some(100.)),
                th("SCOPE", Some(80.)),
                th("SUBNET", Some(160.)),
                th("STATUS", Some(110.)),
                th("", Some(40.)),
            ]))
            .map(|d| {
                if self.network_rows.is_empty() {
                    d.child(empty_state(
                        &p,
                        IconName::Network,
                        "No networks",
                        "Nothing matches the current search.",
                    ))
                } else {
                    d.child(
                        uniform_list(
                            "networks",
                            self.network_rows.len(),
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                this.network_rows_el(range, cx)
                            }),
                        )
                        .track_scroll(&self.list_scroll)
                        .flex_1(),
                    )
                }
            })
    }

    // -- settings ----------------------------------------------------------

    fn setting(&self, title: &'static str, hint: &'static str, control: impl IntoElement) -> Div {
        let p = self.pal;
        h_flex()
            .py(px(10.))
            .gap(px(16.))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(div().child(title))
                    .child(div().text_size(px(12.)).text_color(p.faint).child(hint)),
            )
            .child(div().flex_none().child(control))
    }

    fn toggle(
        &self,
        id: &'static str,
        value: bool,
        set: fn(&mut Config, bool),
        cx: &mut Context<Self>,
    ) -> Switch {
        Switch::new(id)
            .checked(value)
            .on_click(cx.listener(move |this, on: &bool, window, cx| {
                let on = *on;
                this.set_cfg(|c| set(c, on), window, cx)
            }))
    }

    /// A row of mutually exclusive choices.
    fn choice<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: &[(T, &'static str)],
        current: T,
        set: fn(&mut Config, T),
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.pal;
        h_flex()
            .p(px(3.))
            .gap(px(2.))
            .rounded(px(9.))
            .bg(p.bg)
            .border_1()
            .border_color(p.border)
            .children(options.iter().enumerate().map(|(ix, (value, label))| {
                let value = *value;
                let active = value == current;
                h_flex()
                    .id((id, ix))
                    .h(px(26.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .map(|d| {
                        if active {
                            d.bg(p.accent_soft)
                                .text_color(p.text)
                                .font_weight(FontWeight::MEDIUM)
                        } else {
                            d.text_color(p.muted).hover(|s| s.text_color(p.text))
                        }
                    })
                    .child(*label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_cfg(|c| set(c, value), window, cx)
                    }))
            }))
    }

    pub fn settings_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let cfg = self.cfg.clone();
        let section = |title: &'static str| {
            card(&p)
                .px(px(18.))
                .py(px(12.))
                .child(div().pb(px(4.)).child(section_title(title)))
        };

        let theme_ix: usize = match cfg.appearance.theme.to_lowercase().as_str() {
            "light" => 1,
            "system" => 2,
            _ => 0,
        };
        let accent = cfg.appearance.accent.to_lowercase();

        let appearance = section("Appearance")
            .child(self.setting(
                "Theme",
                "System follows your desktop's appearance.",
                self.choice(
                    "theme",
                    &[(0usize, "Dark"), (1, "Light"), (2, "System")],
                    theme_ix,
                    |c, v| c.appearance.theme = ["dark", "light", "system"][v].into(),
                    cx,
                ),
            ))
            .child(self.setting(
                "Accent colour",
                "Any hex colour can be set in the config file.",
                h_flex().gap(px(8.)).children(ACCENTS.iter().enumerate().map(|(ix, (name, rgb_value))| {
                    let name = *name;
                    let color: Hsla = rgb(*rgb_value).into();
                    let active = accent == name;
                    div()
                        .id(("accent", ix))
                        .size(px(24.))
                        .rounded_full()
                        .cursor_pointer()
                        .border_2()
                        .border_color(if active { p.text } else { p.card })
                        .p(px(2.))
                        .child(div().size_full().rounded_full().bg(color))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_cfg(|c| c.appearance.accent = name.into(), window, cx)
                        }))
                })),
            ))
            .child(self.setting(
                "Liquid glass",
                "The whole window turns translucent, blurring whatever is behind it.",
                self.toggle("glass", cfg.appearance.glass, |c, v| c.appearance.glass = v, cx),
            ))
            .when(cfg.appearance.glass, |d| {
                d.child(self.setting(
                    "Glass strength",
                    "How much shows through. Any value from 0 to 100 can be set in the config file.",
                    self.choice(
                        "glass-strength",
                        &[(20u8, "20%"), (35, "35%"), (50, "50%"), (65, "65%"), (80, "80%"), (95, "95%")],
                        cfg.appearance.glass_strength,
                        |c, v| c.appearance.glass_strength = v,
                        cx,
                    ),
                ))
            })
            .child(self.setting(
                "Compact rows",
                "Fit more rows on screen.",
                self.toggle("compact", cfg.appearance.compact, |c, v| c.appearance.compact = v, cx),
            ));

        let behaviour = section("Behaviour")
            .child(self.setting(
                "Confirm destructive actions",
                "Ask before removing or cleaning up anything.",
                self.toggle(
                    "confirm",
                    cfg.general.confirm_destructive,
                    |c, v| c.general.confirm_destructive = v,
                    cx,
                ),
            ))
            .child(self.setting(
                "Group by Compose project",
                "Show containers of one project together.",
                self.toggle(
                    "group",
                    cfg.general.group_by_project,
                    |c, v| c.general.group_by_project = v,
                    cx,
                ),
            ))
            .child(self.setting(
                "Live statistics",
                "Stream CPU and memory for running containers.",
                self.toggle(
                    "stats",
                    cfg.general.live_stats,
                    |c, v| c.general.live_stats = v,
                    cx,
                ),
            ))
            .child(self.setting(
                "Background refresh",
                "Changes appear instantly through engine events; this is the safety net.",
                self.choice(
                    "interval",
                    &[
                        (1000u64, "1s"),
                        (2000, "2s"),
                        (5000, "5s"),
                        (10_000, "10s"),
                        (30_000, "30s"),
                    ],
                    cfg.general.refresh_interval_ms,
                    |c, v| c.general.refresh_interval_ms = v,
                    cx,
                ),
            ))
            .child(self.setting(
                "Stop timeout",
                "How long a container gets to shut down before it is killed.",
                self.choice(
                    "timeout",
                    &[
                        (0i32, "0s"),
                        (5, "5s"),
                        (10, "10s"),
                        (30, "30s"),
                        (60, "60s"),
                    ],
                    cfg.general.stop_timeout_secs,
                    |c, v| c.general.stop_timeout_secs = v,
                    cx,
                ),
            ))
            .child(self.setting(
                "Start page",
                "What opens when Portreeve launches.",
                self.choice(
                    "start",
                    &[(0usize, "Dashboard"), (1, "Containers"), (2, "Images")],
                    match cfg.general.start_page.to_lowercase().as_str() {
                        "containers" => 1,
                        "images" => 2,
                        _ => 0,
                    },
                    |c, v| c.general.start_page = ["dashboard", "containers", "images"][v].into(),
                    cx,
                ),
            ));

        let notifications = section("Notifications")
            .child(self.setting(
                "A container stops with an error",
                "It exited on its own with a non-zero code, or ran out of memory. Stopping one yourself does not count.",
                self.toggle(
                    "n-exited",
                    cfg.notifications.exited,
                    |c, v| c.notifications.exited = v,
                    cx,
                ),
            ))
            .child(self.setting(
                "A container turns unhealthy",
                "Its health check started failing.",
                self.toggle(
                    "n-unhealthy",
                    cfg.notifications.unhealthy,
                    |c, v| c.notifications.unhealthy = v,
                    cx,
                ),
            ))
            .child(self.setting(
                "A container keeps restarting",
                "It went down three times within a minute. Said once per bout.",
                self.toggle(
                    "n-loop",
                    cfg.notifications.restart_loop,
                    |c, v| c.notifications.restart_loop = v,
                    cx,
                ),
            ))
            .child(self.setting(
                "System notifications",
                "Also post these to the system while Portreeve is in the background.",
                self.toggle(
                    "n-system",
                    cfg.notifications.system,
                    |c, v| c.notifications.system = v,
                    cx,
                ),
            ));

        let update_note = self
            .update_note
            .clone()
            .unwrap_or_else(|| format!("You have version {}.", crate::update::CURRENT).into());
        let updates = section("Updates")
            .child(self.setting(
                "Look for new versions",
                "Asks GitHub once a day whether there is a newer Portreeve. Nothing about this machine is sent.",
                Switch::new("u-check")
                    .checked(cfg.updates.check)
                    .on_click(cx.listener(|this, on: &bool, window, cx| {
                        let on = *on;
                        this.set_cfg(|c| c.updates.check = on, window, cx);
                        this.watch_for_updates(window, cx);
                    })),
            ))
            .child(
                h_flex()
                    .py(px(8.))
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(p.muted)
                            .child(update_note),
                    )
                    .when_some(self.update.clone(), |d, release| {
                        d.child(
                            Button::new("u-open")
                                .small()
                                .primary()
                                .label("See what is new")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.open_url(&release.url)
                                })),
                        )
                    })
                    .child(
                        Button::new("u-now")
                            .small()
                            .label("Check now")
                            .loading(self.update_checking)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.check_for_update(true, window, cx)
                            })),
                    ),
            );

        let updates = updates.child(self.setting(
            "Look for newer images",
            "Asks the registries once a day whether the images on the engine have newer versions, and marks the ones that do.",
            self.toggle(
                "u-images",
                cfg.updates.images,
                |c, v| c.updates.images = v,
                cx,
            ),
        ));

        let tray_name = if cfg!(target_os = "macos") {
            "Menu bar icon"
        } else {
            "Tray icon"
        };
        let tray = section(tray_name)
            .child(self.setting(
                "Show the icon",
                "Shows how many containers are running, and starts or stops whole projects from its menu.",
                Switch::new("t-enabled")
                    .checked(cfg.tray.enabled)
                    .on_click(cx.listener(|this, on: &bool, window, cx| {
                        let on = *on;
                        this.set_cfg(|c| c.tray.enabled = on, window, cx);
                        if on {
                            crate::tray::install(cx);
                        } else {
                            crate::tray::remove(cx);
                        }
                    })),
            ))
            .child(self.setting(
                "Keep running when the window is closed",
                "Portreeve stays behind the icon, so notifications keep coming. Quit from the icon's menu.",
                self.toggle(
                    "t-keep",
                    cfg.tray.keep_running,
                    |c, v| c.tray.keep_running = v,
                    cx,
                ),
            ));

        let logs = section("Logs")
            .child(self.setting(
                "History",
                "Lines loaded when a log view opens.",
                self.choice(
                    "tail",
                    &[
                        (100u32, "100"),
                        (500, "500"),
                        (2000, "2,000"),
                        (10_000, "10,000"),
                    ],
                    cfg.logs.tail,
                    |c, v| c.logs.tail = v,
                    cx,
                ),
            ))
            .child(self.setting(
                "Follow by default",
                "Keep the newest output in view.",
                self.toggle("log-follow", cfg.logs.follow, |c, v| c.logs.follow = v, cx),
            ))
            .child(self.setting(
                "Timestamps by default",
                "Prefix each line with the time the engine recorded.",
                self.toggle(
                    "log-ts",
                    cfg.logs.timestamps,
                    |c, v| c.logs.timestamps = v,
                    cx,
                ),
            ));

        let connected = self.connected_profile().map(str::to_string);
        let connecting = match &self.conn {
            ConnState::Connecting(name) => Some(name.clone()),
            _ => None,
        };
        let engines = section("Engines")
            .child(
                div()
                    .pb(px(6.))
                    .text_size(px(12.))
                    .text_color(p.faint)
                    .child("Docker Engine, Moby and Colima share one API. Each profile looks in the usual places for its kind unless you give it an endpoint."),
            )
            .children(cfg.engines.iter().enumerate().map(|(ix, profile)| {
                let is_default = profile.name == cfg.general.default_engine;
                let is_connected = connected.as_deref() == Some(profile.name.as_str());
                let name = profile.name.clone();
                let default_name = profile.name.clone();
                let custom = profile.host.is_some();
                let status = if is_connected {
                    pill("Connected", p.green)
                } else if profile.kind == EngineKind::Remote {
                    pill("Remote", p.blue)
                } else if profile.looks_available() {
                    pill("Available", p.blue)
                } else {
                    pill("Not found", p.faint)
                };
                h_flex()
                    .py(px(10.))
                    .gap(px(10.))
                    .border_t_1()
                    .border_color(p.border.opacity(0.6))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(
                                h_flex()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(profile.name.clone()),
                                    )
                                    .child(tag(profile.kind.label(), &p))
                                    .when(is_default, |d| d.child(tag("default", &p))),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(p.faint)
                                    .child(match &profile.host {
                                        Some(h) => h.clone(),
                                        None => format!(
                                            "Auto-discover · {} locations",
                                            profile.candidates().len()
                                        ),
                                    }),
                            ),
                    )
                    .child(status)
                    .when(!is_default, |d| {
                        d.child(
                            Button::new(("eng-default", ix))
                                .small()
                                .ghost()
                                .label("Make default")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_cfg(
                                        |c| c.general.default_engine = default_name.clone(),
                                        window,
                                        cx,
                                    )
                                })),
                        )
                    })
                    .when(custom && !is_connected, |d| {
                        d.child(
                            icon_button(("eng-rm", ix), IconName::Trash, "Remove profile").on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.set_cfg(
                                        |c| {
                                            if ix < c.engines.len() {
                                                c.engines.remove(ix);
                                            }
                                        },
                                        window,
                                        cx,
                                    )
                                }),
                            ),
                        )
                    })
                    .child(
                        Button::new(("eng-connect", ix))
                            .small()
                            .label(if is_connected { "Reconnect" } else { "Connect" })
                            .loading(connecting.as_deref() == Some(profile.name.as_str()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.connect(Some(name.clone()), false, window, cx)
                            })),
                    )
            }))
            .child(
                h_flex()
                    .pt(px(10.))
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(p.border.opacity(0.6))
                    .child(div().flex_1().child(Input::new(&self.host_input).small()))
                    .child(
                        Button::new("add-engine")
                            .small()
                            .icon(Icon::new(IconName::Plus))
                            .label("Add engine")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_engine(window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .pt(px(6.))
                    .pb(px(4.))
                    .text_size(px(12.))
                    .text_color(p.faint)
                    .child(if cfg!(windows) {
                        "Remote engines: tcp://server:2375 is unencrypted; for TLS add cert_path to the profile in the config file."
                    } else {
                        "Remote engines: ssh://user@server uses your SSH keys, like the docker CLI. tcp://server:2375 is unencrypted; for TLS add cert_path to the profile in the config file."
                    }),
            )
            .child(self.import_panel(cx))
            .when(
                // Colima does not run on Windows, so there is nothing to set up there.
                !cfg!(windows)
                    && (cfg.engines.iter().any(|e| {
                        e.kind == EngineKind::Colima && e.host.is_none() && !e.looks_available()
                    }) || self.install.is_some()),
                |d| d.child(self.install_panel(cx)),
            )
            .child(self.setting(
                "Fall back automatically",
                "If the default engine is not running, connect to the next one that is.",
                self.toggle(
                    "fallback",
                    cfg.general.auto_fallback,
                    |c, v| c.general.auto_fallback = v,
                    cx,
                ),
            ));

        let path = Config::path();
        let open_path = path.clone();
        let file = section("Configuration file")
            .when_some(self.config_warning.clone(), |d, warning| {
                d.child(
                    div()
                        .my(px(6.))
                        .p(px(10.))
                        .rounded(px(8.))
                        .bg(p.red.opacity(0.12))
                        .text_color(p.red)
                        .text_size(px(12.))
                        .child(format!("Using defaults — {warning}")),
                )
            })
            .child(self.setting(
                "Everything here is stored as TOML",
                "More options, such as the monospace font and log buffer size, live in the file.",
                h_flex()
                    .gap(px(8.))
                    .child(
                        Button::new("open-config")
                            .small()
                            .icon(Icon::new(IconName::ExternalLink))
                            .label("Open")
                            .on_click(move |_, _, _| {
                                let _ = if cfg!(target_os = "macos") {
                                    std::process::Command::new("open")
                                        .arg("-t")
                                        .arg(&open_path)
                                        .spawn()
                                } else if cfg!(windows) {
                                    std::process::Command::new("notepad").arg(&open_path).spawn()
                                } else {
                                    std::process::Command::new("xdg-open").arg(&open_path).spawn()
                                };
                            }),
                    )
                    .child(
                        Button::new("reload-config")
                            .small()
                            .icon(Icon::new(IconName::RefreshCw))
                            .label("Reload")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload_config(window, cx)
                            })),
                    ),
            ))
            .child(
                div()
                    .pb(px(6.))
                    .text_size(px(12.))
                    .text_color(p.faint)
                    .child(path.display().to_string()),
            );

        div().id("settings").flex_1().overflow_y_scroll().child(
            v_flex()
                .p(px(20.))
                .gap(px(16.))
                .max_w(px(860.))
                .child(engines)
                .child(appearance)
                .child(behaviour)
                .child(logs)
                .child(notifications)
                .when(crate::tray::SUPPORTED, |d| d.child(tray))
                .child(updates)
                .child(file),
        )
    }

    /// Offer to install or start Docker Engine, with live output while it runs.
    fn install_panel(&self, cx: &mut Context<Self>) -> Div {
        use crate::install::{self, Plan};
        let p = self.pal;
        let plan = install::plan();
        let running = self.install.as_ref().is_some_and(|i| i.running);
        let (hint, label) = match plan {
            Plan::Install => (
                "Not installed. Portreeve can install it with Homebrew, alongside your other engines.",
                "Install Colima",
            ),
            Plan::Start => ("Installed but not running.", "Start Colima"),
            Plan::InstallBinaries => (
                "Not installed. Portreeve can download Colima and Lima into ~/.local, without administrator rights.",
                "Install Colima",
            ),
            Plan::NeedsHomebrew => (
                "Not installed. Installing it needs Homebrew first.",
                "Get Homebrew",
            ),
            Plan::NeedsQemu => (
                "Not installed. Colima needs QEMU from your distribution first.",
                "How to install",
            ),
        };
        v_flex()
            .py(px(10.))
            .gap(px(10.))
            .border_t_1()
            .border_color(p.border.opacity(0.6))
            .child(
                h_flex()
                    .gap(px(16.))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().child("Colima on this computer"))
                            .child(div().text_size(px(12.)).text_color(p.faint).child(hint)),
                    )
                    .child(
                        Button::new("install-docker")
                            .small()
                            .primary()
                            .icon(Icon::new(IconName::Download))
                            .label(label)
                            .loading(running)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.request_install(window, cx)),
                            ),
                    ),
            )
            .when_some(self.install.as_ref(), |d, install| {
                d.child(self.job_log("install-log", install))
            })
    }

    /// What a background job printed, and its error if it failed. While it runs
    /// only the latest lines show; afterwards the whole log can be scrolled.
    fn job_log(&self, id: &'static str, job: &Install) -> impl IntoElement + use<> {
        let p = self.pal;
        let mono: SharedString = self.cfg.appearance.mono_font.clone().into();
        let from = if job.running {
            job.lines.len().saturating_sub(10)
        } else {
            0
        };
        v_flex()
            .id(id)
            .max_h(px(260.))
            .overflow_y_scroll()
            .p(px(10.))
            .gap(px(2.))
            .rounded(px(8.))
            .bg(p.bg)
            .border_1()
            .border_color(p.border)
            .font_family(mono)
            .text_size(px(11.5))
            .text_color(p.muted)
            .children(job.lines[from..].iter().map(|l| {
                // Failures are marked with "!" by the job; make them stand out and wrap.
                let failed = l.trim_start().starts_with('!');
                div()
                    .flex_none()
                    .when(failed, |d| d.text_color(p.red))
                    .when(!failed, |d| d.truncate())
                    .child(l.clone())
            }))
            .when(job.lines.is_empty(), |d| d.child("Starting…"))
            .when_some(job.error.clone(), |d, err| {
                d.child(div().flex_none().pt(px(4.)).text_color(p.red).child(err))
            })
    }

    /// Copy another engine's images, volumes, networks and containers into this one.
    fn import_panel(&self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let connected = self.connected_profile().map(str::to_string);
        let running = self.import.as_ref().is_some_and(|i| i.running);
        let sources: Vec<String> = self
            .cfg
            .engines
            .iter()
            .filter(|e| Some(&e.name) != connected.as_ref())
            .filter(|e| e.kind == EngineKind::Remote || e.looks_available())
            .map(|e| e.name.clone())
            .collect();
        let hint = match (&connected, sources.is_empty()) {
            (None, _) => "Connect to an engine first.".to_string(),
            (Some(into), true) => format!("No other running engine to import into {into} from."),
            (Some(into), false) => format!(
                "Copy images, volumes with their data, networks and containers into {into}. Existing items are kept."
            ),
        };
        v_flex()
            .py(px(10.))
            .gap(px(10.))
            .border_t_1()
            .border_color(p.border.opacity(0.6))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().child("Import from another engine"))
                            .child(div().text_size(px(12.)).text_color(p.faint).child(hint)),
                    )
                    .when(connected.is_some(), |d| {
                        d.children(sources.into_iter().enumerate().map(|(ix, name)| {
                            Button::new(("import-from", ix))
                                .small()
                                .icon(Icon::new(IconName::Download))
                                .label(format!("From {name}"))
                                .loading(running)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.request_import(name.clone(), window, cx)
                                }))
                        }))
                    }),
            )
            .when_some(self.import.as_ref(), |d, import| {
                d.child(self.job_log("import-log", import))
            })
    }

    fn add_engine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = self.host_input.read(cx).value().trim().to_string();
        if host.is_empty() {
            return;
        }
        let remote =
            !(host.starts_with("unix://") || host.starts_with("npipe://") || host.starts_with('/'));
        let (kind, base) = if remote {
            // Name a remote after its machine: ssh://deploy@build01:22 → build01.
            let machine = host
                .split("://")
                .last()
                .unwrap_or(&host)
                .rsplit('@')
                .next()
                .unwrap_or("")
                .split([':', '/'])
                .next()
                .unwrap_or("")
                .to_string();
            (
                EngineKind::Remote,
                if machine.is_empty() {
                    "Remote".to_string()
                } else {
                    machine
                },
            )
        } else {
            (EngineKind::Docker, "Docker Engine (custom)".to_string())
        };
        let mut name = base.clone();
        let mut n = 2;
        while self.cfg.engines.iter().any(|e| e.name == name) {
            name = format!("{base} {n}");
            n += 1;
        }
        self.set_cfg(
            |c| {
                c.engines.push(EngineProfile {
                    name,
                    kind,
                    host: Some(host),
                    cert_path: None,
                })
            },
            window,
            cx,
        );
        self.host_input
            .update(cx, |s, cx| s.set_value("", window, cx));
    }
}
