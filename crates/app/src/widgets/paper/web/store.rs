//! Only successful public reads enter the archive. Pictures stay out of settings.
use super::*;

const LIMIT: usize = 384 * 1024;
const LAST_TIME: u64 = 253_402_300_799;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Archive {
    originals: BTreeMap<usize, Section>,
    pub(super) feeds: BTreeMap<usize, Section>,
    pub(super) front: u64,
    hidden: [bool; SLOTS],
    lead: Option<usize>,
    club: Option<u32>,
    scores: Vec<Fixture>,
    score_stamp: u64,
    markets: Vec<Quote>,
    holidays: Holidays,
}

fn retain_photos(stories: &mut [Story], previous: &[Story]) {
    for item in stories {
        if item.photo.is_some() || item.url.is_empty() {
            continue;
        }
        if let Some(old) = previous.iter().find(|old| {
            old.remote_photo
                && old.url == item.url
                && (item.photo_url.is_empty() || old.photo_url == item.photo_url)
        }) {
            item.photo.clone_from(&old.photo);
            item.photo_url.clone_from(&old.photo_url);
            item.remote_photo = true;
        }
    }
}

impl Section {
    fn valid(&self, index: usize, custom: bool) -> bool {
        let expected = if custom { SLOTS } else { LOCAL };
        if index >= expected
            || self.at > LAST_TIME
            || self.config.is_some() != custom
            || self.publisher.is_empty()
            || self.publisher.chars().count() > 25
            || self.stories.is_empty()
            || self.stories.len() > 6
        {
            return false;
        }
        if let Some(config) = &self.config
            && (config.label.chars().count() > 25 || read::checked(&config.url).is_none())
        {
            return false;
        }
        self.stories.iter().all(|s| {
            !s.title.is_empty()
                && s.title.chars().count() <= 210
                && s.published.len() <= 80
                && s.date.len() <= 30
                && article(&s.url, index, custom).is_some()
                && (s.photo_url.is_empty() || read::checked(&s.photo_url).is_some())
        })
    }
}

impl Widgets {
    /// Restore data, never a request or an image eligibility flag.
    pub fn restore_news(&mut self, value: &Value) {
        if !serde_json::to_vec(value).is_ok_and(|bytes| bytes.len() <= LIMIT) {
            return;
        }
        let Ok(saved) = Archive::deserialize(value) else {
            return;
        };
        for (custom, sections) in [(false, saved.originals), (true, saved.feeds)] {
            for (index, section) in sections {
                if section.valid(index, custom) {
                    self.publish(Data::News(index, section), false);
                }
            }
        }
        for i in 0..SLOTS {
            self.news.hidden[i] = saved.hidden[i] && (i < LOCAL || self.news.sources[i].is_some());
        }
        self.news.lead = saved
            .lead
            .filter(|&i| self.news.sections().any(|slot| slot == i));
        if saved.club.unwrap_or(CHELSEA) == self.prefs.news.club
            && saved.score_stamp <= LAST_TIME
            && (1..=5).contains(&saved.scores.len())
            && saved.scores.iter().all(|s| {
                !s.home.is_empty()
                    && !s.away.is_empty()
                    && !s.goals.is_empty()
                    && s.home.chars().count() <= 40
                    && s.away.chars().count() <= 40
                    && s.goals.len() <= 96
                    && s.date.len() <= 30
                    && (s.link.is_empty() || read::sport(&s.link).is_some())
            })
        {
            self.web.archive.score_stamp = saved.score_stamp;
            self.publish(Data::Scores(saved.scores), false);
        }
        if saved.markets.len() == ASSETS.len()
            && saved.markets.iter().zip(ASSETS).all(|(q, (_, symbol))| {
                q.symbol == symbol
                    && q.change.is_finite()
                    && q.updated.len() <= 80
                    && q.value
                        .starts_with(SYMBOLS[self.prefs.news.currency as usize])
                    && q.value.len() < 64
            })
        {
            self.publish(Data::Markets(saved.markets), false);
        }
        if saved.holidays.iter().all(|days| {
            (1..=192).contains(&days.len())
                && days.iter().all(|(key, name)| {
                    Date::parse(key).is_some() && !name.is_empty() && name.chars().count() <= 142
                })
        }) {
            self.publish(Data::Holidays(saved.holidays), false);
        }
        if (1..=LAST_TIME).contains(&saved.front) {
            self.web.archive.front = saved.front;
            self.news.status = format!("Saved · {}", local_time_label(saved.front));
        }
    }

    pub fn take_news_save(&mut self) -> Option<Value> {
        if !std::mem::take(&mut self.web.changed) || self.web.read_only {
            return None;
        }
        self.web.archive.hidden = self.news.hidden;
        self.web.archive.lead = self
            .news
            .lead
            .filter(|&i| self.news.sources[i].is_none() || self.web.custom(i));
        let value = serde_json::to_value(&self.web.archive).ok();
        if let Some(value) = value
            && serde_json::to_vec(&value).is_ok_and(|bytes| bytes.len() <= LIMIT)
        {
            self.save_news_photos();
            return Some(value);
        }
        self.web.notice = Some((
            "This edition is too large to save. Changes are session only.".into(),
            5,
        ));
        None
    }

    pub(super) fn publish(&mut self, mut data: Data, fresh: bool) {
        if fresh
            && let Data::News(i, section) = &mut data
            && self.same_source(*i, section.config.as_ref())
        {
            retain_photos(&mut section.stories, &self.news.stories[*i]);
        }
        let news = &mut self.news;
        news.invalidate_links();
        let archive = &mut self.web.archive;
        match data {
            Data::SavedPhotos(i, photos) => {
                if news.sources[i].is_some() || !self.prefs.news.images {
                    return;
                }
                retain_photos(&mut news.stories[i], &photos);
            }
            Data::News(i, mut section) => {
                let slots = if let Some(config) = &section.config {
                    let source = news.override_source(i);
                    source.label = plain(&config.label, 25);
                    if source.label.is_empty() {
                        source.label.clone_from(&section.publisher);
                    }
                    source.publisher.clone_from(&section.publisher);
                    &mut archive.feeds
                } else {
                    if news.sources[i].is_some() {
                        return;
                    }
                    &mut archive.originals
                };
                news.stories[i].clone_from(&section.stories);
                for item in &mut section.stories {
                    item.photo = None;
                    item.remote_photo = false;
                }
                news.saved[i] = local_time_label(section.at);
                slots.insert(i, section);
                self.web.fresh[i] = fresh;
            }
            Data::Scores(scores) => {
                archive.club = Some(self.prefs.news.club);
                news.score_club = archive.club;
                if fresh {
                    archive.score_stamp = now();
                }
                archive.scores.clone_from(&scores);
                news.scores = scores;
                news.score = 0;
                news.score_date = local_time_label(archive.score_stamp);
            }
            Data::Markets(prices) => {
                archive.markets.clone_from(&prices);
                news.quotes = prices;
                news.ticker.offset = 0.;
            }
            Data::Holidays(days) => {
                archive.holidays.clone_from(&days);
                self.holiday_dates = days;
            }
        }
        self.web.changed |= fresh;
    }
}
