//! Local editions and explicitly requested public sources share a presentation
//! model. Feed markup is always inert. Network work lives in the web module.
use super::{Date, Effect, Panel, Rect, Value, View, Widgets, feed};
use base64::{Engine, engine::general_purpose::STANDARD};
use glass_ui::style::bright;
use serde::{Deserialize, Serialize};
mod web;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    },
    thread,
};
pub(super) use web::Web;
pub(crate) use web::carry_news_photos;

const EDITION_LIMIT: u64 = 16 * 1024 * 1024;

const LOCAL: usize = 4;
const SLOTS: usize = LOCAL + 8;
const SECTIONS: [(&str, &str); SLOTS] = [
    ("UK", "BBC News"),
    ("Chelsea", "Chelsea News"),
    ("Wrestling", "WrestleZone"),
    ("Technology", "BBC Technology"),
    ("Local", "Local feed"),
    ("Local2", "Local feed"),
    ("Local3", "Local feed"),
    ("Local4", "Local feed"),
    ("Local5", "Local feed"),
    ("Local6", "Local feed"),
    ("Local7", "Local feed"),
    ("Local8", "Local feed"),
];
const ASSETS: [(&str, &str); 5] = [
    ("bitcoin", "BTC"),
    ("ethereum", "ETH"),
    ("solana", "SOL"),
    ("ripple", "XRP"),
    ("dogecoin", "DOGE"),
];

pub(super) const CURRENCIES: &[&str] = &["GBP", "USD", "EUR", "CAD", "AUD"];
const SYMBOLS: [&str; CURRENCIES.len()] = ["£", "$", "€", "C$", "A$"];
const CHELSEA: u32 = 363;

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Options {
    pub header: String,
    pub images: bool,
    pub scores: bool,
    pub markets: bool,
    pub currency: u8,
    pub club: u32,
    pub public_holidays: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            header: String::new(),
            images: true,
            scores: true,
            markets: true,
            currency: 0,
            club: CHELSEA,
            public_holidays: true,
        }
    }
}

impl Options {
    pub fn validate(&mut self) {
        self.header = plain(&self.header, 42);
        if self.currency as usize >= CURRENCIES.len() {
            self.currency = 0;
        }
        if !(1..=999_999).contains(&self.club) {
            self.club = CHELSEA;
        }
    }

    pub(super) fn club_label(&self) -> String {
        if self.club == CHELSEA {
            "Chelsea".into()
        } else {
            format!("ESPN club #{}", self.club)
        }
    }
}

#[derive(Default)]
pub(super) struct Edition {
    stories: [Vec<Story>; SLOTS],
    saved: [String; SLOTS],
    sources: [Option<Source>; SLOTS],
    hidden: [bool; SLOTS],
    lead: Option<usize>,
    score_club: Option<u32>,
    scores: Vec<Fixture>,
    score_date: String,
    quotes: Vec<Quote>,
    section: Option<usize>,
    score: usize,
    offset: usize,
    story_view: Option<(Rect, usize)>,
    tabs: Strip,
    ticker: Strip,
    reveal_tab: bool,
    revision: u64,
    link_revision: u64,
    status: String,
}

#[derive(Default)]
struct Strip {
    area: Option<Rect>,
    offset: f32,
    limit: f32,
}

impl Strip {
    fn layout(&mut self, area: Rect, width: f32) {
        self.area = Some(area);
        self.limit = (width - area.width).max(0.);
        self.offset = self.offset.min(self.limit);
    }

    fn scroll(&mut self, delta: f32, x: f32, y: f32) -> bool {
        if !self.area.is_some_and(|r| r.contains(x, y)) || self.limit == 0. {
            return false;
        }
        self.offset = (self.offset - 66. * delta).clamp(0., self.limit);
        true
    }
}

#[derive(Default)]
struct Source {
    label: String,
    publisher: String,
    original: Vec<Story>,
    saved: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Story {
    title: String,
    date: String,
    published: String,
    #[serde(skip)]
    photo: Option<Arc<[u8]>>,
    #[serde(skip)]
    remote_photo: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    photo_url: String,
    #[serde(skip)]
    photo_fallback: Option<Box<str>>,
}

impl Story {
    fn validate_picture(&mut self) {
        if self
            .photo
            .as_ref()
            .is_some_and(|bytes| !glass_platform::files::readable_picture(bytes))
        {
            self.photo = None;
            self.remote_photo = false;
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Fixture {
    date: String,
    home: String,
    away: String,
    goals: String,
    #[serde(default)]
    link: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Quote {
    symbol: String,
    value: String,
    change: f64,
    updated: String,
}

fn plain(text: &str, max: usize) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

fn short_date(value: &Value) -> String {
    let text = value.as_str().unwrap_or_default();
    feed::timestamp(text, false)
        .and_then(feed::local_stamp)
        .map_or_else(
            || feed::date(text).map_or_else(String::new, Date::short),
            |(day, _)| day,
        )
}

pub(super) fn embedded_photo(source: &str) -> Option<Arc<[u8]>> {
    let (media, data) = source.split_once(',')?;
    if data.len() > 640_000
        || data.is_empty()
        || !matches!(
            media,
            "data:image/jpeg;base64"
                | "data:image/png;base64"
                | "data:image/webp;base64"
                | "data:image/avif;base64"
        )
    {
        return None;
    }
    let bytes = STANDARD.decode(data).ok()?;
    let valid = match media {
        "data:image/png;base64" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "data:image/jpeg;base64" => bytes.starts_with(b"\xff\xd8\xff"),
        "data:image/webp;base64" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        _ => bytes.get(4..12) == Some(b"ftypavif"),
    };
    valid.then(|| Arc::from(bytes))
}

fn story(input: &Value) -> Option<Story> {
    let title = input.get("title")?;
    let title = feed::label(title.as_str().or_else(|| title["rendered"].as_str())?, 210);
    if title.is_empty() {
        return None;
    }
    let photo = ["image", "thumbnail", "photo"]
        .iter()
        .find_map(|&key| input[key].as_str().and_then(embedded_photo));
    let (text, utc) = ["date_gmt", "date", "pubDate"]
        .iter()
        .find_map(|&key| input[key].as_str().map(|text| (text, key != "date")))
        .unwrap_or_default();
    let (date, published) = feed::timestamp(text, utc)
        .and_then(feed::local_stamp)
        .unwrap_or_else(|| {
            (
                feed::date(text).map_or_else(String::new, Date::short),
                feed::published(text),
            )
        });
    Some(Story {
        title,
        date,
        published,
        photo,
        ..Story::default()
    })
}

fn score(row: &Value) -> Option<Fixture> {
    let clubs = row["clubs"].as_array()?;
    let [home, away] = clubs.as_slice() else {
        return None;
    };
    let team = |item: &Value| -> Option<(String, u16)> {
        let name = plain(item[0].as_str()?, 40);
        let goals = item[1].as_str()?.parse().ok()?;
        (!name.is_empty()).then_some((name, goals))
    };
    let (left, home_goals) = team(home)?;
    let (right, away_goals) = team(away)?;
    Some(Fixture {
        date: short_date(&row["date"]),
        home: left,
        away: right,
        goals: format!("{home_goals} – {away_goals}"),
        link: web::score_link(&row["link"]),
    })
}

fn market_value(value: f64, currency: u8) -> String {
    let precision = if value > 100. { 2 } else { 4 };
    let amount = format!("{value:.precision$}");
    let (whole, fraction) = amount.split_once('.').unwrap_or((&amount, ""));
    let mut result = String::from(SYMBOLS[currency as usize]);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(c);
    }
    let fraction = fraction.trim_end_matches('0');
    if !fraction.is_empty() {
        result.push('.');
        result.push_str(fraction);
    }
    result
}

fn quotes(input: &Value, currency: u8) -> Option<Vec<Quote>> {
    let key = CURRENCIES.get(currency as usize)?.to_ascii_lowercase();
    let key_change = format!("{key}_24h_change");
    ASSETS
        .into_iter()
        .map(|(name, symbol)| {
            let row = input.get(name)?;
            let price = row[&key].as_f64()?;
            let change = row[&key_change].as_f64()?;
            let updated = row["last_updated_at"].as_f64()?;
            (price.is_finite()
                && price >= 0.
                && change.is_finite()
                && (0.0..=253_402_300_799.).contains(&updated))
            .then(|| Quote {
                symbol: symbol.to_owned(),
                value: market_value(price.abs(), currency),
                change: if change == 0. { 0. } else { change },
                updated: local_time_label(updated as u64),
            })
        })
        .collect()
}

impl Edition {
    pub(super) fn invalidate_links(&mut self) {
        self.link_revision = self.link_revision.wrapping_add(1);
    }

    pub(super) fn article_key(&self, section: usize, index: usize) -> String {
        format!("read:{}:{section}:{index}", self.link_revision)
    }

    fn score_key(&self, row: usize) -> String {
        format!("score:{}:{row}", self.link_revision)
    }

    fn override_source(&mut self, index: usize) -> &mut Source {
        self.sources[index].get_or_insert_with(|| {
            let mut original = std::mem::take(&mut self.stories[index]);
            for item in &mut original {
                if item.remote_photo {
                    item.photo = None;
                    item.remote_photo = false;
                }
            }
            Source {
                original,
                saved: std::mem::take(&mut self.saved[index]),
                ..Source::default()
            }
        })
    }

    pub fn section_name(&self, index: usize) -> &str {
        if let Some(Some(source)) = self.sources.get(index) {
            return &source.label;
        }
        SECTIONS.get(index).map_or("News", |&(label, _)| label)
    }

    fn publisher(&self, index: usize) -> &str {
        self.sources[index]
            .as_ref()
            .map_or(SECTIONS[index].1, |source| &source.publisher)
    }

    fn configured(&self) -> impl Iterator<Item = usize> + '_ {
        (0..SLOTS).filter(|&i| i < LOCAL || self.sources[i].is_some())
    }

    fn sections(&self) -> impl Iterator<Item = usize> + '_ {
        self.configured().filter(|&i| !self.hidden[i])
    }

    fn free_slot(&self) -> Option<usize> {
        (LOCAL..SLOTS).find(|&i| self.sources[i].is_none())
    }

    fn select(&mut self, section: Option<usize>) {
        self.section = section;
        self.offset = 0;
        self.reveal_tab = true;
        self.revision = self.revision.wrapping_add(1);
    }

    fn front_order(&self) -> impl Iterator<Item = usize> + '_ {
        self.lead
            .into_iter()
            .chain((0..SLOTS).filter(|&i| self.lead != Some(i)))
            .filter(|&i| !self.hidden[i] && !self.stories[i].is_empty())
    }

    fn visible(&self) -> Vec<(usize, usize)> {
        if let Some(index) = self.section.filter(|&i| !self.hidden[i]) {
            (0..self.stories[index].len()).map(|i| (index, i)).collect()
        } else {
            self.front_order().map(|i| (i, 0)).collect()
        }
    }

    pub(super) fn horizontal(&mut self, delta: f32, x: f32, y: f32) -> bool {
        self.tabs.scroll(delta, x, y) || self.ticker.scroll(delta, x, y)
    }

    pub fn scroll(&mut self, delta: f32, x: f32, y: f32) -> bool {
        self.horizontal(delta, x, y) || self.pan(-delta * 55., x, y)
    }

    pub(super) fn pan(&mut self, pixels: f32, x: f32, y: f32) -> bool {
        let Some((body, limit)) = self.story_view else {
            return false;
        };
        if !body.contains(x, y) {
            return false;
        }
        let previous = self.offset;
        let step = pixels.round() as isize;
        self.offset = previous.saturating_add_signed(step).min(limit);
        self.offset != previous
    }
}

/// Only bounded, parsed data crosses back to the window thread. Omitted
/// sections represent failed or absent sources, never a request to clear one.
#[derive(Default)]
struct Update {
    sections: Vec<(usize, Vec<Story>)>,
    saved: String,
    feed_label: Option<String>,
    scores: Vec<Fixture>,
    quotes: Vec<Quote>,
    holidays: [std::collections::BTreeMap<String, String>; 3],
}

impl Update {
    fn from_json(data: &Value) -> Option<Self> {
        let mut update = Self::default();
        for (section, &(key, _)) in SECTIONS[..LOCAL].iter().enumerate() {
            let Some(items) = data[key].as_array() else {
                continue;
            };
            let stories = items
                .iter()
                .take(12)
                .filter_map(|value| {
                    let mut item = story(value)?;
                    if let Some(url) = value["url"]
                        .as_str()
                        .or_else(|| value["link"].as_str())
                        .and_then(|raw| web::article(raw, section, false))
                    {
                        item.url = url.as_str().to_owned();
                    }
                    Some(item)
                })
                .take(6)
                .collect::<Vec<_>>();
            if !stories.is_empty() {
                update.sections.push((section, stories));
            }
        }
        let at = data["at"].as_str().unwrap_or_default();
        update.saved =
            feed::timestamp(at, false).map_or_else(|| feed::published(at), local_time_label);
        if let Some(rows) = data["scores"].as_array() {
            update.scores = rows
                .iter()
                .take(5)
                .map(score)
                .collect::<Option<_>>()
                .unwrap_or_default();
        }
        update.quotes = quotes(&data["prices"], 0).unwrap_or_default();
        for (index, region) in ["england-and-wales", "scotland", "northern-ireland"]
            .iter()
            .enumerate()
        {
            if let Some(days) = data["holidays"][*region].as_object() {
                for (key, value) in days.iter().take(192) {
                    if let Some(day) = Date::parse(key)
                        && let Some(title) = value.as_str()
                    {
                        let title = feed::label(title, 140);
                        if !title.is_empty() {
                            update.holidays[index].insert(day.key(), title);
                        }
                    }
                }
            }
        }
        if update.sections.is_empty()
            && update.scores.is_empty()
            && update.quotes.is_empty()
            && update.holidays.iter().all(|region| region.is_empty())
        {
            return None;
        }
        Some(update)
    }

    fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > EDITION_LIMIT as usize {
            return Err("This edition exceeds 16 MiB.".into());
        }
        let data = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        if data.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<') {
            let feed = feed::parse(data)?;
            let stories = feed
                .items
                .into_iter()
                .take(6)
                .map(|entry| {
                    let (date, published) = entry
                        .epoch
                        .and_then(feed::local_stamp)
                        .unwrap_or((entry.date, entry.published));
                    Story {
                        url: entry
                            .links
                            .iter()
                            .find_map(|link| web::article(link, LOCAL, true))
                            .map_or_else(String::new, |url| url.as_str().to_owned()),
                        title: entry.title,
                        date,
                        published,
                        photo: entry.photo,
                        ..Story::default()
                    }
                })
                .collect();
            return Ok(Self {
                sections: vec![(LOCAL, stories)],
                feed_label: Some(if feed.label.is_empty() {
                    "Local feed".into()
                } else {
                    feed.label
                }),
                ..Self::default()
            });
        }
        let json: Value =
            serde_json::from_slice(data).map_err(|e| format!("Invalid edition JSON · {e}"))?;
        Self::from_json(&json)
            .ok_or_else(|| "No usable stories, scores or GBP prices in this edition.".into())
    }
}

struct Request {
    path: PathBuf,
    cancelled: Arc<AtomicBool>,
}

impl Request {
    fn read(&self) -> Result<Update, String> {
        self.check_cancelled()?;
        let (file, len) = glass_platform::files::edition(&self.path)?;
        let xml = self
            .path
            .extension()
            .and_then(|v| v.to_str())
            .is_some_and(|v| {
                ["xml", "rss", "atom"]
                    .iter()
                    .any(|ext| v.eq_ignore_ascii_case(ext))
            });
        let limit = if xml {
            feed::MAX_BYTES as u64
        } else {
            EDITION_LIMIT
        };
        if len > limit {
            return Err("Choose an edition up to 16 MiB or an RSS or Atom file up to 3 MB.".into());
        }
        let mut bytes = Vec::with_capacity(len as usize);
        let mut file = file.take(limit + 1);
        let mut buffer = [0; 64 * 1024];
        loop {
            self.check_cancelled()?;
            let count = match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(format!("Cannot read this edition · {err}")),
            };
            if bytes.len() + count > limit as usize {
                return Err("This file grew beyond the size limit.".into());
            }
            bytes.extend_from_slice(&buffer[..count]);
        }
        self.check_cancelled()?;
        let mut update = Update::parse(&bytes)?;
        for (_, stories) in &mut update.sections {
            for item in stories {
                self.check_cancelled()?;
                item.validate_picture();
            }
        }
        Ok(update)
    }

    fn check_cancelled(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err("Edition cancelled".into());
        }
        Ok(())
    }
}

/// One worker, one in-flight request and at most one replacement path. The
/// worker never owns UI state, and the window thread never waits for a read.
pub(super) struct Loader {
    send: SyncSender<Request>,
    ready: Receiver<Result<Update, String>>,
    active: Option<Arc<AtomicBool>>,
    next: Option<PathBuf>,
    select_import: bool,
    target: Option<(usize, String)>,
}

impl Loader {
    fn new() -> Result<Self, String> {
        let (send, requests) = sync_channel::<Request>(1);
        let (publish, ready) = sync_channel(1);
        thread::Builder::new()
            .name("Glass editions".into())
            .spawn(move || {
                while let Ok(request) = requests.recv() {
                    if publish.send(request.read()).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("Cannot start the edition reader · {e}"))?;
        Ok(Self {
            send,
            ready,
            active: None,
            next: None,
            select_import: false,
            target: None,
        })
    }

    fn cancel(&mut self) {
        self.next = None;
        if let Some(active) = &self.active {
            active.store(true, Ordering::Relaxed);
        }
    }

    fn start(&mut self, path: PathBuf) -> Result<(), String> {
        let cancelled = Arc::new(AtomicBool::new(false));
        self.send
            .try_send(Request {
                path,
                cancelled: cancelled.clone(),
            })
            .map_err(|_| "The edition reader is unavailable.".to_owned())?;
        self.active = Some(cancelled);
        Ok(())
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Widgets {
    /// Submit a local file for validation and parsing. Repeated choices replace
    /// the pending path, including when the previous result is already queued.
    pub fn load_edition(&mut self, path: &Path) -> Result<(), String> {
        self.cancel_refresh();
        let loader = match &mut self.edition_loader {
            Some(loader) => loader,
            None => self.edition_loader.insert(Loader::new()?),
        };
        loader.select_import = true;
        loader.target = match self.panel {
            Panel::Source(index) => Some((index, plain(&self.input, 25))),
            _ => None,
        };
        if loader.active.is_some() {
            loader.cancel();
            loader.next = Some(path.to_owned());
        } else if let Err(message) = loader.start(path.to_owned()) {
            self.edition_loader = None;
            return Err(message);
        }
        Ok(())
    }

    pub(super) fn cancel_edition(&mut self) {
        if let Some(loader) = &mut self.edition_loader {
            loader.cancel();
        }
    }

    /// Poll without waiting. Stale successes and failures are both discarded.
    pub fn poll_edition(&mut self) -> Option<Result<(), String>> {
        let loader = self.edition_loader.as_mut()?;
        let active = loader.active.as_ref()?;
        let result = match loader.ready.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                let report = loader.next.is_some() || !active.load(Ordering::Relaxed);
                self.edition_loader = None;
                return report.then(|| Err("The edition reader stopped.".into()));
            }
        };
        let cancelled = active.load(Ordering::Relaxed);
        loader.active = None;
        if let Some(path) = loader.next.take() {
            if let Err(message) = loader.start(path) {
                self.edition_loader = None;
                return Some(Err(message));
            }
            return None;
        }
        if cancelled {
            return None;
        }
        let select = loader.select_import;
        let target = loader.target.take();
        Some(result.and_then(|update| self.apply_edition(update, select, target)))
    }

    fn apply_edition(
        &mut self,
        mut update: Update,
        select: bool,
        target: Option<(usize, String)>,
    ) -> Result<(), String> {
        let news = &mut self.news;
        let mut selected = None;
        if let Some(publisher) = update.feed_label {
            let (index, label) = match target {
                Some((index, label)) if index < SLOTS => (index, label),
                _ => (
                    news.free_slot()
                        .ok_or("All eight feed slots are in use. Select a source to replace it.")?,
                    String::new(),
                ),
            };
            let label = if label.is_empty() {
                publisher.clone()
            } else {
                label
            };
            self.web.remove(index);
            news.hidden[index] = false;
            let source = news.override_source(index);
            source.label = label;
            source.publisher.clone_from(&publisher);
            update.sections[0].0 = index;
            selected = Some(index);
            news.status = format!("{} stories · {}", update.sections[0].1.len(), publisher);
        } else if target.is_some() {
            return Err("Choose an RSS or Atom file to replace this section.".into());
        } else {
            news.status = "Local edition".into();
        }
        news.invalidate_links();
        for (index, stories) in update.sections {
            if selected.is_none()
                && let Some(source) = &mut news.sources[index]
            {
                source.original = stories;
                source.saved.clone_from(&update.saved);
                continue;
            }
            if let Panel::Article(section, _) = self.panel
                && section == index
            {
                self.panel = Panel::Article(index, 0);
                self.panel_scroll = 0;
            }
            news.stories[index] = stories;
            self.web.local(index);
            news.saved[index].clone_from(&update.saved);
        }
        if !update.scores.is_empty() {
            news.score_club = None;
            news.scores = update.scores;
            news.score_date.clone_from(&update.saved);
            news.score = 0;
        }
        if !update.quotes.is_empty() {
            news.quotes = update.quotes;
            news.ticker.offset = 0.;
        }
        for (current, days) in self.holiday_dates.iter_mut().zip(update.holidays) {
            if !days.is_empty() {
                *current = days;
            }
        }
        if select {
            news.select(selected);
        }
        Ok(())
    }

    #[cfg(test)]
    fn import_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let update = Update::parse(bytes)?;
        self.apply_edition(update, true, None)
    }

    /// Accept independent updates in the local edition format. An invalid or
    /// empty slot never discards the previous successfully displayed data.
    pub fn update_edition(&mut self, data: &Value) -> bool {
        let Some(update) = Update::from_json(data) else {
            return false;
        };
        self.cancel_edition();
        self.cancel_refresh();
        self.apply_edition(update, false, None).is_ok()
    }

    // Reuse the newspaper cache without fetching or scanning Pictures.
    pub(crate) fn cover_images(&self) -> impl Iterator<Item = (&Arc<[u8]>, &str, String)> {
        self.news
            .front_order()
            .filter(|_| self.prefs.news.images)
            .filter_map(|section| {
                let story = self.news.stories[section].first()?;
                Some((
                    story.photo.as_ref()?,
                    story.title.as_str(),
                    format!("wd:news:{}:0", SECTIONS[section].0),
                ))
            })
    }

    /// The host supplies encoded bytes from its authorised local image provider.
    pub fn set_photo(&mut self, section: &str, index: usize, bytes: Arc<[u8]>) -> bool {
        let Some(slot) = SECTIONS.iter().position(|&(name, _)| name == section) else {
            return false;
        };
        let Some(story) = self.news.stories[slot].get_mut(index) else {
            return false;
        };
        if bytes.is_empty() || bytes.len() > 480_000 {
            return false;
        }
        story.photo = Some(bytes);
        story.remote_photo = false;
        true
    }

    pub(super) fn rename_source(&mut self, index: usize) {
        if let Some(source) = self.news.sources.get_mut(index).and_then(Option::as_mut) {
            source.label = plain(&self.input, 25);
            if source.label.is_empty() {
                source.label.clone_from(&source.publisher);
            }
            self.web.rename(index, &source.label);
            self.news.select(Some(index));
            self.open(Panel::Closed);
        }
    }

    pub(super) fn news_command(&mut self, command: &str) {
        self.prepare_articles();
        if let Some(loader) = &mut self.edition_loader
            && (command == "all" || SECTIONS.iter().any(|&(name, _)| name == command))
        {
            // A tab chosen after opening the file takes precedence.
            loader.select_import = false;
        }
        match command {
            "sources" => self.open(Panel::Sources),
            arg if self.panel == Panel::Sources && arg.starts_with("lead:") => {
                let Ok(i) = arg[5..].parse::<usize>() else {
                    return;
                };
                if self.news.sections().any(|index| index == i) {
                    self.news.lead = (self.news.lead != Some(i)).then_some(i);
                    self.news.select(None);
                    self.web.layout_changed();
                }
            }
            "club" if self.panel == Panel::Settings(super::Kind::Paper) => self.open(Panel::Club),
            arg if self.panel == Panel::Sources && arg.starts_with("visible:") => {
                let Ok(i) = arg[8..].parse::<usize>() else {
                    return;
                };
                if !self.news.configured().any(|index| index == i) {
                    return;
                }
                self.news.hidden[i] ^= true;
                if self.news.hidden[i] && self.news.lead == Some(i) {
                    self.news.lead = None;
                }
                self.web.visibility_changed(i, self.news.hidden[i]);
                self.news
                    .select(self.news.section.filter(|&selected| selected != i));
                self.news.status.clear();
                self.news.invalidate_links();
                if !self.news.hidden[i] {
                    self.load_news_photos();
                }
            }
            arg if arg.starts_with("source:") => {
                let Ok(index) = arg[7..].parse::<usize>() else {
                    return;
                };
                if index < SLOTS {
                    self.open(Panel::Source(index));
                    self.prepare_source(index);
                    if index < LOCAL || self.news.sources[index].is_some() {
                        self.input = self.news.section_name(index).to_owned();
                    }
                }
            }
            "remove" => {
                // A stale button after Back or Close must never target another feed.
                let Panel::Source(i) = self.panel else { return };
                if self.news.sources[i].is_none() || self.loading_source() {
                    return;
                }
                self.cancel_edition();
                self.web.remove(i);
                if self.news.lead == Some(i) {
                    self.news.lead = None;
                }
                if i >= LOCAL {
                    self.news.hidden[i] = false;
                }
                if let Some(source) = self.news.sources[i].take() {
                    self.news.stories[i] = source.original;
                    self.news.saved[i] = source.saved;
                }
                self.news.status.clear();
                self.news.select(None);
                self.open(Panel::Sources);
            }
            "prices" => self.open(Panel::Markets),
            "results" => self.open(Panel::Scores),
            "older" | "newer" if !self.news.scores.is_empty() => {
                let count = self.news.scores.len();
                self.news.score =
                    (self.news.score + if command == "older" { 1 } else { count - 1 }) % count;
            }
            "next" | "previous" => {
                if let Panel::Article(section, i) = self.panel {
                    let count = self.news.stories[section].len();
                    let offset = if command == "next" { 1 } else { count - 1 };
                    self.open(Panel::Article(section, (i + offset) % count));
                }
            }
            "all" => self.news.select(None),
            _ if self.online_action(command) => {}
            _ => {
                if let Some((name, index)) = command.split_once(':')
                    && let Some(section) = SECTIONS.iter().position(|&(key, _)| name == key)
                    && let Ok(i) = index.parse::<usize>()
                    && !self.news.hidden[section]
                    && i < self.news.stories[section].len()
                {
                    self.open(Panel::Article(section, i));
                } else if let Some(i) = SECTIONS.iter().position(|&(key, _)| command == key)
                    && !self.news.hidden[i]
                    && (i < LOCAL || self.news.sources[i].is_some())
                {
                    self.news.select(Some(i));
                }
            }
        }
    }
}

mod render;
pub(super) use render::Sheet;

fn local_time_label(seconds: u64) -> String {
    feed::local_stamp(seconds).map_or_else(|| quote_time(seconds), |(_, label)| label)
}

fn quote_time(seconds: u64) -> String {
    let epoch = Date {
        year: 1970,
        month: 1,
        day: 1,
    };
    let Some(date) = i32::try_from(seconds / 86400)
        .ok()
        .and_then(|days| epoch.add_days(days))
    else {
        return String::new();
    };
    format!(
        "{} {} · {:02}:{:02} UTC",
        date.short(),
        date.year,
        seconds / 3600 % 24,
        seconds / 60 % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Use the real bounded channels without scheduling I/O. Tests decide when
    // each request completes and can reproduce changes made during the read.
    fn reader(widgets: &mut Widgets) -> (Receiver<Request>, SyncSender<Result<Update, String>>) {
        let (send, requests) = sync_channel(1);
        let (publish, ready) = sync_channel(1);
        widgets.edition_loader = Some(Loader {
            send,
            ready,
            active: None,
            next: None,
            select_import: false,
            target: None,
        });
        (requests, publish)
    }

    #[test]
    fn repeated_picks_keep_only_the_latest_and_ignore_stale_success() {
        let mut widgets = Widgets::default();
        let (requests, publish) = reader(&mut widgets);
        widgets.load_edition(Path::new("first.json")).unwrap();
        let first = requests.try_recv().unwrap();
        assert!(widgets.poll_edition().is_none());
        publish
            .send(Update::parse(br#"{"UK":[{"title":"Old"}]}"#))
            .unwrap();
        widgets.load_edition(Path::new("second.json")).unwrap();
        widgets.load_edition(Path::new("third.json")).unwrap();
        assert!(first.check_cancelled().is_err());
        assert!(requests.try_recv().is_err());
        assert!(widgets.poll_edition().is_none());
        assert!(widgets.news.stories[0].is_empty());
        assert_eq!(requests.try_recv().unwrap().path, Path::new("third.json"));
        publish
            .send(Update::parse(br#"{"UK":[{"title":"New"}]}"#))
            .unwrap();
        assert_eq!(widgets.poll_edition(), Some(Ok(())));
        assert_eq!(widgets.news.stories[0][0].title, "New");
        assert!(widgets.poll_edition().is_none());
    }

    #[test]
    fn removed_sources_and_widgets_ignore_pending_results_and_replacements() {
        let rss = br#"<rss><channel><item><title>Headline</title></item></channel></rss>"#;
        for action in ["wd:news:remove", "wd:remove:paper", "wd:reset:paper"] {
            let mut widgets = Widgets::default();
            if action == "wd:news:remove" {
                widgets.import_bytes(rss).unwrap();
                widgets.command("wd:news:source:4");
            }
            let (requests, publish) = reader(&mut widgets);
            widgets.load_edition(Path::new("first.xml")).unwrap();
            let _request = requests.try_recv().unwrap();
            widgets.load_edition(Path::new("replacement.xml")).unwrap();
            widgets.command(action);
            publish.send(Update::parse(rss)).unwrap();
            assert!(widgets.poll_edition().is_none());
            assert!(widgets.news.stories[LOCAL].is_empty());
            assert!(requests.try_recv().is_err());
        }
    }

    #[test]
    fn partial_import_preserves_good_sections_and_the_users_new_panel_and_tab() {
        let mut widgets = Widgets::default();
        assert!(widgets.update_edition(&json!({"UK":[{"title":"Saved"}]})));
        let (requests, publish) = reader(&mut widgets);
        widgets.load_edition(Path::new("partial.json")).unwrap();
        let _request = requests.try_recv().unwrap();
        widgets.command("wd:news:UK");
        widgets.command("wd:choose");
        widgets.key('a');
        publish
            .send(Update::parse(
                br#"{"UK":[],"Technology":[{"title":"New"}]}"#,
            ))
            .unwrap();
        assert_eq!(widgets.poll_edition(), Some(Ok(())));
        assert_eq!(widgets.news.stories[0][0].title, "Saved");
        assert_eq!(widgets.news.stories[3][0].title, "New");
        assert_eq!(widgets.news.section, Some(0));
        assert!(widgets.panel == Panel::Choose);
        assert_eq!(widgets.input, "a");
    }

    #[test]
    fn failed_read_and_disconnected_worker_preserve_the_previous_edition() {
        let mut widgets = Widgets::default();
        assert!(widgets.update_edition(&json!({"UK":[{"title":"Saved"}]})));
        let (requests, publish) = reader(&mut widgets);
        widgets.load_edition(Path::new("bad.json")).unwrap();
        let _request = requests.try_recv().unwrap();
        publish.send(Update::parse(b"{bad")).unwrap();
        assert!(matches!(widgets.poll_edition(), Some(Err(_))));
        widgets.load_edition(Path::new("again.json")).unwrap();
        drop(publish);
        assert!(matches!(widgets.poll_edition(), Some(Err(_))));
        assert!(widgets.edition_loader.is_none());
        assert!(widgets.poll_edition().is_none());
        assert_eq!(widgets.news.stories[0][0].title, "Saved");
    }

    #[test]
    fn afterglow_keeps_the_story_and_footer_inset_on_dark_glass() {
        use glass_ui::view::Paint;
        let mut widgets = Widgets::default();
        assert!(widgets.update_edition(&json!({"UK":[{"title":"News"}]})));
        let area = Rect::new(0., 0., 302., 312.);
        for (rim, own_theme, count) in [(true, 0, 2), (false, 0, 0), (true, 2, 0)] {
            let mut view = View::new(302., 312., (-1., -1.), false);
            view.effects.rim = rim.then_some(0xffffff);
            widgets.prefs.paper.theme = own_theme;
            view.layer("news", area);
            widgets.draw_news(&mut view, area, 0.93, &widgets.sheet(area));
            let cards = view
                .layers
                .iter()
                .flat_map(|l| &l.items)
                .filter(|item| matches!(item.paint, Paint::Fill(15. | 16., 0x101016, 0.6)));
            assert_eq!(cards.count(), count);
        }
    }

    #[test]
    fn next_grid_row_clears_the_taller_photo_card() {
        let mut widgets = Widgets::default();
        widgets.prefs.paper.style = 1;
        let items = json!({"UK":[{"title":"Photo"},{"title":"Text only"},{"title":"Next row"}]});
        assert!(widgets.update_edition(&items));
        widgets.command("wd:news:UK");
        assert!(widgets.set_photo("UK", 0, Arc::from([1_u8])));
        let r = Rect::new(12., 12., 540., 640.);
        let mut view = View::new(580., 700., (-1., -1.), false);
        view.layer("news", r);
        widgets.draw_news(&mut view, r, 0.76, &widgets.sheet(r));
        let card = |action: &str| {
            view.hits
                .iter()
                .find(|hit| hit.action == action)
                .unwrap()
                .rect
        };
        let photo = card("wd:news:UK:0");
        let adjacent = card("wd:news:UK:1");
        let next = card("wd:news:UK:2");
        assert_eq!(photo.height, adjacent.height);
        let title = view.layers.iter().flat_map(|layer| &layer.items).find(|draw| {
            matches!(&draw.paint, glass_ui::view::Paint::Text {value, ..} if value == "Text only")
        }).unwrap().rect;
        assert!((title.y - adjacent.y - adjacent.height * 0.5).abs() < 14.);
        assert_eq!(adjacent.x - (photo.x + photo.width), 8.);
        assert_eq!(next.y - (photo.y + photo.height), 8.);
        assert_eq!(photo.x - r.x, photo.y - r.y);
        assert_eq!(photo.x - r.x, r.x + r.width - adjacent.x - adjacent.width);
    }

    #[test]
    fn paper_height_tracks_real_rows_without_losing_the_resize_cap() {
        use crate::widgets::{Kind, Layout};
        let mut widgets = Widgets::default();
        let layout = |w: &Widgets| Layout::new(w, 1920., 1080., 0.);
        let paper = |w: &Widgets| layout(w).bounds[Kind::Paper as usize];
        let empty = paper(&widgets);
        assert!(empty.height < layout(&widgets).paper_cap);
        assert_eq!(
            widgets.at(empty.x + 30., empty.y + empty.height + 1., 1920., 1080.),
            None
        );
        widgets.edit = true;
        let mut view = View::new(1920., 1080., (-1., -1.), false);
        widgets.draw(&mut view, &Default::default(), &Default::default(), &[]);
        let hit = |action: &str| view.hits.iter().find(|h| h.action == action).unwrap().rect;
        assert_eq!(hit("wd:move:paper"), empty);
        assert_eq!(hit("wd:resize:paper").y, empty.y + empty.height - 22.);
        widgets.drag("wd:move:paper", 0., 900., 1920., 1080.);
        widgets.command("wd:release");
        assert_eq!(paper(&widgets).y + empty.height, 1072.);
        assert_eq!(layout(&widgets).paper_cap, 820.);
        widgets.drag("wd:resize:paper", 0., -220., 1920., 1080.);
        widgets.command("wd:release");
        assert_eq!(layout(&widgets).paper_cap, 600.);
        widgets.edit = false;
        let stories: Vec<_> = (0..12)
            .map(|i| json!({"title": format!("Story {i}")}))
            .collect();
        assert!(widgets.update_edition(&json!({
            "UK": stories, "scores":[{"clubs":[["Home","3"],["Away","0"]]}]
        })));
        widgets.command("wd:news:UK");
        widgets.news.quotes.push(Quote {
            symbol: "BTC".into(),
            value: "£1".into(),
            change: 0.,
            updated: String::new(),
        });
        assert_eq!(paper(&widgets).height, 600.);
        widgets.prefs.news.markets = false;
        let smaller = paper(&widgets);
        assert!(smaller.height < 600.);
        widgets.prefs.news.scores = false;
        assert_eq!(
            smaller.height - paper(&widgets).height,
            600. - smaller.height
        );
        widgets.prefs.news.markets = true;
        widgets.prefs.news.scores = true;
        assert_eq!(paper(&widgets).height, 600.);
        widgets.news.quotes.clear();
        assert_eq!(paper(&widgets).height, smaller.height);
        widgets.news.stories[0].truncate(1);
        assert!(paper(&widgets).height < smaller.height);
        assert_eq!(layout(&widgets).paper_cap, 600.);
    }

    #[test]
    fn empty_edition_controls_fit_a_short_widget_even_with_a_header() {
        let mut widgets = Widgets::default();
        widgets.prefs.paper.scale = 135;
        for width in [300., 630., 920.] {
            for header in ["", "Daily news"] {
                widgets.prefs.news.header = header.into();
                let r = Rect::new(12., 12., width, 250.);
                let mut view = View::new(1024., 300., (-1., -1.), false);
                view.layer("news", r);
                let sheet = widgets.sheet(r);
                widgets.draw_news(&mut view, r, 0.76, &sheet);
                assert!(sheet.height <= r.height);
                let hit =
                    |action: &str| view.hits.iter().find(|h| h.action == action).unwrap().rect;
                let refresh = hit("wd:news:refresh");
                let local = hit("loadEdition");
                let sources = hit("wd:news:sources");
                assert!(local.height >= 20.);
                assert!(local.y >= refresh.y + refresh.height + 7.99);
                assert!(local.y + local.height < sources.y);
                assert_eq!(
                    sources.x - r.x,
                    r.y + sheet.height - sources.y - sources.height
                );
            }
        }
    }

    #[test]
    fn narrow_news_scrolls_content_before_desktop_and_bubbles_at_both_edges() {
        let mut widgets = Widgets::default();
        widgets.prefs.paper.style = 2;
        widgets.prefs.paper.scale = 135;
        let items: Vec<_> = (0..6)
            .map(|i| json!({"title": format!("Story {i}")}))
            .collect();
        assert!(widgets.update_edition(&json!({"UK":items})));
        widgets.command("wd:news:UK");
        widgets.stack_scroll = 400.;
        let mut view = View::new(390., 500., (-1., -1.), false);
        widgets.draw(
            &mut view,
            &crate::settings::Settings::default(),
            &Default::default(),
            &[],
        );
        let (body, limit) = widgets.news.story_view.unwrap();
        let (x, y) = (body.x + 1., body.y + 1.);
        assert!(limit > 0);
        widgets.scroll(-1., x, y, 390., 500.);
        assert!(widgets.news.offset > 0);
        assert_eq!(widgets.stack_scroll, 400.);
        widgets.news.offset = limit;
        widgets.scroll(-1., x, y, 390., 500.);
        assert_eq!(widgets.stack_scroll, 455.);
        widgets.news.offset = 0;
        widgets.draw(
            &mut view,
            &crate::settings::Settings::default(),
            &Default::default(),
            &[],
        );
        widgets.scroll(1., x, y, 390., 500.);
        assert_eq!(widgets.stack_scroll, 400.);
    }

    #[test]
    fn removing_local_feed_preserves_other_sections() {
        let mut widgets = Widgets::default();
        assert!(widgets.update_edition(&json!({"UK":[{"title":"Saved headline"}]})));
        let rss = br#"<rss><channel><title>Local</title><item><title>Second</title></item></channel></rss>"#;
        widgets.import_bytes(rss).unwrap();
        assert_eq!(widgets.news.visible(), [(LOCAL, 0)]);
        assert!(widgets.import_bytes(b"<bad>").is_err());
        assert_eq!(widgets.news.visible(), [(LOCAL, 0)]);
        widgets.command("wd:news:source:4");
        widgets.command("wd:news:sources");
        widgets.command("wd:news:remove");
        assert_eq!(widgets.news.visible(), [(LOCAL, 0)]);
        widgets.command("wd:news:source:4");
        widgets.command("wd:news:remove");
        assert_eq!(widgets.news.visible(), [(0, 0)]);
    }

    #[test]
    fn scaled_reader_caps_art_and_identifies_the_checked_browser_destination() {
        use glass_ui::view::Paint;
        let mut widgets = Widgets::default();
        widgets.news.stories[0].push(Story {
            title: "Headline".into(),
            url: "https://www.bbc.co.uk/story".into(),
            photo: Some(Arc::from(&b"opaque fixture"[..])),
            ..Story::default()
        });
        widgets.command("wd:news:UK:0");
        let area = Rect::new(0., 0., 500., 410.);
        let mut view = View::new(840., 500., (-1., -1.), false);
        view.layer("reader", area);
        view.collect_access = true;
        widgets.news_panel(&mut view, area, 1.5);
        let items = &view.layers[0].items;
        let image = items
            .iter()
            .find(|draw| matches!(draw.paint, Paint::Photo { .. }))
            .unwrap();
        assert!((image.rect.height - 140.).abs() < 0.01);
        assert!(items.iter().any(
            |draw| matches!(&draw.paint, Paint::Text {value, ..} if value == "www.bbc.co.uk")
        ));
        let action = format!("wd:news:{}", widgets.news.article_key(0, 0));
        assert_eq!(view.labels[&action], "Read article on www.bbc.co.uk");
    }

    #[test]
    fn malformed_embedded_images_keep_the_story() {
        for uri in [
            "data:image/png;base64,XXX",
            "data:image/jpeg;base64,AAAA",
            "file:///ignored",
        ] {
            let entry = story(&json!({"title":"Headline", "image":uri})).unwrap();
            assert!(entry.photo.is_none());
            assert_eq!(entry.title, "Headline");
        }
    }

    #[test]
    fn corrupt_and_unrelated_editions_do_not_replace_valid_content() {
        let mut widgets = Widgets::default();
        assert!(
            widgets
                .import_bytes(br#"{"UK":[{"title":"Local headline"}]}"#)
                .is_ok()
        );
        assert!(widgets.import_bytes(b"{bad").is_err());
        assert!(widgets.import_bytes(b"[]").is_err());
        assert!(widgets.import_bytes(br#"{"UK":[]}"#).is_err());
        assert_eq!(widgets.news.stories[0][0].title, "Local headline");
    }

    #[test]
    fn failed_source_keeps_previous_data_while_other_updates_apply() {
        let mut widgets = Widgets::default();
        assert!(!widgets.update_edition(&json!({"UK":[]})));
        assert!(widgets.update_edition(&json!({"UK":[{"title":"First"}]})));
        assert!(
            widgets
                .update_edition(&json!({"UK":[{"title":"  "}],"Technology":[{"title":"Second"}]}))
        );
        assert_eq!(widgets.news.visible(), [(0, 0), (3, 0)]);
        assert_eq!(widgets.news.stories[0][0].title, "First");
        widgets.command("wd:news:Technology:0");
        widgets.command("wd:news:next");
        assert!(widgets.panel == Panel::Article(3, 0));
    }

    #[test]
    fn local_sources_have_independent_tabs_and_can_restore_replaced_sections() {
        let feed = br#"<rss><channel><title>Journal</title><item><title>Story</title></item></channel></rss>"#;
        let mut widgets = Widgets::default();
        assert!(widgets.update_edition(&json!({"UK":[{"title":"Original"}]})));
        widgets
            .apply_edition(
                Update::parse(feed).unwrap(),
                true,
                Some((0, "Local news".into())),
            )
            .unwrap();
        assert_eq!(widgets.news.section_name(0), "Local news");
        assert_eq!(widgets.news.publisher(0), "Journal");
        assert_eq!(widgets.news.stories[0][0].title, "Story");
        widgets.import_bytes(feed).unwrap();
        widgets.import_bytes(feed).unwrap();
        assert_eq!(widgets.news.section, Some(LOCAL + 1));
        widgets.command("wd:news:source:0");
        widgets.command("wd:news:remove");
        assert_eq!(widgets.news.stories[0][0].title, "Original");
        assert_eq!(widgets.news.visible(), [(0, 0), (LOCAL, 0), (LOCAL + 1, 0)]);
    }

    #[test]
    fn tabs_reveal_the_selection_and_scroll_without_moving_the_desktop() {
        let mut widgets = Widgets::default();
        let feed = br#"<rss><channel><title>Additional section</title><item><title>A</title></item></channel></rss>"#;
        widgets.import_bytes(feed).unwrap();
        let mut view = View::new(350., 490., (-1., -1.), false);
        let area = Rect::new(0., 0., 326., 460.);
        widgets.draw_news(&mut view, area, 0., &widgets.sheet(area));
        assert!(widgets.news.tabs.offset > 0.);
        let tab = widgets.news.tabs.area.unwrap();
        assert!(widgets.news.scroll(1., tab.x + 1., tab.y + 1.));
        assert_eq!(widgets.news.offset, 0);
        widgets.command("wd:news:all");
        widgets.draw_news(&mut view, area, 0., &widgets.sheet(area));
        assert_eq!(widgets.news.tabs.offset, 0.);
    }

    #[test]
    fn broken_results_and_holidays_do_not_erase_a_previous_edition() {
        let mut widgets = Widgets::default();
        assert!(widgets.update_edition(&json!({
            "scores":[{"clubs":[["Home","3"],["Away","0"]]}],
            "holidays":{"scotland":{"2031-02-03":"Special day"}}
        })));
        assert!(widgets.update_edition(&json!({
            "UK":[{"title":"Newest"}], "scores":[{"clubs":[["A","1"]]}],
            "holidays":{"scotland":{"bad":""}}
        })));
        assert_eq!(widgets.news.scores[0].goals, "3 – 0");
        assert_eq!(widgets.holiday_dates[1]["2031-02-03"], "Special day");
        assert_eq!(quote_time(0), "1 Jan 1970 · 00:00 UTC");
        assert_eq!(quote_time(951782400), "29 Feb 2000 · 00:00 UTC");
    }

    #[test]
    fn pound_prices_reject_partial_sets_and_format_small_values() {
        assert!(quotes(&json!({"bitcoin":{"gbp":200}}), 0).is_none());
        assert_eq!(market_value(10050.478, 0), "£10,050.48");
        assert_eq!(market_value(0.12345, 0), "£0.1235");
        assert!(bright(0xffffff));
        assert!(!bright(0x18181b));
    }
}
