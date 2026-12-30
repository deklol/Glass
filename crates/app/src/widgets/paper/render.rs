//! Newspaper cards, footer and reader panels for local and public editions.
use super::*;
use glass_ui::view::wrap;

const GAP: f32 = 8.;
const PAD: f32 = 8.;

pub(in crate::widgets) struct Sheet {
    pub height: f32,
    margin: f32,
    size: f32,
    footer_font: f32,
    row: f32,
    scores: bool,
    markets: bool,
    header: f32,
    body: f32,
    content: f32,
    cards: Vec<Card>,
}

struct Card {
    section: usize,
    index: usize,
    bounds: Rect,
    picture: f32,
    lead: bool,
}

impl Widgets {
    // Measure once against the saved maximum. A hidden row never makes other
    // rows taller, and an arriving photo cannot change the type scale.
    pub(in crate::widgets) fn sheet(&self, cap: Rect) -> Sheet {
        let prefs = &self.prefs.news;
        let widget = &self.prefs.paper;
        let compact = cap.height < 450.;
        let size = (cap.width * 0.0248).clamp(11., 17.) * widget.scale as f32 / 100.;
        let footer_font = if compact {
            11.
        } else {
            (size * 0.91).clamp(10., 17.)
        };
        let row = if cap.height < 300. {
            24.
        } else if compact {
            26.
        } else {
            (footer_font * 2.8).max(32.).round()
        };
        let scores = prefs.scores
            && self.news.score_club.is_none_or(|id| id == prefs.club)
            && !self.news.scores.is_empty();
        let markets = prefs.markets
            && self
                .news
                .quotes
                .first()
                .is_some_and(|q| q.value.starts_with(SYMBOLS[prefs.currency as usize]));
        let margin = (cap.width.min(cap.height) * 0.03).round().clamp(8., 18.);
        let header = if prefs.header.is_empty() {
            0.
        } else {
            (size * 2.).ceil().min((cap.height - 228.).max(22.)) + GAP
        };
        let chrome = margin * 2. + header + GAP + 2. * PAD;
        let available = (cap.height - chrome - 4. * row).max(1.);
        let cols = if widget.style == 1 { 2 } else { 1 };
        let width = (cap.width - margin * 2. - GAP * (cols - 1) as f32) / cols as f32;
        let entries = self.news.visible();
        let mut cards = Vec::with_capacity(entries.len());
        let mut content = 0.;
        for (n, items) in entries.chunks(cols).enumerate() {
            let lead = n == 0 && widget.style == 0;
            let stacked = lead || cols == 2;
            let photos = prefs.images
                && items.iter().any(|&(s, i)| {
                    self.news.stories[s][i].photo.is_some() || self.news.stories[s][i].remote_photo
                });
            let picture = if stacked && photos {
                let max_h = if lead {
                    (cap.height * 0.29).clamp(118., 300.)
                } else {
                    220.
                };
                ((width - PAD * 2.) * 0.5625).min(max_h).round()
            } else {
                0.
            };
            let lines = if lead {
                2. * 1.53
            } else if stacked {
                3.
            } else {
                2.
            };
            let text = ((1.35 + lines * 1.25) * size).ceil();
            let height = 2. * PAD + text + if picture > 0. { picture + GAP } else { 0. };
            let top = if n == 0 { 0. } else { content + GAP };
            for (col, &(section, index)) in items.iter().enumerate() {
                let bounds = Rect::new((width + GAP) * col as f32, top, width, height);
                cards.push(Card {
                    section,
                    index,
                    bounds,
                    picture,
                    lead,
                });
            }
            content = top + height;
        }
        let body = if cards.is_empty() { 104. } else { content }.min(available);
        let height = chrome + body + row * (2 + usize::from(scores) + usize::from(markets)) as f32;
        Sheet {
            height,
            margin,
            size,
            footer_font,
            row,
            scores,
            markets,
            header,
            body,
            content,
            cards,
        }
    }

    pub(in crate::widgets) fn draw_news(
        &mut self,
        view: &mut View,
        r: Rect,
        opacity: f32,
        sheet: &Sheet,
    ) {
        if view.over(r) || self.news.section.is_some() {
            self.prepare_articles();
        }
        let prefs = &self.prefs.news;
        let widget = &self.prefs.paper;
        let Sheet {
            size,
            footer_font,
            row,
            scores,
            markets,
            ..
        } = *sheet;
        let afterglow = widget.afterglow(view) && !widget.custom && bright(view.ink);
        let backing = if afterglow {
            0x101016
        } else if bright(view.ink) {
            0
        } else {
            0xffffff
        };
        let card_radius = if afterglow { 16. } else { 14. };
        let alpha = if widget.custom {
            1.
        } else {
            // Keep the artwork’s inset panels and enough contrast on thinner glass.
            let minimum = if afterglow { 0.6 } else { 0. };
            ((0.77 - opacity) / (1.001 - opacity)).max(minimum)
        };
        let inner = Rect {
            height: sheet.height,
            ..r
        }
        .inset(sheet.margin);
        if sheet.header > 0. {
            let head = inner.at(0., 0., inner.width, sheet.header - GAP);
            view.rect(head, 14., backing, alpha);
            view.text(
                head.at(PAD, 0., head.width - PAD * 2., head.height),
                &prefs.header,
                (size * 1.45).min(head.height * 0.74),
                view.ink,
                true,
            );
        }
        let stories = inner.at(0., sheet.header, inner.width, sheet.body);
        let bottom = sheet.header + sheet.body + GAP;
        let footer = inner.at(0., bottom, inner.width, inner.height - bottom);
        self.news.story_view = None;
        if view.motion && !self.edit {
            view.layer(format!("news:section:{}", self.news.revision), stories);
            view.effect(Effect::Popup {
                quick: false,
                pivot: 0.5,
            });
        }
        view.clip(Some(stories));
        if sheet.cards.is_empty() {
            view.rect(stories, card_radius, backing, alpha);
            let refreshing = self.web.refreshing();
            let step = ((stories.height - GAP * 2.) / 3.).clamp(16., 28.);
            let top = (stories.height
                - if refreshing {
                    step * 2. + GAP
                } else {
                    step * 3. + 2. * GAP
                })
                * 0.5;
            view.center(
                stories.at(0., top, stories.width, step),
                if self.news.sections().next().is_none() {
                    "All sections hidden"
                } else {
                    "No saved stories"
                },
                (step * 0.7).min(19.),
                view.ink,
                true,
            );
            let open = stories.at((stories.width - 162.) * 0.5, top + step + GAP, 162., step);
            if refreshing {
                view.button(open, "Cancel refresh", "wd:news:cancel", false);
            } else {
                view.button(open, "Refresh public data", "wd:news:refresh", false);
                view.button(
                    open.at(0., step + GAP, 162., step),
                    "Open local edition",
                    "loadEdition",
                    false,
                );
            }
        } else {
            let limit = (sheet.content - stories.height).ceil().max(0.) as usize;
            self.news.story_view = Some((stories, limit));
            self.news.offset = self.news.offset.min(limit);
            for &Card {
                section,
                index,
                bounds,
                picture,
                lead,
            } in &sheet.cards
            {
                let box_rect = stories.at(
                    bounds.x,
                    bounds.y - self.news.offset as f32,
                    bounds.width,
                    bounds.height,
                );
                if box_rect.y + box_rect.height <= stories.y
                    || box_rect.y >= stories.y + stories.height
                {
                    continue;
                }
                let article = &self.news.stories[section][index];
                let photo = article.photo.as_ref().filter(|_| prefs.images);
                view.rect(box_rect, card_radius, backing, alpha);
                let action = format!("wd:news:{}:{index}", SECTIONS[section].0);
                if view.collect_access {
                    view.labels.insert(
                        action.clone(),
                        format!("{} · {}", self.news.section_name(section), article.title),
                    );
                }
                let hovered = view.over(box_rect.intersection(stories)) && !self.edit;
                let inset = view.fade(&action, hovered);
                view.rect(box_rect, card_radius, view.ink, 0.08 * inset);
                let mut text = box_rect.inset(PAD);
                if photo.is_some() || (prefs.images && article.remote_photo) {
                    let mut image = text;
                    if picture > 0. {
                        image.height = picture;
                        text.y += picture + GAP;
                        text.height -= picture + GAP;
                    } else {
                        image.width = (text.width * 0.23).min(text.height * 1.65);
                        text.x += image.width + GAP;
                        text.width -= image.width + GAP;
                    }
                    let zoom = view.transition(&action, hovered, 350.);
                    if let Some(bytes) = photo {
                        view.photo(
                            image,
                            bytes.clone(),
                            if afterglow {
                                13.
                            } else if lead {
                                14.
                            } else {
                                12.
                            },
                            1. + 0.015 * zoom,
                            if lead { 0.1 } else { 0.5 },
                        );
                    }
                }
                let text_only = picture > 0. && photo.is_none() && !article.remote_photo;
                let title_size = size
                    * if lead {
                        1.53
                    } else if text_only {
                        1.25
                    } else {
                        1.
                    };
                let lines = wrap(&article.title, text.width, title_size);
                let byline_height = size * 1.35;
                // A text-only card paired with a photo shares the row height. Centre
                // the complete text block within it instead of leaving a blank lower half.
                if text_only {
                    let block = byline_height + lines.len() as f32 * title_size * 1.25;
                    let dy = ((text.height - block) * 0.5).max(0.);
                    text.y += dy;
                    text.height -= dy;
                }
                let name = self.news.section_name(section);
                let byline = if article.date.is_empty() {
                    name.to_owned()
                } else {
                    format!("{name} · {}", article.date)
                };
                view.text(
                    text.at(0., 0., text.width, byline_height),
                    byline,
                    size * 0.88,
                    if afterglow {
                        glass_ui::style::mix(view.accent_text(), view.ink, 0.16)
                    } else {
                        glass_ui::style::mix(view.ink, view.accent, 0.22)
                    },
                    true,
                );
                let title = text.at(0., byline_height, text.width, text.height - byline_height);
                headline(view, title, lines, title_size);
                view.button_hit(box_rect, action, card_radius);
            }
        }
        view.clip(None);
        if view.motion && !self.edit {
            view.layer("news:footer", footer);
        }
        view.rect(footer, if afterglow { 15. } else { 14. }, backing, alpha);
        let body = footer.inset(PAD);
        let mut y = 0.;
        if scores {
            let strip = body.at(0., y, body.width, row);
            view.rect(strip.at(0., 0., strip.width, 1.), 0., view.ink, 0.16);
            let arrow = (footer_font * 2.12).min(row);
            view.tool(strip.at(0., 0., arrow, row), '\u{e76b}', "wd:news:older");
            view.tool(
                strip.at(strip.width - arrow, 0., arrow, row),
                '\u{e76c}',
                "wd:news:newer",
            );
            let game = strip.at(arrow, 0., strip.width - arrow * 2., row);
            self.news.scores[self.news.score].draw(view, game, footer_font, true);
            view.button_hit(game, "wd:news:results", 8.);
            y += row;
        }
        self.news.ticker.area = None;
        if markets {
            self.news
                .draw_ticker(view, body.at(0., y, body.width, row), footer_font * 0.96);
            y += row;
        }
        self.news
            .draw_tabs(view, body.at(0., y, body.width, row), footer_font);
        let actions = body.at(0., y + row, body.width, row);
        let button = row.min(34.);
        view.button(
            actions.at(0., 0., 72., row),
            "Sources",
            "wd:news:sources",
            false,
        );
        let status = if self.loading_edition() {
            "Opening local file…".into()
        } else {
            self.public_status()
        };
        view.center(
            actions.at(74., 0., actions.width - 78. - button * 2., row),
            status,
            footer_font * 0.94,
            view.ink,
            false,
        );
        view.tool(
            actions.at(actions.width - button * 2., 0., button, row),
            if self.web.refreshing() {
                '\u{e711}'
            } else {
                '\u{e72c}'
            },
            if self.web.refreshing() {
                "wd:news:cancel"
            } else {
                "wd:news:refresh"
            },
        );
        view.tool(
            actions.at(actions.width - button, 0., button, row),
            '\u{e713}',
            "wd:settings:paper",
        );
    }

    fn loading_edition(&self) -> bool {
        self.edition_loader.as_ref().is_some_and(|reader| {
            reader.next.is_some()
                || reader
                    .active
                    .as_ref()
                    .is_some_and(|a| !a.load(Ordering::Relaxed))
        })
    }

    pub(in crate::widgets) fn news_panel(&mut self, view: &mut View, area: Rect, zoom: f32) {
        match self.panel {
            Panel::Sources => {
                let loading = self.loading_edition();
                let list = area.at(0., 0., area.width, (area.height - 82.).max(1.));
                let sections = self.news.configured().collect::<Vec<_>>();
                let rows = sections.len() + usize::from(self.news.free_slot().is_some());
                let offset = self.panel_offset(rows as f32 * 52., list.height);
                view.clip(Some(list));
                for (row, &index) in sections.iter().enumerate() {
                    let rect = list.at(0., row as f32 * 52. - offset, list.width - 164., 50.);
                    let action = format!("wd:news:source:{index}");
                    let level = view.fade(&action, view.over(rect.intersection(list)));
                    view.rect(rect, 10., view.ink, 0.045 + level * 0.06);
                    view.icon(
                        rect.at(4., 0., 32., 50.),
                        '\u{e774}',
                        17.,
                        view.accent_text(),
                    );
                    let kind = if self.web.custom(index) {
                        "RSS"
                    } else if self.news.sources[index].is_some() {
                        "Local file"
                    } else {
                        "Original"
                    };
                    if view.collect_access {
                        let name = self.news.section_name(index);
                        view.labels.insert(
                            action.clone(),
                            format!("{name} · {} · {kind}", self.news.publisher(index)),
                        );
                    }
                    view.text(
                        rect.at(42., 3., rect.width - 95., 23.),
                        self.news.section_name(index),
                        14.,
                        view.ink,
                        true,
                    );
                    view.text(
                        rect.at(42., 25., rect.width - 95., 21.),
                        format!(
                            "{} · {kind} · {} saved",
                            self.news.publisher(index),
                            self.news.stories[index].len()
                        ),
                        12.,
                        view.dim,
                        false,
                    );
                    view.icon(
                        rect.at(rect.width - 32., 0., 30., 50.),
                        '\u{e76c}',
                        13.,
                        view.dim,
                    );
                    view.button_hit(rect, action, 10.);
                    if !self.news.hidden[index] {
                        let action = format!("wd:news:lead:{index}");
                        let chosen = self.news.lead == Some(index);
                        view.button(
                            rect.at(rect.width + 6., 6., 76., 38.),
                            if chosen { "Unpin" } else { "Lead" },
                            &action,
                            chosen,
                        );
                        if view.collect_access {
                            let verb = if chosen { "Unpin" } else { "Lead with" };
                            view.labels.insert(
                                action.clone(),
                                format!(
                                    "{verb} {} on the front page",
                                    self.news.section_name(index)
                                ),
                            );
                            view.checked.insert(action, chosen);
                        }
                    }
                    let action = format!("wd:news:visible:{index}");
                    let label = if self.news.hidden[index] {
                        "Show"
                    } else {
                        "Hide"
                    };
                    view.button(
                        rect.at(rect.width + 88., 6., 76., 38.),
                        label,
                        &action,
                        false,
                    );
                    if view.collect_access {
                        view.labels
                            .insert(action, format!("{label} {}", self.news.section_name(index)));
                    }
                }
                if let Some(index) = self.news.free_slot() {
                    view.button(
                        list.at(0., sections.len() as f32 * 52. - offset, list.width, 46.),
                        "+ Add RSS or Atom feed",
                        format!("wd:news:source:{index}"),
                        false,
                    );
                }
                view.clip(Some(area));
                let message = if loading {
                    "Opening local file…"
                } else {
                    "Lead puts a section first. Hidden sections stay saved and skip refresh."
                };
                view.text(
                    area.at(0., area.height - 76., area.width, 33.),
                    message,
                    13.,
                    view.dim,
                    false,
                );
                view.button(
                    area.at(0., area.height - 36., 116., 36.),
                    "News settings",
                    "wd:settings:paper",
                    false,
                );
                view.button(
                    area.at(area.width - 148., area.height - 36., 148., 36.),
                    if loading {
                        "Choose another"
                    } else {
                        "Open local edition"
                    },
                    "loadEdition",
                    true,
                );
            }
            Panel::Source(index) => self.source_editor(view, area, index),
            Panel::Refresh => self.refresh_editor(view, area),
            Panel::Article(section, index) => {
                let Some(article) = self.news.stories[section].get(index) else {
                    return;
                };
                let image = article.photo.as_ref().filter(|_| self.prefs.news.images);
                let image_h = if image.is_some() || (self.prefs.news.images && article.remote_photo)
                {
                    (area.width * 0.5625).min(view.height * 0.42 / zoom)
                } else {
                    0.
                };
                let lines = wrap(&article.title, area.width, 26.);
                let title_height = lines.len() as f32 * 32.5;
                let destination =
                    web::article(&article.url, section, self.news.sources[section].is_some());
                let publisher = self.news.publisher(section);
                let byline = if article.published.is_empty() {
                    publisher.to_owned()
                } else {
                    format!("{publisher} · {}", article.published)
                };
                let mut credit = wrap(&byline, area.width, 14.);
                // Keep the checked domain separate from publisher-supplied text.
                if let Some(url) = &destination {
                    credit.extend(wrap(url.host(), area.width, 14.));
                }
                let headline_y = image_h + 18. + 20. * credit.len() as f32;
                let controls = headline_y + title_height + 20.;
                let external = destination.is_some();
                let wrap_actions = external && area.width < 362.;
                let extra = if wrap_actions { 44. } else { 0. };
                let scroll = (controls + 46. + extra - area.height).max(0.);
                self.panel_scroll = self.panel_scroll.min((scroll / 43.).ceil() as usize);
                let content = area.at(
                    0.,
                    -(self.panel_scroll as f32 * 43.).min(scroll),
                    area.width,
                    area.height,
                );
                if let Some(image) = image {
                    view.photo(
                        content.at(0., 0., area.width, image_h),
                        image.clone(),
                        16.,
                        1.,
                        0.5,
                    );
                }
                for (i, line) in credit.into_iter().enumerate() {
                    view.text(
                        content.at(0., image_h + 9. + i as f32 * 20., area.width, 20.),
                        line,
                        14.,
                        view.dim,
                        false,
                    );
                }
                for (i, line) in lines.into_iter().enumerate() {
                    view.text(
                        content.at(0., headline_y + i as f32 * 32.5, area.width, 32.5),
                        line,
                        26.,
                        view.ink,
                        true,
                    );
                }
                view.button(
                    content.at(0., controls, 115., 38.),
                    "Previous story",
                    "wd:news:previous",
                    false,
                );
                view.button(
                    content.at(120., controls, 100., 38.),
                    "Next story",
                    "wd:news:next",
                    false,
                );
                if let Some(url) = destination {
                    let left = if wrap_actions { 0. } else { area.width - 135. };
                    let action = format!("wd:news:{}", self.news.article_key(section, index));
                    view.button(
                        content.at(left, controls + extra, 135., 38.),
                        "Read article ↗",
                        &action,
                        true,
                    );
                    if view.collect_access {
                        view.labels
                            .insert(action, format!("Read article on {}", url.host()));
                    }
                }
            }
            Panel::Scores => {
                let offset =
                    self.panel_offset(self.news.scores.len() as f32 * 52. + 36., area.height);
                for (i, result) in self.news.scores.iter().enumerate() {
                    let row = area.at(0., i as f32 * 52. - offset, area.width, 50.);
                    result.draw(view, row, 15., false);
                    if !result.link.is_empty() {
                        let action = format!("wd:news:{}", self.news.score_key(i));
                        if view.collect_access {
                            view.labels.insert(
                                action.clone(),
                                format!(
                                    "{} {} {} · Open ESPN",
                                    result.home, result.goals, result.away
                                ),
                            );
                        }
                        view.button_hit(row, action, 8.);
                    }
                }
                let y = self.news.scores.len() as f32 * 52. - offset;
                view.text(
                    area.at(0., y, area.width, 36.),
                    format!("FT · ESPN   {}", self.news.score_date),
                    13.,
                    view.dim,
                    false,
                );
            }
            Panel::Markets => {
                let offset =
                    self.panel_offset(self.news.quotes.len() as f32 * 48. + 80., area.height);
                for (i, quote) in self.news.quotes.iter().enumerate() {
                    let row = area.at(0., i as f32 * 48. - offset, area.width, 46.);
                    view.text(row, &quote.symbol, 15., view.ink, true);
                    view.center(row, &quote.value, 14., view.ink, false);
                    view.center(
                        row.at(row.width - 92., 0., 92., row.height),
                        format!("{:+.2}%", quote.change),
                        14.,
                        quote.colour(view.ink),
                        true,
                    );
                    view.rect(row.at(0., row.height, row.width, 1.), 0., view.ink, 0.12);
                }
                let y = self.news.quotes.len() as f32 * 48. - offset;
                let when = self.news.quotes.first().map_or("", |q| q.updated.as_str());
                view.text(
                    area.at(0., y, area.width, 36.),
                    format!("24-hour changes · {when}"),
                    13.,
                    view.dim,
                    false,
                );
                let half = (area.width - 6.) * 0.5;
                view.button(
                    area.at(0., y + 40., half, 35.),
                    "CoinGecko ↗",
                    "wd:news:coingecko",
                    false,
                );
                let control = area.at(half + 6., y + 40., half, 35.);
                if self.web.refreshing() {
                    view.button(control, "Cancel refresh", "wd:news:cancel", false);
                } else {
                    view.button(control, "Refresh public data", "wd:news:refresh", false);
                }
            }
            _ => {}
        }
    }

    pub(in crate::widgets) fn panel_offset(&mut self, height: f32, available: f32) -> f32 {
        let limit = (height - available).max(0.);
        self.panel_scroll = self.panel_scroll.min((limit / 43.).ceil() as usize);
        (self.panel_scroll as f32 * 43.).min(limit)
    }
}

impl Edition {
    fn draw_tabs(&mut self, view: &mut View, area: Rect, font: f32) {
        view.rect(area, 13., view.ink, 0.08);
        let strip = area.inset(3.);
        let mut tabs = vec![(None, "All".to_owned())];
        tabs.extend(
            self.sections()
                .map(|i| (Some(i), self.section_name(i).to_owned())),
        );
        let padding = if area.width < 360. { 1.1 } else { 1.38 };
        let width = |label: &str| (label.chars().count() as f32 * 0.6 + padding) * font;
        let total = tabs.iter().map(|(_, label)| width(label) + 2.).sum::<f32>() - 2.;
        let bonus = ((strip.width - total) / tabs.len() as f32).max(0.);
        self.tabs.layout(strip, total);
        if self.reveal_tab {
            let mut left = 0.;
            for (section, label) in &tabs {
                let w = width(label) + bonus;
                if *section == self.section {
                    let minimum = (left + w - strip.width).max(0.).min(left);
                    self.tabs.offset = self.tabs.offset.clamp(minimum, left).min(self.tabs.limit);
                    break;
                }
                left += w + 2.;
            }
            self.reveal_tab = false;
        }
        view.clip(Some(strip));
        let mut x = -self.tabs.offset;
        for (section, label) in tabs {
            let key = section.map_or("all", |index| SECTIONS[index].0);
            let action = format!("wd:news:{key}");
            let cell = strip.at(x, 0., width(&label) + bonus, strip.height);
            let active = self.section == section;
            if view.collect_access {
                view.labels.insert(action.clone(), label.clone());
                view.checked.insert(action.clone(), active);
            }
            let hover = view.fade(&action, view.over(cell.intersection(strip)));
            let highlight = view.transition(&action, active, 140.);
            view.rect(cell, 10., view.ink, 0.08 * hover + 0.16 * highlight);
            view.outline(cell.inset(0.5), 10., view.ink, 0.16 * highlight, 1.);
            view.center(cell, label, font, view.ink, true);
            view.button_hit(cell, action, 10.);
            x += cell.width + 2.;
        }
        view.clip(None);
    }

    fn draw_ticker(&mut self, view: &mut View, area: Rect, font: f32) {
        view.rect(area.at(0., 0., area.width, 1.), 0., view.ink, 0.16);
        let width = |quote: &Quote| font * (9. + quote.value.chars().count() as f32 * 0.59);
        let total = self
            .quotes
            .iter()
            .map(|q| width(q) + 1.52 * font)
            .sum::<f32>();
        self.ticker.layout(area, total);
        view.clip(Some(area));
        let mut left = -self.ticker.offset;
        for quote in &self.quotes {
            let value = width(quote) - 4.9 * font;
            view.text(
                area.at(left, 0., value, area.height),
                format!("{}  {}", quote.symbol, quote.value),
                font,
                view.ink,
                true,
            );
            view.text(
                area.at(left + value, 0., 4.9 * font, area.height),
                format!("{:+.2}%", quote.change),
                font * 0.95,
                quote.colour(view.ink),
                true,
            );
            left += width(quote) + 1.52 * font;
        }
        if self.ticker.offset < self.ticker.limit {
            let colour = if bright(view.ink) { 0x121212 } else { 0xf8f8f8 };
            for i in 0..8 {
                let rect = area.at(area.width - 16. + 2. * i as f32, 0., 2.1, area.height);
                view.rect(rect, 0., colour, (i + 1) as f32 / 10.);
            }
        }
        view.button_hit(area, "wd:news:prices", 8.);
        view.clip(None);
    }
}

impl Quote {
    fn colour(&self, ink: u32) -> u32 {
        match (bright(ink), self.change >= 0.) {
            (true, true) => 0xa3ffd5,
            (true, false) => 0xffc3bc,
            (false, true) => 0x074d40,
            (false, false) => 0x852519,
        }
    }
}

impl Fixture {
    fn draw(&self, view: &mut View, area: Rect, font: f32, button: bool) {
        let date = if button {
            format!("FT · {}", self.date)
        } else {
            self.date.clone()
        };
        let stamp = font * if button { 6.1 } else { 4. };
        let goals = font * 4.2;
        let team = (area.width - stamp - goals) * 0.5;
        let hover = view.fade(&format!("match:{date}"), view.over(area));
        view.rect(area, 8., view.ink, 0.08 * hover);
        view.center(
            area.at(0., 0., stamp, area.height),
            date,
            font * 0.93,
            view.ink,
            false,
        );
        view.center(
            area.at(stamp, 0., team, area.height),
            &self.home,
            font,
            view.ink,
            true,
        );
        view.center(
            area.at(stamp + team, 0., goals, area.height),
            &self.goals,
            font * 1.22,
            view.accent_text(),
            true,
        );
        view.center(
            area.at(stamp + team + goals, 0., team, area.height),
            &self.away,
            font,
            view.ink,
            true,
        );
    }
}

fn headline(view: &mut View, area: Rect, lines: Vec<String>, size: f32) {
    let line_h = size * 1.25;
    let capacity = (area.height / line_h).floor().max(1.) as usize;
    let overflow = lines.len() > capacity;
    for (i, mut line) in lines.into_iter().take(capacity).enumerate() {
        if i + 1 == capacity && overflow {
            line.push('…');
        }
        view.text(
            area.at(0., i as f32 * line_h, area.width, line_h),
            line,
            size,
            view.ink,
            true,
        );
    }
}
