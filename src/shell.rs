//! Window chrome: sidebar, top bar, connection screens and shared widgets.

use crate::app::*;
use crate::engine::CState;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn icon(name: IconName, size: f32, color: Hsla) -> Icon {
    Icon::new(name).size(px(size)).text_color(color)
}

pub fn card(p: &Pal) -> Div {
    v_flex()
        .bg(p.card)
        .border_1()
        .border_color(p.border)
        .rounded(px(p.radius))
}

/// A small rounded status label with a leading dot.
pub fn pill(label: impl Into<SharedString>, color: Hsla) -> Div {
    h_flex()
        .flex_none()
        .gap(px(6.))
        .px(px(8.))
        .h(px(22.))
        .rounded_full()
        .bg(color.opacity(0.13))
        .text_color(color)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .child(div().size(px(6.)).rounded_full().bg(color))
        .child(label.into())
}

/// A plain rounded label without a dot.
pub fn tag(label: impl Into<SharedString>, p: &Pal) -> Div {
    h_flex()
        .flex_none()
        .px(px(7.))
        .h(px(20.))
        .rounded(px(6.))
        .bg(p.hover)
        .border_1()
        .border_color(p.border)
        .text_color(p.muted)
        .text_size(px(11.))
        .child(label.into())
}

pub fn state_color(state: CState, p: &Pal) -> Hsla {
    match state {
        CState::Running => p.green,
        CState::Paused | CState::Restarting => p.amber,
        CState::Dead => p.red,
        // Anything not running is grey, including containers created but never started.
        CState::Created | CState::Exited | CState::Other => p.faint,
    }
}

pub fn icon_button(id: impl Into<ElementId>, name: IconName, tooltip: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(Icon::new(name))
        .tooltip(tooltip)
}

pub fn empty_state(p: &Pal, name: IconName, title: &str, hint: &str) -> Div {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .child(
            div()
                .size(px(52.))
                .rounded(px(14.))
                .bg(p.accent_soft)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(name, 24., p.accent)),
        )
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string()),
        )
        .child(div().text_color(p.muted).child(hint.to_string()))
}

/// Empty area that moves the window, standing in for the hidden title bar.
fn drag_region() -> Div {
    if cfg!(windows) {
        // Windows moves, snaps and maximises the window itself once told
        // that this is its caption.
        return div().window_control_area(WindowControlArea::Drag);
    }
    div().on_mouse_down(MouseButton::Left, |ev, window, _| {
        if ev.click_count == 2 {
            window.titlebar_double_click();
        } else {
            window.start_window_move();
        }
    })
}

/// Minimise, maximise and close. With the title bar hidden, Windows leaves
/// drawing these to the app and handles the clicks itself.
fn window_buttons(p: &Pal, maximized: bool) -> Div {
    let (muted, hover) = (p.muted, p.hover);
    let button = |id: &'static str, name: IconName, area: WindowControlArea| {
        let close = area == WindowControlArea::Close;
        div()
            .id(id)
            .w(px(46.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(muted)
            .hover(move |s| {
                if close {
                    s.bg(rgb(0xe81123)).text_color(rgb(0xffffff))
                } else {
                    s.bg(hover)
                }
            })
            .window_control_area(area)
            .child(Icon::new(name).size(px(14.)))
    };
    h_flex()
        .h_full()
        .flex_none()
        .child(button(
            "window-minimize",
            IconName::WindowMinimize,
            WindowControlArea::Min,
        ))
        .child(button(
            "window-maximize",
            if maximized {
                IconName::WindowRestore
            } else {
                IconName::WindowMaximize
            },
            WindowControlArea::Max,
        ))
        .child(button(
            "window-close",
            IconName::WindowClose,
            WindowControlArea::Close,
        ))
}

impl Portreeve {
    fn nav_item(
        &self,
        page: Page,
        name: IconName,
        count: Option<usize>,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.pal;
        let active = self.page == page;
        h_flex()
            .id(page.title())
            .h(px(34.))
            .px(px(10.))
            .gap(px(10.))
            .rounded(px(8.))
            .cursor_pointer()
            .when(collapsed, |d| d.justify_center().px(px(0.)))
            .map(|d| {
                if active {
                    d.bg(p.accent_soft)
                        .text_color(p.text)
                        .font_weight(FontWeight::MEDIUM)
                } else {
                    d.text_color(p.muted)
                        .hover(|s| s.bg(p.hover).text_color(p.text))
                }
            })
            .child(icon(name, 16., if active { p.accent } else { p.muted }))
            .when(!collapsed, |d| {
                d.child(div().flex_1().child(page.title()))
                    .when_some(count, |d, n| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.faint)
                                .child(n.to_string()),
                        )
                    })
            })
            .on_click(cx.listener(move |this, _, window, cx| this.go(page, window, cx)))
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let collapsed = self.cfg.appearance.sidebar_collapsed;
        let snap = &self.snap;
        let loaded = self.loaded;
        let count = |n: usize| loaded.then_some(n);

        let (dot, engine_name, engine_sub) = match &self.conn {
            ConnState::Connected(c) => (
                p.green,
                c.info.profile.clone(),
                format!("{} {}", c.info.flavor, c.info.version),
            ),
            ConnState::Connecting(name) => (p.amber, name.clone(), "Connecting…".to_string()),
            ConnState::Failed(_) => (p.red, "No engine".to_string(), "Not connected".to_string()),
        };

        v_flex()
            .flex_none()
            .h_full()
            .w(px(if collapsed { 64. } else { 228. }))
            .bg(p.side)
            .border_r_1()
            .border_color(p.border)
            // Room for the traffic lights.
            .child(drag_region().h(px(40.)).w_full())
            .child(
                h_flex()
                    .px(px(14.))
                    .pb(px(14.))
                    .gap(px(10.))
                    .when(collapsed, |d| d.justify_center().px(px(0.)))
                    .child(
                        div()
                            .size(px(30.))
                            .rounded(px(9.))
                            .bg(p.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(IconName::Container, 17., rgb(0xffffff).into())),
                    )
                    .when(!collapsed, |d| {
                        d.child(
                            v_flex()
                                .child(
                                    div()
                                        .text_size(px(15.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Portreeve"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.faint)
                                        .child("Container manager"),
                                ),
                        )
                    }),
            )
            .child(
                v_flex()
                    .px(px(10.))
                    .gap(px(2.))
                    .child(self.nav_item(
                        Page::Dashboard,
                        IconName::LayoutDashboard,
                        None,
                        collapsed,
                        cx,
                    ))
                    .child(self.nav_item(
                        Page::Containers,
                        IconName::Container,
                        count(snap.plain().count()),
                        collapsed,
                        cx,
                    ))
                    .when(snap.kube().next().is_some(), |d| {
                        d.child(self.nav_item(
                            Page::Kubernetes,
                            IconName::ShipWheel,
                            count(snap.kube().count()),
                            collapsed,
                            cx,
                        ))
                    })
                    .child(self.nav_item(
                        Page::Images,
                        IconName::Layers,
                        count(snap.images.len()),
                        collapsed,
                        cx,
                    ))
                    .child(self.nav_item(
                        Page::Volumes,
                        IconName::HardDrive,
                        count(snap.volumes.len()),
                        collapsed,
                        cx,
                    ))
                    .child(self.nav_item(
                        Page::Networks,
                        IconName::Network,
                        count(snap.networks.len()),
                        collapsed,
                        cx,
                    ))
                    .child(self.nav_item(Page::Topology, IconName::Waypoints, None, collapsed, cx))
                    .child(self.nav_item(Page::Activity, IconName::Activity, None, collapsed, cx)),
            )
            .child(drag_region().flex_1().w_full())
            .child(
                v_flex()
                    .px(px(10.))
                    .pb(px(10.))
                    .gap(px(2.))
                    .when_some(self.update.clone().filter(|_| !collapsed), |d, release| {
                        d.child(
                            h_flex()
                                .id("update")
                                .mx(px(4.))
                                .mb(px(4.))
                                .px(px(10.))
                                .py(px(7.))
                                .gap(px(8.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .bg(p.accent_soft)
                                .text_size(px(12.))
                                .hover(|s| s.text_color(p.accent))
                                .child(icon(IconName::CircleArrowUp, 14., p.accent))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(format!("Version {} is out", release.version)),
                                )
                                .on_click(
                                    cx.listener(move |_, _, _, cx| cx.open_url(&release.url)),
                                ),
                        )
                    })
                    .child(self.nav_item(Page::Settings, IconName::Settings, None, collapsed, cx))
                    .when(self.engine_menu && !collapsed, |d| {
                        d.child(self.engine_switcher(cx))
                    })
                    .child(
                        h_flex()
                            .id("engine")
                            .mt(px(8.))
                            .p(px(10.))
                            .gap(px(10.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.card)
                            .cursor_pointer()
                            .hover(|s| s.bg(p.hover))
                            .when(collapsed, |d| d.justify_center())
                            .child(div().flex_none().size(px(8.)).rounded_full().bg(dot))
                            .when(!collapsed, |d| {
                                d.child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(engine_name),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(11.))
                                                .text_color(p.faint)
                                                .child(engine_sub),
                                        ),
                                )
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.engine_menu = !this.engine_menu;
                                cx.notify();
                            })),
                    ),
            )
    }

    /// The engines to switch between, shown above the sidebar's engine card.
    fn engine_switcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let connected = self.connected_profile().map(str::to_string);
        v_flex()
            .mt(px(8.))
            .p(px(4.))
            .gap(px(1.))
            .rounded(px(10.))
            .border_1()
            .border_color(p.border)
            .bg(gpui_kit::component::ActiveTheme::theme(&**cx).popover)
            .children(self.cfg.engines.iter().enumerate().map(|(ix, profile)| {
                let active = connected.as_deref() == Some(profile.name.as_str());
                let name = profile.name.clone();
                let dot = if active {
                    p.green
                } else if profile.kind == crate::engine::EngineKind::Remote
                    || profile.looks_available()
                {
                    p.blue
                } else {
                    p.faint
                };
                h_flex()
                    .id(("switch-engine", ix))
                    .h(px(30.))
                    .px(px(8.))
                    .gap(px(8.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.hover))
                    .child(div().flex_none().size(px(7.)).rounded_full().bg(dot))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(profile.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.faint)
                            .child(profile.kind.label()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.connect(Some(name.clone()), false, window, cx)
                    }))
            }))
            .child(
                h_flex()
                    .id("manage-engines")
                    .h(px(30.))
                    .px(px(8.))
                    .gap(px(8.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_color(p.muted)
                    .hover(|s| s.bg(p.hover).text_color(p.text))
                    .child(icon(IconName::Plus, 13., p.muted))
                    .child("Add or manage engines…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.engine_menu = false;
                        this.go(Page::Settings, window, cx)
                    })),
            )
    }

    fn top_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let collapsed = self.cfg.appearance.sidebar_collapsed;
        let detail_name = self.detail.as_ref().map(|d| {
            self.snap
                .containers
                .iter()
                .find(|c| c.id == d.id)
                .map(|c| c.display_name())
                .unwrap_or_else(|| d.id.chars().take(12).collect())
        });
        let searchable = self.detail.is_none()
            && matches!(
                self.page,
                Page::Containers
                    | Page::Kubernetes
                    | Page::Images
                    | Page::Volumes
                    | Page::Networks
                    | Page::Topology
            )
            && matches!(self.conn, ConnState::Connected(_));

        h_flex()
            .flex_none()
            .h(px(52.))
            .pl(px(12.))
            .pr(px(16.))
            .gap(px(8.))
            .border_b_1()
            .border_color(p.border)
            .child(
                icon_button(
                    "toggle-sidebar",
                    if collapsed {
                        IconName::PanelLeftOpen
                    } else {
                        IconName::PanelLeftClose
                    },
                    "Toggle sidebar",
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.set_cfg(
                        |c| c.appearance.sidebar_collapsed = !c.appearance.sidebar_collapsed,
                        window,
                        cx,
                    )
                })),
            )
            .map(|d| match detail_name {
                Some(name) => d
                    .child(
                        div()
                            .id("crumb")
                            .cursor_pointer()
                            .text_color(p.muted)
                            .hover(|s| s.text_color(p.text))
                            .child(self.page.title())
                            .on_click(cx.listener(|this, _, window, cx| {
                                let page = this.page;
                                this.go(page, window, cx)
                            })),
                    )
                    .child(icon(IconName::ChevronRight, 14., p.faint))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    ),
                None => d.child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.page.title()),
                ),
            })
            .child(drag_region().flex_1().h_full())
            .when(searchable, |d| {
                d.child(
                    div().w(px(260.)).child(
                        Input::new(&self.search)
                            .small()
                            .cleanable(true)
                            .prefix(icon(IconName::Search, 14., p.faint)),
                    ),
                )
            })
            .child(
                icon_button(
                    "refresh",
                    IconName::RefreshCw,
                    if cfg!(target_os = "macos") {
                        "Refresh (⌘R)"
                    } else {
                        "Refresh (Ctrl+R)"
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .when(cfg!(windows), |d| {
                d.pr(px(0.))
                    .child(window_buttons(&p, window.is_maximized()))
            })
    }

    fn connecting_screen(&self, name: &str) -> Div {
        let p = self.pal;
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(Spinner::new())
            .child(
                div()
                    .text_color(p.muted)
                    .child(format!("Connecting to {name}…")),
            )
    }

    fn failed_screen(&self, error: &str, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        v_flex().flex_1().items_center().justify_center().child(
            card(&p)
                .w(px(520.))
                .p(px(24.))
                .gap(px(14.))
                .child(
                    h_flex()
                        .gap(px(12.))
                        .child(
                            div()
                                .size(px(40.))
                                .rounded(px(10.))
                                .bg(p.red.opacity(0.14))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(IconName::Unplug, 20., p.red)),
                        )
                        .child(
                            v_flex()
                                .child(
                                    div()
                                        .text_size(px(16.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("No container engine reachable"),
                                )
                                .child(div().text_color(p.muted).child(
                                    "Portreeve keeps looking and connects as soon as one starts.",
                                )),
                        ),
                )
                .child(
                    v_flex()
                        .p(px(12.))
                        .gap(px(4.))
                        .rounded(px(8.))
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.border)
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .children(error.lines().map(|l| div().child(l.to_string()))),
                )
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(Button::new("retry").primary().label("Try again").on_click(
                            cx.listener(|this, _, window, cx| this.connect(None, true, window, cx)),
                        ))
                        // Colima does not run on Windows.
                        .when(!cfg!(windows), |d| {
                            d.child(
                                Button::new("install-docker-failed")
                                    .label("Set up Colima")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.go(Page::Settings, window, cx);
                                        this.request_install(window, cx);
                                    })),
                            )
                        })
                        .child(
                            Button::new("to-settings")
                                .label("Engine settings")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.go(Page::Settings, window, cx)
                                })),
                        ),
                ),
        )
    }
}

impl Render for Portreeve {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rebuild_rows(cx);
        crate::tray::update(self.tray_summary(), cx);
        let sidebar_w = if self.cfg.appearance.sidebar_collapsed {
            64.
        } else {
            228.
        };
        self.main_w = f32::from(window.viewport_size().width) - sidebar_w;
        self.main_h = f32::from(window.viewport_size().height) - 102.;
        let p = self.pal;

        let body: AnyElement = if self.page == Page::Settings {
            self.settings_page(cx).into_any_element()
        } else {
            match &self.conn {
                ConnState::Connecting(name) => self.connecting_screen(name).into_any_element(),
                ConnState::Failed(err) => {
                    let err = err.clone();
                    self.failed_screen(&err, cx).into_any_element()
                }
                ConnState::Connected(_) if !self.loaded => {
                    self.connecting_screen("engine").into_any_element()
                }
                ConnState::Connected(_) if self.form.is_some() => {
                    self.form_page(cx).into_any_element()
                }
                ConnState::Connected(_) if self.compose.is_some() => {
                    self.compose_page(cx).into_any_element()
                }
                ConnState::Connected(_) if self.plogs.is_some() => {
                    self.project_logs_page(cx).into_any_element()
                }
                ConnState::Connected(_) if self.detail.is_some() => {
                    self.detail_page(window, cx).into_any_element()
                }
                ConnState::Connected(_) => match self.page {
                    Page::Dashboard => self.dashboard_page(cx).into_any_element(),
                    Page::Containers => self.containers_page(window, cx).into_any_element(),
                    Page::Kubernetes => self.kubernetes_page(cx).into_any_element(),
                    Page::Images => self.images_page(cx).into_any_element(),
                    Page::Volumes => self.volumes_page(cx).into_any_element(),
                    Page::Networks => self.networks_page(cx).into_any_element(),
                    Page::Topology => self.topology_page(cx).into_any_element(),
                    Page::Activity => self.activity_page(cx).into_any_element(),
                    Page::Settings => unreachable!(),
                },
            }
        };

        div()
            .id("portreeve")
            .key_context("Portreeve")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            // In glass mode the window root already paints the one tint layer.
            .when(!p.glass, |d| d.bg(p.bg))
            .text_color(p.text)
            .text_size(px(13.))
            .on_action(cx.listener(|this, _: &GoDashboard, w, cx| this.go(Page::Dashboard, w, cx)))
            .on_action(
                cx.listener(|this, _: &GoContainers, w, cx| this.go(Page::Containers, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &GoKubernetes, w, cx| this.go(Page::Kubernetes, w, cx)),
            )
            .on_action(cx.listener(|this, _: &GoTopology, w, cx| this.go(Page::Topology, w, cx)))
            .on_action(cx.listener(|this, _: &GoActivity, w, cx| this.go(Page::Activity, w, cx)))
            .on_action(cx.listener(|this, _: &GoImages, w, cx| this.go(Page::Images, w, cx)))
            .on_action(cx.listener(|this, _: &GoVolumes, w, cx| this.go(Page::Volumes, w, cx)))
            .on_action(cx.listener(|this, _: &GoNetworks, w, cx| this.go(Page::Networks, w, cx)))
            .on_action(cx.listener(|this, _: &GoSettings, w, cx| this.go(Page::Settings, w, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.search.read(cx).focus_handle(cx).focus(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &OpenPalette, window, cx| this.toggle_palette(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Back, window, cx| {
                if this.form.is_some() {
                    this.close_form(window, cx);
                } else if this.detail.is_some() || this.plogs.is_some() || this.compose.is_some() {
                    let page = this.page;
                    this.go(page, window, cx);
                }
            }))
            .child(self.sidebar(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.top_bar(window, cx))
                    .child(body),
            )
            .children(self.palette_overlay(cx))
    }
}
