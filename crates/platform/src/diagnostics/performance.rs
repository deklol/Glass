//! Bounded, process-local measurements for an explicitly requested trial.
mod report;
mod sampler;

use crate::files::{FileKind, open_file};
#[cfg(test)]
pub(crate) use sampler::RenderProbe;
use sampler::Sampler;
use serde_json::Value;
use std::{
    cell::RefCell,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const FRAME_LIMIT: usize = 131_072;
const SWITCH_LIMIT: usize = 4096;
const BASELINE_BYTES: u64 = 65_536;

pub(super) struct Performance {
    output: PathBuf,
    baseline: Option<Value>,
    scenario: String,
    started: Instant,
    sampler: Sampler,
    timings: RefCell<Timings>,
}

#[derive(Clone, Copy, PartialEq)]
struct Context {
    hardware: bool,
    width: u32,
    height: u32,
    dpi: u32,
}

#[derive(Default)]
struct Timings {
    context: Option<Context>,
    period: Option<Duration>,
    changed: bool,
    dropped: bool,
    frames: Vec<u32>,
    over_budget: usize,
    switches: Vec<u32>,
}

fn record(values: &mut Vec<u32>, limit: usize, elapsed: Duration) -> bool {
    let Ok(us) = u32::try_from(elapsed.as_nanos().div_ceil(1000)) else {
        return false;
    };
    if values.len() == limit || us == 0 {
        return false;
    }
    values.push(us);
    true
}

fn read_json(path: &Path) -> io::Result<Value> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid local trial baseline");
    // Reuse the local JSON reader's reparse, device and offline-file checks.
    let (mut file, size) = open_file(path, FileKind::Edition).map_err(|_| invalid())?;
    if size > BASELINE_BYTES {
        return Err(invalid());
    }
    let mut bytes = vec![0; size as usize];
    file.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|_| invalid())
}

fn clean_exit(report: &Value, finish: &Value) -> bool {
    let Some(status @ ("recorded" | "ok" | "regression")) = report["status"].as_str() else {
        return false;
    };
    report["schema"] == 1
        && finish["schema"] == 1
        && finish["performance"] == status
        && finish["exit"] == super::outcome(false, false, status)
        && finish.get("host_error") == Some(&Value::Null)
        && finish["panic"] == false
        && finish["journal_error"] == false
        && finish["dropped"] == 0
        && finish["elapsed_ms"]
            .as_u64()
            .zip(report["duration_ms"].as_u64())
            .is_some_and(|(host, duration)| host >= duration)
}

fn baseline(path: &Path) -> io::Result<Value> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Choose performance.json from a complete Glass trial",
        )
    };
    if !path
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("performance.json"))
    {
        return Err(invalid());
    }
    let report = read_json(path)?;
    let finish = read_json(&path.with_file_name("finish.json"))?;
    clean_exit(&report, &finish)
        .then_some(report)
        .ok_or_else(invalid)
}

impl Performance {
    pub(super) fn start(
        run_dir: &Path,
        previous: Option<&Path>,
        scenario: &str,
    ) -> io::Result<Self> {
        if !matches!(scenario, "idle" | "desktop" | "switcher" | "mixed") {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Unknown trial scenario",
            ));
        }
        Ok(Self {
            output: run_dir.to_owned(),
            baseline: previous.map(baseline).transpose()?,
            scenario: scenario.to_owned(),
            started: Instant::now(),
            sampler: Sampler::start()?,
            timings: RefCell::new(Timings {
                frames: Vec::with_capacity(1024),
                switches: Vec::with_capacity(32),
                ..Timings::default()
            }),
        })
    }

    pub(super) fn context(&self, hardware: bool, width: u32, height: u32, dpi: u32) {
        let next = Context {
            hardware,
            width,
            height,
            dpi,
        };
        let mut t = self.timings.borrow_mut();
        t.changed |= t.context.replace(next).is_some_and(|old| old != next);
    }

    pub(super) fn frame(&self, elapsed: Duration, period: Duration) {
        let mut t = self.timings.borrow_mut();
        t.changed |= t.period.replace(period).is_some_and(|old| old != period);
        if record(&mut t.frames, FRAME_LIMIT, elapsed) {
            t.over_budget += usize::from(elapsed > period);
        } else {
            t.dropped = true;
        }
    }

    pub(super) fn switch(&self, elapsed: Duration) {
        let mut t = self.timings.borrow_mut();
        t.dropped |= !record(&mut t.switches, SWITCH_LIMIT, elapsed);
    }

    pub(super) fn finish(self) -> io::Result<&'static str> {
        let elapsed = self.started.elapsed();
        let samples = self.sampler.finish();
        let (report, status) = report::build(
            &self.scenario,
            elapsed,
            &self.timings.into_inner(),
            samples.as_deref(),
            self.baseline.as_ref(),
        );
        super::save(&self.output, "performance.json", report)?;
        Ok(status)
    }
}

#[test]
fn timings_reject_unmeasured_overflow_and_capacity_loss() {
    let mut samples = Vec::new();
    assert!(!record(&mut samples, 1, Duration::ZERO));
    assert!(!record(&mut samples, 1, Duration::MAX));
    assert!(record(&mut samples, 1, Duration::from_nanos(1200)));
    assert!(!record(&mut samples, 1, Duration::from_secs(1)));
    assert_eq!(samples, [2]);
}

#[test]
fn a_report_written_before_host_failure_cannot_be_a_baseline() {
    use serde_json::json;
    let mut report = json!({"schema":1, "status":"recorded", "duration_ms":61000});
    let mut finish = json!({
        "schema":1, "elapsed_ms":61100, "exit":0, "performance":"recorded",
        "host_error":null, "journal_error":false, "panic":false, "dropped":0
    });
    assert!(clean_exit(&report, &finish));
    for (key, value) in [
        ("panic", json!(true)),
        ("host_error", json!(1)),
        ("journal_error", json!(true)),
        ("dropped", json!(1)),
        ("exit", json!(1)),
        ("performance", json!("ok")),
        ("elapsed_ms", json!(60000)),
    ] {
        let mut bad = finish.clone();
        bad[key] = value;
        assert!(!clean_exit(&report, &bad));
    }
    for (status, code, allowed) in [("regression", 3, true), ("inconclusive", 4, false)] {
        report["status"] = json!(status);
        finish["performance"] = json!(status);
        finish["exit"] = json!(code);
        assert_eq!(clean_exit(&report, &finish), allowed);
    }
    assert!(!clean_exit(&report, &Value::Null));
}
