use super::{Control, ISLANDS, Settings, WIDGETS, control, valid_text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, Error, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::Ordering,
        mpsc::{SyncSender, TrySendError, sync_channel},
    },
    thread::{self, JoinHandle},
};

const LIMIT: usize = 1024 * 1024;
const VERSION: u8 = 1;

#[derive(Default)]
pub struct Writer {
    worker: Option<Worker>,
    failure: Option<(ErrorKind, String)>,
}

struct Worker {
    pending: Arc<Pending>,
    wake: SyncSender<()>,
    thread: JoinHandle<io::Result<()>>,
}

#[derive(Default)]
struct Pending(Mutex<Option<Settings>>);

impl Pending {
    // Keep cloning, disposal, serialization and I/O outside this exchange.
    fn exchange(&self, next: Option<Settings>) -> io::Result<Option<Settings>> {
        let mut slot = self
            .0
            .lock()
            .map_err(|_| Error::other("Settings queue failed"))?;
        Ok(std::mem::replace(&mut *slot, next))
    }
}

impl Worker {
    fn start() -> io::Result<Self> {
        let pending = Arc::new(Pending::default());
        let slot = pending.clone();
        let (wake, signals) = sync_channel(1);
        let thread = thread::Builder::new()
            .name("Glass preferences".into())
            .spawn(move || {
                while signals.recv().is_ok() {
                    if let Some(settings) = slot.exchange(None)? {
                        settings.save()?;
                    }
                }
                Ok(())
            })?;
        Ok(Self {
            pending,
            wake,
            thread,
        })
    }
}

impl Writer {
    pub fn submit(&mut self, settings: &Settings) -> io::Result<()> {
        self.check()?;
        let worker = match &mut self.worker {
            Some(worker) => worker,
            slot @ None => slot.insert(Worker::start().inspect_err(|error| {
                self.failure = Some((error.kind(), error.to_string()));
            })?),
        };
        // A full signal channel already guarantees a wake-up for this slot.
        drop(worker.pending.exchange(Some(settings.snapshot()))?);
        match worker.wake.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) => Ok(()),
            Err(TrySendError::Disconnected(())) => self.finish(),
        }
    }

    pub fn check(&mut self) -> io::Result<()> {
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.thread.is_finished())
        {
            return self.finish();
        }
        self.status()
    }

    fn status(&self) -> io::Result<()> {
        match &self.failure {
            Some((kind, message)) => Err(Error::new(*kind, message.clone())),
            None => Ok(()),
        }
    }

    pub fn finish(&mut self) -> io::Result<()> {
        if let Some(worker) = self.worker.take() {
            // Disconnect only after publishing the final wake-up. The receiver
            // drains that wake-up before returning its disconnection error.
            drop(worker.wake);
            let result = worker
                .thread
                .join()
                .unwrap_or_else(|_| Err(Error::other("Settings writer panicked")));
            if let Err(error) = result {
                self.failure = Some((error.kind(), error.to_string()));
            }
        }
        self.status()
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document<T> {
    version: u8,
    revision: u64,
    settings: T,
}

fn path() -> io::Result<&'static PathBuf> {
    // Load resolves the package folder on the STA. The writer needs no apartment.
    static PATH: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| glass_platform::settings_folder().map(|dir| dir.join("settings.json")))
        .as_ref()
        .ok_or_else(|| Error::new(ErrorKind::NotFound, "Glass data folder unavailable"))
}

fn invalid() -> Error {
    Error::new(
        ErrorKind::InvalidData,
        "Invalid or unsupported Glass settings",
    )
}

// Each feature owns its internal format. Bound the tree before writing, and
// check the shared fields that this module reads or edits directly.
fn bounded(value: &Value, depth: u8, budget: &mut usize) -> bool {
    // Charge for each node and string so a small set of very large strings
    // cannot bypass the aggregate limit.
    let cost = 16 + value.as_str().map_or(0, str::len);
    if depth == 0 || *budget < cost {
        return false;
    }
    *budget -= cost;
    match value {
        Value::Array(items) => items.iter().all(|v| bounded(v, depth - 1, budget)),
        Value::Object(map) => map.iter().all(|(key, v)| {
            if key.len() > 1024 || *budget < key.len() {
                return false;
            }
            *budget -= key.len();
            bounded(v, depth - 1, budget)
        }),
        Value::String(text) => text.len() <= 65536,
        _ => true,
    }
}

fn string_list(value: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|items| items.iter().all(Value::is_string))
}

pub(super) fn valid_extra(key: &str, value: &Value) -> bool {
    if key.is_empty()
        || key.len() > 64
        || key.contains(char::is_control)
        || !bounded(value, 16, &mut (LIMIT / 2))
    {
        return false;
    }
    match key {
        "hidden" | "tray" => string_list(value),
        "hiddenCaptures" => value
            .as_array()
            .is_some_and(|items| items.len() <= 256 && items.iter().all(Value::is_i64)),
        "news" => value.is_object(),
        "localApps" => value.as_object().is_some_and(|items| {
            items.len() <= 128
                && items.values().all(|r| {
                    r["source"]
                        .as_str()
                        .is_some_and(|s| s.len() <= 1024 && !s.contains(char::is_control))
                        && r["target"]
                            .as_array()
                            .is_some_and(|id| id.len() == 4 && id.iter().all(Value::is_u64))
                })
        }),
        "home" => {
            value.is_object()
                && value.get("todo").is_none_or(|tasks| {
                    tasks.as_array().is_some_and(|items| {
                        items
                            .iter()
                            .all(|task| task["text"].is_string() && task["done"].is_boolean())
                    })
                })
                && value.get("launcher").is_none_or(|pins| {
                    pins.is_object()
                        && crate::panels::start::folders::valid_saved(pins)
                        && ["bar", "start", "recent", "hidden", "tray"]
                            .iter()
                            .all(|key| pins.get(*key).is_none_or(string_list))
                })
        }
        "desktops" => {
            value.is_object()
                && value.get("snapToGrid").is_none_or(Value::is_boolean)
                && value.get("agenda").is_none_or(|days| {
                    days.as_object()
                        .is_some_and(|dates| dates.values().all(string_list))
                })
                && WIDGETS.iter().all(|(id, _, _)| {
                    value.get(*id).is_none_or(|widget| {
                        widget.is_object()
                            && widget
                                .get("opacity")
                                .is_none_or(|v| v.as_u64().is_some_and(|v| v <= 100))
                            && widget.get("textOnly").is_none_or(Value::is_boolean)
                    })
                })
        }
        _ => true,
    }
}

pub(super) fn valid_setting(key: &str, value: &Value) -> bool {
    match control(key) {
        Some(Control::Range(min, max, _)) => value.as_i64().is_some_and(|v| {
            (i64::from(min)..=i64::from(max)).contains(&v) && (key != "pillWidth" || v % 5 == 0)
        }),
        Some(Control::Toggle(_)) => value.is_boolean(),
        _ => value.as_str().is_some_and(|text| valid_text(key, text)),
    }
}

impl Settings {
    pub(super) fn validate(&self) -> io::Result<()> {
        if self.rejected.is_some()
            || !self.valid_custom_pills()
            || !self.valid_profiles()
            || !self.valid_appearances()
            || self.order.len() > ISLANDS.len() + self.custom.len()
            || self
                .order
                .iter()
                .enumerate()
                .any(|(i, id)| self.pill_name(id).is_none() || self.order[..i].contains(id))
            || ["apps", "pill", "status"]
                .iter()
                .any(|id| !self.order.iter().any(|item| item == id))
            || self.values.iter().any(|(k, v)| !valid_setting(k, v))
            || self
                .pill_opacity
                .iter()
                .any(|(id, &level)| self.pill_name(id).is_none() || level > 100)
            || self.number("iconSize") > self.number("size") - 4
            || self.extra.len() > 64
            || self.extra.iter().any(|(k, v)| !valid_extra(k, v))
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn load() -> io::Result<Self> {
        let path = path()?;
        let mut settings = if glass_platform::diagnostics::desktop_trial()
            && let Ok(previous) = std::env::var("GLASS_PREVIOUS_TRIAL")
            && !path.try_exists()?
        {
            Self::carry_forward(path, &previous)?
        } else {
            Self::read(path)?
        };
        // Only the UI apartment decodes artwork. The writer rechecks revision
        // numbers without allocating a second image or needing COM.
        if let Some(value) = settings.extra("startPicture") {
            use base64::{Engine, engine::general_purpose::STANDARD};
            settings.start_picture = value
                .as_str()
                .and_then(|s| STANDARD.decode(s).ok())
                .filter(|bytes| glass_platform::files::valid_icon_picture(bytes))
                .map(Arc::from);
            if settings.start_picture.is_none() {
                glass_platform::diagnostics::record("start.picture_invalid", 1);
            }
        }
        Ok(settings)
    }

    pub(super) fn fits_next_save(&self) -> bool {
        let doc = Document {
            version: VERSION,
            revision: u64::MAX,
            settings: self,
        };
        serde_json::to_vec(&doc).is_ok_and(|bytes| bytes.len() <= LIMIT)
    }

    // A supervised reload can seed its new, private journal from one sibling.
    // Keep the original immutable and start an independent revision sequence.
    fn carry_forward(path: &Path, previous: &str) -> io::Result<Self> {
        if !previous.starts_with("desktop-")
            || previous.len() > 64
            || !previous
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(invalid());
        }
        let root = path.ancestors().nth(3).ok_or_else(invalid)?;
        let source = root
            .join(previous)
            .join("preferences")
            .join("settings.json");
        let (file, len) = glass_platform::files::edition(&source).map_err(|_| invalid())?;
        if len > LIMIT as u64 {
            return Err(invalid());
        }
        let mut bytes = Vec::with_capacity(len as usize);
        file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() != len as usize {
            return Err(invalid());
        }
        let settings = Self::decode(&bytes)?;
        settings.revision.store(0, Ordering::Relaxed);
        settings.write(path)?;
        crate::widgets::carry_news_photos(&source, path);
        Ok(settings)
    }

    fn read(path: &Path) -> io::Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > LIMIT {
            return Err(invalid());
        }
        Self::decode(&bytes)
    }

    fn decode(bytes: &[u8]) -> io::Result<Self> {
        let mut doc: Document<Self> = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if doc.version != VERSION || doc.revision == 0 {
            return Err(invalid());
        }
        // DEV85 stored an independent opt-in for the retired Ctrl+Space pair.
        // Keep the user's switcher preference and reject malformed legacy data.
        if doc
            .settings
            .values
            .remove("globalSwitch")
            .is_some_and(|old| !old.is_boolean())
        {
            return Err(invalid());
        }
        // Earlier versions had two switches controlling the same alert destination.
        match doc.settings.values.remove("quiet") {
            Some(Value::Bool(true)) => {
                if doc
                    .settings
                    .values
                    .get("inPill")
                    .is_some_and(|v| !v.is_boolean())
                {
                    return Err(invalid());
                }
                doc.settings.values.insert("inPill".into(), false.into());
            }
            None | Some(Value::Bool(false)) => {}
            _ => return Err(invalid()),
        }
        doc.settings.validate()?;
        // Only pre-voice layouts lack an explicit link state when Discord is absent.
        if !doc.settings.values.contains_key("discordLink") {
            doc.settings.include_discord();
        }
        // Never attach a legacy link without its original ID to a new publisher.
        if doc.settings.text("discordApp").is_empty() && doc.settings.enabled("discordLink") {
            doc.settings.toggle("discordLink");
        }
        if doc.settings.text("gmailApp").is_empty() && doc.settings.enabled("gmailLink") {
            doc.settings.toggle("gmailLink");
        }
        if doc.settings.text("spotifyApp").is_empty() && doc.settings.enabled("spotifyLink") {
            doc.settings.toggle("spotifyLink");
        }
        doc.settings.revision.store(doc.revision, Ordering::Relaxed);
        Ok(doc.settings)
    }

    pub fn save(&self) -> io::Result<()> {
        self.write(path()?)
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        self.validate()?;
        fs::create_dir_all(path.parent().ok_or_else(invalid)?)?;
        // Hold the lock across validation and replacement. A second instance
        // must reload before it can overwrite another instance's changes.
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock()
            .map_err(|error| Error::new(ErrorKind::WouldBlock, error))?;
        let current = Self::read(path)?.revision.load(Ordering::Relaxed);
        if current != self.revision.load(Ordering::Relaxed) {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                "Glass settings changed since opening",
            ));
        }
        let revision = current.checked_add(1).ok_or_else(invalid)?;
        let document = Document {
            version: VERSION,
            revision,
            settings: self,
        };
        let bytes = serde_json::to_vec(&document).map_err(Error::other)?;
        if bytes.len() > LIMIT {
            return Err(invalid());
        }
        atomic_write(path, |file| file.write_all(&bytes))?;
        self.revision.store(revision, Ordering::Relaxed);
        Ok(())
    }
}

pub(crate) fn atomic_write(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let pending = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = File::create_new(&pending)?;
    let result = write(&mut file).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result.and_then(|()| fs::rename(&pending, path)) {
        let _ = fs::remove_file(&pending);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn start_picture_is_bounded_and_reversible_without_changing_the_original_file() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let picture: Arc<[u8]> = Arc::from(&include_bytes!("../../assets/gmail.png")[..]);
        let mut cfg = Settings::default();
        cfg.set_start_picture(picture.clone()).unwrap();
        assert!(
            cfg.set_start_picture(vec![0; glass_platform::files::START_PICTURE_LIMIT + 1].into())
                .is_err()
        );
        let document = serde_json::to_vec(&Document {
            version: VERSION,
            revision: 1,
            settings: &cfg,
        })
        .unwrap();
        let mut restored = Settings::decode(&document).unwrap();
        let saved = restored.extra("startPicture").unwrap().as_str().unwrap();
        assert_eq!(STANDARD.decode(saved).unwrap().as_slice(), picture.as_ref());
        cfg.set_text("startIcon", "Windows");
        assert!(cfg.extra("startPicture").is_none() && cfg.start_picture.is_none());
        restored.preset("reset");
        assert!(restored.extra("startPicture").is_none());
    }

    #[test]
    fn trial_reload_preserves_preferences_without_sharing_the_origin() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("glass-reload-{}", std::process::id()));
        fs::create_dir(&root)?;
        let first = root.join("desktop-first/preferences/settings.json");
        let second = root.join("desktop-second/preferences/settings.json");
        let mut cfg = Settings::default();
        cfg.set_text("stripColor", "#1177ee");
        cfg.set_number("mediaPulseStrength", 72);
        cfg.write(&first)?;
        assert!(Settings::carry_forward(&second, "desktop-../first").is_err());
        let mut next = Settings::carry_forward(&second, "desktop-first")?;
        assert_eq!(next.text("stripColor"), "#1177ee");
        assert!(next.enabled("mediaFollowPlayer"));
        next.toggle("mediaFollowPlayer");
        next.set_number("mediaPulseStrength", 60);
        next.write(&second)?;
        assert!(!Settings::read(&second)?.enabled("mediaFollowPlayer"));
        assert_eq!(Settings::read(&first)?.number("mediaPulseStrength"), 72);
        assert_eq!(Settings::read(&second)?.number("mediaPulseStrength"), 60);
        for path in [&first, &second] {
            fs::remove_file(path.with_extension("lock"))?;
            fs::remove_file(path)?;
            fs::remove_dir(path.parent().unwrap())?;
            fs::remove_dir(path.ancestors().nth(2).unwrap())?;
        }
        fs::remove_dir(root)
    }
    use super::*;
    use serde_json::json;

    fn decode_preferences(settings: impl Serialize) -> io::Result<Settings> {
        let bytes = serde_json::to_vec(&Document {
            version: VERSION,
            revision: 9,
            settings,
        })
        .unwrap();
        Settings::decode(&bytes)
    }

    #[test]
    fn only_fresh_preferences_offer_setup_automatically() {
        let cfg = Settings::default();
        assert!(cfg.first_open());
        assert!(!decode_preferences(cfg).unwrap().first_open());
    }

    #[test]
    fn switching_and_saving_themes_preserves_local_edits_and_shared_preferences() {
        let mut cfg = Settings::default();
        cfg.set_text("palette", "Lagoon");
        cfg.set_text("surfaceColor", "#123456");
        cfg.set_text("pillColor.cpu", "#DD3300");
        cfg.set_number("opacity:cpu", 31);
        cfg.set_number("size", 48);
        cfg.set_text("position", "Top");
        cfg.set_text("taskbarDate", "Short");
        cfg.set_text("mediaImage", "Artwork");
        cfg.set_text("display.discord", "None");
        let mut cfg = decode_preferences(cfg).unwrap();
        cfg.set_text("theme", "Linux");
        assert_eq!(cfg.text("position"), "Left");
        assert_eq!(cfg.text("startIcon"), "Linux");
        assert_eq!(cfg.text("palette"), "Custom");
        assert_eq!(cfg.pill_colour("cpu"), None);
        assert_eq!(cfg.opacity("cpu"), 88);
        assert_eq!(cfg.text("surfaceColor"), "");
        cfg.set_text("position", "Right");
        cfg.set_number("size", 60);
        cfg.set_text("theme", "Mac");
        assert_eq!(cfg.text("position"), "Bottom");
        assert_eq!(cfg.text("startIcon"), "Glass");
        assert_eq!(cfg.number("size"), 72);
        let mut cfg = decode_preferences(cfg.snapshot()).unwrap();
        cfg.set_text("theme", "Dark");
        assert_eq!(cfg.text("palette"), "Lagoon");
        assert_eq!(cfg.text("surfaceColor"), "#123456");
        assert_eq!(cfg.pill_colour("cpu"), Some(0xdd3300));
        assert_eq!(cfg.opacity("cpu"), 31);
        assert_eq!(cfg.number("size"), 48);
        assert_eq!(cfg.text("position"), "Top");
        cfg.set_text("theme", "Linux");
        assert_eq!(cfg.text("position"), "Right");
        assert_eq!(cfg.number("size"), 60);
        assert_eq!(cfg.text("taskbarDate"), "Short");
        assert_eq!(cfg.text("mediaImage"), "Artwork");
        assert_eq!(cfg.text("display.discord"), "None");
    }

    #[test]
    fn hidden_theme_profiles_cannot_change_accounts_or_keep_removed_pills() {
        let mut cfg = Settings::default();
        let (id, _) = cfg
            .import_pill(crate::extensions::TEMPLATE.as_bytes())
            .unwrap();
        cfg.set_number(&format!("opacity:{id}"), 21);
        cfg.set_text(&format!("pillColor.{id}"), "#001122");
        cfg.set_text("theme", "Clean");
        for (key, value) in [
            ("discordLink", json!(true)),
            ("iconSize", json!(44)),
            ("position", json!("Unknown")),
        ] {
            let mut invalid = json!(cfg);
            invalid["appearances"]["Dark"]["values"][key] = value;
            assert!(decode_preferences(invalid).is_err(), "{key}");
        }
        assert!(cfg.remove_pill(id));
        let mut cfg = decode_preferences(cfg).unwrap();
        cfg.set_text("theme", "Dark");
        assert!(!cfg.pill_opacity.contains_key(id));
        assert!(cfg.pill_colour(id).is_none());
    }

    #[test]
    fn taskbar_formats_round_trip_independently_of_the_general_clock() {
        let mut cfg = Settings::default();
        assert_eq!(cfg.text("taskbarDate"), "Full");
        assert_eq!(cfg.text("taskbarTime"), "Follow general");
        assert_eq!(cfg.taskbar_time(), "12 h");
        cfg.set_text("clock", "24 h");
        assert_eq!(cfg.taskbar_time(), "24 h");
        let rows = cfg.pill_rows("status");
        for (key, value) in [
            ("taskbarDate", "DD/MM/YYYY"),
            ("taskbarTime", "12 h seconds"),
        ] {
            assert!(rows.iter().any(|row| row.key == key));
            cfg.set_text(key, value);
            cfg.set_text(key, "unknown");
            assert_eq!(cfg.text(key), value);
            let mut malformed = json!(&cfg);
            malformed["values"][key] = json!("unknown");
            assert!(decode_preferences(malformed).is_err());
        }
        let restored = decode_preferences(cfg).unwrap();
        assert_eq!(restored.text("taskbarDate"), "DD/MM/YYYY");
        assert_eq!(restored.taskbar_time(), "12 h seconds");
        assert_eq!(restored.text("clock"), "24 h");
    }

    #[test]
    fn paired_files_require_an_explicit_local_slot_and_replacement_revokes_access() {
        let mut cfg = Settings::default();
        let source = br#"{"version":1,"name":"Reader","text":"{value}","detail":"{detail}"}"#;
        let (slot, _) = cfg.import_pill(source).unwrap();
        let key =
            glass_platform::pill_feed::Key::parse("aabbccdd11223344aabbccdd11223344").unwrap();
        cfg.set_feed_key(slot, Some(key));
        let mut cfg = decode_preferences(cfg).unwrap();
        assert_eq!(cfg.feed_key(slot), Some(key));
        assert!(!cfg.enabled("plugin.local"));
        let mut invalid = json!(cfg);
        invalid["values"]["feed.custom2"] = json!(key.to_string());
        assert!(decode_preferences(invalid).is_err());
        let mut bad = json!(cfg);
        bad["values"]["feed.custom1"] = json!("../secrets");
        assert!(decode_preferences(bad).is_err());
        cfg.import_pill(source).unwrap();
        assert_eq!(cfg.feed_key(slot), None);
        cfg.set_feed_key(slot, Some(key));
        assert!(cfg.remove_pill(slot));
        assert!(decode_preferences(cfg).unwrap().feed_key(slot).is_none());
    }

    #[test]
    fn display_presentation_round_trips_without_leaking_into_other_surfaces() {
        use glass_platform::{Display, Monitor};
        let monitor = |id| Monitor {
            display: Display {
                id,
                primary: id == 1,
            },
            key: format!("{id:032x}"),
            name: String::new(),
            width: 1920,
            height: 1080,
        };
        let mut cfg = Settings::default();
        cfg.set_monitors(vec![monitor(1), monitor(2)]);
        let id = monitor(2).key;
        let field = |name| format!("screen.{id}.{name}");
        cfg.set_text("theme", "Linux");
        cfg.set_text("startIcon", "Windows");
        cfg.set_text("accent", "#112233");
        cfg.set_number("size", 69);
        cfg.set_text("theme", "Light");
        cfg.set_text("position", "Top");
        cfg.set_text(&field("theme"), "Linux");
        cfg.set_text(&field("hide"), "Always");
        cfg.set_text(&field("bar"), "Show");
        assert!(cfg.vertical_alignment(&field("align")));
        assert!(!cfg.vertical_alignment("align"));
        cfg.set_text(&field("position"), "Right");
        cfg.set_text(&field("menuEdge"), "Bottom");
        let document = json!(cfg);
        for key in ["theme", "hide", "bar", "position", "menu_edge"] {
            let mut bad = document.clone();
            bad["profiles"][&id][key] = json!("unsupported");
            assert!(decode_preferences(bad).is_err());
        }
        let mut cfg = decode_preferences(document.clone()).unwrap();
        let mut replacement = monitor(2);
        replacement.display.id = 300;
        let screen = Some(replacement.display);
        cfg.set_monitors(vec![monitor(1), replacement]);
        assert!(cfg.menu_bottom(screen));
        assert!(
            cfg.display_rows(&id, false)
                .iter()
                .any(|r| r.key == field("menuEdge"))
        );
        cfg.paint_display(screen);
        assert_eq!(cfg.text("position"), "Right");
        assert_eq!(cfg.text("theme"), "Linux");
        assert_eq!(cfg.text("hide"), "Always");
        assert_eq!(cfg.text("startIcon"), "Windows");
        assert_eq!(cfg.colour_override("accent"), Some("#112233"));
        assert_eq!(cfg.number("size"), 69);
        assert_eq!(json!(cfg), document);
        cfg.paint_display(Some(monitor(1).display));
        assert_eq!(cfg.text("position"), "Top");
        assert_eq!(cfg.text("theme"), "Light");
        assert_eq!(cfg.text("hide"), "Never");
        cfg.paint_display(None);
        cfg.set_text(&field("position"), "Bottom");
        assert!(!cfg.menu_bottom(screen));
        assert!(
            !cfg.display_rows(&id, false)
                .iter()
                .any(|r| r.key == field("menuEdge"))
        );
        cfg.set_text(&field("position"), "Default");
        assert!(cfg.menu_bottom(screen));
        cfg.set_text(&field("menuEdge"), "Default");
        assert!(!cfg.menu_bottom(screen));
        assert_eq!(cfg.display_position(screen), "Left");
        cfg.reset_display(&id);
        assert_eq!(cfg.display_position(screen), "Top");
        assert_eq!(cfg.display_theme(screen), "Light");
    }

    #[test]
    fn display_profiles_follow_reconnected_monitors_without_saving_names_or_handles() {
        use glass_platform::{Display, Monitor};
        let monitor = |n: isize| Monitor {
            display: Display {
                id: n,
                primary: n == 1,
            },
            key: format!("{n:032x}"),
            name: format!("Private monitor {n}"),
            width: 1920,
            height: 1080,
        };
        let mut cfg = Settings::default();
        let devices: Vec<_> = (1..=5).map(monitor).collect();
        cfg.set_monitors(devices.clone());
        let id = &devices[2].key;
        cfg.set_text(&format!("screen.{id}.align"), "Right");
        cfg.set_number(&format!("screen.{id}.scale"), 124);
        cfg.set_text(&format!("screen.{id}.windows"), "This display");
        cfg.set_text("display.cpu", "None");
        assert!(!cfg.pill_active("cpu"));
        cfg.toggle(&format!("displayPill.{id}.cpu"));
        assert!(cfg.pill_active("cpu"));
        assert!(cfg.visible_on("cpu", Some(devices[2].display), Some(false)));
        assert!(!cfg.visible_on("cpu", Some(devices[1].display), Some(false)));
        let doc = json!(cfg);
        assert!(!doc.to_string().contains("Private monitor"));
        let mut bad = doc.clone();
        bad["profiles"][id]["scale"] = json!(300);
        assert!(decode_preferences(bad).is_err());
        let mut cfg = decode_preferences(doc).unwrap();
        cfg.set_monitors(devices[..2].to_vec());
        assert!(!cfg.pill_active("cpu"));
        let mut reconnected = devices[2].clone();
        reconnected.display.id = 99;
        cfg.set_monitors(vec![devices[0].clone(), reconnected.clone()]);
        assert!(cfg.pill_active("cpu"));
        let screen = Some(reconnected.display);
        assert!(cfg.local_windows(reconnected.display));
        assert_eq!(cfg.display_scale(screen), 124);
        assert_eq!(cfg.display_align(screen), "Right");
        cfg.set_text("display.cpu", "None");
        assert!(!cfg.pill_active("cpu"));
        cfg.reset_display(id);
        assert_eq!(cfg.display_scale(screen), cfg.number("scale"));
        assert_eq!(cfg.display_align(screen), cfg.text("align"));
    }

    #[test]
    fn codex_gates_both_pills_and_gmail_alert_consent_is_separate() {
        let mut cfg = Settings::default();
        assert!(cfg.enabled("plugin.codex") && !cfg.enabled("gmailAlerts"));
        cfg.toggle("island:ai");
        cfg.set_text("display.chatgpt", "Primary");
        cfg.set_text("display.ai", "Secondary");
        cfg.toggle("gmailAlerts");
        cfg.toggle("plugin.codex");
        let mut restored = decode_preferences(cfg).unwrap();
        assert!(!restored.pill_active("chatgpt") && !restored.pill_active("ai"));
        assert!(restored.enabled("gmailAlerts") && !restored.enabled("gmailLink"));
        restored.toggle("plugin.codex");
        assert!(restored.pill_active("chatgpt") && restored.pill_active("ai"));
        assert_eq!(restored.text("display.chatgpt"), "Primary");
        assert_eq!(restored.text("display.ai"), "Secondary");
    }

    #[test]
    fn shortcut_clock_start_and_window_preferences_survive_reload() -> io::Result<()> {
        let mut cfg = Settings::default();
        let choices = [
            ("startView", "List"),
            ("startSize", "Large"),
            ("startPlace", "Start button"),
            ("clockClick", "Calendar"),
            ("previewMode", "Multiple windows"),
            ("groupClick", "Show previews"),
            ("networkUnit", "Bits/s"),
            ("cpuDetail", "Numbers"),
            ("memoryDetail", "Compact"),
            ("diskDetail", "Numbers"),
            ("networkDetail", "Compact"),
            ("appMarker", "Lines"),
            ("stripWhen", "Always"),
            ("battery", "20% or less"),
        ];
        for (key, value) in choices {
            cfg.set_text(key, value);
        }
        let toggled = [
            "wheelWindows",
            "switchHere",
            "switchAtBar",
            "separateWindows",
            "mediaLine",
        ];
        for key in toggled {
            cfg.toggle(key);
        }
        cfg.toggle("appBadges");
        cfg.toggle("fileHover");
        cfg.set_number("previewDelay", 720);
        let shortcuts = json!([
            "mixer",
            "colour",
            "clipboard",
            "hardware",
            "calendar",
            "player",
            "timer",
            "snip"
        ]);
        cfg.set_extra("quickTiles", shortcuts.clone());
        let restored = decode_preferences(cfg)?;
        for (key, value) in choices {
            assert_eq!(restored.text(key), value, "{key}");
        }
        assert!(!restored.enabled("appBadges") && !restored.enabled("fileHover"));
        for key in toggled {
            assert!(restored.enabled(key));
        }
        assert_eq!(restored.number("previewDelay"), 720);
        assert_eq!(restored.extra("quickTiles"), Some(&shortcuts));
        Ok(())
    }

    #[test]
    fn publisher_clients_simplify_setup_without_reassigning_saved_grants() {
        use crate::settings::{PAGES, PUBLIC_CLIENTS};
        let page = PAGES.iter().position(|p| *p == "Accounts").unwrap();
        let mut cfg = Settings::default();
        let rows = cfg.rows(page);
        let visible = |key: &str| rows.iter().any(|r| r.key == key);
        let providers = [
            (
                "discordApp",
                "discordLink",
                "discord:connect",
                "123456789012345678",
            ),
            (
                "spotifyApp",
                "spotifyLink",
                "accounts:library",
                "abcdef0123456789abcdef0123456789",
            ),
            (
                "gmailApp",
                "gmailLink",
                "gmail:connect",
                "123-dev.apps.googleusercontent.com",
            ),
        ];
        let mut configured = false;
        for ((key, raw), (field, link, button, custom)) in PUBLIC_CLIENTS.into_iter().zip(providers)
        {
            assert_eq!(key, field);
            let id = raw.filter(|id| !id.is_empty() && valid_text(key, id));
            configured |= id.is_some();
            assert_eq!(visible(key), id.is_none());
            assert!(visible(button));
            assert_eq!(cfg.sign_in_client(key), id.unwrap_or_default());
            assert!(cfg.text(key).is_empty() && !cfg.enabled(link));
            cfg.toggle(link);
            assert!(!decode_preferences(&cfg).unwrap().enabled(link));
            cfg.pin_client(key);
            cfg = decode_preferences(cfg).unwrap();
            assert_eq!(cfg.enabled(link), id.is_some());
            assert_eq!(cfg.text(key), id.unwrap_or_default());
            cfg.set_text(key, custom);
            cfg.pin_client(key);
            assert_eq!(cfg.sign_in_client(key), custom);
        }
        assert_eq!(visible("manualClients"), configured);
        let mut manual = Settings::default();
        manual.toggle("manualClients");
        for (key, ..) in providers {
            assert!(manual.sign_in_client(key).is_empty());
            assert!(manual.rows(page).iter().any(|r| r.key == key));
        }
    }

    #[test]
    fn service_switches_never_forget_accounts_or_change_display_choices() {
        let mut cfg = Settings::default();
        assert!(!cfg.pill_active("gmail"));
        for (key, client, id, link) in [
            (
                "plugin.gmail",
                "gmailApp",
                "1234567-abcdef.apps.googleusercontent.com",
                "gmailLink",
            ),
            (
                "plugin.discord",
                "discordApp",
                "123456789012345678",
                "discordLink",
            ),
            (
                "plugin.spotify",
                "spotifyApp",
                "abcdef0123456789abcdef0123456789",
                "spotifyLink",
            ),
        ] {
            if !cfg.enabled(key) {
                cfg.toggle(key);
            }
            cfg.set_text(client, id);
            cfg.toggle(link);
            cfg.set_text("display.gmail", "Secondary");
            cfg.toggle(key);
            cfg = decode_preferences(cfg).unwrap();
            assert!(!cfg.enabled(key) && cfg.enabled(link));
            assert_eq!(cfg.text(client), id);
            if key == "plugin.gmail" {
                assert!(!cfg.pill_active("gmail"));
            }
            cfg.toggle(key);
            assert!(cfg.pill_active("gmail"));
            assert_eq!(cfg.text("display.gmail"), "Secondary");
        }
    }

    #[test]
    fn legacy_layouts_keep_their_colours_without_custom_definitions() {
        let old = json!({
            "order": Settings::default().order(),
            "values": {"accent":"#ABC123","stripColor":"#002233","display.cpu":"Primary"},
            "pill_opacity": {"cpu":35},
            "extra": {}
        });
        let cfg = decode_preferences(old).unwrap();
        assert_eq!(cfg.custom_pills().count(), 0);
        assert_eq!(cfg.text("palette"), "Custom");
        assert_eq!(cfg.text("accent"), "#ABC123");
        assert_eq!(cfg.text("stripColor"), "#002233");
        assert_eq!(cfg.text("display.cpu"), "Primary");
        assert_eq!(cfg.opacity("cpu"), 35);
        assert!(json!(cfg).get("custom").is_none());
    }

    #[test]
    fn custom_pill_update_preserves_slot_placement_and_theme_overrides() {
        let mut cfg = Settings::default();
        let template = crate::extensions::TEMPLATE.as_bytes();
        let (slot, new) = cfg.import_pill(template).unwrap();
        assert!(new);
        cfg.move_island(slot, 0);
        cfg.set_text("palette", "Lagoon");
        cfg.set_text(&format!("display.{slot}"), "Secondary");
        cfg.set_number(&format!("opacity:{slot}"), 31);
        let colours = [
            ("surfaceColor", "#101415"),
            ("textColor", "#F2F8FA"),
            ("glowColor", "#BC128D"),
            ("liquidColor", "#218BF0"),
            ("underlightColor", "#3277A1"),
            ("indicatorColor", "#3443FB"),
            ("pillColor.cpu", "#0090FF"),
        ];
        for (key, colour) in colours {
            cfg.set_text(key, colour);
        }
        cfg.set_text(&format!("pillColor.{slot}"), "#0aFC00");
        let before = cfg.snapshot();
        let updated = br##"{"version":1,"name":"Network speeds","icon":"cpu","colour":"#001144","text":"{cpu}","open":"cpu"}"##;
        assert_eq!(cfg.import_pill(updated), Ok((slot, false)));
        assert_eq!(before.custom_pill(slot).unwrap().action(), "widget:network");
        cfg.validate().unwrap();
        let mut restored = decode_preferences(cfg.snapshot()).unwrap();
        assert_eq!(restored.order(), before.order());
        assert_eq!(restored.order()[0], slot);
        assert_eq!(restored.custom_pill(slot), cfg.custom_pill(slot));
        assert_eq!(restored.custom_pill(slot).unwrap().action(), "widget:cpu");
        assert_eq!(restored.text("palette"), "Lagoon");
        for (key, colour) in colours {
            assert_eq!(restored.text(key), colour);
        }
        assert!(!restored.shows_pill(slot, Some(true)));
        assert!(restored.shows_pill(slot, Some(false)));
        assert_eq!(restored.opacity(slot), 31);
        assert_eq!(restored.pill_colour(slot), Some(0x0afc00));
        restored.reset_colour(&format!("pillColor.{slot}"));
        restored.reset_colour("glowColor");
        let reset = decode_preferences(restored).unwrap();
        assert_eq!(reset.pill_colour(slot), None);
        assert!(!reset.values.contains_key("glowColor"));
        assert_eq!(reset.pill_colour("cpu"), Some(0x0090ff));
    }

    #[test]
    fn full_custom_directory_allows_replacement_and_reuses_clean_slots() {
        let mut cfg = Settings::default();
        let pill = |name: &str, text: &str| {
            serde_json::to_vec(&json!({"version":1,"name":name,"text":text})).unwrap()
        };
        for id in crate::extensions::SLOTS {
            assert_eq!(cfg.import_pill(&pill(id, "First")), Ok((id, true)));
        }
        let mut cfg = decode_preferences(cfg).unwrap();
        let before = json!(cfg);
        assert!(cfg.import_pill(&pill("Ninth", "Extra")).is_err());
        assert_eq!(json!(cfg), before);
        let id = "custom4";
        assert_eq!(
            cfg.import_pill(&pill("CUSTOM4", "Updated")),
            Ok((id, false))
        );
        cfg.set_text("display.custom4", "None");
        cfg.set_text("pillColor.custom4", "#FF6600");
        cfg.set_number("opacity:custom4", 0);
        cfg.toggle("island:custom4");
        let mut cfg = decode_preferences(cfg).unwrap();
        assert!(!cfg.pill_active(id));
        assert_eq!(cfg.custom_pills().count(), 8);
        assert!(cfg.remove_pill(id));
        assert!(!cfg.remove_pill(id));
        let mut cfg = decode_preferences(cfg).unwrap();
        assert_eq!(cfg.custom_pills().count(), 7);
        assert_eq!(cfg.import_pill(&pill("Ninth", "New")), Ok((id, true)));
        let reused = decode_preferences(cfg).unwrap();
        assert!(reused.pill_active(id));
        assert_eq!(reused.text("display.custom4"), "All");
        assert_eq!(reused.pill_colour(id), None);
        assert!(!reused.pill_opacity.contains_key(id));
        assert_eq!(reused.pill_name(id), Some("Ninth"));
    }

    #[test]
    fn invalid_pill_definitions_or_orphan_preferences_block_restore() {
        let mut cfg = Settings::default();
        cfg.import_pill(crate::extensions::TEMPLATE.as_bytes())
            .unwrap();
        let mut invalid = json!(cfg);
        let definition = invalid["custom"]["custom1"].clone();
        for (key, value) in [
            ("name", json!("memory")),
            ("width", json!(0)),
            ("text", json!("{private}")),
            ("command", json!("run")),
            ("colour", json!("#12345Z")),
        ] {
            invalid["custom"]["custom1"] = definition.clone();
            invalid["custom"]["custom1"][key] = value;
            assert!(decode_preferences(&invalid).is_err(), "{key}");
        }
        for slot in ["custom2", "custom9", "cpu"] {
            let mut duplicate = json!(cfg);
            duplicate["custom"][slot] = definition.clone();
            if slot != "custom2" {
                duplicate["custom"][slot]["name"] = json!("Distinct");
            }
            assert!(decode_preferences(duplicate).is_err());
        }
        let mut orphan = json!(cfg);
        orphan["custom"] = json!({});
        assert!(decode_preferences(orphan).is_err());
        for (key, value) in [
            ("pillColor.custom2", json!("#FFFFFF")),
            ("display.custom2", json!("None")),
            ("pillColor.custom1", json!("#+ABC12")),
            ("surfaceColor", json!("#-ABC12")),
            ("display.custom1", json!("Somewhere")),
            ("palette", json!("Unknown palette")),
            ("liquidColor", json!(12345)),
        ] {
            let mut prefs = json!(cfg);
            prefs["values"][key] = value;
            assert!(decode_preferences(prefs).is_err(), "{key}");
        }
        let mut prefs = json!(cfg);
        prefs["pill_opacity"]["custom2"] = json!(50);
        assert!(decode_preferences(prefs).is_err());
    }

    #[test]
    fn account_ids_round_trip_and_legacy_links_wait_for_the_users_id() {
        let encode = |settings| {
            serde_json::to_vec(&Document {
                version: VERSION,
                revision: 2,
                settings,
            })
            .unwrap()
        };
        let mut old = Settings::default();
        old.toggle("discordLink");
        let mut cfg = Settings::decode(&encode(old)).unwrap();
        assert!(!cfg.enabled("discordLink"));
        let ids = [
            ("discordApp", "123456789012345678"),
            ("spotifyApp", "abcdef0123456789abcdef0123456789"),
        ];
        for (key, id) in ids {
            assert!(cfg.text(key).is_empty());
            cfg.set_text(key, id);
            cfg.set_text(key, "not a public ID");
            assert_eq!(cfg.text(key), id);
        }
        cfg.set_text("githubUser", &"a".repeat(39));
        cfg.toggle("discordLink");
        cfg.toggle("spotifyLink");
        let cfg = Settings::decode(&encode(cfg)).unwrap();
        assert!(cfg.enabled("discordLink"));
        assert!(cfg.enabled("spotifyLink"));
        assert_eq!(cfg.text("githubUser").len(), 39);
        for (key, id) in ids {
            assert_eq!(cfg.text(key), id);
        }
    }

    #[test]
    fn older_layouts_gain_voice_once_and_respect_removal() {
        let encode = |settings| {
            serde_json::to_vec(&Document {
                version: VERSION,
                revision: 2,
                settings,
            })
            .unwrap()
        };
        let mut old = Settings::default();
        old.order.retain(|id| id != "discord");
        let mut cfg = Settings::decode(&encode(old)).unwrap();
        assert!(cfg.enabled("island:discord"));
        cfg.toggle("island:discord");
        let cfg = Settings::decode(&encode(cfg)).unwrap();
        assert!(!cfg.enabled("island:discord"));
        assert!(!cfg.enabled("discordLink"));
        let mut linked = cfg;
        linked.set_text("discordApp", "123456789012345678");
        linked.toggle("discordLink");
        linked.toggle("island:discord");
        let mut restored = Settings::decode(&encode(linked)).unwrap();
        assert!(!restored.pill_active("discord"));
        assert!(restored.enabled("discordLink"));
        restored.toggle("island:discord");
        assert!(restored.pill_active("discord") && restored.enabled("discordLink"));
    }

    #[test]
    fn legacy_alert_preferences_keep_their_destination() {
        for (quiet, in_pill) in [(true, true), (false, true), (false, false), (true, false)] {
            let mut settings = Settings::default();
            settings.values.insert("quiet".into(), quiet.into());
            settings.values.insert("inPill".into(), in_pill.into());
            let bytes = serde_json::to_vec(&Document {
                version: VERSION,
                revision: 1,
                settings,
            })
            .unwrap();
            let cfg = Settings::decode(&bytes).unwrap();
            assert_eq!(cfg.enabled("inPill"), in_pill && !quiet);
            assert!(!cfg.values.contains_key("quiet"));
        }
    }

    #[test]
    fn legacy_shortcut_migration_preserves_switcher_choice_and_revision() {
        for old in [json!(true), json!(false), json!("invalid")] {
            for enabled in [true, false] {
                let mut settings = Settings::default();
                settings.values.insert("globalSwitch".into(), old.clone());
                settings.values.insert("altKey".into(), json!(enabled));
                let bytes = serde_json::to_vec(&Document {
                    version: VERSION,
                    revision: 7,
                    settings,
                })
                .unwrap();
                let result = Settings::decode(&bytes);
                if old.is_boolean() {
                    let cfg = result.unwrap();
                    assert_eq!(cfg.enabled("altKey"), enabled);
                    assert!(!cfg.values.contains_key("globalSwitch"));
                    assert_eq!(cfg.revision.load(Ordering::Relaxed), 7);
                } else {
                    assert!(result.is_err());
                }
            }
        }
    }

    #[test]
    fn an_idle_writer_starts_no_worker_and_finishes_twice() -> io::Result<()> {
        let mut writer = Writer::default();
        writer.check()?;
        writer.finish()?;
        writer.finish()?;
        assert!(writer.worker.is_none());
        Ok(())
    }

    #[test]
    fn coalescing_keeps_the_active_and_newest_snapshots_only() -> io::Result<()> {
        let slot = Pending::default();
        let mut source = Settings::default();
        let independent = source.clone();
        assert!(slot.exchange(Some(source.snapshot()))?.is_none());
        let active = slot.exchange(None)?.unwrap();
        source.set_number("tint", 40);
        assert!(slot.exchange(Some(source.snapshot()))?.is_none());
        source.set_number("tint", 49);
        let superseded = slot.exchange(Some(source.snapshot()))?.unwrap();
        source.set_number("tint", 60);
        active.revision.store(1, Ordering::Relaxed);
        let newest = slot.exchange(None)?.unwrap();
        assert_eq!(active.number("tint"), 58);
        assert_eq!(superseded.number("tint"), 40);
        assert_eq!(newest.number("tint"), 49);
        assert_eq!(newest.revision.load(Ordering::Relaxed), 1);
        assert_eq!(source.revision.load(Ordering::Relaxed), 1);
        assert_eq!(independent.revision.load(Ordering::Relaxed), 0);
        assert!(slot.exchange(None)?.is_none());
        Ok(())
    }

    #[test]
    fn malformed_fields_and_oversized_extras_are_rejected() {
        let mut s = Settings::default();
        s.values.insert("size".into(), json!(99));
        assert!(s.validate().is_err());
        s.values.clear();
        s.order.push("cpu".into());
        assert!(s.validate().is_err());
        assert!(!valid_extra("desktops", &json!({"clock": 0})));
        assert!(valid_extra("desktops", &json!({"snapToGrid": true})));
        assert!(!valid_extra("desktops", &json!({"snapToGrid": 1})));
        assert!(!valid_extra(
            "desktops",
            &json!({"agenda": {"2028-01-01": 0}})
        ));
        assert!(!valid_extra("home", &json!({"todo": [42]})));
        assert!(valid_extra("hiddenCaptures", &json!([1, 2, 3])));
        assert!(!valid_extra("hiddenCaptures", &json!(["a.jpg"])));
        assert!(!valid_extra("hiddenCaptures", &json!(vec![1; 257])));
        assert!(!valid_extra("home", &json!({"launcher": {"bar": 0}})));
        assert!(!valid_extra("home", &json!({"notes": "x".repeat(65537)})));
    }

    #[test]
    fn save_preserves_stale_corrupt_and_oversized_files() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("glass-settings-test-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("settings.json");
        let mut s = Settings::read(&path)?;
        let stale = s.clone();
        s.set_number("tint", 53);
        s.write(&path)?;
        assert!(stale.write(&path).is_err());
        assert_eq!(Settings::read(&path)?.number("tint"), 53);
        s.set_number("tint", 37);
        s.write(&path)?;
        assert_eq!(Settings::read(&path)?.number("tint"), 37);
        for invalid in [b"{".to_vec(), vec![b' '; LIMIT + 1]] {
            fs::write(&path, &invalid)?;
            assert!(Settings::read(&path).is_err());
            assert!(Settings::default().write(&path).is_err());
            assert_eq!(fs::read(&path)?, invalid);
        }
        fs::remove_file(path.with_extension("lock"))?;
        fs::remove_file(path)?;
        fs::remove_dir(dir)
    }
}
