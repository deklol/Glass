//! Closed measurement names and thresholds. Never echo baseline text or paths.
use super::{
    FRAME_LIMIT, SWITCH_LIMIT, Timings,
    sampler::{self, Sample},
};
use serde_json::{Value, json};
use std::time::Duration;

const MIN_POLLS: u64 = 60;
const MIN_FRAMES: u64 = 120;
const MIN_SWITCHES: u64 = 30;

fn summary(values: impl Iterator<Item = f64>) -> Value {
    let mut values = values.collect::<Vec<_>>();
    let (Some(&first), Some(&last)) = (values.first(), values.last()) else {
        return Value::Null;
    };
    let n = values.len();
    values.sort_unstable_by(f64::total_cmp);
    let percentile = |p: usize| values[(n * p).div_ceil(100) - 1];
    json!({
        "samples": n, "first": first, "last": last, "min": values[0],
        "mean": values.iter().sum::<f64>() / n as f64, "max": values[n-1],
        "p50": percentile(50), "p95": percentile(95), "p99": percentile(99)
    })
}

pub(super) fn build(
    scenario: &str,
    elapsed: Duration,
    t: &Timings,
    samples: Option<&[Sample]>,
    baseline: Option<&Value>,
) -> (Value, &'static str) {
    let mut issues = Vec::new();
    if samples.is_none() {
        issues.push("resource_worker_unavailable");
    }
    let samples = samples.unwrap_or_default();
    if t.dropped || samples.len() == sampler::LIMIT {
        issues.push("sampling_incomplete");
    }
    let processors = sampler::processors();
    let context = t.context.map(|ctx| {
        json!({
            "scenario": scenario,
            "alt_tab": crate::diagnostics::trial_alt_tab(),
            "debug": cfg!(debug_assertions),
            "hardware_only": cfg!(feature = "measure-hardware"),
            "warp_only": cfg!(feature = "measure-warp"),
            "offscreen": cfg!(feature = "measure-offscreen") && crate::diagnostics::desktop_trial()
                && crate::diagnostics::trial_alt_tab() == Some(false),
            "hardware": ctx.hardware,
            "processors": processors,
            "width_px": ctx.width, "height_px": ctx.height, "dpi": ctx.dpi,
            "period_ns": t.period.map(|p| u64::try_from(p.as_nanos()).unwrap_or(u64::MAX)),
        })
    });
    let resource = |get: fn(&Sample) -> Option<f64>| summary(samples.iter().filter_map(get));
    let mut report = json!({
        "schema": 1, "context": context, "stable_context": !t.changed,
        "duration_ms": elapsed.as_millis() as u64,
        "polls": samples.len(), "frames": t.frames.len(), "switches": t.switches.len(),
        "over_budget": t.over_budget,
        "metrics": {
            "cpu_core_pct": resource(|s| s.cpu_core_pct),
            "handles": resource(|s| s.handles),
            "private_mib": resource(|s| s.private_mib),
            "working_mib": resource(|s| s.working_mib),
            "private_working_mib": resource(|s| s.private_working_mib),
            "gpu_busy_pct": resource(|s| s.gpu_busy_pct),
            "dedicated_mib": resource(|s| s.dedicated_mib),
            "shared_mib": resource(|s| s.shared_mib),
            "frame_work_us": summary(t.frames.iter().copied().map(f64::from)),
            "switch_request_us": summary(t.switches.iter().copied().map(f64::from)),
        }
    });
    let status = compare(&mut report, baseline, issues);
    (report, status)
}

fn count(v: &Value, key: &str) -> u64 {
    v[key].as_u64().unwrap_or_default()
}

fn sufficient(v: &Value) -> bool {
    let duration = count(v, "duration_ms");
    let polls = count(v, "polls");
    let frames = count(v, "frames");
    let switches = count(v, "switches");
    let context = &v["context"];
    v["schema"] == 1
        && v["stable_context"] == true
        && ["hardware", "debug", "hardware_only", "warp_only", "alt_tab"]
            .iter()
            .all(|key| context[key].is_boolean())
        && count(context, "processors") > 0
        && count(context, "width_px") > 0
        && count(context, "height_px") > 0
        && count(context, "dpi") > 0
        && (1_000_000..=42_000_000).contains(&count(context, "period_ns"))
        && !(context["hardware_only"] == true && context["warp_only"] == true)
        && (MIN_POLLS..sampler::LIMIT as u64).contains(&polls)
        && duration >= MIN_POLLS * 1000
        && duration / 1000 >= polls.saturating_sub(1)
        && duration.saturating_mul(9) <= polls * 10_000
        && (1..=FRAME_LIMIT as u64).contains(&frames)
        && v["switches"].is_u64()
        && switches <= SWITCH_LIMIT as u64
        && v["over_budget"].as_u64().is_some_and(|n| n <= frames)
        && match context["scenario"].as_str() {
            Some("idle") => switches == 0,
            Some("desktop") => frames >= MIN_FRAMES,
            Some("switcher" | "mixed") => {
                frames >= MIN_FRAMES && context["alt_tab"] == true && switches >= MIN_SWITCHES
            }
            _ => false,
        }
}

fn compatible(previous: &Value, current: &Value) -> bool {
    sufficient(previous)
        && previous["context"] == current["context"]
        && (count(previous, "switches") >= MIN_SWITCHES)
            == (count(current, "switches") >= MIN_SWITCHES)
        && matches!(
            previous["status"].as_str(),
            Some("recorded" | "ok" | "regression")
        )
        && previous["issues"].as_array().is_some_and(Vec::is_empty)
        && ["duration_ms", "polls", "frames", "switches"]
            .iter()
            .all(|key| {
                let before = count(previous, key);
                before.abs_diff(count(current, key)) <= before / 10
            })
}

// Relative allowance is 10% or the named absolute floor, whichever is larger.
const RULES: &[(&str, &str, f64)] = &[
    ("cpu_core_pct", "mean", 0.5),
    ("handles", "max", 8.),
    ("private_mib", "max", 4.),
    ("working_mib", "max", 4.),
    ("private_working_mib", "max", 4.),
    ("gpu_busy_pct", "p95", 2.),
    ("dedicated_mib", "max", 8.),
    ("shared_mib", "max", 8.),
    ("frame_work_us", "p95", 150.),
    ("frame_work_us", "p99", 300.),
    ("over_budget_pct", "rate", 1.),
    ("switch_request_us", "p95", 1000.),
];

fn metric(data: &Value, name: &str, stat: &str) -> Option<f64> {
    let row = &data["metrics"][name];
    let samples = row["samples"].as_u64();
    let polls = count(data, "polls");
    let valid = match name {
        "over_budget_pct" => {
            let n = count(data, "frames");
            return (n > 0).then(|| 100. * count(data, "over_budget") as f64 / n as f64);
        }
        "frame_work_us" => samples? == count(data, "frames"),
        "switch_request_us" => samples? == count(data, "switches"),
        _ => (polls * 9).div_ceil(10) <= samples? && samples? <= polls,
    };
    let min = row["min"].as_f64()?;
    let max = row["max"].as_f64()?;
    let p50 = row["p50"].as_f64()?;
    let p95 = row["p95"].as_f64()?;
    let p99 = row["p99"].as_f64()?;
    let mean = row["mean"].as_f64()?;
    let ceiling = match name {
        "cpu_core_pct" => 100. * (1. + count(&data["context"], "processors") as f64),
        "gpu_busy_pct" => 100.,
        "frame_work_us" | "switch_request_us" | "handles" => u32::MAX as f64,
        _ => u64::MAX as f64 / 1_048_576.,
    };
    let positive = matches!(
        name,
        "frame_work_us" | "switch_request_us" | "handles" | "private_mib" | "working_mib"
    );
    (valid
        && min >= 0.
        && (!positive || min > 0.)
        && min <= p50
        && p50 <= p95
        && p95 <= p99
        && p99 <= max
        && (min..=max).contains(&row["first"].as_f64()?)
        && (min..=max).contains(&row["last"].as_f64()?)
        && (min - 1e-8..=max + 1e-8).contains(&mean)
        && max <= ceiling)
        .then(|| row[stat].as_f64())?
}

fn compare(v: &mut Value, previous: Option<&Value>, mut issues: Vec<&'static str>) -> &'static str {
    let mut regressions = Vec::new();
    let mut checks = json!({});
    let valid = sufficient(v);
    if !valid {
        issues.push("insufficient_samples_or_unstable_context");
    }
    let baseline = previous.filter(|before| valid && compatible(before, v));
    if previous.is_some() && baseline.is_none() {
        issues.push("comparison_unavailable");
    }

    let scenario = v["context"]["scenario"].as_str().unwrap_or_default();
    for &(name, stat, floor) in RULES {
        if scenario == "idle"
            && matches!(
                name,
                "frame_work_us" | "over_budget_pct" | "switch_request_us"
            )
            || scenario == "desktop"
                && name == "switch_request_us"
                && count(v, "switches") < MIN_SWITCHES
        {
            continue;
        }
        let key = format!("{name}.{stat}");
        let Some(current) = metric(v, name, stat) else {
            issues.push(name);
            continue;
        };
        let Some(before) = baseline else { continue };
        let Some(old) = metric(before, name, stat) else {
            issues.push(name);
            continue;
        };
        let limit = old + (old * 0.10).max(floor);
        let regressed = current > limit;
        checks[&key] = json!({
            "previous": old, "current": current, "allowance_pct": 10,
            "floor": floor, "limit": limit, "regressed": regressed
        });
        if regressed {
            regressions.push(key);
        }
    }
    let status = if !issues.is_empty() {
        "inconclusive"
    } else if !regressions.is_empty() {
        "regression"
    } else if previous.is_some() {
        "ok"
    } else {
        "recorded"
    };
    v["status"] = json!(status);
    issues.sort_unstable();
    issues.dedup();
    v["issues"] = json!(issues);
    v["regressions"] = json!(regressions);
    v["comparisons"] = checks;
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        let mut v = json!({
            "schema": 1, "duration_ms": 60_500, "polls": 60,
            "context": {
                "scenario": "switcher", "processors": 8, "hardware": true, "alt_tab": true,
                "debug": false, "hardware_only": false, "warp_only": false,
                "dpi": 96, "width_px": 1600, "height_px": 900, "period_ns": 8_333_333
            },
            "stable_context": true, "switches": 30, "frames": 120, "over_budget": 0,
            "metrics": {}
        });
        let series = |n| summary(std::iter::repeat_n(100., n));
        for &(name, _, _) in RULES {
            v["metrics"][name] = match name {
                "over_budget_pct" => continue,
                "frame_work_us" => series(120),
                "switch_request_us" => series(30),
                _ => series(60),
            };
        }
        compare(&mut v, None, vec![]);
        assert_eq!(v["status"], "recorded");
        v
    }

    #[test]
    fn percentiles_use_nearest_rank_and_keep_chronological_endpoints() {
        let values = summary((1..=100).rev().map(f64::from));
        for (key, expected) in [
            ("first", 100.),
            ("last", 1.),
            ("p50", 50.),
            ("p95", 95.),
            ("p99", 99.),
        ] {
            assert_eq!(values[key], expected);
        }
        assert!(summary(std::iter::empty()).is_null());
    }

    #[test]
    fn regression_requires_exceeding_the_relative_and_absolute_allowances() {
        let before = fixture();
        let mut current = before.clone();
        current["metrics"]["private_mib"]["max"] = json!(110);
        current["metrics"]["frame_work_us"] = summary(std::iter::repeat_n(250., 120));
        compare(&mut current, Some(&before), vec![]);
        assert_eq!(current["status"], "ok");
        current["metrics"]["private_mib"]["max"] = json!(111);
        current["metrics"]["frame_work_us"] = summary(std::iter::repeat_n(251., 120));
        current["over_budget"] = json!(2);
        compare(&mut current, Some(&before), vec![]);
        assert_eq!(current["status"], "regression");
        assert_eq!(
            current["regressions"],
            json!([
                "private_mib.max",
                "frame_work_us.p95",
                "over_budget_pct.rate"
            ])
        );
    }

    #[test]
    fn unavailable_gpu_never_passes_or_hides_an_observed_handle_regression() {
        let mut before = fixture();
        let mut current = before.clone();
        before["metrics"]["gpu_busy_pct"] = Value::Null;
        current["metrics"]["dedicated_mib"]["samples"] = json!(53);
        current["metrics"]["handles"]["max"] = json!(112);
        compare(&mut current, Some(&before), vec![]);
        assert_eq!(current["status"], "inconclusive");
        assert_eq!(current["issues"], json!(["dedicated_mib", "gpu_busy_pct"]));
        assert_eq!(current["regressions"], json!(["handles.max"]));
    }

    #[test]
    fn idle_needs_a_rendered_surface_and_desktop_needs_an_active_workload() {
        let mut v = fixture();
        v["context"]["scenario"] = json!("idle");
        v["switches"] = json!(0);
        v["frames"] = json!(1);
        v["metrics"]["switch_request_us"] = Value::Null;
        v["metrics"]["frame_work_us"] = summary([250.].into_iter());
        assert_eq!(compare(&mut v, None, vec![]), "recorded");
        v["frames"] = json!(0);
        assert_eq!(compare(&mut v, None, vec![]), "inconclusive");
        v["context"]["scenario"] = json!("desktop");
        v["frames"] = json!(119);
        assert_eq!(compare(&mut v, None, vec![]), "inconclusive");
        v["frames"] = json!(120);
        v["metrics"]["frame_work_us"] = summary(std::iter::repeat_n(250., 120));
        assert_eq!(compare(&mut v, None, vec![]), "recorded");
    }

    #[test]
    fn unlike_short_and_malformed_baselines_produce_no_comparison() {
        let mut current = fixture();
        for (path, value) in [
            ("/context/dpi", json!(144)),
            ("/context/alt_tab", json!(false)),
            ("/context/scenario", json!("mixed")),
            ("/context/hardware", json!(false)),
            ("/duration_ms", json!(u64::MAX)),
            ("/switches", json!(29)),
            ("/frames", json!(180)),
            ("/polls", json!(59)),
            ("/stable_context", json!(false)),
            ("/schema", json!(2)),
            ("/status", json!("unknown")),
        ] {
            let mut previous = fixture();
            *previous.pointer_mut(path).unwrap() = value;
            compare(&mut current, Some(&previous), vec![]);
            assert_eq!(current["status"], "inconclusive", "{path}");
            assert_eq!(current["comparisons"], json!({}));
        }
    }
}
