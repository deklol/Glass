use super::{LocalTime, Rect, View, Widgets};

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub(crate) const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Date {
    pub(crate) year: i32,
    pub(crate) month: u32,
    pub(crate) day: u32,
}

impl Date {
    pub fn parse(value: &str) -> Option<Self> {
        let (year, rest) = value.split_once('-')?;
        let (month, day) = rest.split_once('-')?;
        Self::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?)
    }

    pub(crate) fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        let date = Self { year, month, day };
        ((1..=9999).contains(&year)
            && (1..=12).contains(&month)
            && (1..=date.length()).contains(&day))
        .then_some(date)
    }

    pub(crate) fn length(self) -> u32 {
        match self.month {
            2 if self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    pub(crate) fn month_name(self) -> &'static str {
        MONTHS[self.month as usize - 1]
    }

    /// Days since 1 January 1, a Monday.
    fn ordinal(self) -> i32 {
        let y = self.year - 1;
        let mut days = 365 * y + y / 4 - y / 100 + y / 400 + self.day as i32 - 1;
        for month in 1..self.month {
            days += Self { month, ..self }.length() as i32;
        }
        days
    }

    pub(crate) fn epoch_days(self) -> i32 {
        self.ordinal()
            - Self {
                year: 1970,
                month: 1,
                day: 1,
            }
            .ordinal()
    }

    pub(crate) fn add_days(self, days: i32) -> Option<Self> {
        let target = Self::new(self.year, self.month, self.day)?
            .ordinal()
            .checked_add(days)?;
        if !(0..=Self::new(9999, 12, 31)?.ordinal()).contains(&target) {
            return None;
        }
        // Ignoring leap years gives an upper bound within seven years of the answer.
        let mut date = Self {
            year: target / 365 + 1,
            month: 1,
            day: 1,
        };
        while date.ordinal() > target {
            date.year -= 1;
        }
        let mut remaining = (target - date.ordinal()) as u32;
        while remaining >= date.length() {
            remaining -= date.length();
            date.month += 1;
        }
        date.day += remaining;
        Some(date)
    }

    pub(crate) fn weekday(self) -> usize {
        (self.ordinal() % 7) as usize
    }

    pub(crate) fn shift(self, offset: i32) -> Self {
        let index = (self.year * 12 + self.month as i32 - 1 + offset).clamp(12, 119999);
        Self {
            year: index / 12,
            month: (index % 12 + 1) as u32,
            day: 1,
        }
    }

    pub(crate) fn cell(self, index: i32, monday: bool) -> Self {
        let first = Self { day: 1, ..self };
        let start = (first.weekday() + usize::from(!monday)) % 7;
        let day = index + 1 - start as i32;
        if day < 1 {
            let previous = first.shift(-1);
            Self {
                day: (previous.length() as i32 + day) as u32,
                ..previous
            }
        } else if day as u32 > self.length() {
            Self {
                day: day as u32 - self.length(),
                ..first.shift(1)
            }
        } else {
            Self {
                day: day as u32,
                ..first
            }
        }
    }

    pub fn key(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn short(self) -> String {
        format!("{} {}", self.day, &self.month_name()[..3])
    }

    fn label(self, format: u8) -> String {
        let weekday = DAYS[self.weekday()];
        match format {
            1 => format!("{} {}", &weekday[..3], self.short()),
            2 => format!("{:02}/{:02}/{:04}", self.day, self.month, self.year),
            3 => weekday.to_owned(),
            4 => String::new(),
            _ => format!("{weekday} {} {}", self.day, self.month_name()),
        }
    }

    pub(crate) fn holiday(self, region: u8) -> Option<&'static str> {
        // Public GOV.UK bank holiday dates present in the approved offline edition.
        // Index by year from 2021. Do not extrapolate exceptional or substitute days.
        if (2021..=2029).contains(&self.year) {
            let i = (self.year - 2021) as usize;
            let code = 100 * self.month + self.day;
            let scotland = region == 1;
            let northern_ireland = region == 2;
            let summer = if scotland {
                [802, 801, 807, 805, 804, 803, 802, 807, 806]
            } else {
                [830, 829, 828, 826, 825, 831, 830, 828, 827]
            };
            match code {
                102 | 103 if [101, 103, 102, 101, 101, 101, 101, 103, 101][i] == code => {
                    return Some("New Year’s Day (substitute)");
                }
                102 if scotland && matches!(self.year, 2024..=2026 | 2029) => {
                    return Some("2nd January");
                }
                103 | 104
                    if scotland && [104, 104, 103, 102, 102, 102, 104, 104, 102][i] == code =>
                {
                    return Some("2nd January (substitute)");
                }
                317 if northern_ireland && !matches!(self.year, 2024 | 2029) => {
                    return Some("St Patrick’s Day");
                }
                318 | 319
                    if northern_ireland
                        && matches!((self.year, code), (2024, 318) | (2029, 319)) =>
                {
                    return Some("St Patrick’s Day (substitute)");
                }
                _ if [402, 415, 407, 329, 418, 403, 326, 414, 330][i] == code => {
                    return Some("Good Friday");
                }
                _ if !scotland && [405, 418, 410, 401, 421, 406, 329, 417, 402][i] == code => {
                    return Some("Easter Monday");
                }
                _ if [503, 502, 501, 506, 505, 504, 503, 501, 507][i] == code => {
                    return Some("Early May bank holiday");
                }
                508 if self.year == 2023 => {
                    return Some("Bank holiday for the coronation of King Charles III");
                }
                _ if [531, 602, 529, 527, 526, 525, 531, 529, 528][i] == code => {
                    return Some("Spring bank holiday");
                }
                603 if self.year == 2022 => return Some("Platinum Jubilee bank holiday"),
                615 if scotland && self.year == 2026 => return Some("World Cup bank holiday"),
                712 if northern_ireland && !matches!(self.year, 2025 | 2026) => {
                    return Some("Battle of the Boyne (Orangemen’s Day)");
                }
                713 | 714
                    if northern_ireland
                        && matches!((self.year, code), (2025, 714) | (2026, 713)) =>
                {
                    return Some("Battle of the Boyne (Orangemen’s Day) (substitute)");
                }
                _ if code == summer[i] => return Some("Summer bank holiday"),
                919 if self.year == 2022 => {
                    return Some("Bank Holiday for the State Funeral of Queen Elizabeth II");
                }
                1130 if scotland && !matches!(self.year, 2024 | 2025) => {
                    return Some("St Andrew’s Day");
                }
                1201 | 1202
                    if scotland && matches!((self.year, code), (2024, 1202) | (2025, 1201)) =>
                {
                    return Some("St Andrew’s Day (substitute)");
                }
                1227 if matches!(self.year, 2021 | 2022 | 2027) => {
                    return Some("Christmas Day (substitute)");
                }
                1228 if matches!(self.year, 2021 | 2026 | 2027) => {
                    return Some("Boxing Day (substitute)");
                }
                _ => {}
            }
        }
        match (self.month, self.day) {
            (1, 1) => Some("New Year’s Day"),
            (2, 14) => Some("Valentine’s Day"),
            (10, 31) => Some("Halloween"),
            (11, 5) => Some("Bonfire Night"),
            (12, 24) => Some("Christmas Eve"),
            (12, 25) => Some("Christmas Day"),
            (12, 26) => Some("Boxing Day"),
            (12, 31) => Some("New Year’s Eve"),
            _ => None,
        }
    }
}

fn event_tone(view: &View) -> u32 {
    if !view.light_surface() {
        return view.accent;
    }
    let channel = |shift: u32| {
        let value = (view.accent >> shift) & 255;
        let dark = (0x251500_u32 >> shift) & 255;
        ((value * 32 + dark * 68) / 100) << shift
    };
    channel(16) | channel(8) | channel(0)
}

impl Widgets {
    pub(super) fn draw_clock(&self, view: &mut View, r: Rect, now: &LocalTime) {
        let Some(today) = Date::new(now.year, now.month, now.day) else {
            return;
        };
        let prefs = &self.prefs;
        let hour = if prefs.twelve_hour {
            (now.hour + 11) % 12 + 1
        } else {
            now.hour
        };
        let mut time = format!("{hour:02}:{:02}", now.minute);
        if prefs.seconds {
            time.push_str(&format!(":{:02}", now.second));
        }
        let date = today.label(prefs.date_format);
        let factor = prefs.clock.scale as f32 / 100.;
        let date_size = (r.width * 0.056).min(r.height * 0.14) * factor;
        let (cw, ch) = if prefs.seconds {
            (0.20, 0.52)
        } else {
            (0.29, 0.54)
        };
        let size = (r.width * cw).min(r.height * ch) * factor;
        let extra = if date.is_empty() {
            0.
        } else {
            date_size * 1.3 + r.height * 0.05
        };
        let top = (r.height - size - extra) * 0.5;
        let suffix = if prefs.twelve_hour { size * 0.5 } else { 0. };
        let time_box = r.at(0., top - size * 0.1, r.width - suffix, size * 1.2);
        view.clock_text(time_box, time, size, view.ink, prefs.clock.style);
        if prefs.twelve_hour {
            let period = if now.hour < 12 { "AM" } else { "PM" };
            view.center(
                r.at(r.width - suffix - 5., top + size * 0.6, suffix, size * 0.4),
                period,
                size * 0.23,
                view.accent,
                true,
            );
        }
        if !date.is_empty() {
            let line = r.at(
                5.,
                top + size + r.height * 0.05,
                r.width - 10.,
                date_size * 1.3,
            );
            let dot = date_size * 0.38;
            let offset =
                ((line.width - date.chars().count() as f32 * date_size * 0.53) * 0.5 - dot).max(0.);
            view.rect(
                line.at(offset, (line.height - dot) * 0.5, dot, dot),
                dot,
                event_tone(view),
                1.,
            );
            view.center(
                line.at(dot, 0., line.width - dot, line.height),
                date,
                date_size,
                view.ink,
                true,
            );
        }
    }

    fn holiday(&self, date: Date) -> Option<&str> {
        if self.prefs.holidays {
            self.holiday_dates[self.prefs.region as usize]
                .get(&date.key())
                .map(String::as_str)
                .or_else(|| date.holiday(self.prefs.region))
        } else {
            None
        }
    }

    pub(super) fn day_label(&self, date: Date) -> String {
        self.holiday(date)
            .map_or_else(|| format!("{} {}", date.label(0), date.year), str::to_owned)
    }

    fn marked(&self, day: Date) -> bool {
        self.holiday(day).is_some()
            || self
                .prefs
                .agenda
                .get(&day.key())
                .is_some_and(|v| !v.is_empty())
    }

    fn note(&self, date: Date) -> String {
        let events = self.prefs.agenda.get(&date.key()).into_iter().flatten();
        self.holiday(date)
            .into_iter()
            .chain(events.map(String::as_str))
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub(super) fn draw_calendar(
        &mut self,
        view: &mut View,
        rect: Rect,
        now: &LocalTime,
        monday: bool,
    ) {
        let Some(today) = Date::new(now.year, now.month, now.day) else {
            return;
        };
        self.calendar_today = Some(today);
        let shown = self.month.unwrap_or(today);
        let selected = self.selected.unwrap_or(today);
        let size = (rect.width * 0.0436).min(rect.height * 0.048)
            * self.prefs.calendar.scale as f32
            / 100.;
        let r = rect.at(
            rect.width * 0.05,
            rect.height * 0.04,
            rect.width * 0.90,
            rect.height * 0.93,
        );
        let head = r.at(0., 0., r.width, (size * 1.9).max(24.));
        let title = head.at(5., 0., head.width - 78., head.height);
        let hover = view.fade("calendar:today", view.over(title));
        view.text(
            title,
            format!("{} {}", shown.month_name(), shown.year),
            size * 1.23,
            glass_ui::style::mix(view.ink, view.accent, hover),
            true,
        );
        view.hit(title, "wd:today");
        for (i, icon) in [(-1, '\u{e76b}'), (1, '\u{e76c}')] {
            let x = head.width - if i == 1 { 34. } else { 70. };
            let month = shown.shift(i);
            let action = format!("wd:month:{}", month.key());
            if view.collect_access {
                view.labels.insert(
                    action.clone(),
                    format!("Show {} {}", month.month_name(), month.year),
                );
            }
            view.tool(head.at(x, 0., 34., head.height), icon, action);
        }
        let note_h = (rect.height * 0.10).max(23.);
        let body = r.at(
            0.,
            head.height + 5.,
            r.width,
            r.height - head.height - note_h - 7.,
        );
        if self.prefs.calendar.style == 1 {
            self.draw_agenda(view, body, shown, selected, size);
        } else {
            self.draw_month(view, body, [shown, selected, today], monday, size);
        }
        let note = self.note(selected);
        let label = if note.is_empty() {
            "Add an event"
        } else {
            &note
        };
        let foot = r.at(0., r.height - note_h, r.width, note_h + 4.);
        view.rect(foot.at(0., 0., r.width, 1.), 0., view.ink, 0.16);
        view.icon(
            foot.at(3., 3., 19., note_h),
            '\u{e787}',
            size * 0.84,
            event_tone(view),
        );
        view.text(
            foot.at(26., 3., r.width - 26., note_h),
            format!("{}   {label}", selected.short()),
            size * 0.88,
            view.ink,
            true,
        );
        let action = format!("wd:events:{}", selected.key());
        if view.collect_access {
            view.labels.insert(
                action.clone(),
                format!("Edit events for {} · {label}", selected.short()),
            );
        }
        view.hit(foot, action);
    }

    pub(super) fn scroll_month(&mut self, delta: f32) -> bool {
        let Some(shown) = self.month.or(self.calendar_today) else {
            return false;
        };
        // A precision wheel can deliver many fractions of a notch.
        self.calendar_wheel -= delta.clamp(-12., 12.);
        let months = self.calendar_wheel.trunc() as i32;
        self.calendar_wheel -= months as f32;
        if months != 0 {
            self.month = Some(shown.shift(months));
            self.agenda_scroll = 0;
        }
        true
    }

    pub(super) fn scroll_agenda(&mut self, step: isize, x: f32, y: f32) -> bool {
        let Some((body, limit)) = self.agenda_view else {
            return false;
        };
        if !body.contains(x, y) {
            return false;
        }
        let previous = self.agenda_scroll;
        self.agenda_scroll = previous.saturating_add_signed(step).min(limit);
        previous != self.agenda_scroll
    }

    fn draw_agenda(&mut self, view: &mut View, r: Rect, shown: Date, selected: Date, size: f32) {
        let marked: Vec<_> = (1..=shown.length())
            .map(|day| Date { day, ..shown })
            .filter(|&date| self.marked(date))
            .collect();
        if marked.is_empty() {
            view.center(r, "No marked days this month", size, view.dim, false);
            return;
        }
        let row = (size * 2.65).max(23.);
        let capacity = (r.height / row).floor().max(1.) as usize;
        let limit = marked.len().saturating_sub(capacity);
        self.agenda_view = Some((r, limit));
        self.agenda_scroll = self.agenda_scroll.min(limit);
        let first = self.agenda_scroll;
        for (i, &date) in marked.iter().skip(first).take(capacity).enumerate() {
            let note = self
                .holiday(date)
                .map_or_else(|| self.note(date), str::to_owned);
            let label = format!("{}   {note}", date.day);
            view.button(
                r.at(0., row * i as f32, r.width, row),
                label,
                format!("wd:date:{}", date.key()),
                selected == date,
            );
        }
    }

    fn draw_month(&self, view: &mut View, r: Rect, dates: [Date; 3], monday: bool, size: f32) {
        let [shown, selected, today] = dates;
        let start = (shown.shift(0).weekday() + usize::from(!monday)) % 7;
        let weeks = (start + shown.length() as usize).div_ceil(7);
        let w = r.width / 7.;
        let h = r.height / (weeks + 1) as f32;
        for i in 0..7 {
            let name = DAYS[(i + if monday { 0 } else { 6 }) % 7];
            view.center(
                r.at(i as f32 * w, 0., w, h),
                &name[..1],
                size * 0.8,
                view.dim,
                false,
            );
        }
        for i in 0..weeks * 7 {
            let date = shown.cell(i as i32, monday);
            let cell = r.at((i % 7) as f32 * w, (i / 7 + 1) as f32 * h, w, h);
            let side = (h * 0.95).min(w);
            let circle = cell.at((w - side) * 0.5, (h - side) * 0.5, side, side);
            let mut ink = view.ink;
            let hover = view.fade(&date.key(), !self.edit && view.over(cell));
            if date == today {
                view.rect(circle, side * 0.5, view.accent, 1.);
                ink = 0x161614;
            } else if date == selected {
                view.outline(circle, side * 0.5, view.accent, 1., 1.5);
            } else {
                view.rect(circle, side * 0.5, view.ink, 0.12 * hover);
                if date.month != shown.month {
                    ink = glass_ui::style::mix(view.base, view.ink, 0.8);
                }
            }
            view.center(cell, date.day.to_string(), size, ink, date == today);
            if self.marked(date) {
                let marker = if date == today { ink } else { event_tone(view) };
                view.rect(
                    cell.at(w * 0.5 - 2., h * 0.5 + side * 0.45 - 4., 4., 4.),
                    2.,
                    marker,
                    1.,
                );
            }
            let action = format!("wd:date:{}", date.key());
            if view.collect_access {
                let label = self.holiday(date).map_or_else(
                    || self.day_label(date),
                    |holiday| format!("{} {} · {holiday}", date.label(0), date.year),
                );
                view.labels.insert(action.clone(), label);
            }
            view.hit(cell, action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_weeks_cross_year_boundaries_and_leap_days() {
        let month = Date::parse("2028-01-01").unwrap();
        assert_eq!(month.cell(0, true).key(), "2027-12-27");
        assert_eq!(month.cell(0, false).key(), "2027-12-26");
        assert_eq!(month.shift(1).length(), 29);
        assert_eq!(month.shift(-1).key(), "2027-12-01");
        assert!(Date::parse("2100-02-29").is_none());
        assert!(Date::parse("2000-02-29").is_some());
        assert!(Date::parse("2026-00-13").is_none());
    }

    #[test]
    fn day_offsets_cross_leap_days_centuries_and_supported_years() {
        let day = |s| Date::parse(s).unwrap();
        assert_eq!(day("2000-03-01").add_days(-1), Some(day("2000-02-29")));
        assert_eq!(day("1900-02-28").add_days(1), Some(day("1900-03-01")));
        assert_eq!(day("2000-01-01").add_days(36525), Some(day("2100-01-01")));
        assert_eq!(day("9999-12-31").add_days(0), Some(day("9999-12-31")));
        assert_eq!(day("9999-12-31").add_days(1), None);
        assert_eq!(day("0001-01-01").add_days(-1), None);
        assert_eq!(day("2026-12-29").add_days(i32::MAX), None);
    }

    #[test]
    fn regional_and_substitute_dates_stay_within_the_edition() {
        let day = Date::parse("2026-06-15").unwrap();
        assert_eq!(day.holiday(1), Some("World Cup bank holiday"));
        assert_eq!(day.holiday(0), None);
        assert_eq!(
            Date::parse("2026-12-28").unwrap().holiday(0),
            Some("Boxing Day (substitute)")
        );
        assert_eq!(Date::parse("2032-06-15").unwrap().holiday(1), None);
        assert_eq!(
            Date::parse("2032-12-26").unwrap().holiday(2),
            Some("Boxing Day")
        );
    }
}
