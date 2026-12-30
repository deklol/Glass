//! Read the forecast in the chosen town's local time. No machine clock or
//! fixed 24-row offset is needed to join a partial hourly series to a date.
use super::{degrees, fetch::condition};
use crate::{
    settings::Settings,
    widgets::calendar::{DAYS, Date},
};
use glass_ui::view::{Rect, View};
use serde_json::Value;

const WEEK: usize = 7;
const PAGE: usize = 6;
const CARD_STEP: f32 = 74.;
const ROW: f32 = 26.;

fn hour_height(width: f32) -> f32 {
    if width < 280. { ROW + 22. } else { ROW }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Outlook {
    days: Vec<Day>,
    selected: usize,
    page: usize,
}

#[derive(Clone, Debug)]
struct Day {
    date: Date,
    high: Option<f32>,
    low: Option<f32>,
    condition: &'static str,
    precipitation: Option<u8>,
    uv: Option<f32>,
    sunrise: Option<u16>,
    sunset: Option<u16>,
    hours: Vec<Hour>,
    opening_page: usize,
}

#[derive(Clone, Debug)]
struct Hour {
    minute: u16,
    temperature: Option<f32>,
    condition: &'static str,
    precipitation: Option<u8>,
}

fn local_time(value: &str) -> Option<(Date, u16)> {
    let (date, time) = value.split_once('T')?;
    let (hour, minute) = time.split_once(':')?;
    let (hour, minute) = (hour.parse::<u16>().ok()?, minute.parse::<u16>().ok()?);
    if hour >= 24 || minute >= 60 {
        return None;
    }
    Some((Date::parse(date)?, hour * 60 + minute))
}

fn temperature(value: &Value) -> Option<f32> {
    value
        .as_f64()
        .filter(|v| (-110.0..=70.0).contains(v))
        .map(|v| v as f32)
}

fn description(value: &Value) -> &'static str {
    value
        .as_u64()
        .and_then(|v| u8::try_from(v).ok())
        .and_then(condition)
        .unwrap_or("—")
}

fn chance(value: &Value) -> Option<u8> {
    value
        .as_f64()
        .filter(|v| (0.0..=100.0).contains(v))
        .map(|v| v.round() as u8)
}

fn from_column(values: &Value) -> impl Iterator<Item = (usize, &str)> {
    values["time"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, value)| Some((i, value.as_str()?)))
}

impl Outlook {
    pub(super) fn read(daily: &Value, hourly: &Value, current: Option<&str>) -> Self {
        let mut outlook = Self::default();
        for (i, key) in from_column(daily).take(WEEK) {
            let Some(date) = Date::parse(key) else {
                continue;
            };
            if outlook.days.iter().any(|d| d.date == date) {
                continue;
            }
            let solar = |field: &str| {
                let (day, time) = local_time(daily[field][i].as_str()?)?;
                (day == date).then_some(time)
            };
            let high = temperature(&daily["temperature_2m_max"][i]);
            let low = temperature(&daily["temperature_2m_min"][i]);
            if high.zip(low).is_some_and(|(h, l)| h < l) {
                continue;
            }
            outlook.days.push(Day {
                date,
                high,
                low,
                condition: description(&daily["weather_code"][i]),
                precipitation: chance(&daily["precipitation_probability_max"][i]),
                uv: daily["uv_index_max"][i]
                    .as_f64()
                    .filter(|u| (0.0..=50.0).contains(u))
                    .map(|u| u as f32),
                sunrise: solar("sunrise"),
                sunset: solar("sunset"),
                hours: Vec::with_capacity(24),
                opening_page: 0,
            });
        }
        let now = current.and_then(local_time);
        for (i, key) in from_column(hourly).take(WEEK * 25) {
            let Some((date, minute)) = local_time(key) else {
                continue;
            };
            let Some(day) = outlook.days.iter_mut().find(|day| day.date == date) else {
                continue;
            };
            if day.hours.last().is_some_and(|last| last.minute > minute) {
                continue;
            }
            if now.is_some_and(|(today, t)| today == date && minute <= t) {
                day.opening_page = day.hours.len() / PAGE;
            }
            day.hours.push(Hour {
                minute,
                temperature: temperature(&hourly["temperature_2m"][i]),
                condition: description(&hourly["weather_code"][i]),
                precipitation: chance(&hourly["precipitation_probability"][i]),
            });
        }
        if let Some((today, _)) = now
            && let Some(i) = outlook.days.iter().position(|day| day.date == today)
        {
            outlook.selected = i;
            outlook.page = outlook.days[i].opening_page;
        }
        outlook
    }

    pub(super) fn select(&mut self, arg: &str) {
        let (key, page) = arg
            .split_once(':')
            .map_or((arg, None), |(date, n)| (date, Some(n)));
        let Some(date) = Date::parse(key) else { return };
        let Some(index) = self.days.iter().position(|d| d.date == date) else {
            return;
        };
        let day = &self.days[index];
        self.page = if let Some(n) = page {
            let Ok(n) = n.parse::<usize>() else { return };
            if n >= day.hours.len().div_ceil(PAGE) {
                return;
            }
            n
        } else {
            day.opening_page
        };
        self.selected = index;
    }

    fn columns(&self, width: f32) -> usize {
        let count = self.days.len().max(1);
        let fit = (width / 42.).floor().max(1.) as usize;
        count.div_ceil(count.div_ceil(fit))
    }

    pub(super) fn height(&self, width: f32) -> f32 {
        let Some(day) = self.days.get(self.selected) else {
            return 0.;
        };
        self.days.len().div_ceil(self.columns(width)) as f32 * CARD_STEP
            + 124.
            + hour_height(width) * day.hours.len().clamp(1, PAGE) as f32
    }

    pub(super) fn draw(&self, v: &mut View, area: Rect, cfg: &Settings) {
        let Some(day) = self.days.get(self.selected) else {
            return;
        };
        let w = area.width;
        let cols = self.columns(w);
        let step = (w + 4.) / cols as f32;
        for (i, entry) in self.days.iter().enumerate() {
            let slot = area.at(
                (i % cols) as f32 * step,
                (i / cols) as f32 * CARD_STEP,
                step - 4.,
                CARD_STEP - 6.,
            );
            entry.tab(v, slot, cfg, i == self.selected);
        }
        let y = self.days.len().div_ceil(cols) as f32 * CARD_STEP;
        v.text(area.at(0., y, 56., 22.), day.date.short(), 14., v.ink, true);
        v.text(
            area.at(56., y, w - 56., 22.),
            day.condition,
            12.,
            v.ink,
            false,
        );
        let uv = day.uv.map_or_else(|| "—".to_owned(), |u| format!("{u:.1}"));
        let left = w * 0.56;
        for (i, (a, b)) in [
            (
                format!("Precip. {}", percent(day.precipitation)),
                format!("UV max {uv}"),
            ),
            (
                format!("Sunrise {}", clock(day.sunrise)),
                format!("Sunset {}", clock(day.sunset)),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let top = y + 25. + i as f32 * 25.;
            v.text(area.at(0., top, left, 24.), a, 12., v.ink, false);
            v.text(area.at(left, top, w - left, 24.), b, 12., v.ink, false);
        }
        let head = area.at(0., y + 80., w, 34.);
        v.text(
            head.at(0., 0., w - 76., 34.),
            if w < 220. {
                "Local hours"
            } else {
                "Hourly · local time"
            },
            13.,
            v.ink,
            true,
        );
        for (next, glyph, label, x) in [
            (
                self.page.checked_sub(1),
                '\u{e76b}',
                "Previous hours",
                w - 72.,
            ),
            (Some(self.page + 1), '\u{e76c}', "Next hours", w - 34.),
        ] {
            let Some(page) = next.filter(|p| *p < day.hours.len().div_ceil(PAGE)) else {
                continue;
            };
            let action = format!("forecast:{}:{page}", day.date.key());
            if v.collect_access {
                v.labels.insert(action.clone(), label.into());
            }
            v.tool(head.at(x, 0., 34., 34.), glyph, action);
        }
        let row = head.at(0., 38., w, hour_height(w));
        if day.hours.is_empty() {
            v.text(row, "Hourly data unavailable", 12., v.dim, false);
        }
        for (index, hour) in day
            .hours
            .iter()
            .skip(self.page * PAGE)
            .take(PAGE)
            .enumerate()
        {
            let r = row.at(0., index as f32 * row.height, w, row.height);
            if index % 2 == 0 {
                v.rect(r, 6., v.ink, 0.045);
            }
            v.center(
                r.at(0., 0., 46., ROW),
                clock(Some(hour.minute)),
                12.,
                v.dim,
                false,
            );
            let detail = if row.height > ROW {
                r.at(6., ROW, w - 12., row.height - ROW)
            } else {
                r.at(51., 0., w - 139., ROW)
            };
            v.text(detail, hour.condition, 12., v.ink, false);
            v.center(
                r.at(w - 86., 0., 42., ROW),
                temp(cfg, hour.temperature),
                12.,
                v.ink,
                true,
            );
            v.center(
                r.at(w - 44., 0., 44., ROW),
                percent(hour.precipitation),
                12.,
                v.accent_text(),
                false,
            );
        }
    }
}

fn temp(cfg: &Settings, value: Option<f32>) -> String {
    value.map_or_else(|| "—".into(), |c| format!("{:.0}°", degrees(cfg, c).0))
}

fn clock(minute: Option<u16>) -> String {
    minute.map_or_else(|| "—".into(), |m| format!("{:02}:{:02}", m / 60, m % 60))
}

fn percent(value: Option<u8>) -> String {
    value.map_or_else(|| "—".into(), |p| format!("{p}%"))
}

impl Day {
    fn tab(&self, v: &mut View, r: Rect, cfg: &Settings, selected: bool) {
        let key = format!("forecast:{}", self.date.key());
        let name = DAYS[self.date.weekday()];
        let hi = temp(cfg, self.high);
        let lo = temp(cfg, self.low);
        if v.collect_access {
            v.checked.insert(key.clone(), selected);
            v.labels.insert(
                key.clone(),
                format!(
                    "{name} {}, {}, high {hi}, low {lo}",
                    self.date.short(),
                    self.condition
                ),
            );
        }
        v.rect(r, 10., v.ink, 0.04);
        let face = v.button_face(r, &key, selected);
        v.center(
            face.at(0., 2., face.width, 20.),
            &name[..3],
            12.,
            v.ink,
            true,
        );
        v.center(face.at(0., 23., face.width, 20.), hi, 12., v.ink, true);
        v.center(face.at(0., 43., face.width, 20.), lo, 12., v.dim, false);
        if selected {
            v.rect(
                face.at(face.width * 0.3, face.height - 3., face.width * 0.4, 2.),
                1.,
                v.accent,
                1.,
            );
        }
        v.button_hit(r, key, 10.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn week() -> Outlook {
        let start = Date::parse("2028-02-28").unwrap();
        let dates: Vec<_> = (0..7).map(|n| start.add_days(n).unwrap().key()).collect();
        let times: Vec<_> = dates
            .iter()
            .flat_map(|date| (0..24).map(move |h| format!("{date}T{h:02}:00")))
            .collect();
        Outlook::read(
            &json!({"time": dates, "temperature_2m_max": vec![20;7], "temperature_2m_min":vec![10;7]}),
            &json!({"time": times, "temperature_2m": vec![10;168],"weather_code": vec![61;168],"precipitation_probability":vec![75;168]}),
            Some("2028-02-28T17:45"),
        )
    }

    #[test]
    fn hourly_pages_use_the_selected_town_and_do_not_cross_midnight() {
        let mut forecast = week();
        assert_eq!((forecast.selected, forecast.page), (0, 2));
        assert!(forecast.days.iter().all(|d| d.hours.len() == 24));
        forecast.select("2028-02-29");
        assert_eq!((forecast.selected, forecast.page), (1, 0));
        forecast.select("2028-02-29:3");
        for invalid in [
            "2028-02-30",
            "2028-02-28:-1",
            "2028-02-28:4",
            "2028-03-05:1:2",
            "2028-03-06",
        ] {
            forecast.select(invalid);
        }
        assert_eq!((forecast.selected, forecast.page), (1, 3));
        let hour = &forecast.days[1].hours[23];
        assert_eq!(clock(Some(hour.minute)), "23:00");
        assert_eq!(hour.condition, "Light rain");
        assert_eq!(hour.precipitation, Some(75));
        let mut cfg = Settings::default();
        cfg.set_text("temp", "°F");
        assert_eq!(temp(&cfg, hour.temperature), "50°");
        forecast.select("2028-02-28");
        assert_eq!(forecast.page, 2);
    }

    #[test]
    fn gaps_keep_their_timestamps_and_missing_values_never_become_clear_skies() {
        let forecast = Outlook::read(
            &json!({"time":["2028-03-26","2028-03-27"],"weather_code":[42],"uv_index_max":[3.5],
                "precipitation_probability_max":[101],"sunrise":[null],"sunset":["2028-03-26T18:38"]}),
            &json!({"time":["2028-03-26T00:00","2028-03-26T02:00","2028-03-26T24:00","2028-03-27T00:00"],
                "temperature_2m":[null,9,12,100],"precipitation_probability":[0,null,99,11]}),
            None,
        );
        let day = &forecast.days[0];
        assert_eq!(day.hours.len(), 2);
        assert_eq!(
            (day.condition, day.precipitation, day.uv),
            ("—", None, Some(3.5))
        );
        assert_eq!(clock(day.sunrise), "—");
        assert_eq!(clock(day.sunset), "18:38");
        assert_eq!(day.hours[0].precipitation, Some(0));
        assert_eq!(day.hours[1].minute, 120);
        assert_eq!(day.hours[1].temperature, Some(9.));
        assert_eq!(forecast.days[1].hours[0].temperature, None);
        assert_eq!(forecast.days[1].hours[0].precipitation, Some(11));
    }

    #[test]
    fn day_cards_and_hour_navigation_remain_independent_and_accessible_at_narrow_widths() {
        let outlook = week();
        for w in [184., 244., 306., 344.] {
            let h = outlook.height(w);
            let mut v = View::new(w, h, (-1., -1.), false);
            v.collect_access = true;
            let area = Rect::new(0., 0., w, h);
            v.layer("widget:weather", area);
            outlook.draw(&mut v, area, &Settings::default());
            assert_eq!(v.hits.len(), 9);
            assert_eq!(v.checked.values().filter(|&&on| on).count(), 1);
            let mut labels: Vec<Rect> = Vec::new();
            for draw in &v.layers[0].items {
                if matches!(&draw.paint, glass_ui::view::Paint::Text { .. }) {
                    let r = draw.rect;
                    assert!(
                        r.x >= 0. && r.y >= 0. && r.x + r.width <= w + 0.01 && r.y + r.height <= h
                    );
                    assert!(labels.iter().all(|other| {
                        let overlap = r.intersection(*other);
                        overlap.width <= 0.01 || overlap.height <= 0.01
                    }));
                    labels.push(r);
                }
            }
            assert!(labels.len() >= 7 * 3 + 6 * 4);
            for (index, hit) in v.hits.iter().enumerate() {
                assert!(v.labels.contains_key(&hit.action));
                let r = hit.rect;
                assert!(r.width >= 34. && r.height >= 34.);
                assert!(r.x >= 0. && r.y >= 0. && r.x + r.width <= w + 0.01 && r.y + r.height <= h);
                for other in &v.hits[..index] {
                    let intersection = r.intersection(other.rect);
                    assert!(intersection.width <= 0. || intersection.height <= 0.);
                }
            }
        }
    }
}
