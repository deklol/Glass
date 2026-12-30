//! Editing or pasting an address never starts a request. Load and save and
//! Refresh now are the only actions that authorise a public read.
use super::*;
use glass_ui::view::wrap;

#[derive(Default)]
pub(super) struct Editor {
    pub(super) message: String,
    url: String,
    address: bool,
    relay: bool,
    metadata: bool,
}

impl Widgets {
    // Keep only an integer. The worker always builds its own allowlisted URL.
    pub(in crate::widgets) fn club_id(&self) -> Option<u32> {
        let input = self.input.trim();
        let id = if input.starts_with("https://") {
            let url = read::sport(input)?;
            let path = url.as_str().split(['?', '#']).next()?;
            let (prefix, suffix) = path.split_once("/team/_/id/")?;
            if !prefix.ends_with("/football") && !prefix.ends_with("/soccer") {
                return None;
            }
            suffix.split('/').next()?.parse().ok()?
        } else {
            input.parse().ok()?
        };
        (1..=999_999).contains(&id).then_some(id)
    }

    pub(in crate::widgets) fn save_club(&mut self) {
        if let Some(id) = self.club_id() {
            if self.prefs.news.club != id {
                self.cancel_refresh();
                self.prefs.news.club = id;
            }
            self.open(Panel::Settings(crate::widgets::Kind::Paper));
        }
    }

    pub(in crate::widgets) fn source_heading(&self, index: usize) -> String {
        if index < LOCAL || self.news.sources[index].is_some() {
            format!("Edit source · {}", self.news.section_name(index))
        } else {
            "Add RSS or Atom feed".into()
        }
    }

    pub(in crate::widgets::paper) fn prepare_source(&mut self, index: usize) {
        let config = self
            .web
            .archive
            .feeds
            .get(&index)
            .and_then(|s| s.config.as_ref());
        self.web.editor = Editor {
            address: true,
            url: config.map(|c| c.url.clone()).unwrap_or_default(),
            relay: config.is_some_and(|c| c.relay),
            metadata: config.is_some_and(|c| c.metadata),
            ..Editor::default()
        };
    }

    pub(in crate::widgets) fn leave_source(&mut self) {
        if self.web.batch.as_ref().is_some_and(|batch| batch.single) {
            self.cancel_refresh();
        }
        self.web.editor = Editor::default();
    }

    pub fn editing_feed_url(&self) -> bool {
        matches!(self.panel, Panel::Source(_)) && self.web.editor.address && !self.loading_source()
    }

    pub(in crate::widgets) fn feed_url(&self) -> &str {
        &self.web.editor.url
    }

    pub(in crate::widgets) fn set_feed_url(&mut self, value: &str) {
        let editor = &mut self.web.editor;
        editor.message.clear();
        editor.url.clear();
        editor.url.push_str(value);
    }

    pub fn paste_feed(&mut self, text: &str) {
        if !self.editing_feed_url() {
            return;
        }
        let editor = &mut self.web.editor;
        let text = text.trim();
        if text.contains(char::is_control) || text.chars().count() > 2048 {
            editor.message = "Paste a single address up to 2,048 characters.".into();
            return;
        }
        self.set_feed_url(text);
    }

    pub(in crate::widgets) fn loading_source(&self) -> bool {
        self.web.batch.as_ref().is_some_and(|batch| batch.single)
    }

    pub(in crate::widgets) fn feed_key(&mut self, ch: char) {
        let editor = &mut self.web.editor;
        editor.message.clear();
        match ch {
            '\u{8}' => {
                editor.url.pop();
            }
            '\r' | '\n' => editor.address = false,
            c if !c.is_control() && editor.url.chars().count() < 2048 => editor.url.push(c),
            _ => {}
        }
    }

    pub(in crate::widgets) fn feed_enter(&mut self, index: usize) {
        if self.web.editor.url.is_empty()
            && self.news.sources[index].is_some()
            && !self.web.custom(index)
        {
            self.rename_source(index);
        } else {
            self.web.editor.address = true;
        }
    }

    fn submit_feed(&mut self, index: usize) {
        if self.web.refreshing() {
            return;
        }
        let Some(url) = read::checked(&self.web.editor.url) else {
            self.web.editor.message = INVALID_URL.into();
            return;
        };
        self.cancel_edition();
        let editor = &mut self.web.editor;
        let config = Config {
            label: plain(&self.input, 25),
            url: url.as_str().to_owned(),
            relay: editor.relay,
            metadata: editor.metadata,
        };
        let mut batch = Batch::new(true, self.prefs.news.images);
        batch
            .pending
            .push_back((String::new(), self.news_topic(index, Some(config))));
        batch.launch();
        self.web.batch = Some(batch);
        self.web.editor.message = "Checking stories and images…".into();
    }

    pub(in crate::widgets::paper) fn online_action(&mut self, command: &str) -> bool {
        match (command, self.panel) {
            ("refresh", _) if !self.web.refreshing() => self.open(Panel::Refresh),
            ("refreshNow", Panel::Refresh) => self.refresh_public(),
            ("cancel", _) => self.cancel_refresh(),
            (id, Panel::Article(i, j)) if id == self.news.article_key(i, j) => {
                let url = self.news.stories[i]
                    .get(j)
                    .and_then(|s| article(&s.url, i, self.news.sources[i].is_some()));
                self.web.open_link(url);
            }
            ("coingecko", Panel::Markets) => self
                .web
                .open_link(read::checked("https://www.coingecko.com/")),
            (id, Panel::Scores) if id.starts_with("score:") => {
                if let Some((_, raw)) = id.rsplit_once(':')
                    && let Ok(row) = raw.parse::<usize>()
                    && id == self.news.score_key(row)
                    && let Some(result) = self.news.scores.get(row)
                {
                    self.web.open_link(read::sport(&result.link));
                }
            }
            (_, Panel::Source(i)) if !self.loading_source() => {
                let editor = &mut self.web.editor;
                match command {
                    "address" => editor.address = true,
                    "label" => editor.address = false,
                    "clearAddress" => {
                        editor.address = true;
                        editor.url.clear();
                        editor.message.clear();
                    }
                    "relay" => editor.relay ^= true,
                    "metadata" => editor.metadata ^= true,
                    "load" => self.submit_feed(i),
                    "rename" => self.rename_source(i),
                    _ => return false,
                }
            }
            _ => return false,
        }
        true
    }

    pub(in crate::widgets::paper) fn source_editor(
        &mut self,
        view: &mut View,
        area: Rect,
        index: usize,
    ) {
        let chosen = self.news.sources[index].is_some();
        let busy = self.loading_source();
        let w = area.width;
        let storage = if self.web.read_only {
            "Session only · Saving is unavailable. Never use private links or tokens."
        } else {
            "URLs and public photos are saved locally. Never use private links or tokens."
        };
        let url = read::checked(&self.web.editor.url);
        let host = url.as_ref().map_or("the publisher", PublicUrl::host);
        let photos = if self.prefs.news.images {
            " and image hosts."
        } else {
            ". Photos are off."
        };
        let mut info = wrap(storage, w, 13.);
        info.extend(wrap(&format!("Loading contacts {host}{photos}"), w, 13.));
        let permissions = [
            (
                "wd:news:relay",
                "Allow RSS2JSON fallback",
                "Shares the feed address with RSS2JSON if direct reading fails.",
                self.web.editor.relay,
            ),
            (
                "wd:news:metadata",
                "Look for missing photos",
                "Reads article pages for image metadata when photos are on.",
                self.web.editor.metadata,
            ),
        ]
        .map(|(key, title, detail, checked)| (key, title, wrap(detail, w - 52., 13.), checked));
        let note = wrap(
            "Your current source stays in place until the new feed loads.",
            w,
            13.,
        );
        let message = if self.web.refreshing() && !busy {
            "Refreshing public data…"
        } else {
            &self.web.editor.message
        };
        let status = wrap(message, w, 13.);
        let details = permissions
            .iter()
            .map(|(_, _, lines, _)| lines.len())
            .sum::<usize>();
        let rows = info.len() + note.len() + status.len().max(2) + details;
        let actions = 238. + rows as f32 * 20.;
        let offset = self.panel_offset(
            actions + if chosen && !busy { 93. } else { 45. },
            area.height,
        );
        let body = area.at(0., -offset, w, area.height);
        let editor = &self.web.editor;
        let field = |v: &mut View, y, label: &str, text: &str, hint: &str, address| {
            v.text(body.at(0., y, w, 23.), label, 14., v.ink, true);
            let r = body.at(0., y + 26., w, 36.);
            v.rect(r, 11., v.ink, 0.075);
            if editor.address == address && !busy {
                v.outline(r.inset(0.5), 11., v.accent, 0.82, 1.);
            }
            let available = r.width - if address { 50. } else { 20. };
            let action = if address {
                "wd:news:address"
            } else {
                "wd:news:label"
            };
            v.entry_text(action, r.at(10., 0., available, 36.), text, hint, 14.);
            if !busy {
                if v.collect_access {
                    v.labels.insert(action.to_owned(), label.to_owned());
                }
                v.button_hit(r, action, 11.);
                if address && !text.is_empty() {
                    if v.collect_access {
                        v.labels
                            .insert("wd:news:clearAddress".into(), "Clear feed address".into());
                    }
                    v.tool(
                        r.at(w - 32., 3., 30., 30.),
                        '\u{e711}',
                        "wd:news:clearAddress",
                    );
                }
            }
        };
        field(
            view,
            0.,
            "Section name",
            &self.input,
            "Optional · Use the feed title",
            false,
        );
        field(
            view,
            70.,
            "Public RSS or Atom address",
            &editor.url,
            "Paste a public HTTPS address with Ctrl+V",
            true,
        );
        let mut y = 137.;
        for line in info {
            view.text(body.at(0., y, w, 20.), line, 13., view.dim, false);
            y += 20.;
        }
        y += 10.;
        for (key, title, lines, checked) in permissions {
            let r = body.at(0., y, w, 25. + lines.len() as f32 * 20.);
            view.text(r.at(0., 0., w - 48., 23.), title, 14., view.ink, true);
            for (i, line) in lines.into_iter().enumerate() {
                view.text(
                    r.at(0., 23. + i as f32 * 20., w - 48., 20.),
                    line,
                    13.,
                    view.dim,
                    false,
                );
            }
            view.toggle(
                r.at(w - 40., (r.height - 22.) * 0.5, 39., 22.),
                key,
                checked,
                !busy,
            );
            if !busy {
                if view.collect_access {
                    view.labels.insert(key.to_owned(), title.to_owned());
                    view.checked.insert(key.to_owned(), checked);
                }
                view.button_hit(r, key, 10.);
            }
            y += r.height + 10.;
        }
        for line in note {
            view.text(body.at(0., y, w, 20.), line, 13., view.dim, false);
            y += 20.;
        }
        for line in status {
            view.text(
                body.at(0., y + 5., w, 20.),
                line,
                13.,
                view.accent_text(),
                false,
            );
            y += 20.;
        }
        let width = (w - 12.) / 3.;
        view.button(
            body.at(0., actions, width, 37.),
            "Back",
            "wd:news:sources",
            false,
        );
        if self.web.refreshing() {
            view.button(
                body.at(width + 6., actions, width * 2. + 6., 37.),
                "Cancel refresh",
                "wd:news:cancel",
                false,
            );
        } else {
            view.button(
                body.at(width + 6., actions, width, 37.),
                "Open local feed",
                "loadEdition",
                false,
            );
            let label = if self.web.read_only {
                "Load for session"
            } else {
                "Load and save"
            };
            view.button(
                body.at(2. * width + 12., actions, width, 37.),
                label,
                "wd:news:load",
                true,
            );
        }
        if chosen && !busy {
            let half = (w - 6.) / 2.;
            view.button(
                body.at(0., actions + 48., half, 37.),
                "Rename section",
                "wd:news:rename",
                false,
            );
            view.button(
                body.at(half + 6., actions + 48., half, 37.),
                if index < LOCAL {
                    "Restore original"
                } else {
                    "Remove feed"
                },
                "wd:news:remove",
                false,
            );
        }
    }

    pub(in crate::widgets::paper) fn refresh_editor(&mut self, view: &mut View, area: Rect) {
        let mut lines = Vec::new();
        let mut add = |text: &str| lines.extend(wrap(text, area.width, 14.));
        let mut enabled = false;
        let mut photos = false;
        for source in self.refresh_sources() {
            enabled = true;
            match source {
                RequestSource::Club(_) => add(&format!(
                    "ESPN · Premier League · {}",
                    self.prefs.news.club_label()
                )),
                RequestSource::Currency(i) => {
                    add(&format!("CoinGecko · {} prices", CURRENCIES[i as usize]))
                }
                RequestSource::BankHolidays => add("GOV.UK · Bank holidays"),
                RequestSource::Feed(i, config) => {
                    photos |= self.prefs.news.images;
                    if let Some(c) = config {
                        if let Some(url) = read::checked(&c.url) {
                            let relay = if c.relay {
                                " · RSS2JSON may receive the feed URL on failure"
                            } else {
                                ""
                            };
                            let pages = if c.metadata && self.prefs.news.images {
                                " · Read article pages for photos"
                            } else {
                                ""
                            };
                            add(&format!(
                                "{} · {}{relay}{pages}",
                                self.news.section_name(i),
                                url.host()
                            ));
                        }
                    } else {
                        add(&format!(
                            "{} · {}",
                            self.news.section_name(i),
                            SECTIONS[i].1
                        ));
                    }
                }
            }
        }
        if !enabled {
            view.center(
                area.at(0., 0., area.width, 42.),
                "No public sources selected",
                15.,
                view.ink,
                true,
            );
            view.button(
                area.at(0., 52., area.width, 38.),
                "Manage sources",
                "wd:news:sources",
                true,
            );
            return;
        }
        add(
            "Only the sources above refresh once. Local files stay on this device. Failed sections keep their previous data.",
        );
        add(if self.web.read_only {
            "Session only · Saving is unavailable."
        } else {
            "Feed URLs, text and up to 8 MB of public photos reopen offline."
        });
        if photos {
            add("Photos are on. This can contact image hosts and approved article pages.");
        }
        let top = lines.len() as f32 * 24. + 16.;
        let y = self.panel_offset(top + 42., area.height);
        for (n, line) in lines.into_iter().enumerate() {
            view.text(
                area.at(0., n as f32 * 24. - y, area.width, 24.),
                line,
                14.,
                view.ink,
                false,
            );
        }
        let half = (area.width - 6.) / 2.;
        view.button(area.at(0., top - y, half, 38.), "Cancel", "wd:close", false);
        view.button(
            area.at(half + 6., top - y, half, 38.),
            "Refresh now",
            "wd:news:refreshNow",
            true,
        );
    }
}
