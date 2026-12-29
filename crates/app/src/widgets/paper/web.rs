//! Manual public updates. The window thread validates requests and publishes
//! complete sections. Only a deliberate action can start network work.
mod cache;
pub(crate) use cache::carry_news_photos;
mod editor;
mod read;
mod store;
pub(super) use read::article;

use super::*;
use glass_platform::public_web::PublicUrl;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::atomic::AtomicUsize,
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const INVALID_URL: &str = "Enter a public HTTPS feed address without credentials.";
const CANCELLED: &str = "Refresh cancelled. Saved data was kept.";
const PHOTO_BUDGET: usize = 8 * 1024 * 1024;
type Holidays = [BTreeMap<String, String>; 3];

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(super) fn score_link(value: &Value) -> String {
    value
        .as_str()
        .and_then(read::sport)
        .map_or_else(String::new, |url| url.as_str().to_owned())
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Config {
    label: String,
    url: String,
    metadata: bool,
    relay: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Section {
    config: Option<Config>,
    publisher: String,
    stories: Vec<Story>,
    at: u64,
}

#[derive(Default)]
pub(in crate::widgets) struct Web {
    editor: editor::Editor,
    batch: Option<Batch>,
    opening: Option<JoinHandle<Result<(), String>>>,
    notice: Option<(String, u64)>,
    archive: store::Archive,
    cache: cache::Cache,
    changed: bool,
    read_only: bool,
    fresh: [bool; SLOTS],
}

enum Topic {
    News(usize, Option<Config>, Vec<Story>),
    Scores,
    Markets,
    Holidays,
}

enum Data {
    News(usize, Section),
    SavedPhotos(usize, Vec<Story>),
    Scores(Vec<Fixture>),
    Markets(Vec<Quote>),
    Holidays(Holidays),
}

struct Worker {
    label: String,
    index: Option<usize>,
    cancel: Arc<AtomicBool>,
    task: JoinHandle<Result<Data, String>>,
}

struct Batch {
    pending: VecDeque<(String, Topic)>,
    workers: Vec<Worker>,
    results: Vec<Data>,
    failed: Vec<String>,
    ignored: [bool; SLOTS],
    cancelled: bool,
    budget: Arc<AtomicUsize>,
    started: Instant,
    expired: bool,
    single: bool,
    images: bool,
}

impl Batch {
    fn new(single: bool, images: bool) -> Self {
        Self {
            pending: VecDeque::new(),
            workers: Vec::with_capacity(3),
            results: vec![],
            failed: vec![],
            ignored: [false; SLOTS],
            cancelled: false,
            budget: Arc::new(AtomicUsize::new(PHOTO_BUDGET)),
            started: Instant::now(),
            expired: false,
            single,
            images,
        }
    }

    fn ignore(&mut self, index: usize) {
        self.ignored[index] = true;
        for worker in &self.workers {
            if worker.index == Some(index) {
                worker.cancel.store(true, Ordering::Release);
            }
        }
    }

    fn stop(&mut self) {
        self.cancelled = true;
        for worker in &self.workers {
            worker.cancel.store(true, Ordering::Release);
        }
    }

    fn launch(&mut self) {
        while self.workers.len() < 3 && !self.cancelled {
            let Some((label, topic)) = self.pending.pop_front() else {
                break;
            };
            let index = match &topic {
                Topic::News(i, ..) if self.ignored[*i] => continue,
                Topic::News(i, ..) => Some(*i),
                _ => None,
            };
            let cancel = Arc::new(AtomicBool::new(false));
            let ticket = Arc::clone(&cancel);
            let budget = Arc::clone(&self.budget);
            let images = self.images;
            let worker = thread::Builder::new()
                .name("Glass public data".into())
                .spawn(move || read::fetch(topic, images, &ticket, &budget));
            match worker {
                Ok(task) => self.workers.push(Worker {
                    label,
                    index,
                    cancel,
                    task,
                }),
                Err(_) => self.failed.push(if self.single {
                    "Could not start the feed reader.".into()
                } else {
                    label
                }),
            }
        }
    }

    fn poll(&mut self) -> bool {
        if !self.cancelled && self.started.elapsed() > Duration::from_secs(90) {
            self.stop();
            self.expired = true;
            self.failed
                .extend(self.pending.drain(..).map(|(name, _)| name));
        }
        for i in (0..self.workers.len()).rev() {
            if !self.workers[i].task.is_finished() {
                continue;
            }
            let Worker {
                label, index, task, ..
            } = self.workers.swap_remove(i);
            let result = task
                .join()
                .unwrap_or_else(|_| Err("The reader stopped.".into()));
            if index.is_some_and(|i| self.ignored[i]) {
                continue;
            }
            match result {
                Ok(result) => {
                    if matches!(result, Data::SavedPhotos(..)) {
                        self.failed.push(label);
                    }
                    self.results.push(result);
                }
                Err(error) => self.failed.push(if self.single { error } else { label }),
            }
        }
        self.launch();
        self.workers.is_empty()
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Web {
    pub(super) fn local(&mut self, index: usize) {
        self.fresh[index] = false;
    }

    pub(super) fn refreshing(&self) -> bool {
        self.batch.is_some()
    }

    pub(super) fn custom(&self, index: usize) -> bool {
        self.archive.feeds.contains_key(&index)
    }

    pub(super) fn remove(&mut self, index: usize) {
        if let Some(batch) = &mut self.batch {
            batch.ignore(index);
        }
        self.changed |= self.archive.feeds.remove(&index).is_some();
        self.local(index);
    }

    pub(super) fn rename(&mut self, index: usize, name: &str) {
        if let Some(config) = self
            .archive
            .feeds
            .get_mut(&index)
            .and_then(|section| section.config.as_mut())
        {
            config.label = name.to_owned();
            if let Some(batch) = &mut self.batch {
                batch.ignore(index);
            }
            self.changed = true;
        }
    }

    fn open_link(&mut self, link: Option<PublicUrl>) {
        if self.opening.is_some() {
            return;
        }
        let Some(link) = link else {
            self.notice = Some(("This publisher link is unavailable.".into(), 4));
            return;
        };
        match thread::Builder::new()
            .name("Glass article".into())
            .spawn(move || link.open())
        {
            Ok(worker) => self.opening = Some(worker),
            Err(_) => self.notice = Some(("Could not start the article opener.".into(), 4)),
        }
    }
}

impl Widgets {
    pub fn set_read_only(&mut self) {
        self.web.read_only = true;
    }

    fn same_source(&self, i: usize, config: Option<&Config>) -> bool {
        match config {
            Some(c) => self
                .web
                .archive
                .feeds
                .get(&i)
                .and_then(|s| s.config.as_ref())
                .is_some_and(|old| old.url == c.url),
            None => self.news.sources[i].is_none(),
        }
    }

    fn news_topic(&self, i: usize, config: Option<Config>) -> Topic {
        let same_source = self.same_source(i, config.as_ref());
        let recover = config.is_none() && self.prefs.news.images;
        let previous = self.news.stories[i]
            .iter()
            .filter(|s| {
                same_source
                    && !s.remote_photo
                    && (s.photo.is_some() || recover && !s.photo_url.is_empty())
            })
            .cloned()
            .collect();
        Topic::News(i, config, previous)
    }

    pub(super) fn public_status(&self) -> String {
        if self.web.refreshing() {
            return "Refreshing…".into();
        }
        let section = self.news.section;
        if self.prefs.news.images
            && self.news.sections().any(|i| {
                section.is_none_or(|index| index == i)
                    && !self.web.fresh[i]
                    && self.news.stories[i].iter().any(|item| {
                        item.photo.is_none() && !item.remote_photo && !item.photo_url.is_empty()
                    })
            })
        {
            return "Saved · Refresh for photos".into();
        }
        if let Some(i) = section
            && !self.news.saved[i].is_empty()
        {
            let status = if self.web.fresh[i] {
                "Updated"
            } else {
                "Saved"
            };
            return format!("{status} · {}", self.news.saved[i]);
        }
        if !self.news.status.is_empty() {
            return self.news.status.clone();
        }
        if self.news.stories.iter().all(Vec::is_empty) {
            "Offline".into()
        } else {
            "Saved".into()
        }
    }

    pub fn news_busy(&self) -> bool {
        self.web.batch.is_some()
            || self.web.opening.is_some()
            || self.web.notice.is_some()
            || self.web.cache.busy()
    }

    pub(in crate::widgets) fn cancel_refresh(&mut self) {
        if let Some(batch) = &mut self.web.batch {
            batch.expired = false;
            batch.stop();
        }
    }

    fn refresh_public(&mut self) {
        if self.web.batch.is_some() || self.panel != Panel::Refresh {
            return;
        }
        self.cancel_edition();
        let mut batch = Batch::new(false, self.prefs.news.images);
        for index in self.news.sections() {
            let config = self
                .web
                .archive
                .feeds
                .get(&index)
                .and_then(|feed| feed.config.clone());
            if self.news.sources[index].is_some() && config.is_none() {
                continue;
            }
            batch.pending.push_back((
                self.news.section_name(index).to_owned(),
                self.news_topic(index, config),
            ));
        }
        batch.pending.extend([
            ("Chelsea results".into(), Topic::Scores),
            ("Markets".into(), Topic::Markets),
            ("Holidays".into(), Topic::Holidays),
        ]);
        batch.launch();
        self.web.batch = Some(batch);
        self.open(Panel::Closed);
    }

    pub fn poll_news(&mut self) -> Option<(String, u64)> {
        if let Some(notice) = self.web.notice.take() {
            return Some(notice);
        }
        if let Some(worker) = self.web.opening.take_if(|task| task.is_finished())
            && let Err(message) = worker
                .join()
                .unwrap_or_else(|_| Err("The article opener stopped.".into()))
        {
            return Some((message, 4));
        }
        let mut batch = self.web.batch.take_if(Batch::poll)?;
        if batch.cancelled && !batch.expired
            || batch.single && !matches!(self.panel, Panel::Source(_))
        {
            self.web.editor.message.clear();
            return Some((CANCELLED.into(), 4));
        }
        if batch.single
            && let Some(message) = batch.failed.pop()
        {
            self.web.editor.message = message.chars().take(180).collect();
            return Some((
                "Could not load that feed. The previous source was kept.".into(),
                4,
            ));
        }
        let mut chosen = None;
        for data in batch.results.drain(..) {
            if let Data::SavedPhotos(index, _) = &data
                && batch.ignored[*index]
            {
                continue;
            }
            if let Data::News(index, section) = &data {
                if batch.ignored[*index] {
                    continue;
                }
                if batch.single {
                    let mode = if self.web.read_only {
                        " for this session"
                    } else {
                        ""
                    };
                    chosen = Some((
                        *index,
                        format!(
                            "Loaded {} stories from {}{mode}",
                            section.stories.len(),
                            section.publisher
                        ),
                    ));
                }
            }
            self.publish(data, true);
        }
        if let Some((index, message)) = chosen {
            self.news.status.clear();
            self.news.select(Some(index));
            self.open(Panel::Closed);
            return Some((message, 4));
        }
        if let Panel::Article(i, _) = self.panel {
            self.news.invalidate_links();
            self.panel = Panel::Article(i, 0);
            self.panel_scroll = 0;
        }
        let message = if batch.failed.is_empty() && !batch.ignored.contains(&true) {
            self.web.archive.front = now();
            self.news.status = format!("Updated {}", local_time_label(self.web.archive.front));
            if self.web.read_only {
                "News, results, holidays and markets refreshed for this session".to_owned()
            } else {
                "News, results, holidays and markets refreshed".to_owned()
            }
        } else if !batch.failed.is_empty() {
            let names = batch.failed.join(", ");
            self.news.status = format!("Failed · {names}");
            format!("Could not refresh {names}. Existing data was kept.")
        } else {
            "Refresh finished. Newer source changes were kept.".to_owned()
        };
        Some((message, 5))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(custom: bool) -> Section {
        let config = custom.then(|| Config {
            label: "Local interest".into(),
            url: "https://example.org/news.xml".into(),
            metadata: true,
            relay: true,
        });
        let entry = Story {
            title: if custom { "Alternate" } else { "Original" }.into(),
            url: if custom {
                "https://example.org/story"
            } else {
                "https://www.bbc.com/story"
            }
            .into(),
            photo_url: "https://example.org/img.jpg".into(),
            photo: Some(Arc::from([1, 2, 3])),
            ..Story::default()
        };
        Section {
            config,
            publisher: "Daily".into(),
            stories: vec![entry],
            at: 1_782_765_000,
        }
    }

    #[test]
    fn failed_publisher_can_recover_saved_photos_without_advancing_the_edition() {
        let mut widgets = Widgets::default();
        let mut old = section(false);
        let photo = old.stories[0].photo.take();
        widgets.publish(Data::News(0, old), false);
        let saved = widgets.news.saved[0].clone();
        let Topic::News(0, None, mut missing) = widgets.news_topic(0, None) else {
            panic!()
        };
        assert_eq!(missing.len(), 1);
        missing[0].photo = photo;
        missing[0].remote_photo = true;
        let mut batch = Batch::new(false, true);
        batch.workers.push(Worker {
            label: "UK".into(),
            index: Some(0),
            cancel: Arc::default(),
            task: thread::spawn(move || Ok(Data::SavedPhotos(0, missing))),
        });
        while !batch.workers[0].task.is_finished() {
            thread::yield_now();
        }
        widgets.web.batch = Some(batch);
        let (message, _) = widgets.poll_news().unwrap();
        assert!(message.contains("Could not refresh UK"));
        assert!(widgets.news.stories[0][0].photo.is_some());
        assert!(!widgets.web.fresh[0]);
        assert_eq!(widgets.news.saved[0], saved);
        assert_eq!(widgets.web.archive.front, 0);
        assert!(widgets.take_news_save().is_some());
    }

    #[test]
    fn refresh_keeps_a_failed_picture_only_for_the_same_source_and_story() {
        let mut widgets = Widgets::default();
        let mut original = section(true);
        original.stories[0].remote_photo = true;
        let photo = original.stories[0].photo.clone().unwrap();
        widgets.publish(Data::News(0, original), true);
        let mut next = section(true);
        next.stories[0].photo = None;
        next.stories[0].title = "Updated headline".into();
        let mut other = next.stories[0].clone();
        other.url.push_str("-different");
        next.stories.insert(0, other);
        widgets.publish(Data::News(0, next.clone()), true);
        let stories = &widgets.news.stories[0];
        assert!(stories[0].photo.is_none());
        assert!(stories[1].remote_photo);
        assert!(Arc::ptr_eq(stories[1].photo.as_ref().unwrap(), &photo));
        let mut changed = next.clone();
        changed.stories[1].photo_url.push_str("?new");
        widgets.publish(Data::News(0, changed), true);
        assert!(widgets.news.stories[0][1].photo.is_none());
        next.stories[1].photo = Some(photo);
        next.stories[1].remote_photo = true;
        widgets.publish(Data::News(0, next.clone()), true);
        next.stories[1].photo = None;
        next.stories[1].remote_photo = false;
        next.config.as_mut().unwrap().url.push_str("?other");
        widgets.publish(Data::News(0, next), true);
        assert!(widgets.news.stories[0][1].photo.is_none());
    }

    #[test]
    fn secondary_photos_survive_a_front_page_save_and_load_offline_on_demand() {
        let path =
            std::env::temp_dir().join(format!("glass-pages-{}-{}", std::process::id(), now()));
        std::fs::create_dir(&path).unwrap();
        let image = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z/D/PwAG/gL+DHWJ3gAAAABJRU5ErkJggg==").unwrap();
        let mut edition = section(false);
        edition.stories[0].photo = Some(image.clone().into());
        edition.stories[0].remote_photo = true;
        let mut more = edition.stories[0].clone();
        more.url.push_str("/next");
        edition.stories.push(more);
        let mut first = Widgets::default();
        first.open_news_photos(path.clone());
        first.publish(Data::News(0, edition), true);
        let saved = first.take_news_save().unwrap();
        drop(first);

        let wait = |app: &mut Widgets| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while app.web.cache.busy() {
                assert!(Instant::now() < deadline);
                app.poll_news_photos();
                thread::sleep(Duration::from_millis(1));
            }
        };
        let mut app = Widgets::default();
        app.restore_news(&saved);
        app.open_news_photos(path.clone());
        wait(&mut app);
        assert_eq!(
            app.news.stories[0][0].photo.as_deref(),
            Some(image.as_slice())
        );
        assert!(app.news.stories[0][1].remote_photo);
        assert!(app.news.stories[0][1].photo.is_none());
        assert!(!app.public_status().contains("Refresh for photos"));
        app.save_news_photos();
        app.news_command(SECTIONS[0].0);
        wait(&mut app);
        assert!(app.web.batch.is_none());
        assert_eq!(
            app.news.stories[0][1].photo.as_deref(),
            Some(image.as_slice())
        );
        drop(app);
        std::fs::remove_file(path.join("news-photos.cache")).unwrap();
        std::fs::remove_dir(path).unwrap();
    }

    #[test]
    fn offline_photos_follow_the_edition_through_a_trial_reload() {
        use glass_ui::view::Paint;
        use std::fs;
        let root =
            std::env::temp_dir().join(format!("glass-news-{}-{}", std::process::id(), now()));
        fs::create_dir(&root).unwrap();
        let next = root.join("next");
        fs::create_dir(&next).unwrap();
        let mut first = Widgets::default();
        first.open_news_photos(root.clone());
        let mut edition = section(false);
        let image = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z/D/PwAG/gL+DHWJ3gAAAABJRU5ErkJggg==").unwrap();
        edition.stories[0].photo = Some(image.clone().into());
        edition.stories[0].remote_photo = true;
        first.publish(Data::News(0, edition), true);
        let mut embedded = section(true);
        embedded.stories[0].photo = Some(image.clone().into());
        first.publish(Data::News(1, embedded), true);
        let saved = first.take_news_save().unwrap();
        drop(first);
        carry_news_photos(&root.join("settings.json"), &next.join("settings.json"));
        let mut second = Widgets::default();
        second.restore_news(&saved);
        second.prefs.news.images = false;
        second.open_news_photos(next.clone());
        assert!(!second.web.cache.busy());
        second.prefs.news.images = true;
        second.load_news_photos();
        let until = Instant::now() + Duration::from_secs(5);
        while second.web.cache.busy() {
            assert!(Instant::now() < until);
            second.poll_news_photos();
            thread::sleep(Duration::from_millis(1));
        }
        assert!(second.web.batch.is_none());
        assert!(second.news.stories[1][0].photo.is_none());
        assert_eq!(
            second.news.stories[0][0].photo.as_deref(),
            Some(image.as_slice())
        );
        let area = Rect::new(0., 0., 540., 640.);
        let mut view = View::new(600., 700., (-1., -1.), false);
        view.layer("news", area);
        second.draw_news(&mut view, area, 0.76, &second.sheet(area));
        assert!(
            view.layers.iter().flat_map(|l| &l.items).any(
                |draw| matches!(&draw.paint, Paint::Photo { pixels, .. } if **pixels == image)
            )
        );
        fs::remove_file(next.join("news-photos.cache")).unwrap();
        fs::remove_dir(next).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn restore_shows_saved_sections_without_photos_or_network_work() {
        let mut news = Widgets::default();
        news.publish(Data::News(0, section(false)), true);
        news.publish(Data::News(0, section(true)), true);
        let saved = news.take_news_save().unwrap();
        assert!(saved["feeds"]["0"]["stories"][0].get("photo").is_none());
        assert!(news.take_news_save().is_none());
        let mut restored = Widgets::default();
        restored.restore_news(&saved);
        assert_eq!(restored.news.section_name(0), "Local interest");
        assert!(restored.news.stories[0][0].photo.is_none());
        assert_eq!(restored.public_status(), "Saved · Refresh for photos");
        assert!(!restored.news_busy());
        assert!(restored.take_news_save().is_none());
        restored.command("wd:news:source:0");
        assert!(restored.editing_feed_url());
        restored.command("wd:news:remove");
        assert_eq!(restored.news.stories[0][0].title, "Original");
        assert!(restored.take_news_save().unwrap()["feeds"]["0"].is_null());
    }

    #[test]
    fn corrupt_or_private_addresses_cannot_become_saved_requests() {
        let mut source = Widgets::default();
        source.publish(Data::News(0, section(false)), true);
        source.publish(Data::News(LOCAL, section(true)), true);
        let mut saved = source.take_news_save().unwrap();
        saved["feeds"]["4"]["config"]["url"] = "https://local.lan/feed".into();
        saved["originals"]["0"]["stories"][0]["url"] = "https://other.org/fake".into();
        let mut restored = Widgets::default();
        restored.restore_news(&saved);
        assert!(restored.news.visible().is_empty());
        assert!(!restored.news_busy());
    }

    #[test]
    fn opening_the_confirm_sheet_or_pasting_a_url_does_not_contact_a_server() {
        let mut widgets = Widgets::default();
        widgets.command("wd:news:refresh");
        assert!(widgets.panel == Panel::Refresh);
        widgets.command("wd:backdrop");
        assert!(widgets.panel == Panel::Closed);
        widgets.command("wd:news:source:4");
        widgets.paste_feed("https://example.org/feed");
        widgets.command("wd:news:metadata");
        widgets.command("wd:news:relay");
        widgets.key('\r');
        assert!(!widgets.news_busy());
        widgets.command("wd:news:address");
        widgets.paste_feed("https://example.org/?access_token=private");
        widgets.command("wd:news:load");
        assert!(!widgets.news_busy());
        assert_eq!(widgets.web.editor.message, INVALID_URL);
        assert!(widgets.take_news_save().is_none());
    }

    #[test]
    fn leaving_the_source_form_discards_an_already_completed_replacement() {
        let mut widgets = Widgets::default();
        widgets.publish(Data::News(0, section(false)), false);
        widgets.command("wd:news:source:0");
        let mut replacement = Batch::new(true, false);
        replacement.results.push(Data::News(0, section(true)));
        widgets.web.batch = Some(replacement);
        widgets.command("wd:news:sources");
        assert_eq!(widgets.poll_news(), Some((CANCELLED.into(), 4)));
        assert_eq!(widgets.news.stories[0][0].title, "Original");
        assert!(widgets.take_news_save().is_none());
    }

    #[test]
    fn removing_a_feed_stops_only_its_own_active_ticket() {
        let mut widgets = Widgets::default();
        let mut batch = Batch::new(false, true);
        for index in [0, LOCAL] {
            batch.workers.push(Worker {
                label: String::new(),
                index: Some(index),
                cancel: Arc::default(),
                task: thread::spawn(|| Err("No request".into())),
            });
        }
        widgets.web.batch = Some(batch);
        widgets.web.remove(LOCAL);
        let batch = widgets.web.batch.as_ref().unwrap();
        assert!(!batch.workers[0].cancel.load(Ordering::Acquire));
        assert!(batch.workers[1].cancel.load(Ordering::Acquire));
        assert!(batch.ignored[LOCAL]);
    }

    #[test]
    fn source_and_navigation_changes_invalidate_links_without_reusing_remote_photos() {
        let mut widgets = Widgets::default();
        let mut original = section(false);
        original.stories[0].remote_photo = true;
        widgets.publish(Data::News(0, original), false);
        let Topic::News(_, _, saved) = widgets.news_topic(0, None) else {
            panic!()
        };
        assert!(saved.is_empty());
        widgets.command("wd:news:UK:0");
        let reader = widgets.news.article_key(0, 0);
        let result = widgets.news.score_key(0);
        widgets.command("wd:news:next");
        assert_ne!(widgets.news.article_key(0, 0), reader);
        let next = widgets.news.article_key(0, 0);
        widgets.publish(Data::News(0, section(true)), true);
        assert_ne!(widgets.news.article_key(0, 0), next);
        assert_ne!(widgets.news.score_key(0), result);
        let replacement = Config {
            url: "https://other.org/news.xml".into(),
            ..Config::default()
        };
        let Topic::News(_, _, saved) = widgets.news_topic(0, Some(replacement)) else {
            panic!()
        };
        assert!(saved.is_empty());
        widgets.command("wd:news:source:0");
        widgets.command("wd:news:remove");
        assert!(widgets.news.stories[0][0].photo.is_none());
    }

    #[test]
    fn local_replacement_and_session_only_mode_cannot_leak_photos_or_settings() {
        let mut widgets = Widgets::default();
        widgets.set_read_only();
        widgets.publish(Data::News(0, section(true)), true);
        let file = br#"<rss><channel><title>Other</title><item><title>Alternate</title></item></channel></rss>"#;
        widgets
            .apply_edition(Update::parse(file).unwrap(), true, Some((0, String::new())))
            .unwrap();
        assert!(widgets.news.stories[0][0].photo.is_none());
        assert!(!widgets.web.custom(0));
        assert!(widgets.take_news_save().is_none());
    }

    #[test]
    fn single_feed_publication_selects_the_source_and_restores_its_choices() {
        let mut widgets = Widgets::default();
        widgets.command("wd:news:source:4");
        let mut batch = Batch::new(true, false);
        batch.results.push(Data::News(LOCAL, section(true)));
        widgets.web.batch = Some(batch);
        let (notice, seconds) = widgets.poll_news().unwrap();
        assert_eq!(seconds, 4);
        assert!(notice.contains("Daily"));
        assert!(widgets.panel == Panel::Closed);
        assert_eq!(widgets.news.section, Some(LOCAL));
        widgets.command("wd:news:source:4");
        let area = Rect::new(0., 0., 584., 494.);
        let mut view = View::new(620., 575., (-1., -1.), false);
        view.layer("feed", area);
        view.collect_access = true;
        widgets.news_panel(&mut view, area, 1.);
        assert!(view.checked["wd:news:relay"]);
        assert!(view.checked["wd:news:metadata"]);
        assert!(view.hits.iter().any(|hit| hit.action == "wd:news:remove"));
        assert!(!widgets.news_busy());
    }

    #[test]
    fn independent_refresh_keeps_failed_and_removed_sources_and_front_time() {
        let mut widgets = Widgets::default();
        widgets.publish(Data::News(0, section(false)), false);
        widgets.publish(Data::News(LOCAL, section(true)), false);
        widgets.web.archive.front = 120;
        let mut batch = Batch::new(false, true);
        batch.results.push(Data::News(LOCAL, section(true)));
        batch.results.push(Data::News(3, section(false)));
        batch.failed.push("UK".into());
        widgets.web.batch = Some(batch);
        widgets.command("wd:news:source:4");
        widgets.command("wd:news:remove");
        let (notice, seconds) = widgets.poll_news().unwrap();
        assert!(notice.contains("UK"));
        assert_eq!(seconds, 5);
        assert_eq!(widgets.news.visible(), [(0, 0), (3, 0)]);
        assert_eq!(widgets.web.archive.front, 120);
        assert!(widgets.take_news_save().is_some());
        assert!(!widgets.news_busy());
    }
}
