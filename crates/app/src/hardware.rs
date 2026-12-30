//! Hardware readings stay in memory. Preserve real sample times and gaps.
use glass_platform::hardware::Reading;
use glass_ui::view::{Rect, View};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const HISTORY: Duration = Duration::from_secs(120);
const LIMIT: usize = 121;
const LABELS: [&str; 5] = [
    "CPU utilisation",
    "CPU temperature",
    "GPU utilisation",
    "GPU temperature",
    "Dedicated VRAM",
];

#[derive(Default)]
pub struct Monitor {
    samples: VecDeque<(Instant, [Option<f32>; 5])>,
    adapter_id: Option<u64>,
    capacity: Option<u64>,
    expanded: Option<usize>,
}

impl Monitor {
    pub fn clear(&mut self) {
        self.samples.clear();
        self.adapter_id = None;
        self.capacity = None;
    }

    pub fn push(&mut self, now: Instant, cpu: Option<f32>, reading: Reading) {
        if self.samples.back().is_some_and(|(last, _)| now <= *last) {
            return;
        }
        if self.adapter_id != reading.adapter_id || self.capacity != reading.vram_total {
            self.samples.clear();
        }
        self.adapter_id = reading.adapter_id;
        self.capacity = reading.vram_total.filter(|&n| n > 0);
        while self.samples.len() >= LIMIT
            || self
                .samples
                .front()
                .is_some_and(|(at, _)| now.duration_since(*at) > HISTORY)
        {
            self.samples.pop_front();
        }
        let memory = reading.vram_used.map(gib);
        self.samples.push_back((
            now,
            [
                cpu,
                reading.cpu_c,
                reading.gpu_percent,
                reading.gpu_c,
                memory,
            ],
        ));
    }

    pub fn expand(&mut self, index: usize) -> f32 {
        if index < LABELS.len() {
            self.expanded = (self.expanded != Some(index)).then_some(index);
        }
        self.expanded.map_or(0., |row| row as f32 * 54.)
    }

    fn latest(&self, index: usize) -> Option<f32> {
        self.samples.back().and_then(|(at, data)| {
            if at.elapsed() > Duration::from_secs(5) {
                None
            } else {
                data[index]
            }
        })
    }

    fn value(&self, index: usize) -> String {
        let Some(value) = self.latest(index) else {
            return "—".into();
        };
        match index {
            0 | 2 => format!("{value:.0}%"),
            1 | 3 => format!("{value:.0} °C"),
            _ => match self.capacity {
                Some(bytes) => format!("{value:.1} / {:.1} GiB", gib(bytes)),
                None => format!("{value:.1} GiB"),
            },
        }
    }

    fn pill_label(&self) -> String {
        format!("GPU {}  ·  {}", self.value(2), self.value(3))
    }

    pub fn pill_width(&self, inset: f32) -> f32 {
        2. * inset + 23. + glass_platform::text_width("GPU 100%  ·  100 °C", 12., true).ceil()
    }

    pub fn pill(&self, v: &mut View, r: Rect, inset: f32) {
        if r.width < 80. {
            v.center(r.at(0., 7., r.width, 15.), "GPU", 11., v.dim, false);
            for (i, index) in [2, 3].into_iter().enumerate() {
                v.center(
                    r.at(0., 22. + i as f32 * 16., r.width, 16.),
                    self.value(index),
                    11.,
                    v.ink,
                    true,
                );
            }
            return;
        }
        v.icon(r.at(inset, 0., 16., r.height), '\u{e950}', 16., v.accent);
        v.center(
            r.at(inset + 23., 0., r.width - 2. * inset - 23., r.height),
            self.pill_label(),
            12.,
            v.ink,
            true,
        );
    }

    pub fn draw(&self, v: &mut View, r: Rect, scroll: f32, pinned: bool) -> f32 {
        let body = r.inset(16.);
        let w = body.width;
        crate::panels::task_manager_button(v, body.at(w - 184., 0., 32., 32.));
        v.text(
            body.at(2., 0., w - 190., 32.),
            if w < 360. {
                "Hardware"
            } else {
                "Hardware monitor"
            },
            18.,
            v.ink,
            true,
        );
        v.button(
            body.at(w - 146., 0., 106., 32.),
            if pinned { "Unpin" } else { "Pin to bar" },
            "toggle:island:hardware",
            pinned,
        );
        v.tool(body.at(w - 32., 0., 32., 32.), '\u{e711}', "close");
        let mut window = self
            .samples
            .front()
            .zip(self.samples.back())
            .map_or(0., |((start, _), (end, _))| {
                end.duration_since(*start).as_secs_f32()
            });
        window = window.ceil().clamp(15., HISTORY.as_secs_f32());
        v.text(
            body.at(3., 38., w - 6., 22.),
            format!("Last {window:.0} seconds  ·  Click a graph to expand"),
            12.,
            v.dim,
            false,
        );
        let panel = body.at(0., 68., w, (body.height - 68.).max(1.));
        let height = if self.expanded.is_some() {
            4. * 54. + 212.
        } else {
            5. * 84.
        };
        let limit = (height + 46. - panel.height).max(0.);
        let mut y = -scroll.clamp(0., limit);
        v.clip(Some(panel));
        for (i, name) in LABELS.iter().enumerate() {
            let expanded = self.expanded == Some(i);
            let step = if expanded {
                212.
            } else if self.expanded.is_some() {
                54.
            } else {
                84.
            };
            let card = panel.at(0., y, w, step - 6.);
            y += step;
            if card.intersection(panel).height <= 0. {
                continue;
            }
            v.rect(
                card,
                13.,
                if expanded { v.accent } else { v.ink },
                if v.over(card) || expanded {
                    0.12
                } else {
                    0.055
                },
            );
            v.text(card.at(12., 6., w - 165., 23.), *name, 13., v.ink, true);
            v.center(
                card.at(w - 151., 6., 116., 23.),
                self.value(i),
                13.,
                v.ink,
                true,
            );
            v.icon(
                card.at(w - 34., 6., 26., 23.),
                if expanded { '\u{e70e}' } else { '\u{e70d}' },
                12.,
                v.dim,
            );
            let plot = card.at(12., 34., w - 24., card.height - 42.);
            self.graph(v, plot, i, window);
            v.button_hit(card, format!("hardware:{i}"), 13.);
        }
        let note = if self.latest(1).is_none() {
            "CPU temperature needs a local sensor provider."
        } else {
            "Readings are held only while monitoring."
        };
        v.text(panel.at(2., y, w - 4., 20.), note, 12., v.dim, false);
        v.text(
            panel.at(2., y + 20., w - 4., 20.),
            "A dash means no current reading.",
            12.,
            v.dim,
            false,
        );
        v.clip(Some(r));
        limit
    }

    fn graph(&self, v: &mut View, rect: Rect, index: usize, window: f32) {
        let Some((latest, _)) = self.samples.back() else {
            return;
        };
        let ceiling = match index {
            0 | 2 => 100.,
            1 | 3 => 120.,
            _ => self.capacity.map_or(1., gib),
        };
        let ceiling = self
            .samples
            .iter()
            .filter_map(|(_, values)| values[index])
            .fold(ceiling, f32::max);
        let mut points = Vec::with_capacity(self.samples.len());
        let mut prior = None;
        for (at, data) in &self.samples {
            if prior.is_some_and(|last| at.duration_since(last) > Duration::from_secs(4)) {
                points.push(None);
            }
            let age = latest.duration_since(*at).as_secs_f32();
            points.push(
                data[index].map(|value| (1. - age / window, (value / ceiling).clamp(0., 1.))),
            );
            prior = Some(*at);
        }
        v.trace(rect, points);
    }
}

fn gib(bytes: u64) -> f32 {
    bytes as f32 / 1_073_741_824.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopping_monitoring_clears_graphs_and_capacity_before_any_new_sample() {
        let mut monitor = Monitor::default();
        monitor.push(
            Instant::now(),
            Some(35.),
            Reading {
                vram_total: Some(8 << 30),
                vram_used: Some(1 << 30),
                ..Default::default()
            },
        );
        monitor.clear();
        assert!(monitor.samples.is_empty());
        assert_eq!(monitor.capacity, None);
        assert_eq!(monitor.latest(0), None);
    }

    #[test]
    fn equal_capacity_adapter_changes_and_delayed_samples_do_not_mix_histories() {
        let mut monitor = Monitor::default();
        let reading = |id| Reading {
            adapter_id: Some(id),
            vram_total: Some(8 << 30),
            ..Reading::default()
        };
        let now = Instant::now();
        monitor.push(now, Some(12.), reading(1));
        monitor.push(now + Duration::from_secs(2), Some(34.), reading(2));
        monitor.push(now + Duration::from_secs(1), Some(56.), reading(1));
        assert_eq!(monitor.adapter_id, Some(2));
        assert_eq!(monitor.samples.len(), 1);
        assert_eq!(monitor.latest(0), Some(34.));
        monitor.clear();
        assert_eq!(monitor.adapter_id, None);
    }

    #[test]
    fn history_has_a_time_and_count_limit_and_never_fabricates_missing_data() {
        let mut monitor = Monitor::default();
        let start = Instant::now();
        for i in 0..180 {
            monitor.push(start + Duration::from_secs(i), Some(0.), Reading::default());
        }
        assert_eq!(monitor.samples.len(), LIMIT);
        assert_eq!(monitor.value(0), "0%");
        assert_eq!(monitor.value(1), "—");
        monitor.push(
            start + Duration::from_secs(301),
            None,
            Reading {
                vram_used: Some(1 << 30),
                vram_total: Some(8 << 30),
                ..Reading::default()
            },
        );
        assert_eq!(monitor.samples.len(), 1);
        assert_eq!(monitor.value(4), "1.0 / 8.0 GiB");
    }

    #[test]
    fn one_trace_per_sensor_keeps_missing_values_and_time_gaps() {
        let mut monitor = Monitor::default();
        let now = Instant::now();
        for (second, cpu) in [(0, Some(20.)), (1, None), (2, Some(15.)), (10, Some(80.))] {
            monitor.push(now + Duration::from_secs(second), cpu, Reading::default());
        }
        let mut v = View::new(200., 100., (0., 0.), false);
        monitor.graph(&mut v, Rect::new(0., 0., 200., 100.), 0, 10.);
        let items = &v.layers[0].items;
        assert_eq!(items.len(), 1);
        let glass_ui::view::Paint::Graph(points, _, false) = &items[0].paint else {
            panic!()
        };
        assert!(matches!(
            points.as_slice(),
            [Some(_), None, Some(_), None, Some(_)]
        ));
        assert_eq!(points[4], Some((1., 0.8)));
    }

    #[test]
    fn narrow_view_keeps_all_graphs_reachable_after_expansion() {
        let mut monitor = Monitor::default();
        let area = Rect::new(0., 0., 374., 390.);
        let mut v = View::new(area.width, area.height, (-1., -1.), false);
        v.layer("monitor", area);
        monitor.expand(0);
        let end = monitor.draw(&mut v, area, 0., false);
        let task_button = v.hits.iter().find(|h| h.action == "taskManager").unwrap();
        assert!(
            v.hits
                .iter()
                .filter(|h| h.action != "taskManager")
                .all(|h| {
                    let overlap = h.rect.intersection(task_button.rect);
                    overlap.width <= 0. || overlap.height <= 0.
                })
        );
        assert!(end > 0. && v.hits.iter().any(|h| h.action == "hardware:0"));
        v.hits.clear();
        monitor.draw(&mut v, area, end, false);
        assert!(v.hits.iter().any(|h| h.action == "hardware:4"));
        monitor.expand(0);
        assert_eq!(monitor.expanded, None);
    }
}
