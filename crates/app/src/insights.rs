//! Small, user-requested readings. Painting the bar never starts a network request.
mod fetch;
mod forecast;

use crate::{desktop::Desktop, settings::Settings};
use fetch::{Activity, Weather};
use glass_ui::view::{Rect, View};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Instant,
};

type Reading<T> = Result<T, &'static str>;

struct Job<T> {
    cancelled: Arc<AtomicBool>,
    handle: JoinHandle<Reading<T>>,
}

impl<T> Drop for Source<T> {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.cancelled.store(true, Ordering::Release);
        }
    }
}

struct Source<T> {
    key: String,
    job: Option<Job<T>>,
    reading: Option<(Instant, T)>,
    error: Option<&'static str>,
}

impl<T> Default for Source<T> {
    fn default() -> Self {
        Self {
            key: String::new(),
            job: None,
            reading: None,
            error: None,
        }
    }
}

impl<T: Send + 'static> Source<T> {
    fn start(&mut self, key: &str, fetch: fn(&str, &AtomicBool) -> Reading<T>) -> Reading<()> {
        if key.is_empty() {
            return Err("Enter a location or public username before refreshing.");
        }
        if self.key != key {
            *self = Self::default();
            self.key.push_str(key);
        }
        if self.job.is_some() {
            return Ok(());
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let name = self.key.clone();
        let handle = thread::Builder::new()
            .name("Glass public data".into())
            .spawn(move || fetch(&name, &stop))
            .map_err(|_| "Could not start the refresh.")?;
        self.job = Some(Job { cancelled, handle });
        self.error = None;
        Ok(())
    }

    fn poll(&mut self, key: &str, visible: bool) -> bool {
        if self.key.is_empty() {
            return false;
        }
        if !visible || self.key != key {
            *self = Self::default();
            return true;
        }
        if !self
            .job
            .as_ref()
            .is_some_and(|job| job.handle.is_finished())
        {
            return false;
        }
        let Some(Job { handle, .. }) = self.job.take() else {
            return false;
        };
        match handle
            .join()
            .unwrap_or(Err("The update stopped. Try again."))
        {
            Ok(data) => self.reading = Some((Instant::now(), data)),
            Err(message) => self.error = Some(message),
        }
        true
    }

    fn status(&self) -> String {
        if self.job.is_some() {
            return "Updating…".into();
        }
        if let Some(error) = self.error {
            return error.into();
        }
        match &self.reading {
            Some((at, _)) if at.elapsed().as_secs() < 60 => "Updated just now".into(),
            Some((at, _)) => format!("Updated {} min ago", at.elapsed().as_secs() / 60),
            None => "Updates only when you choose Refresh".into(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Insights {
    weather: Source<Weather>,
    github: Source<Activity>,
}

impl Insights {
    pub fn weather_height(&self, width: f32) -> f32 {
        186. + self
            .weather
            .reading
            .as_ref()
            .map_or(0., |(_, w)| w.outlook.height(width))
    }

    pub fn select_forecast(&mut self, arg: &str) {
        if let Some((_, weather)) = &mut self.weather.reading {
            weather.outlook.select(arg);
        }
    }

    pub fn refresh(&mut self, cfg: &Settings, id: &str) -> Reading<()> {
        match id {
            "weather" if cfg.text("themeCity").trim().is_empty() => {
                Err("Enter your town under Settings → Weather.")
            }
            "github" if cfg.text("githubUser").trim().is_empty() => {
                Err("Enter a GitHub username under Settings → Accounts.")
            }
            "weather" => self
                .weather
                .start(cfg.text("themeCity").trim(), fetch::weather),
            "github" => self
                .github
                .start(cfg.text("githubUser").trim(), fetch::github),
            _ => Err("Unknown source."),
        }
    }

    // Only explicit refresh starts these jobs. Temporary hiding must not discard the result.
    pub fn poll(&mut self, cfg: &Settings, panel: &str) -> bool {
        let weather = !self.weather.key.is_empty()
            && self.weather.poll(
                cfg.text("themeCity").trim(),
                panel == "widget:weather" || cfg.pill_active("weather"),
            );
        let github = !self.github.key.is_empty()
            && self.github.poll(
                cfg.text("githubUser").trim(),
                panel == "widget:github" || cfg.pill_active("github"),
            );
        weather || github
    }
}

const BOLT: char = '\u{e945}';
fn degrees(cfg: &Settings, c: f32) -> (f32, char) {
    if cfg.text("temp") == "°F" {
        (c.mul_add(1.8, 32.), 'F')
    } else {
        (c, 'C')
    }
}

fn temperature(cfg: &Settings, weather: &Weather) -> String {
    let (value, unit) = degrees(cfg, weather.temperature);
    format!("{value:.0}°{unit}")
}

fn quota(cfg: &Settings, used: u8) -> u8 {
    if cfg.text("aiNumber") == "Used" {
        used
    } else {
        100_u8.saturating_sub(used)
    }
}

pub fn pill_width(cfg: &Settings, id: &str) -> f32 {
    let text = match id {
        "weather" => "−100°C",
        "github" => "GitHub",
        _ => "100% used",
    };
    23. + glass_platform::text_width(text, 13., false).ceil() + 2. * cfg.number("padding") as f32
}

pub(crate) fn weather_label(d: &Desktop) -> String {
    d.insights
        .weather
        .reading
        .as_ref()
        .map_or_else(|| "Weather".into(), |(_, w)| temperature(&d.cfg, w))
}

pub fn pill(d: &Desktop, v: &mut View, r: Rect, id: &str, scale: f32) {
    let cfg = &d.cfg;
    let (glyph, label) = match id {
        "weather" => ('\u{e753}', weather_label(d)),
        "github" => ('\u{e71b}', "GitHub".into()),
        _ => {
            let limits = d.chatgpt.limits();
            if cfg.text("aiDetail") == "Rings" && limits.iter().any(Option::is_some) {
                let size = (r.height - 4. * scale).clamp(1., 24. * scale);
                for (i, value) in limits.into_iter().enumerate() {
                    let rect = r.at(
                        r.width * 0.5 - size + i as f32 * (size + 6. * scale) - 3. * scale,
                        (r.height - size) * 0.5,
                        size,
                        size,
                    );
                    if let Some(used) = value {
                        v.ring(rect, f32::from(quota(cfg, used)) / 100., BOLT);
                    } else {
                        v.center(rect, "—", 13. * scale, v.dim, false);
                    }
                }
                return;
            }
            (
                BOLT,
                limits.into_iter().flatten().next().map_or_else(
                    || "Codex".into(),
                    |n| format!("{}% {}", quota(cfg, n), cfg.text("aiNumber").to_lowercase()),
                ),
            )
        }
    };
    if crate::bar::themes::on_side(cfg, id) {
        v.icon(r.at(0., 9., r.width, 20.), glyph, 16., v.ink);
        v.center(r.at(3., 32., r.width - 6., 17.), label, 10.5, v.ink, true);
        return;
    }
    let pad = cfg.number("padding") as f32 * scale;
    v.icon(
        r.at(pad, 0., 16. * scale, r.height),
        glyph,
        16. * scale,
        v.ink,
    );
    v.center(
        r.at(
            pad + 23. * scale,
            0.,
            r.width - 2. * pad - 23. * scale,
            r.height,
        ),
        label,
        13. * scale,
        v.ink,
        true,
    );
}

pub fn details(d: &Desktop, v: &mut View, area: Rect, id: &str) {
    let w = area.width;
    let line = |v: &mut View, y: f32, text: &str, strong: bool| {
        v.text(
            area.at(0., y, w, 22.),
            text,
            if strong { 14. } else { 12. },
            if strong { v.ink } else { v.dim },
            strong,
        );
    };
    let cfg = &d.cfg;
    let status = match id {
        "weather" => {
            let source = &d.insights.weather;
            if let Some((_, data)) = &source.reading {
                line(v, 0., &format!("{}, {}", data.name, data.country), true);
                line(
                    v,
                    24.,
                    &format!("{} · {}", temperature(cfg, data), data.condition),
                    true,
                );
                line(v, 48., &format!("Wind {:.0} km/h", data.wind), false);
                data.outlook
                    .draw(v, area.at(0., 76., w, data.outlook.height(w)), cfg);
            } else {
                line(v, 0., "Seven-day forecast", true);
                line(v, 24., "Set a town in Settings. Refresh", false);
                line(v, 46., "shares it with Open-Meteo.", false);
            }
            line(v, area.height - 96., "Open-Meteo · GeoNames", false);
            source.status()
        }
        "github" => {
            let source = &d.insights.github;
            if let Some((_, data)) = &source.reading {
                line(
                    v,
                    0.,
                    &format!("{} public events returned", data.count),
                    true,
                );
                line(v, 24., &format!("{}  {}", data.event, data.repo), false);
                line(v, 46., &data.time, false);
                let step = (w + 3.) / 18.;
                for (i, count) in data.days.iter().enumerate() {
                    let cell = area.at(
                        (i / 7) as f32 * step,
                        74. + (i % 7) as f32 * step,
                        step - 3.,
                        step - 3.,
                    );
                    if *count == 0 {
                        v.rect(cell, 2., v.ink, 0.07);
                    } else {
                        v.rect(cell, 2., 0x49b97c, 0.4 + 0.12 * f32::from((*count).min(5)));
                    }
                }
                line(
                    v,
                    78. + 7. * step,
                    "Last 100 public events · UTC days",
                    false,
                );
            } else {
                line(v, 0., "GitHub public activity", true);
                line(v, 32., "Enter a username in settings. Refresh sends", false);
                line(v, 54., "that name to GitHub for public events.", false);
            }
            source.status()
        }
        "ai" => {
            line(v, 0., "Codex usage", true);
            for (i, limit) in d.chatgpt.limits().into_iter().enumerate() {
                let name = ["Primary", "Secondary"][i];
                let value = limit.map_or_else(
                    || "Unavailable".into(),
                    |used| {
                        format!(
                            "{}% {}",
                            quota(cfg, used),
                            cfg.text("aiNumber").to_lowercase()
                        )
                    },
                );
                line(v, 28. + 26. * i as f32, &format!("{name} · {value}"), false);
            }
            if d.codex_running {
                v.button(
                    area.at(0., area.height - 34., w, 34.),
                    "Open usage details",
                    "usageDetails",
                    false,
                );
            } else {
                line(v, 86., "Open Codex to load usage.", false);
            }
            return;
        }
        _ => return,
    };
    line(v, area.height - 63., &status, false);
    v.button(
        area.at(0., area.height - 34., w * 0.48, 34.),
        "Settings",
        if id == "weather" {
            "settings:Weather"
        } else {
            "settings:Accounts"
        },
        false,
    );
    v.button(
        area.at(w * 0.52, area.height - 34., w * 0.48, 34.),
        "Refresh",
        format!("refreshPublic:{id}"),
        true,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_start_off_and_discard_stale_responses() {
        let mut source = Source::default();
        assert!(source.start("", |_, _| Ok(1)).is_err());
        assert!(source.reading.is_none() && source.job.is_none());
        source.start("one", |_, _| Ok(1)).unwrap();
        assert!(source.poll("two", true));
        assert!(source.reading.is_none() && source.job.is_none());
        source.start("two", |_, _| Ok(2)).unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while !source.poll("two", true) {
            assert!(
                Instant::now() < deadline,
                "synthetic reading did not finish"
            );
            std::thread::yield_now();
        }
        assert_eq!(source.reading.as_ref().unwrap().1, 2);
        assert!(source.poll("two", false));
        assert!(source.reading.is_none());
    }

    #[test]
    fn units_and_quota_choices_use_observations() {
        let mut cfg = Settings::default();
        let weather = Weather {
            name: "".into(),
            country: "".into(),
            temperature: 10.,
            wind: 0.,
            condition: "",
            outlook: Default::default(),
        };
        assert_eq!(temperature(&cfg, &weather), "10°C");
        cfg.set_text("temp", "°F");
        assert_eq!(temperature(&cfg, &weather), "50°F");
        assert_eq!(quota(&cfg, 32), 68);
        cfg.set_text("aiNumber", "Used");
        assert_eq!(quota(&cfg, 32), 32);
    }
}
