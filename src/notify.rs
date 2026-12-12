//! Telling the user when a container goes wrong on its own: it exits with an
//! error, runs out of memory, turns unhealthy or keeps restarting.

use std::collections::{HashMap, HashSet};

/// Something the engine reported about a container.
#[derive(Clone, Debug, Default)]
pub struct Happening {
    pub id: String,
    pub name: String,
    /// The engine's word for it: start, die, kill, oom, `health_status: unhealthy`…
    pub action: String,
    pub exit_code: Option<i64>,
    /// Seconds since 1970.
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Incident {
    /// Stopped by itself with this exit code.
    Exited(i64),
    OutOfMemory,
    Unhealthy,
    /// Went down this many times within a minute.
    RestartLoop(usize),
}

impl Incident {
    /// The key of the setting that turns this kind off.
    pub fn title(&self, name: &str) -> String {
        match self {
            Incident::Exited(code) => format!("{name} exited with code {code}"),
            Incident::OutOfMemory => format!("{name} ran out of memory"),
            Incident::Unhealthy => format!("{name} is unhealthy"),
            Incident::RestartLoop(_) => format!("{name} keeps restarting"),
        }
    }

    pub fn body(&self) -> String {
        match self {
            Incident::Exited(137) => {
                "It was killed, which often means it ran out of memory.".into()
            }
            Incident::Exited(_) => "It stopped on its own. Its logs should say why.".into(),
            Incident::OutOfMemory => {
                "The engine killed it for using more memory than it is allowed.".into()
            }
            Incident::Unhealthy => "Its health check is failing.".into(),
            Incident::RestartLoop(n) => format!("It has gone down {n} times in the last minute."),
        }
    }
}

/// How long a burst of exits counts as one restart loop, in seconds.
const WINDOW: i64 = 60;
/// Exits within the window that make a loop.
const LOOP: usize = 3;

/// Turns the engine's stream of events into the few worth interrupting for.
#[derive(Default)]
pub struct Tracker {
    /// Containers someone asked to stop: their exit is no surprise.
    killed: HashSet<String>,
    /// Containers whose coming exit has been explained already.
    explained: HashSet<String>,
    deaths: HashMap<String, Vec<i64>>,
    looping: HashSet<String>,
}

impl Tracker {
    pub fn observe(&mut self, h: &Happening) -> Option<Incident> {
        let id = h.id.as_str();
        match h.action.as_str() {
            // Stopping, killing and restarting by hand all start with a signal.
            "kill" => {
                self.killed.insert(id.to_string());
                None
            }
            "start" => {
                self.killed.remove(id);
                self.explained.remove(id);
                None
            }
            "destroy" => {
                self.killed.remove(id);
                self.explained.remove(id);
                self.deaths.remove(id);
                self.looping.remove(id);
                None
            }
            "oom" => self
                .explained
                .insert(id.to_string())
                .then_some(Incident::OutOfMemory),
            "health_status: unhealthy" => Some(Incident::Unhealthy),
            "die" => {
                if self.killed.contains(id) {
                    return None;
                }
                let deaths = self.deaths.entry(id.to_string()).or_default();
                deaths.retain(|at| h.at - at < WINDOW);
                deaths.push(h.at);
                let count = deaths.len();
                if count >= LOOP {
                    // Said once per loop, however long it goes on.
                    return self
                        .looping
                        .insert(id.to_string())
                        .then_some(Incident::RestartLoop(count));
                }
                self.looping.remove(id);
                let explained = self.explained.remove(id);
                match h.exit_code {
                    Some(code) if code != 0 && count == 1 && !explained => {
                        Some(Incident::Exited(code))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(action: &str, time: i64, code: Option<i64>) -> Happening {
        Happening {
            id: "c1".into(),
            name: "web".into(),
            action: action.into(),
            exit_code: code,
            at: time,
        }
    }

    #[test]
    fn a_crash_is_reported_and_a_stop_is_not() {
        let mut t = Tracker::default();
        assert_eq!(
            t.observe(&at("die", 10, Some(1))),
            Some(Incident::Exited(1))
        );
        // Stopped by hand: a signal comes first.
        let mut t = Tracker::default();
        assert_eq!(t.observe(&at("kill", 10, None)), None);
        assert_eq!(t.observe(&at("die", 11, Some(143))), None);
        // Once started again, a crash counts.
        assert_eq!(t.observe(&at("start", 20, None)), None);
        assert_eq!(
            t.observe(&at("die", 200, Some(2))),
            Some(Incident::Exited(2))
        );
        // Finishing cleanly is nothing to report.
        let mut t = Tracker::default();
        assert_eq!(t.observe(&at("die", 10, Some(0))), None);
    }

    #[test]
    fn a_restart_loop_is_said_once() {
        let mut t = Tracker::default();
        assert_eq!(t.observe(&at("die", 0, Some(1))), Some(Incident::Exited(1)));
        assert_eq!(t.observe(&at("start", 1, None)), None);
        assert_eq!(t.observe(&at("die", 5, Some(1))), None);
        assert_eq!(t.observe(&at("start", 6, None)), None);
        assert_eq!(
            t.observe(&at("die", 10, Some(1))),
            Some(Incident::RestartLoop(3))
        );
        assert_eq!(t.observe(&at("die", 15, Some(1))), None);
        assert_eq!(t.observe(&at("die", 20, Some(1))), None);
        // Quiet for a while, then it starts over.
        assert_eq!(
            t.observe(&at("die", 500, Some(1))),
            Some(Incident::Exited(1))
        );
    }

    #[test]
    fn running_out_of_memory_is_said_once() {
        let mut t = Tracker::default();
        assert_eq!(t.observe(&at("oom", 10, None)), Some(Incident::OutOfMemory));
        assert_eq!(t.observe(&at("oom", 10, None)), None);
        assert_eq!(t.observe(&at("die", 11, Some(137))), None);
        assert_eq!(
            t.observe(&at("health_status: unhealthy", 12, None)),
            Some(Incident::Unhealthy)
        );
    }

    #[test]
    #[ignore = "needs PORTREEVE_TEST_ENGINE"]
    fn the_engine_reports_a_crash_but_not_a_stop() {
        use crate::spec::{Spec, run};
        let docker = crate::engine::test_engine();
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
            remove("pt-crash").await;
            remove("pt-stopped").await;
            let (_ticks, happenings, _handle) = crate::engine::watch_events(docker.clone());
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            let spec = |name: &str, command: &str| Spec {
                image: "alpine:3.20".into(),
                name: name.into(),
                command: command.into(),
                ..Default::default()
            };
            run(
                docker.clone(),
                spec("pt-crash", "sh -c 'exit 3'"),
                true,
                None,
            )
            .await
            .unwrap();
            let stopped = run(docker.clone(), spec("pt-stopped", "sleep 600"), true, None)
                .await
                .unwrap();
            crate::engine::container_op(
                docker.clone(),
                stopped,
                crate::engine::ContainerOp::Stop,
                1,
            )
            .await
            .unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let mut tracker = Tracker::default();
            let mut said = Vec::new();
            while let Ok(h) = happenings.try_recv() {
                if let Some(incident) = tracker.observe(&h) {
                    said.push(incident.title(&h.name));
                }
            }
            remove("pt-crash").await;
            remove("pt-stopped").await;
            assert_eq!(said, vec!["pt-crash exited with code 3".to_string()]);
        });
    }
}
