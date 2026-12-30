use super::{Effect, Kind, Panel, Rect, Settings, View, Widgets, Window, expand};
use glass_ui::view::{WIDGET_PADDING, WIDGET_TILT};

const ACCENTS: [u32; 8] = [
    0xf4b489, 0xff8ca0, 0xc0a6ff, 0x87cbff, 0x61dfc2, 0xe4ce88, 0xffffff, 0x18181b,
];
const REGIONS: [&str; 3] = ["England and Wales", "Scotland", "Northern Ireland"];

fn limits(key: &str) -> (u8, u8) {
    match key.split(':').next().unwrap_or_default() {
        "size" => (18, 66),
        "gap" => (2, 38),
        "padding" => (0, 28),
        "zoom" => (100, 175),
        "scale" => (65, 135),
        "shadow" => (0, 140),
        _ => (0, 100),
    }
}

struct Row {
    title: &'static str,
    value: String,
    action: String,
    range: Option<u8>,
    toggle: Option<bool>,
    options: &'static [&'static str],
}

impl Row {
    fn action(title: &'static str, value: impl Into<String>, action: impl Into<String>) -> Self {
        Self {
            title,
            value: value.into(),
            action: action.into(),
            range: None,
            toggle: None,
            options: &[],
        }
    }

    fn choice(title: &'static str, value: impl Into<String>, key: &str) -> Self {
        Self::action(title, value, format!("wd:option:{key}"))
    }

    fn segments(
        title: &'static str,
        key: &str,
        options: &'static [&'static str],
        index: u8,
    ) -> Self {
        let mut row = Self::choice(title, options[index as usize], key);
        row.options = options;
        row
    }

    fn on(title: &'static str, value: bool, key: &str) -> Self {
        let mut row = Self::choice(title, if value { "On" } else { "Off" }, key);
        row.toggle = Some(value);
        row
    }

    fn number(title: &'static str, value: u8, unit: &str, key: &str) -> Self {
        let mut row = Self::choice(title, format!("{value}{unit}"), key);
        row.range = Some(value);
        row
    }

    fn draw(self, view: &mut View, r: Rect) {
        view.rect(r, 9., view.ink, 0.055);
        let segmented =
            !self.options.is_empty() && r.width >= 80. + 66. * self.options.len() as f32;
        let width = if segmented {
            (r.width - 80.).min(76. * self.options.len() as f32 + 8.)
        } else {
            (r.width * 0.5).min(195.)
        };
        view.text(
            r.at(12., 0., r.width - width - 16., r.height),
            self.title,
            13.,
            view.ink,
            false,
        );
        let control = r.at(r.width - width, 3., width - 5., r.height - 6.);
        if segmented {
            let slot = control.width / self.options.len() as f32;
            for (index, &label) in self.options.iter().enumerate() {
                let cell = control.at(index as f32 * slot + 1., 0., slot - 2., control.height);
                let action = format!("{}:{index}", self.action);
                let selected = label == self.value;
                view.button(cell, label, &action, selected);
                if view.collect_access {
                    view.labels
                        .insert(action.clone(), format!("{} · {label}", self.title));
                    view.checked.insert(action, selected);
                }
            }
        } else if let Some(value) = self.range {
            let key = self.action.trim_start_matches("wd:option:");
            let mut control = control;
            if key.starts_with("shadow:") {
                let reset = control.at(control.width - 29., 3., 29., control.height - 6.);
                view.tool(reset, '\u{e777}', "wd:option:inherit");
                if view.collect_access {
                    view.labels.insert(
                        "wd:option:inherit".into(),
                        "Use the global drop shadow".into(),
                    );
                }
                control.width -= 31.;
            }
            let (min, max) = limits(key);
            let amount = f32::from(value - min) / f32::from(max - min);
            let track = control.at(6., 0., (control.width - 63.).max(8.), control.height);
            let fill = track.width * amount;
            let middle = track.height * 0.5;
            view.rect(
                track.at(0., middle - 2., track.width, 4.),
                2.,
                view.ink,
                0.14,
            );
            view.rect(track.at(0., middle - 2., fill, 4.), 2., view.accent, 1.);
            view.rect(
                track.at(fill - 6., middle - 6., 12., 12.),
                6.,
                view.accent,
                1.,
            );
            let action = format!("wd:range:{key}");
            if view.collect_access {
                view.labels.insert(action.clone(), self.title.into());
            }
            view.hit(track, action);
            view.center(
                control.at(control.width - 53., 0., 53., control.height),
                self.value,
                13.,
                view.ink,
                true,
            );
        } else if let Some(on) = self.toggle {
            let toggle = control.at(control.width - 48., (control.height - 23.) * 0.5, 42., 23.);
            let progress = view.transition(&self.action, on, 140.);
            view.rect(toggle, 12., view.ink, 0.16);
            view.rect(toggle, 12., view.accent, progress);
            view.rect(
                toggle.at(3. + 19. * progress, 3., 17., 17.),
                9.,
                if on { 0x181716 } else { view.ink },
                1.,
            );
            if view.collect_access {
                view.labels.insert(self.action.clone(), self.title.into());
                view.checked.insert(self.action.clone(), on);
            }
            view.button_hit(toggle, self.action, 12.);
        } else if self.action.is_empty() {
            view.center(control, self.value, 12., view.dim, false);
        } else {
            view.button(control, self.value, self.action, true);
        }
    }
}

impl Widgets {
    pub(crate) fn range_value(&self, key: &str) -> Option<(u8, u8, u8)> {
        let Panel::Settings(kind) = self.panel else {
            return None;
        };
        let item = self.prefs.item(kind);
        let value = match key {
            "opacity" => item.opacity,
            s if s.starts_with("opacity:") => s.strip_prefix("opacity:")?.parse().ok()?,
            "scale" if kind != Kind::Quick => item.scale,
            "size" if kind == Kind::Quick => self.prefs.dock.size,
            "gap" if kind == Kind::Quick => self.prefs.dock.space,
            "padding" if kind == Kind::Quick => self.prefs.dock.padding,
            "zoom" if kind == Kind::Quick => self.prefs.dock.zoom,
            key => item
                .shadow
                .unwrap_or(key.strip_prefix("shadow:")?.parse().ok()?),
        };
        let (min, max) = limits(key);
        Some((min, max, value.clamp(min, max)))
    }

    pub fn adjust(&mut self, hit: &glass_ui::view::Hit, x: f32) {
        let Panel::Settings(kind) = self.panel else {
            return;
        };
        let Some(key) = hit.action.strip_prefix("wd:range:") else {
            return;
        };
        if !x.is_finite() || hit.rect.width <= 0. {
            return;
        }
        let (min, max) = limits(key);
        let fraction = ((x - hit.rect.x) / hit.rect.width).clamp(0., 1.);
        let next = min + (fraction * f32::from(max - min)).round() as u8;
        match key {
            s if s == "opacity" || s.starts_with("opacity:") => {
                self.prefs.item_mut(kind).set_opacity(next)
            }
            "scale" => self.prefs.item_mut(kind).scale = next,
            s if s.starts_with("shadow:") => self.prefs.item_mut(kind).shadow = Some(next),
            "size" => self.prefs.dock.size = next,
            "gap" => self.prefs.dock.space = next,
            "padding" => self.prefs.dock.padding = next,
            "zoom" => self.prefs.dock.zoom = next,
            _ => {}
        }
    }

    pub(super) fn edit_handles(
        &self,
        view: &mut View,
        kind: Kind,
        bounds: Rect,
        radius: f32,
        shell_accent: u32,
    ) {
        let id = kind.id();
        let active = self.grabbed == Some(kind);
        let outline = if active { shell_accent } else { 0xffffff };
        view.outline(bounds, radius, outline, 0.72, 2.);
        // The desktop clips at the physical display edge even with an expanded
        // window region. Move only the handles that could swing past that edge.
        // Keep the same inset while grabbed so the resize handle stays put.
        let margin = if view.motion {
            1. + (bounds.width.max(bounds.height) * 0.5 + WIDGET_PADDING)
                * WIDGET_TILT.to_radians().sin()
        } else {
            0.
        };
        let safe = |start: f32, limit: f32| {
            if (0.0..=limit).contains(&(start + 15.)) {
                start.clamp(margin, (limit - 30. - margin).max(margin))
            } else {
                start // An offscreen stack item must scroll back into view first.
            }
        };
        for (verb, icon, x, y) in [
            ("remove", '\u{e738}', -8., -8.),
            ("settings", '\u{e713}', bounds.width - 22., -8.),
            (
                "resize",
                '\u{e740}',
                bounds.width - 22.,
                bounds.height - 22.,
            ),
        ] {
            let button = Rect::new(
                safe(bounds.x + x, view.width),
                safe(bounds.y + y, view.height),
                30.,
                30.,
            );
            view.rect(
                button,
                15.,
                if view.over(button) {
                    view.accent
                } else {
                    view.ink
                },
                1.,
            );
            view.icon(
                button,
                icon,
                14.,
                if view.over(button) {
                    0x111111
                } else {
                    view.base
                },
            );
            let action = format!("wd:{verb}:{id}");
            if view.collect_access {
                let label = match verb {
                    "remove" => "Remove",
                    "settings" => "Customise",
                    _ => "Resize",
                };
                view.labels
                    .insert(action.clone(), format!("{label} {}", kind.title()));
            }
            view.button_hit(button, action, 15.);
        }
    }

    pub(super) fn edit_toolbar(&mut self, view: &mut View) {
        let mut actions = Kind::ALL
            .into_iter()
            .filter(|&kind| self.prefs.item(kind).hidden)
            .map(|kind| {
                (
                    format!("+ {}", kind.title()),
                    format!("wd:restore:{}", kind.id()),
                )
            })
            .collect::<Vec<_>>();
        actions.push(("Arrange".into(), "wd:arrange".into()));
        actions.push(("Snap to grid".into(), "wd:snap".into()));
        actions.push(("Done".into(), "wd:done".into()));
        let content = 120. * actions.len() as f32;
        let width = (content + 10.).min((view.width - 10.).max(1.));
        let right = view.width - width - 5.;
        // Widget handles are drawn first. Place the toolbar in the first free
        // slot so a widget at the upper right still has a reachable gear.
        let r = [12., 72., view.height - 58., view.height - 118.]
            .into_iter()
            .flat_map(|y| [right, 5.].map(move |x| Rect::new(x, y, width, 46.)))
            .find(|r| {
                r.y >= 0.
                    && r.y + r.height <= view.height
                    && !view.hits.iter().any(|h| {
                        let overlap = r.intersection(expand(h.rect, 6.));
                        overlap.width > 0.
                            && overlap.height > 0.
                            && ["wd:remove:", "wd:settings:", "wd:resize:"]
                                .into_iter()
                                .any(|s| h.action.starts_with(s))
                    })
            })
            .unwrap_or(Rect::new(right, 12., width, 46.));
        let limit = (content + 10. - width).max(0.);
        if self.toolbar_view.is_none() && self.toolbar_scroll == 0. {
            self.toolbar_scroll = limit;
        }
        self.toolbar_scroll = self.toolbar_scroll.min(limit);
        self.toolbar_view = Some((r, limit));
        view.layer("widget:tools", expand(r, 24.));
        view.glass(r, 21., 0.88, 0.5);
        view.clip(Some(r.inset(5.)));
        if view.collect_access {
            view.checked
                .insert("wd:snap".into(), self.prefs.snap_to_grid);
        }
        for (i, (title, action)) in actions.into_iter().enumerate() {
            let x = i as f32 * 120. + 5. - self.toolbar_scroll;
            let selected = action == "wd:done" || action == "wd:snap" && self.prefs.snap_to_grid;
            view.button(r.at(x, 5., 116., 36.), title, &action, selected);
        }
        view.clip(None);
    }

    pub(super) fn draw_panel(&mut self, view: &mut View, settings: &Settings, windows: &[Window]) {
        let (title, width, height): (String, f32, f32) = match self.panel {
            Panel::Closed => return,
            Panel::Settings(kind) => (kind.title().to_owned(), 512., 635.),
            Panel::Events(date) => (format!("{} {}", date.short(), date.year), 456., 400.),
            Panel::Choose => ("Add to quick access".into(), 520., 610.),
            Panel::Header => ("News header".into(), 480., 180.),
            Panel::Colour(_, ink) => (
                if ink { "Text colour" } else { "Accent colour" }.into(),
                480.,
                258.,
            ),
            Panel::Regions => ("Bank holidays".into(), 440., 290.),
            Panel::Sources => ("News sources".into(), 620., 490.),
            Panel::Source(index) => (self.source_heading(index), 620., 575.),
            Panel::Refresh => ("Refresh public data".into(), 560., 440.),
            Panel::Article(section, _) => (self.news.section_name(section).into(), 580., 520.),
            Panel::Markets => (
                format!(
                    "Markets · {}",
                    super::paper::CURRENCIES[self.prefs.news.currency as usize]
                ),
                540.,
                390.,
            ),
            Panel::Scores => ("Football results".into(), 540., 390.),
            Panel::Club => ("Premier League club".into(), 496., 242.),
        };
        let page = crate::panels::PageSize::fit(
            (view.width, view.height),
            settings.number("scale"),
            width,
            90.,
        );
        let (width, height) = page.frame(view, height);
        let panel = Rect::new(
            ((view.width - width) * 0.5).round().max(8.),
            ((view.height - height) * 0.5 - 10.).round().max(8.),
            width,
            height,
        );
        let key = match self.panel {
            Panel::Article(i, j) => format!("widget:article:{}", self.news.article_key(i, j)),
            Panel::Source(i) => format!("widget:source:{i}"),
            Panel::Sources => "widget:sources".into(),
            Panel::Settings(kind) => format!("widget:settings:{}", kind.id()),
            Panel::Choose => "widget:choose".into(),
            Panel::Regions => "widget:regions".into(),
            Panel::Refresh => "widget:refresh".into(),
            Panel::Markets => "widget:markets".into(),
            Panel::Scores => "widget:scores".into(),
            Panel::Club => "widget:club".into(),
            Panel::Header => "widget:header".into(),
            Panel::Colour(..) => "widget:colour".into(),
            Panel::Events(_) => "widget:events".into(),
            Panel::Closed => return,
        };
        view.layer(format!("panel:{key}"), panel);
        if view.motion {
            view.effect(Effect::Popup {
                quick: false,
                pivot: 0.5,
            });
        }
        let backing = if view.light_surface() {
            0.76_f32
        } else {
            0.77_f32
        };
        view.glass(
            panel,
            24.,
            backing.max(settings.number("tint") as f32 / 100.),
            settings.number("shadow") as f32 / 100.,
        );
        view.hit(Rect::new(0., 0., view.width, view.height), "wd:backdrop");
        view.hit(panel, "wd:panel");
        view.page(panel, page.zoom, |view, panel| {
            let r = panel.inset(18.);
            if view.collect_access {
                view.labels
                    .insert("wd:close".into(), format!("Close {title}"));
            }
            view.text(r.at(2., 0., r.width - 44., 34.), title, 19., view.ink, true);
            view.tool(r.at(r.width - 34., 0., 34., 34.), '\u{e711}', "wd:close");
            let body = r.at(0., 45., r.width, r.height - 45.);
            view.clip(Some(body));
            // Leave a row of overlap and keep the chooser search and tabs fixed.
            let fixed = if self.panel == Panel::Choose {
                109.
            } else {
                48.
            };
            self.page_rows = ((body.height - fixed) / 43. - 1.).floor().max(1.) as usize;
            match self.panel {
                Panel::Settings(kind) => self.settings_panel(view, body, settings, kind),
                Panel::Choose => self.draw_chooser(view, body, windows, settings),
                Panel::Regions => {
                    let offset = self.panel_offset(187., body.height);
                    for (i, name) in REGIONS.iter().enumerate() {
                        let action = format!("wd:region:{i}");
                        let selected = self.prefs.region as usize == i;
                        view.button(
                            body.at(0., i as f32 * 46. - offset, body.width, 42.),
                            *name,
                            &action,
                            selected,
                        );
                        if view.collect_access {
                            view.checked.insert(action, selected);
                        }
                    }
                    view.button(
                        body.at(0., 147. - offset, 90., 37.),
                        "Back",
                        "wd:settings:calendar",
                        false,
                    );
                }
                Panel::Events(date) => {
                    self.input_field(view, body.at(0., 0., body.width - 45., 38.), "Add an event");
                    view.tool(
                        body.at(body.width - 39., 0., 39., 38.),
                        '\u{e710}',
                        "wd:submit",
                    );
                    if let Some(events) = self.prefs.agenda.get(&date.key()) {
                        let rows = ((body.height - 45.) / 38.).floor().max(1.) as usize;
                        self.panel_scroll =
                            self.panel_scroll.min(events.len().saturating_sub(rows));
                        let skip = self.panel_scroll;
                        for (i, event) in events.iter().enumerate().skip(skip).take(rows) {
                            let row = body.at(0., 46. + (i - skip) as f32 * 38., body.width, 36.);
                            view.text(
                                row.at(6., 0., row.width - 46., row.height),
                                event,
                                14.,
                                view.ink,
                                false,
                            );
                            view.tool(
                                row.at(row.width - 34., 0., 34., row.height),
                                '\u{e74d}',
                                format!("wd:delete:{i}"),
                            );
                        }
                    }
                }
                Panel::Club => {
                    let body = body.at(0., -self.panel_offset(144., body.height), body.width, 144.);
                    view.text(
                        body.at(0., 0., body.width, 25.),
                        "Paste an ESPN team link or enter the numeric club ID.",
                        13.,
                        view.ink,
                        false,
                    );
                    self.input_field(
                        view,
                        body.at(0., 32., body.width, 38.),
                        "ESPN club link or ID",
                    );
                    let parsed = self.club_id();
                    let message = match parsed {
                        Some(id) => format!("Refresh public feeds to load results for club #{id}."),
                        None if self.input.is_empty() => {
                            format!("Current club · {}", self.prefs.news.club_label())
                        }
                        None => "Use the link to the club's football page on ESPN.".into(),
                    };
                    view.text(
                        body.at(0., 72., body.width, 25.),
                        message,
                        13.,
                        view.dim,
                        false,
                    );
                    view.button(
                        body.at(0., 105., 92., 36.),
                        "Back",
                        "wd:settings:paper",
                        false,
                    );
                    if parsed.is_some() {
                        view.button(
                            body.at(body.width - 95., 105., 95., 36.),
                            "Save",
                            "wd:submit",
                            true,
                        );
                    }
                }
                Panel::Header => {
                    let mut body = body;
                    body.y -= self.panel_offset(84., body.height);
                    self.input_field(view, body.at(0., 0., body.width, 38.), "No header");
                    view.button(
                        body.at(body.width - 88., 48., 88., 36.),
                        "Save",
                        "wd:submit",
                        true,
                    );
                }
                Panel::Colour(kind, ink) => {
                    let mut body = body;
                    body.y -= self.panel_offset(141., body.height);
                    self.input_field(
                        view,
                        body.at(0., 0., body.width, 38.),
                        "Six hexadecimal digits",
                    );
                    let width = body.width / ACCENTS.len() as f32;
                    for (i, rgb) in ACCENTS.iter().enumerate() {
                        let swatch = body.at(i as f32 * width + 3., 51., width - 6., 36.);
                        view.rect(swatch, 10., *rgb, 1.);
                        let action = format!("wd:swatch:{rgb:06X}");
                        if view.collect_access {
                            view.labels
                                .insert(action.clone(), format!("Use colour #{rgb:06X}"));
                        }
                        view.button_hit(swatch, action, 10.);
                    }
                    let valid = self.input.trim().trim_start_matches('#');
                    let valid = valid.len() == 6 && valid.bytes().all(|c| c.is_ascii_hexdigit());
                    view.button(
                        body.at(0., 105., 82., 36.),
                        "Back",
                        format!("wd:settings:{}", kind.id()),
                        false,
                    );
                    if !ink {
                        view.button(
                            body.at(88., 105., 100., 36.),
                            "Use global",
                            "wd:swatch:",
                            false,
                        );
                    }
                    if valid {
                        view.button(
                            body.at(body.width - 80., 105., 80., 36.),
                            "Save",
                            "wd:submit",
                            true,
                        );
                    }
                }
                _ => self.news_panel(view, body, page.zoom),
            }
            view.clip(None);
        });
    }

    pub(super) fn input_field(&self, view: &mut View, r: Rect, placeholder: &str) {
        view.rect(r, 12., view.ink, 0.085);
        view.rect(
            r.at(8., r.height - 2., r.width - 16., 2.),
            1.,
            view.accent,
            1.,
        );
        if view.collect_access {
            view.labels
                .insert("wd:input".into(), placeholder.to_owned());
        }
        view.entry_text("wd:input", r.inset(8.), &self.input, placeholder, 14.);
        view.hit(r, "wd:input");
    }

    fn settings_panel(&mut self, view: &mut View, area: Rect, settings: &Settings, kind: Kind) {
        let prefs = &self.prefs;
        let item = prefs.item(kind);
        let mut rows = match kind {
            Kind::Clock => vec![
                Row::segments(
                    "Type",
                    "style",
                    &["Editorial", "Digital", "Classic"],
                    item.style,
                ),
                Row::segments(
                    "Time",
                    "format",
                    &["12 h", "24 h"],
                    u8::from(!prefs.twelve_hour),
                ),
                Row::segments(
                    "Date",
                    "date",
                    &["Long", "Short", "Numeric", "Weekday", "Hidden"],
                    prefs.date_format,
                ),
                Row::on("Show seconds", prefs.seconds, "seconds"),
                Row::on("Text only", item.text_only, "textOnly"),
            ],
            Kind::Calendar => vec![
                Row::segments("Layout", "style", &["Month", "Agenda"], item.style),
                Row::on("Mark holidays", prefs.holidays, "holidays"),
                Row::action(
                    "Bank holidays",
                    REGIONS[prefs.region as usize],
                    "wd:regions",
                ),
                Row::action("Built-in dates", "2021–2029", ""),
            ],
            Kind::Quick => vec![
                Row::segments("Shape", "style", &["Pill", "Rounded", "Square"], item.style),
                Row::number("Icon size", prefs.dock.size, " px", "size"),
                Row::number("Icon spacing", prefs.dock.space, " px", "gap"),
                Row::number("Padding", prefs.dock.padding, " px", "padding"),
                Row::on("Animate icons", prefs.dock.motion, "motion"),
                Row::number("Hover zoom", prefs.dock.zoom, "%", "zoom"),
                Row::action("Pinned apps", "Edit apps", "wd:choose"),
            ],
            Kind::Paper => vec![
                Row::action(
                    "Header",
                    if prefs.news.header.is_empty() {
                        "None"
                    } else {
                        &prefs.news.header
                    },
                    "wd:header",
                ),
                Row::action("RSS feeds", "Manage sources", "wd:news:sources"),
                Row::segments("Layout", "style", &["Feature", "Grid", "List"], item.style),
                Row::on("Story photos", prefs.news.images, "images"),
                Row::on("Crypto prices", prefs.news.markets, "markets"),
                Row::segments(
                    "Currency",
                    "currency",
                    super::paper::CURRENCIES,
                    prefs.news.currency,
                ),
                Row::on("Football results", prefs.news.scores, "scores"),
                Row::action("Premier League", prefs.news.club_label(), "wd:news:club"),
                Row::on(
                    "Refresh GOV.UK holidays",
                    prefs.news.public_holidays,
                    "publicHolidays",
                ),
                Row::action("Refresh data", "Refresh", "wd:news:refresh"),
                Row::action("Local edition", "Open local file", "loadEdition"),
            ],
        };
        let style_rows = rows.len();
        rows.push(Row::segments(
            "Theme",
            "theme",
            &["Auto", "Light", "Dark"],
            item.theme,
        ));
        if settings.enabled("unifiedOpacity") {
            rows.push(Row::action(
                "Background",
                format!("Manage · {}%", settings.number("sharedOpacity")),
                "settings:Backgrounds",
            ));
        } else {
            let level = item.background(settings, kind);
            let key = if level == item.opacity {
                "opacity".into()
            } else {
                format!("opacity:{level}")
            };
            rows.push(Row::number("Background", level, "%", &key));
        }
        if item.opacity(settings, kind) > 0. {
            let shadow = item
                .shadow
                .unwrap_or_else(|| settings.pane_shadow().clamp(0, 140) as u8);
            rows.push(Row::number(
                "Drop shadow",
                shadow,
                "%",
                &format!("shadow:{shadow}"),
            ));
        } else {
            rows.push(Row::action("Drop shadow", "No background", ""));
        }
        if kind != Kind::Quick {
            rows.push(Row::number("Font size", item.scale, "%", "scale"));
        }
        rows.push(Row::action(
            "Accent colour",
            format!("#{:06X}", item.accent.unwrap_or(view.accent)),
            "wd:colour:accent",
        ));
        rows.push(Row::on("Custom text colour", item.custom, "custom"));
        if item.custom {
            rows.push(Row::action(
                "Text colour",
                format!("#{:06X}", item.ink),
                "wd:colour:ink",
            ));
        }
        let available = (area.height - 48.).max(1.);
        let body = area.at(0., 0., area.width, available);
        view.clip(Some(body));
        let help = glass_ui::view::wrap(
            "Hold a widget for half a second or choose Edit desktop. Drag to move it or resize from the lower-right corner. Turn on Snap to grid to align edges, or leave it off to place widgets freely.",
            body.width - 22.,
            13.,
        );
        let height = rows.len() as f32 * 43. + help.len() as f32 * 19. + 70.;
        let limit = (height - available).max(0.);
        let offset = self.panel_offset(height, available);
        let mut y = -offset;
        for (i, row) in rows.into_iter().enumerate() {
            if i == 0 || i == style_rows {
                view.text(
                    body.at(8., y, body.width - 14., 29.),
                    if i == 0 { "Style" } else { "Appearance" },
                    13.,
                    view.dim,
                    true,
                );
                y += 29.;
            }
            if y + 41. > 0. && y < available {
                row.draw(view, body.at(0., y, body.width, 41.));
            }
            y += 43.;
        }
        for line in help {
            view.text(
                body.at(9., y + 6., body.width - 18., 19.),
                line,
                13.,
                view.dim,
                false,
            );
            y += 19.;
        }
        if limit > 0. {
            view.rect(
                body.at(body.width - 3., offset / limit * (available - 32.), 3., 32.),
                2.,
                view.dim,
                0.68,
            );
        }
        view.clip(None);
        let buttons = [
            ("Edit desktop", "wd:edit".to_owned()),
            ("Reset", format!("wd:reset:{}", kind.id())),
            ("Remove", format!("wd:remove:{}", kind.id())),
        ];
        let slot = area.width / 3.;
        for (i, (title, action)) in buttons.into_iter().enumerate() {
            view.button(
                area.at(slot * i as f32, area.height - 36., slot - 4., 36.),
                title,
                action,
                i == 0,
            );
        }
    }

    pub(super) fn change_option(&mut self, arg: &str) {
        let Panel::Settings(kind) = self.panel else {
            return;
        };
        let (key, minus) = arg.strip_suffix(":-").map_or((arg, false), |s| (s, true));
        let adjust = |n: u8, min: u8, max: u8| {
            n.saturating_add_signed(if minus { -1 } else { 1 })
                .clamp(min, max)
        };
        let prefs = &mut self.prefs;
        let item = prefs.item_mut(kind);
        let styles = if kind == Kind::Calendar { 2 } else { 3 };
        if let Some((name, value)) = key.split_once(':')
            && let Ok(i) = value.parse::<u8>()
            && !matches!(name, "shadow" | "opacity")
        {
            match name {
                "style" if i < styles => item.style = i,
                "theme" if i < 3 => item.theme = i,
                "format" if kind == Kind::Clock && i < 2 => prefs.twelve_hour = i == 0,
                "date" if kind == Kind::Clock && i < 5 => prefs.date_format = i,
                "currency"
                    if kind == Kind::Paper
                        && (i as usize) < super::paper::CURRENCIES.len()
                        && i != prefs.news.currency =>
                {
                    prefs.news.currency = i;
                    self.cancel_refresh();
                }
                _ => {}
            }
            return;
        }
        match key {
            "style" => item.style = (item.style + 1) % styles,
            "theme" => item.theme = (item.theme + 1) % 3,
            "textOnly" => item.text_only ^= true,
            "opacity" => item.set_opacity(adjust(item.opacity, 0, 100)),
            key if key.starts_with("opacity:") => {
                if let Ok(n) = key[8..].parse::<u8>() {
                    item.set_opacity(adjust(n, 0, 100));
                }
            }
            key if key.starts_with("shadow:") => {
                if let Ok(value) = key[7..].parse::<u8>() {
                    item.shadow = Some(adjust(value, 0, 140));
                }
            }
            "inherit" => item.shadow = None,
            "scale" => item.scale = adjust(item.scale, 65, 135),
            "custom" => item.custom ^= true,
            "format" => prefs.twelve_hour ^= true,
            "date" => prefs.date_format = (prefs.date_format + 1) % 5,
            "seconds" => prefs.seconds ^= true,
            "holidays" if kind == Kind::Calendar => {
                prefs.holidays ^= true;
                if !prefs.holidays {
                    self.cancel_refresh();
                }
            }
            "region" => prefs.region = (prefs.region + 1) % 3,
            "size" => prefs.dock.size = adjust(prefs.dock.size, 18, 66),
            "gap" => prefs.dock.space = adjust(prefs.dock.space, 2, 38),
            "padding" => prefs.dock.padding = adjust(prefs.dock.padding, 0, 28),
            "motion" => prefs.dock.motion ^= true,
            "zoom" => prefs.dock.zoom = adjust(prefs.dock.zoom, 100, 175),
            "images" => {
                prefs.news.images ^= true;
                if !prefs.news.images {
                    self.cancel_news_photos();
                } else {
                    self.load_news_photos();
                }
            }
            "markets" | "scores" | "publicHolidays" if kind == Kind::Paper => {
                let enabled = match key {
                    "markets" => &mut prefs.news.markets,
                    "scores" => &mut prefs.news.scores,
                    _ => &mut prefs.news.public_holidays,
                };
                *enabled ^= true;
                if !*enabled {
                    self.cancel_refresh();
                }
            }
            _ => {}
        }
    }
}
