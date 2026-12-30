//! Opt-in portable trials. Normal startup creates no journal, sampler or folder.
mod crash;
mod errors;
pub use errors::failure;
pub(crate) use errors::{install as local_errors, production};
mod performance;

use performance::Performance;
#[cfg(test)]
pub(crate) use performance::RenderProbe;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    ffi::OsString,
    fs::{self, File},
    io::{self, Error, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

struct Options {
    desktop: bool,
    dir: PathBuf,
    scenario: String,
    baseline: Option<PathBuf>,
    pins: Option<PathBuf>,
    alt_tab: bool,
}

fn invalid() -> Error {
    Error::new(io::ErrorKind::InvalidInput, "Invalid Glass trial arguments")
}

fn parse(mut args: impl Iterator<Item = OsString>) -> io::Result<Option<Options>> {
    let Some(flag) = args.next() else {
        return Ok(None);
    };
    if flag != "--trial" {
        return Err(invalid());
    }
    let dir = PathBuf::from(args.next().ok_or_else(invalid)?);
    let mut scenario = None;
    let mut baseline = None;
    let mut pins = None;
    let mut alt_tab = false;
    let mut desktop = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--alt-tab") if !alt_tab => alt_tab = true,
            Some("--desktop") if !desktop => desktop = true,
            Some("--scenario") if scenario.is_none() => {
                let value = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .ok_or_else(invalid)?;
                if !matches!(value.as_str(), "idle" | "desktop" | "switcher" | "mixed") {
                    return Err(invalid());
                }
                scenario = Some(value);
            }
            Some(flag @ ("--baseline" | "--pins")) => {
                let target = if flag == "--pins" {
                    &mut pins
                } else {
                    &mut baseline
                };
                if target.is_some() {
                    return Err(invalid());
                }
                let path = PathBuf::from(args.next().ok_or_else(invalid)?);
                if crate::files::drive(&path).is_none() {
                    return Err(invalid());
                }
                *target = Some(path);
            }
            _ => return Err(invalid()),
        }
    }
    if crate::files::drive(&dir).is_none()
        || dir.parent().is_none()
        || (!alt_tab && matches!(scenario.as_deref(), Some("switcher" | "mixed")))
    {
        return Err(invalid());
    }
    Ok(Some(Options {
        desktop,
        dir,
        scenario: scenario.unwrap_or_else(|| "desktop".into()),
        baseline,
        pins,
        alt_tab,
    }))
}

fn save(dir: &Path, file: &str, value: Value) -> io::Result<()> {
    let mut out = File::create_new(dir.join(file))?;
    serde_json::to_writer(&mut out, &value)?;
    out.sync_all()
}

struct Event {
    micros: u128,
    name: &'static str,
    value: i64,
}

struct Journal {
    desktop: bool,
    dir: PathBuf,
    alt_tab: bool,
    pins: Option<Value>,
    start: Instant,
    events: SyncSender<Option<Event>>,
    dropped: AtomicUsize,
}

static JOURNAL: OnceLock<Journal> = OnceLock::new();
thread_local! {
    static METRICS: RefCell<Option<Performance>> = const { RefCell::new(None) };
    static BAR: RefCell<Option<(Instant, Value)>> = const { RefCell::new(None) };
}

/// Keep a single, anonymous layout sample. Do not retain layer keys, window
/// handles, labels, image data, pointer locations or accessibility nodes.
pub(crate) fn layout(view: &glass_ui::view::View) {
    if JOURNAL.get().is_none() {
        return;
    }
    BAR.with_borrow_mut(|slot| {
        if slot
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        if let Some(value) = bar_snapshot(view) {
            *slot = Some((Instant::now(), value));
        }
    });
}

fn bar_snapshot(view: &glass_ui::view::View) -> Option<Value> {
    let mut groups = Vec::new();
    let mut icons = Vec::new();
    for layer in &view.layers {
        let r = layer.bounds;
        let rect = [r.x, r.y, r.width, r.height];
        if layer.key.starts_with("bar:") {
            groups.push(rect);
        } else if layer.key.starts_with("launcher:") {
            icons.push(rect);
        }
    }
    if groups.is_empty() {
        return None;
    }
    Some(json!({"schema":1, "viewport_dip":[view.width,view.height],
        "motion":view.motion, "groups":groups, "icons":icons}))
}

pub fn trial_alt_tab() -> Option<bool> {
    JOURNAL.get().map(|j| j.alt_tab)
}

pub fn desktop_trial() -> bool {
    JOURNAL.get().is_some_and(|trial| trial.desktop)
}

pub fn trial_pins() -> Option<&'static Value> {
    JOURNAL.get()?.pins.as_ref()
}

fn pin_list(path: &Path) -> io::Result<Value> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Err(invalid());
    }
    let (file, len) = crate::files::edition(path).map_err(|_| invalid())?;
    if len > 16384 {
        return Err(invalid());
    }
    let value: Value = serde_json::from_reader(file)?;
    if !valid_pins(&value) {
        return Err(invalid());
    }
    Ok(value)
}

// The launcher still resolves every label against its local catalogue.
// A layout can never supply an executable, launch arguments or a URL.
fn valid_pins(value: &Value) -> bool {
    value.as_object().is_some_and(|lists| {
        !lists.is_empty()
            && lists.iter().all(|(key, items)| {
                matches!(key.as_str(), "bar" | "start")
                    && items.as_array().is_some_and(|names| {
                        names.len() <= 64
                            && names.iter().enumerate().all(|(i, item)| {
                                item.as_str().is_some_and(|s| {
                                    !s.is_empty()
                                        && s.trim() == s
                                        && s.len() <= 128
                                        && !s.contains(['/', '\\', ':', '"'])
                                        && !s.chars().any(char::is_control)
                                        && !names[..i].iter().any(|old| {
                                            old.as_str()
                                                .is_some_and(|name| name.eq_ignore_ascii_case(s))
                                        })
                                })
                            })
                    })
            })
    })
}

pub(crate) fn settings_folder() -> Option<PathBuf> {
    JOURNAL.get().map(|j| j.dir.join("preferences"))
}

/// Static event codes only. Never forward UI strings, paths, targets or keys.
pub fn record(name: &'static str, value: i64) {
    if let Some(journal) = JOURNAL.get() {
        let event = Event {
            micros: journal.start.elapsed().as_micros(),
            name,
            value,
        };
        if journal.events.try_send(Some(event)).is_err() {
            journal.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn measure(sample: impl FnOnce(&Performance)) {
    if JOURNAL.get().is_some() {
        METRICS.with_borrow(|metrics| {
            if let Some(metrics) = metrics {
                sample(metrics);
            }
        });
    }
}

pub(crate) fn switch(elapsed: Duration) {
    measure(|metrics| metrics.switch(elapsed));
}

pub(crate) fn frame(
    start: Instant,
    period: Duration,
    context: impl FnOnce() -> (bool, u32, u32, u32),
) {
    measure(|metrics| {
        let (hardware, width, height, dpi) = context();
        metrics.context(hardware, width, height, dpi);
        let work = start.elapsed();
        metrics.frame(work, period);
        if work > period {
            record("frame.over_budget_us", work.as_micros() as i64);
        }
    });
}

fn write_events(
    mut out: impl Write,
    events: Receiver<Option<Event>>,
    limit: usize,
) -> io::Result<usize> {
    let mut dropped = 0;
    for (index, event) in events.into_iter().map_while(|event| event).enumerate() {
        if index >= limit {
            dropped += 1;
            continue;
        }
        let mut line =
            json!({"us":event.micros,"event":event.name,"value":event.value}).to_string();
        // One complete record per write, including just before a crash.
        line.push('\n');
        out.write_all(line.as_bytes())?;
    }
    out.flush()?;
    Ok(dropped)
}

pub(crate) struct Trial {
    writer: JoinHandle<io::Result<usize>>,
    crash: crash::Monitor,
}

impl Trial {
    pub fn start(args: impl Iterator<Item = OsString>) -> io::Result<Option<Self>> {
        let Some(options) = parse(args)? else {
            return Ok(None);
        };
        let Options {
            desktop,
            dir,
            baseline,
            pins,
            scenario,
            alt_tab,
        } = options;
        let pins = pins.as_deref().map(pin_list).transpose()?;
        crate::files::local_directory(dir.parent().ok_or_else(invalid)?).map_err(|_| invalid())?;
        // Never adopt an existing user directory or overwrite an earlier run.
        fs::create_dir(&dir)?;
        crate::files::local_directory(&dir).map_err(|_| invalid())?;
        let start = Instant::now();
        save(
            &dir,
            "start.json",
            json!({
                "schema":1, "version":env!("CARGO_PKG_VERSION"), "pid":std::process::id(),
                "scenario":scenario, "alt_tab":alt_tab, "comparison":baseline.is_some(),
                "pin_layout":pins.is_some(),
                "desktop":desktop,
            }),
        )?;
        let crash = crash::Monitor::start(&dir)?;
        let file = File::create_new(dir.join("events.jsonl"))?;
        let (events, rx) = sync_channel(256);
        let writer = thread::Builder::new()
            .name("Glass trial journal".into())
            .spawn(move || write_events(file, rx, 32768))?;
        let metrics = Performance::start(&dir, baseline.as_deref(), &scenario)?;
        METRICS.with_borrow_mut(|slot| *slot = Some(metrics));
        JOURNAL
            .set(Journal {
                desktop,
                dir,
                alt_tab,
                pins,
                start,
                events,
                dropped: AtomicUsize::new(0),
            })
            .map_err(|_| Error::other("Trial already initialized"))?;
        record("trial.start", 0);
        Ok(Some(Self { writer, crash }))
    }

    pub fn finish(self, failure: Option<i32>) -> io::Result<ExitCode> {
        let journal = JOURNAL.get().ok_or_else(invalid)?;
        record("host.exit", i64::from(failure.unwrap_or(0)));
        let result = METRICS
            .with_borrow_mut(Option::take)
            .ok_or_else(invalid)?
            .finish();
        let _ = journal.events.send(None);
        let written = self
            .writer
            .join()
            .map_err(|_| Error::other("Journal thread stopped"))?;
        let dropped =
            journal.dropped.load(Ordering::Relaxed) + written.as_ref().copied().unwrap_or(0);
        let panic = self.crash.occurred();
        let status = result.unwrap_or("failed");
        if let Some((_, snapshot)) = BAR.with_borrow_mut(Option::take) {
            save(&journal.dir, "layout.json", snapshot)?;
        }
        let code = outcome(
            failure.is_some() || panic,
            written.is_err() || dropped != 0,
            status,
        );
        save(
            &journal.dir,
            "finish.json",
            json!({
                "schema":1, "exit":code, "host_error":failure, "panic":panic,
                "elapsed_ms":journal.start.elapsed().as_millis(), "performance":status,
                "journal_error":written.is_err(), "dropped":dropped,
            }),
        )?;
        Ok(ExitCode::from(code))
    }
}

fn outcome(failed: bool, incomplete: bool, status: &str) -> u8 {
    match (failed, incomplete, status) {
        (true, _, _) => 1,
        (_, true, _) => 2,
        (_, _, "recorded" | "ok") => 0,
        (_, _, "regression") => 3,
        (_, _, "inconclusive") => 4,
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_evidence_excludes_window_and_application_identifiers() {
        use glass_ui::view::{Rect, View};
        let mut view = View::new(1280., 720., (338., 342.), true);
        let rect = Rect::new(1., 2., 3., 4.);
        view.layer("other:private", rect);
        assert!(bar_snapshot(&view).is_none());
        view.layer("bar:private", rect);
        view.layer("launcher:4321", rect);
        let report = bar_snapshot(&view).unwrap();
        assert_eq!(report["icons"], json!([[1., 2., 3., 4.]]));
        let text = report.to_string();
        for value in ["private", "4321", "338", "342"] {
            assert!(!text.contains(value));
        }
    }

    #[test]
    fn trial_layout_allows_only_unique_labels_in_launch_surfaces() {
        assert!(valid_pins(
            &json!({"bar":["App A","App B"],"start":["App B"]})
        ));
        for bad in [
            json!({"bar":["X","x"]}),
            json!({"bar":["C:\\bad"]}),
            json!({"start":["../other"]}),
            json!({"hidden":[]}),
            json!({"bar":[1]}),
            json!({"bar":[""]}),
            json!({"bar":vec!["test";65]}),
        ] {
            assert!(!valid_pins(&bad));
        }
    }

    #[test]
    fn trials_require_a_new_local_target_and_explicit_shortcut_choice() {
        let options = |args: &[&str]| parse(args.iter().map(OsString::from));
        assert!(options(&[]).unwrap().is_none());
        let trial = ["--trial", r"G:\tests\example"];
        let default = options(&trial).unwrap().unwrap();
        assert!(!default.alt_tab);
        assert_eq!(default.scenario, "desktop");
        assert!(!default.desktop);
        assert!(
            options(&["--trial", trial[1], "--desktop"])
                .unwrap()
                .unwrap()
                .desktop
        );
        assert!(options(&["--trial", trial[1], "--desktop", "--desktop"]).is_err());
        assert!(options(&["--trial", trial[1], "--scenario", "mixed", "--alt-tab"]).is_ok());
        assert!(
            options(&["--trial", trial[1], "--alt-tab"])
                .unwrap()
                .unwrap()
                .alt_tab
        );
        for args in [
            vec!["--alt-tab"],
            vec!["--trial", r"\\share\dir"],
            vec!["--trial", "trial"],
            vec!["--trial", trial[1], "--alt-tab", "--alt-tab"],
            vec!["--trial", trial[1], "--scenario", "personal data"],
            vec!["--trial", trial[1], "--scenario", "switcher"],
            vec!["--trial", trial[1], "--scenario", "mixed"],
            vec!["--trial", trial[1], "--baseline", "file.json"],
        ] {
            assert!(options(&args).is_err());
        }
    }

    #[test]
    fn journal_limits_are_reported_and_preserve_valid_json() {
        let (tx, rx) = sync_channel(3);
        for value in 0..3 {
            tx.send(Some(Event {
                micros: 7,
                name: "example",
                value,
            }))
            .unwrap();
        }
        drop(tx);
        let mut bytes = Vec::new();
        assert_eq!(write_events(&mut bytes, rx, 2).unwrap(), 1);
        let items: Vec<Value> = serde_json::Deserializer::from_slice(&bytes)
            .into_iter()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[1]["value"], 1);
    }

    #[test]
    fn failed_or_missing_evidence_cannot_pass() {
        assert_eq!(outcome(true, false, "ok"), 1);
        assert_eq!(outcome(false, true, "recorded"), 2);
        assert_eq!(outcome(false, false, "regression"), 3);
        assert_eq!(outcome(false, false, "inconclusive"), 4);
        assert_eq!(outcome(false, false, "failed"), 2);
        assert_eq!(outcome(false, false, "ok"), 0);
    }
}
