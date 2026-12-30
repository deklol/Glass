//! Disposable public pictures. The edition is authoritative, including when
//! it changes while the background decoder is running.
use super::*;
use glass_platform::files;
use std::{
    fs,
    io::{self, BufReader, BufWriter, Seek, SeekFrom, Write},
};

const FILE: &str = "news-photos.cache";
const MAGIC: &[u8; 8] = b"GLASSP01";
const LIMIT: usize = 8_000_000;
const MAX_STORIES: usize = SLOTS * 6;
const KEEP_WARM: Duration = Duration::from_secs(30);
// A validated picture can remain in the local cache until its page is needed.
// A missing buffer in a write request means preserve that exact saved key.
type Photos = Vec<(String, Option<Arc<[u8]>>)>;

fn key(index: usize, source: &str, item: &Story) -> String {
    // PublicUrl rejects control characters. Never use a headline or row number.
    format!("{index}\n{source}\n{}\n{}", item.url, item.photo_url)
}

fn open(path: &Path) -> io::Result<BufReader<fs::File>> {
    let (file, len) = files::open_local_file(path).map_err(io::Error::other)?;
    let mut reader = BufReader::new(file);
    let mut header = [0; MAGIC.len()];
    reader.read_exact(&mut header)?;
    if len > LIMIT as u64 || &header != MAGIC {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(reader)
}

// Transfer only the disposable cache on an explicit, validated trial handoff.
// Journals and preferences remain independent. Missing artwork is non-fatal.
pub(crate) fn carry_news_photos(previous: &Path, current: &Path) {
    let from = previous.with_file_name(FILE);
    let to = current.with_file_name(FILE);
    if from.exists() && !to.exists() && open(&from).is_ok() && fs::rename(from, to).is_err() {
        glass_platform::diagnostics::record("news.cache.transfer_failed", 1);
    }
}

fn scan(
    path: &Path,
    mut visit: impl FnMut(String, Arc<[u8]>, u64),
) -> io::Result<BufReader<fs::File>> {
    let mut file = open(path)?;
    let mut size = [0; 4];
    file.read_exact(&mut size)?;
    let count = u32::from_le_bytes(size) as usize;
    if count > MAX_STORIES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut offset = (MAGIC.len() + size.len()) as u64;
    for _ in 0..count {
        file.read_exact(&mut size)?;
        let key_len = u32::from_le_bytes(size) as usize;
        file.read_exact(&mut size)?;
        let len = u32::from_le_bytes(size) as usize;
        if !(1..=32_768).contains(&key_len) || !(24..=480_000).contains(&len) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut identity = vec![0; key_len];
        let mut bytes = files::image_buffer(len);
        file.read_exact(&mut identity)?;
        file.read_exact(Arc::get_mut(&mut bytes).expect("new image buffer"))?;
        offset += (8 + key_len) as u64;
        if let Ok(identity) = String::from_utf8(identity) {
            visit(identity, bytes, offset);
        }
        offset += len as u64;
    }
    Ok(file)
}

fn read(path: &Path, front: Option<&[String]>) -> io::Result<Photos> {
    let mut result = vec![];
    scan(path, |identity, bytes, _| {
        if files::readable_picture(&bytes) {
            let needed = front.is_none_or(|ids| ids.contains(&identity));
            result.push((identity, needed.then_some(bytes)));
        }
    })?;
    Ok(result)
}

// Match the exact, already validated bytes, one file entry at a time. A partial
// cache, an older picture at the same URL or a failed save cannot evict a photo.
type Candidates = Vec<(String, Arc<[u8]>)>;

fn verify(path: &Path, mut candidates: Candidates) -> io::Result<Candidates> {
    let mut verified = vec![];
    scan(path, |id, bytes, _| {
        if let Some(i) = candidates.iter().position(|(key, _)| *key == id) {
            let entry = candidates.swap_remove(i);
            if bytes == entry.1 {
                verified.push(entry);
            }
        }
    })?;
    Ok(verified)
}

fn save(path: &Path, photos: Photos) -> io::Result<()> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    files::local_directory(folder).map_err(io::Error::other)?;
    // Hold the same write-protected file through validation and copying.
    // Retain only offsets, never a second edition's worth of image buffers.
    let mut saved = vec![None; photos.len()];
    let mut source = if photos.iter().any(|(_, bytes)| bytes.is_none()) && path.exists() {
        Some(scan(path, |key, image, offset| {
            for ((id, bytes), slot) in photos.iter().zip(&mut saved) {
                if bytes.is_none()
                    && slot.is_none()
                    && *id == key
                    && files::readable_picture(&image)
                {
                    *slot = Some((offset, image.len()));
                }
            }
        })?)
    } else {
        None
    };
    let mut remaining = LIMIT - MAGIC.len() - 4;
    let entries: Vec<_> = photos
        .into_iter()
        .zip(saved)
        .filter_map(|((id, bytes), old)| {
            let len = bytes
                .as_ref()
                .map(|b| b.len())
                .or_else(|| old.map(|(_, len)| len))?;
            remaining = remaining.checked_sub(id.len() + len + 8)?;
            Some((id, bytes, old, len))
        })
        .collect();
    let count = entries.len();
    crate::settings::atomic_write(path, move |file| {
        let mut out = BufWriter::new(file);
        out.write_all(MAGIC)?;
        out.write_all(&(count as u32).to_le_bytes())?;
        for (id, bytes, old, len) in entries {
            out.write_all(&(id.len() as u32).to_le_bytes())?;
            out.write_all(&(len as u32).to_le_bytes())?;
            out.write_all(id.as_bytes())?;
            if let Some(bytes) = bytes {
                out.write_all(&bytes)?;
            } else if let (Some(reader), Some((offset, _))) = (&mut source, old) {
                reader.seek(SeekFrom::Start(offset))?;
                if io::copy(&mut reader.take(len as u64), &mut out)? != len as u64 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
            } else {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        out.flush()
    })?;
    glass_platform::diagnostics::record("news.photos.saved", count as i64);
    Ok(())
}

enum Completed {
    Loaded(Photos),
    Saved,
    Verified(Candidates),
}

#[derive(Default)]
pub(super) struct Cache {
    path: Option<PathBuf>,
    worker: Option<JoinHandle<io::Result<Completed>>>,
    pending: Option<Photos>,
    browsing: bool,
    release_at: Option<Instant>,
    retry: bool,
}

impl Cache {
    pub(super) fn busy(&self) -> bool {
        self.worker.is_some()
    }

    fn start(
        &mut self,
        task: impl FnOnce() -> io::Result<Completed> + Send + 'static,
    ) -> io::Result<()> {
        self.worker = Some(
            thread::Builder::new()
                .name("Glass newspaper".into())
                .spawn(task)?,
        );
        Ok(())
    }

    fn write(&mut self, path: PathBuf, photos: Photos) -> io::Result<()> {
        self.start(move || save(&path, photos).map(|()| Completed::Saved))
    }

    fn finish_write(&mut self) {
        if let Some(worker) = self.worker.take()
            && !matches!(worker.join(), Ok(Ok(_)))
        {
            glass_platform::diagnostics::record("news.cache.failed", 1);
        }
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        self.finish_write();
        // The pending save may validate older pictures. It needs the worker
        // apartment even when the UI is shutting down.
        if let (Some(path), Some(photos)) = (self.path.take(), self.pending.take()) {
            if self.write(path, photos).is_err() {
                glass_platform::diagnostics::record("news.cache.failed", 1);
            }
            self.finish_write();
        }
    }
}

impl Widgets {
    pub(crate) fn open_news_photos(&mut self, folder: PathBuf) {
        if self.web.read_only {
            return;
        }
        self.web.cache.path = Some(folder.join(FILE));
        self.load_news_photos();
    }

    pub(in crate::widgets) fn prepare_articles(&mut self) {
        if !self.prefs.news.images {
            return;
        }
        self.web.cache.release_at = Some(Instant::now() + KEEP_WARM);
        if self.web.cache.browsing {
            return;
        }
        self.web.cache.browsing = true;
        if self.web.cache.busy() {
            self.web.cache.retry = true;
        } else if self
            .news
            .sections()
            .flat_map(|i| &self.news.stories[i])
            .any(|item| !item.photo_url.is_empty() && item.photo.is_none())
        {
            self.load_news_photos();
        }
    }

    pub(in crate::widgets) fn load_news_photos(&mut self) {
        let Some(path) = self.web.cache.path.clone() else {
            return;
        };
        if !self.prefs.news.images {
            return;
        }
        if self.web.cache.busy() {
            self.web.cache.retry = true;
            return;
        }
        // Keep hidden feeds on disk for later without decoding them into this edition.
        let count = if self.web.cache.browsing { 6 } else { 1 };
        let mut wanted = Vec::new();
        for i in self.news.sections() {
            for story in self.news.stories[i].iter().take(count) {
                if story.photo.is_none() && !story.photo_url.is_empty() {
                    wanted.push(key(i, self.web.photo_source(i), story));
                }
            }
        }
        if !wanted.is_empty()
            && path.exists()
            && self
                .web
                .cache
                .start(move || read(&path, Some(&wanted)).map(Completed::Loaded))
                .is_err()
        {
            self.web.notice = Some(("Could not open saved news pictures.".into(), 4));
        }
    }

    pub(super) fn save_news_photos(&mut self) {
        let Some(path) = self.web.cache.path.clone() else {
            return;
        };
        let mut photos = vec![];
        // Reserve the cache budget for visible front-page photos before
        // secondary stories. Hidden sources can use any remaining space.
        let mut include = |i: usize, item: &Story| {
            // A deferred picture can still exist in the cache before an initial
            // read (for example, when every lead is text only). Preserve only
            // the exact previously verified key. Never save local image bytes.
            if item.remote_photo || (item.photo.is_none() && !item.photo_url.is_empty()) {
                photos.push((key(i, self.web.photo_source(i), item), item.photo.clone()));
            }
        };
        for position in 0..6 {
            for i in self.news.front_order() {
                if let Some(item) = self.news.stories[i].get(position) {
                    include(i, item);
                }
            }
        }
        for i in self.news.configured().filter(|&i| self.news.hidden[i]) {
            for item in self.news.stories[i].iter().take(6) {
                include(i, item);
            }
        }
        if self.web.cache.busy() {
            self.web.cache.pending = Some(photos);
        } else if self.web.cache.write(path, photos).is_err() {
            self.web.notice = Some(("Could not save news pictures.".into(), 4));
        }
    }

    fn reading_section(&self) -> bool {
        self.news.section.is_some() || matches!(self.panel, Panel::Article(..))
    }

    fn check_inactive_photos(&mut self) {
        if self
            .web
            .cache
            .release_at
            .is_none_or(|at| at > Instant::now())
            || self.reading_section()
        {
            return;
        }
        self.web.cache.release_at = None;
        self.web.cache.browsing = false;
        let Some(path) = self.web.cache.path.clone() else {
            return;
        };
        let mut candidates = vec![];
        for (i, stories) in self.news.stories.iter().enumerate() {
            for item in stories.iter().skip(usize::from(!self.news.hidden[i])) {
                if item.remote_photo
                    && !item.photo_url.is_empty()
                    && let Some(bytes) = &item.photo
                {
                    candidates.push((key(i, self.web.photo_source(i), item), bytes.clone()));
                }
            }
        }
        if candidates.is_empty() {
            return;
        }
        let task = move || {
            let matched = verify(&path, candidates).unwrap_or_else(|_| {
                glass_platform::diagnostics::record("news.cache.verify_failed", 1);
                vec![]
            });
            Ok(Completed::Verified(matched))
        };
        if self.web.cache.start(task).is_err() {
            glass_platform::diagnostics::record("news.cache.verify_failed", 1);
        }
    }

    fn release_verified(&mut self, verified: Candidates) {
        if self.web.cache.browsing || self.web.cache.pending.is_some() || self.reading_section() {
            return;
        }
        let mut released = 0;
        for (i, stories) in self.news.stories.iter_mut().enumerate() {
            for item in stories.iter_mut().skip(usize::from(!self.news.hidden[i])) {
                if item.remote_photo
                    && let Some(bytes) = &item.photo
                    && verified.iter().any(|(id, original)| {
                        Arc::ptr_eq(original, bytes)
                            && *id == key(i, self.web.photo_source(i), item)
                    })
                {
                    released += bytes.len();
                    item.photo = None;
                }
            }
        }
        glass_platform::diagnostics::record("news.photos.released_bytes", released as i64);
    }

    pub(crate) fn poll_news_photos(&mut self) -> bool {
        if !self.web.cache.busy() {
            self.check_inactive_photos();
            return false;
        }
        let Some(worker) = self.web.cache.worker.take_if(|task| task.is_finished()) else {
            return false;
        };
        let mut restored = 0;
        let mut deferred = 0;
        match worker.join() {
            Ok(Ok(Completed::Loaded(photos))) => {
                for (i, stories) in self.news.stories.iter_mut().enumerate() {
                    let source = self.web.photo_source(i);
                    for item in stories {
                        if item.photo.is_some() || item.photo_url.is_empty() {
                            continue;
                        }
                        let id = key(i, source, item);
                        if let Some((_, bytes)) = photos.iter().find(|(k, _)| *k == id) {
                            item.photo.clone_from(bytes);
                            item.remote_photo = true;
                            if bytes.is_some() {
                                restored += 1
                            } else {
                                deferred += 1
                            }
                        }
                    }
                }
            }
            Ok(Ok(Completed::Saved)) => {
                self.web.cache.release_at = Some(Instant::now() + KEEP_WARM);
            }
            Ok(Ok(Completed::Verified(verified))) => self.release_verified(verified),
            _ => self.web.notice = Some(("News pictures unavailable. Refresh to retry.".into(), 4)),
        }
        if deferred > 0 {
            glass_platform::diagnostics::record("news.photos.deferred", deferred);
        }
        if restored > 0 {
            glass_platform::diagnostics::record("news.photos.restored", restored);
            if !self.web.cache.browsing {
                self.news.revision = self.news.revision.wrapping_add(1);
            }
        }
        if self.web.cache.pending.take().is_some() {
            self.save_news_photos();
        }
        if !self.web.cache.busy() && std::mem::take(&mut self.web.cache.retry) {
            self.load_news_photos();
        }
        restored > 0
    }
}

impl Web {
    fn photo_source(&self, index: usize) -> &str {
        self.archive
            .feeds
            .get(&index)
            .and_then(|s| s.config.as_ref())
            .map_or("", |c| &c.url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(app: &mut Widgets) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.web.cache.busy() {
            assert!(Instant::now() < deadline);
            app.poll_news_photos();
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn expire(app: &mut Widgets) {
        app.web.cache.release_at = Some(Instant::now());
        app.poll_news_photos();
    }

    #[test]
    fn secondary_only_picture_survives_an_offline_save_before_browsing() {
        let root =
            std::env::temp_dir().join(format!("glass-secondary-{}-{}", std::process::id(), now()));
        fs::create_dir(&root).unwrap();
        let path = root.join(FILE);
        let png = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z/D/PwAG/gL+DHWJ3gAAAABJRU5ErkJggg==").unwrap();
        let second = Story {
            url: "https://example.org/second".into(),
            photo_url: "https://example.org/second.png".into(),
            ..Story::default()
        };
        save(&path, vec![(key(0, "", &second), Some(png.clone().into()))]).unwrap();
        let mut app = Widgets::default();
        app.news.stories[0] = vec![Story::default(), second];
        app.open_news_photos(root.clone());
        drain(&mut app);
        assert!(app.news.stories[0][1].photo.is_none());
        app.save_news_photos();
        drain(&mut app);
        app.prepare_articles();
        drain(&mut app);
        assert_eq!(
            app.news.stories[0][1].photo.as_deref(),
            Some(png.as_slice())
        );
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn idle_pictures_release_only_after_verification_and_reopen_offline() {
        let root =
            std::env::temp_dir().join(format!("glass-idle-{}-{}", std::process::id(), now()));
        fs::create_dir(&root).unwrap();
        let path = root.join(FILE);
        let png = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z/D/PwAG/gL+DHWJ3gAAAABJRU5ErkJggg==").unwrap();
        let mut app = Widgets::default();
        app.open_news_photos(root.clone());
        for i in 0..3 {
            app.news.stories[0].push(Story {
                url: format!("https://example.org/{i}"),
                photo_url: format!("https://example.org/{i}.png"),
                photo: Some(png.clone().into()),
                remote_photo: i != 2,
                ..Story::default()
            });
        }
        app.save_news_photos();
        drain(&mut app);
        let second = Arc::downgrade(app.news.stories[0][1].photo.as_ref().unwrap());
        app.news.select(Some(0));
        expire(&mut app);
        assert!(!app.web.cache.busy());
        app.news.select(None);
        app.panel = Panel::Article(0, 1);
        expire(&mut app);
        assert!(!app.web.cache.busy());
        app.panel = Panel::Closed;

        expire(&mut app);
        assert!(app.web.cache.busy());
        app.prepare_articles();
        drain(&mut app);
        assert!(second.upgrade().is_some());
        expire(&mut app);
        app.save_news_photos();
        drain(&mut app);
        assert!(second.upgrade().is_some());
        expire(&mut app);
        drain(&mut app);
        assert!(second.upgrade().is_none());
        assert!(app.news.stories[0][0].photo.is_some());
        assert!(app.news.stories[0][2].photo.is_some());
        assert!(app.news.stories[0][1].remote_photo);
        app.prepare_articles();
        drain(&mut app);
        assert_eq!(
            app.news.stories[0][1].photo.as_deref(),
            Some(png.as_slice())
        );
        assert!(app.web.batch.is_none());

        // Same URL, different bytes. Neither stale nor damaged backing can evict.
        let id = key(0, "", &app.news.stories[0][1]);
        save(&path, vec![(id, Some(vec![42; 64].into()))]).unwrap();
        expire(&mut app);
        drain(&mut app);
        assert!(app.news.stories[0][1].photo.is_some());
        fs::write(&path, MAGIC).unwrap();
        expire(&mut app);
        drain(&mut app);
        assert!(app.news.stories[0][1].photo.is_some());
        assert!(app.web.notice.is_none());
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn partial_refresh_streams_a_full_cache_in_new_priority_order() {
        let root =
            std::env::temp_dir().join(format!("glass-refresh-{}-{}", std::process::id(), now()));
        fs::create_dir(&root).unwrap();
        let path = root.join(FILE);
        let mut png = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z/D/PwAG/gL+DHWJ3gAAAABJRU5ErkJggg==").unwrap();
        png.resize(480_000, 0);
        let picture = |i: u8| {
            let mut image = png.clone();
            *image.last_mut().unwrap() = i;
            Arc::<[u8]>::from(image)
        };
        save(
            &path,
            (0..16)
                .map(|i| (format!("story-{i}"), Some(picture(i))))
                .collect(),
        )
        .unwrap();
        let mut changes = vec![
            ("story-2".into(), Some(picture(42))),
            ("absent".into(), None),
        ];
        changes.extend(
            (0..16)
                .rev()
                .filter(|&i| i != 2)
                .map(|i| (format!("story-{i}"), None)),
        );
        save(&path, changes).unwrap();
        let mut actual = vec![];
        scan(&path, |id, data, _| {
            actual.push((id, data.len(), *data.last().unwrap()))
        })
        .unwrap();
        assert_eq!(actual.len(), 16);
        assert_eq!(actual[0], ("story-2".into(), 480_000, 42));
        for (row, i) in actual[1..].iter().zip((0..16).rev().filter(|&i| i != 2)) {
            assert_eq!(*row, (format!("story-{i}"), 480_000, i));
        }
        fs::write(&path, MAGIC).unwrap();
        assert!(save(&path, vec![("story-0".into(), None)]).is_err());
        assert_eq!(fs::read(&path).unwrap(), MAGIC);
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn limits_the_whole_file_and_rejects_truncation_and_unreadable_images() {
        let root = std::env::temp_dir().join(format!(
            "glass-photo-budget-{}-{}",
            std::process::id(),
            now()
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join(FILE);
        let bytes: Arc<[u8]> = vec![0; 480_000].into();
        save(
            &path,
            (0..20)
                .map(|i| (i.to_string(), Some(bytes.clone())))
                .collect(),
        )
        .unwrap();
        let len = fs::metadata(&path).unwrap().len() as usize;
        assert!((16 * 480_000..=LIMIT).contains(&len));
        assert!(read(&path, None).unwrap().is_empty());
        fs::write(&path, MAGIC).unwrap();
        assert!(read(&path, None).is_err());
        fs::write(&path, [MAGIC.as_slice(), &u32::MAX.to_le_bytes()].concat()).unwrap();
        assert!(read(&path, None).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
