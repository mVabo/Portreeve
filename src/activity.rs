//! Activity: each container's CPU and memory over the last minutes, its lowest
//! and highest use, and what coincided with every spike.

use crate::app::*;
use crate::engine::{self, CState, StatSample};
use crate::shell::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How much history is kept and summarised.
pub const WINDOW_SECS: f64 = 15. * 60.;
/// How many spikes are remembered per container.
const MAX_SPIKES: usize = 40;

pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.)
}

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub t: f64,
    pub cpu: f64,
    pub mem: u64,
    /// Bytes received and sent since the previous sample.
    pub net: (u64, u64),
}

#[derive(Clone, Debug)]
pub struct Spike {
    pub t: f64,
    /// Highest CPU seen while it lasted.
    pub peak: f64,
    /// What the container usually used before it.
    pub usual: f64,
    pub net: (u64, u64),
    /// What coincided with it; `None` while still being looked into.
    pub why: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub cpu_min: f64,
    pub cpu_avg: f64,
    pub cpu_max: f64,
    pub mem_min: u64,
    pub mem_max: u64,
}

#[derive(Default)]
pub struct History {
    pub samples: VecDeque<Sample>,
    pub spikes: Vec<Spike>,
    last_totals: Option<(u64, u64)>,
    in_spike: bool,
}

impl History {
    /// Records a reading taken at `t`. Returns the time of a spike if this
    /// reading starts one: CPU well above what the container usually uses.
    pub fn push(&mut self, t: f64, s: &StatSample) -> Option<f64> {
        let net = match self.last_totals {
            Some((rx, tx)) => (s.rx.saturating_sub(rx), s.tx.saturating_sub(tx)),
            None => (0, 0),
        };
        self.last_totals = Some((s.rx, s.tx));
        while self.samples.front().is_some_and(|f| t - f.t > WINDOW_SECS) {
            self.samples.pop_front();
        }
        // "Usual" is the median, which a few spikes do not move.
        let usual = (self.samples.len() >= 10).then(|| {
            let mut cpus: Vec<f64> = self.samples.iter().map(|x| x.cpu).collect();
            cpus.sort_by(f64::total_cmp);
            cpus[cpus.len() / 2]
        });
        self.samples.push_back(Sample {
            t,
            cpu: s.cpu,
            mem: s.mem,
            net,
        });
        let Some(usual) = usual else { return None };
        let high = s.cpu >= 10. && s.cpu >= usual * 3. + 5.;
        if !high {
            self.in_spike = false;
            return None;
        }
        if self.in_spike {
            // Still the same spike: keep its peak and traffic up to date.
            if let Some(spike) = self.spikes.last_mut() {
                spike.peak = spike.peak.max(s.cpu);
                spike.net = (spike.net.0 + net.0, spike.net.1 + net.1);
            }
            return None;
        }
        self.in_spike = true;
        self.spikes.push(Spike {
            t,
            peak: s.cpu,
            usual,
            net,
            why: None,
        });
        if self.spikes.len() > MAX_SPIKES {
            self.spikes.remove(0);
        }
        Some(t)
    }

    pub fn summary(&self) -> Option<Summary> {
        let n = self.samples.len();
        (n > 0).then(|| Summary {
            cpu_min: self.samples.iter().map(|s| s.cpu).fold(f64::MAX, f64::min),
            cpu_avg: self.samples.iter().map(|s| s.cpu).sum::<f64>() / n as f64,
            cpu_max: self.samples.iter().map(|s| s.cpu).fold(0., f64::max),
            mem_min: self.samples.iter().map(|s| s.mem).min().unwrap_or(0),
            mem_max: self.samples.iter().map(|s| s.mem).max().unwrap_or(0),
        })
    }
}

/// Seconds since 1970 for a timestamp like `2026-12-10T11:11:22.560664043Z`
/// or `…+01:00`, as Docker writes them.
pub fn parse_time(s: &str) -> Option<f64> {
    let (date, rest) = s.split_once('T')?;
    let mut ymd = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (ymd.next()??, ymd.next()??, ymd.next()??);
    let (clock, offset) = match rest.find(['Z', '+', '-']) {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "Z"),
    };
    let mut hms = clock.split(':');
    let h: f64 = hms.next()?.parse().ok()?;
    let min: f64 = hms.next()?.parse().ok()?;
    let sec: f64 = hms.next()?.parse().ok()?;
    let offset_secs = if offset == "Z" {
        0.
    } else {
        let sign = if offset.starts_with('-') { -1. } else { 1. };
        let (oh, om) = offset[1..].split_once(':')?;
        sign * (oh.parse::<f64>().ok()? * 3600. + om.parse::<f64>().ok()? * 60.)
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    Some(days as f64 * 86400. + h * 3600. + min * 60. + sec - offset_secs)
}

/// The busiest process from `docker top` output, as (command, cpu percent).
pub fn busiest(titles: &[String], processes: &[Vec<String>]) -> Option<(String, f64)> {
    let cpu = titles.iter().position(|t| t == "%CPU")?;
    let cmd = titles.iter().position(|t| t == "COMMAND" || t == "CMD")?;
    processes
        .iter()
        .filter_map(|row| Some((row.get(cmd)?.clone(), row.get(cpu)?.parse::<f64>().ok()?)))
        .filter(|(_, pct)| *pct >= 1.)
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(max).collect::<String>())
    }
}

/// What coincided with a spike at `t`, most telling first. `inspect` is the
/// container's inspect output taken shortly after, `top` its busiest process.
pub fn explain(
    t: f64,
    net: (u64, u64),
    inspect: &serde_json::Value,
    top: Option<(String, f64)>,
) -> Vec<String> {
    let mut why = Vec::new();
    // Docker keeps the last few health-check runs with their start and end.
    let ran_check = inspect["State"]["Health"]["Log"]
        .as_array()
        .is_some_and(|log| {
            log.iter().any(|run| {
                let start = run["Start"].as_str().and_then(parse_time);
                let end = run["End"].as_str().and_then(parse_time);
                // Readings are one-second averages that arrive a little late.
                matches!((start, end), (Some(s), Some(e)) if t >= s - 1.5 && t <= e + 3.)
            })
        });
    if ran_check {
        let test = inspect["Config"]["Healthcheck"]["Test"]
            .as_array()
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|p| p.as_str())
                    .filter(|p| !matches!(*p, "CMD" | "CMD-SHELL"))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let every = inspect["Config"]["Healthcheck"]["Interval"]
            .as_f64()
            .filter(|ns| *ns > 0.)
            .map(|ns| format!(", every {:.0}s", ns / 1e9))
            .unwrap_or_default();
        why.push(format!(
            "Its health check ran at that moment ({}{every}). Each run starts a new process in the container.",
            short(&test, 60)
        ));
    }
    if let Some(started) = inspect["State"]["StartedAt"].as_str().and_then(parse_time) {
        if t >= started && t - started < 30. {
            why.push("The container had just started; this is startup work.".to_string());
        }
    }
    if net.0 + net.1 >= 20_000 {
        why.push(format!(
            "Network traffic at the same time (↓ {}, ↑ {}): something was talking to it.",
            crate::util::bytes(net.0 as i64),
            crate::util::bytes(net.1 as i64)
        ));
    }
    if let Some((command, _)) = top {
        why.push(format!(
            "Busiest process at that moment: {}",
            short(&command, 70)
        ));
    }
    if why.is_empty() || (why.len() == 1 && why[0].starts_with("Busiest")) {
        why.push(
            "No health check, traffic or restart coincided, so it is most likely background work \
             inside the application (scheduled jobs, garbage collection, database maintenance)."
                .to_string(),
        );
    }
    why
}

/// Looks into a spike: the busiest process right now, then (once a health
/// check that was running has had time to finish and be logged) the inspect data.
async fn investigate(docker: bollard::Docker, id: String, t: f64, net: (u64, u64)) -> Vec<String> {
    use bollard::query_parameters::TopOptionsBuilder;
    let top = docker
        .top_processes(&id, Some(TopOptionsBuilder::new().ps_args("aux").build()))
        .await
        .ok()
        .and_then(|r| {
            busiest(
                &r.titles.unwrap_or_default(),
                &r.processes.unwrap_or_default(),
            )
        });
    tokio::time::sleep(Duration::from_millis(3500)).await;
    let inspect = match docker.inspect_container(&id, None).await {
        Ok(i) => serde_json::to_value(i).unwrap_or_default(),
        Err(_) => serde_json::Value::Null,
    };
    explain(t, net, &inspect, top)
}

fn since(t: f64) -> String {
    let secs = (now() - t).max(0.) as u64;
    match secs {
        0..=59 => format!("{secs}s ago"),
        _ => format!("{} min ago", secs / 60),
    }
}

impl Portreeve {
    /// Adds a batch of readings to the history and looks into any new spikes.
    pub fn record_stats(&mut self, batch: &[(String, StatSample)], cx: &mut Context<Self>) {
        let t = now();
        for (id, sample) in batch {
            let Some(spike_t) = self.history.entry(id.clone()).or_default().push(t, sample) else {
                continue;
            };
            let Some(docker) = self.docker() else {
                continue;
            };
            let net = self.history[id].spikes.last().map_or((0, 0), |s| s.net);
            let id = id.clone();
            cx.spawn(async move |this, cx| {
                let why = io(investigate(docker, id.clone(), spike_t, net)).await;
                this.update(cx, |this, cx| {
                    if let Some(spike) = this
                        .history
                        .get_mut(&id)
                        .and_then(|h| h.spikes.iter_mut().find(|s| s.t == spike_t))
                    {
                        spike.why = Some(why);
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    pub fn activity_page(&mut self, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let snap = self.snap.clone();
        let t_now = now();
        let mut rows: Vec<(&engine::ContainerRow, &History, Summary)> = snap
            .containers
            .iter()
            .filter(|c| c.k8s.is_none())
            .filter_map(|c| {
                let h = self.history.get(&c.id)?;
                Some((c, h, h.summary()?))
            })
            .collect();
        // Running first, then whatever peaked highest.
        rows.sort_by(|a, b| {
            (b.0.state == CState::Running)
                .cmp(&(a.0.state == CState::Running))
                .then(b.2.cpu_max.total_cmp(&a.2.cpu_max))
        });

        let stat = |label: &'static str, value: String| {
            v_flex()
                .flex_none()
                .w(px(86.))
                .child(div().text_size(px(11.)).text_color(p.faint).child(label))
                .child(div().font_weight(FontWeight::MEDIUM).child(value))
        };

        let cards: Vec<AnyElement> = rows
            .into_iter()
            .map(|(c, h, sum)| {
                let now_cpu = self.stats.get(&c.id).map(|s| s.cpu);
                // The chart spans the history there is (at least two minutes), up to
                // the full window, so a short history is not squeezed into a corner.
                let span = h.samples.front().map_or(WINDOW_SECS, |first| {
                    (t_now - first.t).clamp(120., WINDOW_SECS)
                });
                let points: Vec<(f32, f32)> = h
                    .samples
                    .iter()
                    .map(|s| (((s.t - (t_now - span)) / span) as f32, s.cpu as f32))
                    .collect();
                let marks: Vec<(f32, f32)> = h
                    .spikes
                    .iter()
                    .filter(|s| t_now - s.t <= span)
                    .map(|s| (((s.t - (t_now - span)) / span) as f32, s.peak as f32))
                    .collect();
                let top = (sum.cpu_max as f32).max(10.);
                let (line, mark) = (p.accent, p.amber);
                let chart = canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let (w, hgt) =
                            (f32::from(bounds.size.width), f32::from(bounds.size.height));
                        let at = |x: f32, cpu: f32| {
                            bounds.origin
                                + point(
                                    px(x.clamp(0., 1.) * w),
                                    px(hgt - 2. - (cpu / top) * (hgt - 6.)),
                                )
                        };
                        let mut path = PathBuilder::stroke(px(1.4));
                        for (ix, (x, cpu)) in points.iter().enumerate() {
                            if ix == 0 {
                                path.move_to(at(*x, *cpu));
                            } else {
                                path.line_to(at(*x, *cpu));
                            }
                        }
                        if points.len() > 1 {
                            if let Ok(path) = path.build() {
                                window.paint_path(path, line);
                            }
                        }
                        for (x, cpu) in &marks {
                            let c = at(*x, *cpu);
                            window.paint_quad(
                                fill(
                                    Bounds::new(c - point(px(3.), px(3.)), size(px(6.), px(6.))),
                                    mark,
                                )
                                .corner_radii(px(3.)),
                            );
                        }
                    },
                )
                .w_full()
                .h(px(48.));

                let recent: Vec<&Spike> = h.spikes.iter().rev().take(4).collect();
                card(&p)
                    .p(px(14.))
                    .gap(px(10.))
                    .child(
                        h_flex()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(state_color(c.state, &p)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(c.display_name().to_string()),
                            )
                            .child(stat(
                                "CPU NOW",
                                now_cpu.map_or("—".into(), |v| format!("{v:.1}%")),
                            ))
                            .child(stat("LOWEST", format!("{:.1}%", sum.cpu_min)))
                            .child(stat("AVERAGE", format!("{:.1}%", sum.cpu_avg)))
                            .child(stat("HIGHEST", format!("{:.1}%", sum.cpu_max)))
                            .child(
                                stat(
                                    "MEMORY",
                                    format!(
                                        "{} – {}",
                                        crate::util::bytes(sum.mem_min as i64),
                                        crate::util::bytes(sum.mem_max as i64)
                                    ),
                                )
                                .w(px(150.)),
                            )
                            .child(stat("SPIKES", h.spikes.len().to_string()).w(px(54.))),
                    )
                    .child(chart)
                    .when(!recent.is_empty(), |d| {
                        d.child(v_flex().gap(px(6.)).children(recent.into_iter().map(|s| {
                            h_flex()
                                .items_start()
                                .gap(px(10.))
                                .text_size(px(12.))
                                .child(div().flex_none().pt(px(2.)).child(icon(
                                    IconName::Zap,
                                    12.,
                                    p.amber,
                                )))
                                .child(div().flex_none().w(px(150.)).text_color(p.muted).child(
                                    format!(
                                        "{} · {:.0}% (usually {:.1}%)",
                                        since(s.t),
                                        s.peak,
                                        s.usual
                                    ),
                                ))
                                .child(v_flex().flex_1().min_w_0().gap(px(2.)).map(
                                    |d| match &s.why {
                                        None => d.child(
                                            div().text_color(p.faint).child("Looking into it…"),
                                        ),
                                        Some(why) => d.children(
                                            why.iter().map(|line| div().child(line.clone())),
                                        ),
                                    },
                                ))
                        })))
                    })
                    .into_any_element()
            })
            .collect();

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(50.))
                    .px(px(20.))
                    .text_size(px(12.))
                    .text_color(p.faint)
                    .child(
                        "CPU and memory over the last 15 minutes while Portreeve has been open. \
                         Amber dots are spikes, listed with what coincided with them.",
                    ),
            )
            .map(|d| {
                if !self.cfg.general.live_stats {
                    d.child(empty_state(
                        &p,
                        IconName::Activity,
                        "Live stats are off",
                        "Turn on live stats in Settings to record activity.",
                    ))
                } else if cards.is_empty() {
                    d.child(empty_state(
                        &p,
                        IconName::Activity,
                        "Nothing recorded yet",
                        "Readings appear here once a container is running.",
                    ))
                } else {
                    d.child(
                        v_flex()
                            .id("activity")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(20.))
                            .pb(px(20.))
                            .gap(px(12.))
                            .children(cards),
                    )
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{History, busiest, explain, parse_time};
    use crate::engine::StatSample;

    fn sample(cpu: f64) -> StatSample {
        StatSample {
            cpu,
            mem: 100,
            mem_limit: 0,
            rx: 0,
            tx: 0,
        }
    }

    #[test]
    fn reads_docker_timestamps() {
        assert_eq!(parse_time("1970-01-02T00:00:00Z"), Some(86400.));
        assert_eq!(parse_time("2026-12-10T11:11:22.5Z"), Some(1796901082.5));
        // The same instant written with an offset.
        assert_eq!(
            parse_time("2026-12-10T12:11:22.5+01:00"),
            Some(1796901082.5)
        );
        assert_eq!(parse_time("nonsense"), None);
    }

    #[test]
    fn finds_spikes_and_extremes() {
        let mut h = History::default();
        for i in 0..20 {
            assert_eq!(h.push(i as f64, &sample(1.0)), None);
        }
        // A jump well above the usual 1% starts a spike, once.
        assert_eq!(h.push(20., &sample(40.)), Some(20.));
        assert_eq!(h.push(21., &sample(55.)), None);
        assert_eq!(h.push(22., &sample(1.)), None);
        assert_eq!(h.spikes.len(), 1);
        assert_eq!(h.spikes[0].peak, 55.);
        let sum = h.summary().unwrap();
        assert_eq!((sum.cpu_min, sum.cpu_max), (1., 55.));
        // A steadily busy container is not spiking.
        let mut busy = History::default();
        for i in 0..30 {
            assert_eq!(busy.push(i as f64, &sample(60.)), None);
        }
    }

    #[test]
    fn blames_a_health_check_that_ran_at_the_time() {
        let inspect = serde_json::json!({
            "Config": { "Healthcheck": { "Test": ["CMD", "pg_isready"], "Interval": 30_000_000_000u64 } },
            "State": {
                "StartedAt": "2026-12-10T10:00:00Z",
                "Health": { "Log": [{ "Start": "2026-12-10T11:11:22Z", "End": "2026-12-10T11:11:23Z" }] }
            }
        });
        let at = parse_time("2026-12-10T11:11:23Z").unwrap();
        let why = explain(at, (0, 0), &inspect, None);
        assert!(
            why[0].contains("health check")
                && why[0].contains("pg_isready")
                && why[0].contains("every 30s"),
            "{why:?}"
        );
        // Ten minutes later nothing coincides.
        let why = explain(at + 600., (0, 0), &inspect, None);
        assert!(why[0].contains("background work"), "{why:?}");
    }

    #[test]
    fn picks_the_busiest_process() {
        let titles: Vec<String> = ["USER", "PID", "%CPU", "COMMAND"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let rows = vec![
            vec![
                "root".to_string(),
                "1".to_string(),
                "0.3".to_string(),
                "postgres".to_string(),
            ],
            vec![
                "root".to_string(),
                "9".to_string(),
                "42.0".to_string(),
                "bun -e fetch".to_string(),
            ],
        ];
        assert_eq!(
            busiest(&titles, &rows),
            Some(("bun -e fetch".to_string(), 42.0))
        );
    }
}
