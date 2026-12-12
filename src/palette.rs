//! The command palette: everything the app can do, a few keystrokes away.

use crate::app::*;
use crate::engine::{CState, ContainerOp};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::*;
use std::rc::Rc;

/// What picking a line of the palette does.
#[derive(Clone)]
pub enum Cmd {
    Go(Page),
    Run,
    Compose,
    Refresh,
    CheckImages,
    CheckVersion,
    Open(String, DetailTab),
    Shell(String),
    Files(String),
    Container(String, String, ContainerOp),
    Update(String),
    ProjectLogs(String),
    Project(String, ContainerOp),
    Engine(String),
}

type Groups = Vec<(&'static str, Vec<(CommandItem, Cmd)>)>;

impl Portreeve {
    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            self.focus.focus(window, cx);
        } else {
            let state = cx.new(|cx| CommandState::new(window, cx));
            state.update(cx, |state, cx| state.focus(window, cx));
            self.palette = Some(state);
        }
        cx.notify();
    }

    fn palette_groups(&self) -> Groups {
        let item =
            |label: String, icon: IconName| CommandItem::new().label(label).icon(Icon::new(icon));
        let connected = matches!(self.conn, ConnState::Connected(_));
        let mut groups: Groups = Vec::new();

        let pages = [
            (Page::Dashboard, IconName::LayoutDashboard),
            (Page::Containers, IconName::Container),
            (Page::Images, IconName::Layers),
            (Page::Volumes, IconName::HardDrive),
            (Page::Networks, IconName::Network),
            (Page::Topology, IconName::Waypoints),
            (Page::Activity, IconName::Activity),
            (Page::Settings, IconName::Settings),
        ];
        groups.push((
            "Go to",
            pages
                .into_iter()
                .map(|(page, icon)| (item(page.title().into(), icon), Cmd::Go(page)))
                .collect(),
        ));

        let mut actions = vec![(
            item(
                "Check for a new version of Portreeve".into(),
                IconName::CircleArrowUp,
            ),
            Cmd::CheckVersion,
        )];
        if connected {
            actions.splice(
                0..0,
                [
                    (item("Run a container".into(), IconName::Plus), Cmd::Run),
                    (
                        item("Open a compose file".into(), IconName::FileCode),
                        Cmd::Compose,
                    ),
                    (item("Refresh".into(), IconName::RefreshCw), Cmd::Refresh),
                    (
                        item("Check images for updates".into(), IconName::RefreshCw),
                        Cmd::CheckImages,
                    ),
                ],
            );
        }
        groups.push(("Actions", actions));

        if connected {
            let mut containers = Vec::new();
            for c in self.snap.containers.iter().filter(|c| c.k8s.is_none()) {
                let (id, name) = (c.id.clone(), c.display_name().to_string());
                let running = c.state == CState::Running;
                containers.push((
                    item(name.clone(), IconName::Container),
                    Cmd::Open(id.clone(), DetailTab::Overview),
                ));
                containers.push((
                    item(format!("Logs of {name}"), IconName::ScrollText),
                    Cmd::Open(id.clone(), DetailTab::Logs),
                ));
                if running {
                    containers.push((
                        item(format!("Shell in {name}"), IconName::SquareTerminal),
                        Cmd::Shell(id.clone()),
                    ));
                    containers.push((
                        item(format!("Files in {name}"), IconName::Folder),
                        Cmd::Files(id.clone()),
                    ));
                }
                let ops: &[(&str, IconName, ContainerOp)] = if c.state.is_active() {
                    &[
                        ("Stop", IconName::Square, ContainerOp::Stop),
                        ("Restart", IconName::RotateCw, ContainerOp::Restart),
                    ]
                } else {
                    &[("Start", IconName::Play, ContainerOp::Start)]
                };
                for (verb, icon, op) in ops {
                    containers.push((
                        item(format!("{verb} {name}"), icon.clone()),
                        Cmd::Container(id.clone(), name.clone(), *op),
                    ));
                }
                if self.outdated.contains(&c.image) {
                    containers.push((
                        item(
                            format!("Update {name} to the newer image"),
                            IconName::CircleArrowUp,
                        ),
                        Cmd::Update(id.clone()),
                    ));
                }
            }
            if !containers.is_empty() {
                groups.push(("Containers", containers));
            }

            let mut projects: Vec<&str> = self
                .snap
                .containers
                .iter()
                .filter_map(|c| c.project.as_deref())
                .collect();
            projects.sort();
            projects.dedup();
            let mut lines = Vec::new();
            for project in projects {
                lines.push((
                    item(format!("Logs of project {project}"), IconName::ScrollText),
                    Cmd::ProjectLogs(project.to_string()),
                ));
                for (verb, icon, op) in [
                    ("Start", IconName::Play, ContainerOp::Start),
                    ("Stop", IconName::Square, ContainerOp::Stop),
                    ("Restart", IconName::RotateCw, ContainerOp::Restart),
                ] {
                    lines.push((
                        item(format!("{verb} project {project}"), icon),
                        Cmd::Project(project.to_string(), op),
                    ));
                }
            }
            if !lines.is_empty() {
                groups.push(("Projects", lines));
            }
        }

        let current = self.connected_profile();
        let engines: Vec<_> = self
            .cfg
            .engines
            .iter()
            .filter(|e| Some(e.name.as_str()) != current)
            .map(|e| {
                (
                    item(format!("Switch to {}", e.name), IconName::Plug),
                    Cmd::Engine(e.name.clone()),
                )
            })
            .collect();
        if !engines.is_empty() {
            groups.push(("Engines", engines));
        }
        groups
    }

    fn run_cmd(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.focus.focus(window, cx);
        match cmd {
            Cmd::Go(page) => self.go(page, window, cx),
            Cmd::Run => self.open_run_form(None, window, cx),
            Cmd::Compose => self.pick_compose_file(window, cx),
            Cmd::Refresh => self.refresh(cx),
            Cmd::CheckImages => {
                self.go(Page::Images, window, cx);
                self.check_images(cx);
            }
            Cmd::CheckVersion => {
                self.go(Page::Settings, window, cx);
                self.check_for_update(true, window, cx);
            }
            Cmd::Open(id, tab) => self.show_container(id, tab, window, cx),
            Cmd::Shell(id) => {
                self.show_container(id, DetailTab::Overview, window, cx);
                self.open_shell(false, window, cx);
            }
            Cmd::Files(id) => {
                self.show_container(id, DetailTab::Overview, window, cx);
                self.open_files(window, cx);
            }
            Cmd::Container(id, name, op) => {
                self.request(Act::Container { id, name, op }, window, cx)
            }
            Cmd::Update(id) => self.update_container(id, window, cx),
            Cmd::ProjectLogs(project) => self.open_project_logs(project, window, cx),
            Cmd::Project(project, op) => self.request(Act::Project { project, op }, window, cx),
            Cmd::Engine(name) => self.connect(Some(name), false, window, cx),
        }
        cx.notify();
    }

    /// Opens a container's detail from wherever the app is.
    fn show_container(
        &mut self,
        id: String,
        tab: DetailTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form = None;
        self.plogs = None;
        self.compose = None;
        if self.page == Page::Settings {
            self.page = Page::Containers;
        }
        self.open_detail(id, tab, window, cx);
    }

    /// The palette, over the rest of the window.
    pub fn palette_overlay(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let p = self.pal;
        let state = self.palette.clone()?;
        let groups = self.palette_groups();
        let cmds: Rc<Vec<Vec<Cmd>>> = Rc::new(
            groups
                .iter()
                .map(|(_, lines)| lines.iter().map(|(_, cmd)| cmd.clone()).collect())
                .collect(),
        );
        let weak = cx.entity().downgrade();
        let closer = weak.clone();
        let mut command = Command::new(&state)
            .placeholder("Type what you want to do, or a container's name…")
            .on_confirm(move |index, window, cx| {
                let Some(cmd) = cmds
                    .get(index.section)
                    .and_then(|g| g.get(index.row))
                    .cloned()
                else {
                    return;
                };
                weak.update(cx, |this, cx| this.run_cmd(cmd, window, cx))
                    .ok();
            })
            .on_cancel(move |window, cx| {
                closer
                    .update(cx, |this, cx| {
                        if this.palette.is_some() {
                            this.toggle_palette(window, cx)
                        }
                    })
                    .ok();
            });
        for (label, lines) in groups {
            command = command.group(
                CommandGroup::new()
                    .label(label)
                    .items(lines.into_iter().map(|(item, _)| item)),
            );
        }
        Some(
            div()
                .id("palette-backdrop")
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .size_full()
                .occlude()
                .bg(gpui_kit::black().opacity(0.25))
                .flex()
                .justify_center()
                .items_start()
                .pt(px(110.))
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.palette.is_some() {
                        this.toggle_palette(window, cx)
                    }
                }))
                .child(
                    div()
                        .id("palette")
                        .w(px(580.))
                        .rounded(px(12.))
                        .bg(p.card)
                        .shadow_lg()
                        .overflow_hidden()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(command),
                ),
        )
    }
}
