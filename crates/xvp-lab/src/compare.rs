//! Compare complete browser reports. Only time cases that passed every
//! repetition on both builds, keeping the sample population consistent.

use crate::Result;
use crate::report::{Observation, Report, Status};
use serde::Serialize;

#[derive(Default)]
pub struct Limits {
    pub first_frame_ms: Option<f64>,
    pub ready_ms: Option<f64>,
    pub seek_ms: Option<f64>,
    pub drop_percent: Option<f64>,
    pub motion_gap_ms: Option<f64>,
    pub sound_gap_ms: Option<f64>,
    pub buffering_events: Option<f64>,
}

impl Limits {
    fn validate(&self) -> Result<()> {
        if self
            .drop_percent
            .is_some_and(|p| !(0.0..=100.0).contains(&p))
        {
            return Err("Use a drop budget from 0 to 100 percent".into());
        }
        if self
            .buffering_events
            .is_some_and(|count| count < 0. || count.fract() != 0.)
        {
            return Err("Use a nonnegative integer for the buffering event budget".into());
        }
        if [
            self.first_frame_ms,
            self.ready_ms,
            self.seek_ms,
            self.motion_gap_ms,
            self.sound_gap_ms,
        ]
        .into_iter()
        .flatten()
        .any(|ms| !ms.is_finite() || ms <= 0.0)
        {
            return Err("Use a positive millisecond budget".into());
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct Comparison {
    pub regressions: Vec<String>,
    gains: Vec<String>,
    shared: usize,
    p95: Timings,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Timings {
    first_frame_ms: Pair,
    ready_ms: Pair,
    seek_ms: Pair,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Pair {
    baseline: Option<u64>,
    candidate: Option<u64>,
    baseline_samples: usize,
    candidate_samples: usize,
}

impl Pair {
    fn check(&self, name: &str, limit: Option<f64>, regressions: &mut Vec<String>) {
        if let Some(max) = limit
            && self.candidate.is_none_or(|ms| ms as f64 > max)
        {
            regressions.push(format!("{name} p95 exceeds budget or has no samples"));
        }
    }
}

// The probe always records readiness. A case may legitimately have no picture
// (audio only) or no timed seek (live or cadence). Once either build reports a
// timing, compare that case only with complete samples from both builds.
fn check_timing_coverage(id: &str, before: &[&Observation], after: &[&Observation]) -> Result<()> {
    let rows = before.iter().chain(after);
    let total = before.len() + after.len();
    let count = |metric: fn(&Observation) -> Option<u64>| {
        rows.clone().filter(|row| metric(row).is_some()).count()
    };
    for (name, samples, required) in [
        ("readyMs", count(|r| r.ready_ms), true),
        ("firstFrameMs", count(|r| r.first_frame_ms), false),
        ("seekMs", count(|r| r.seek_ms), false),
    ] {
        if (required || samples > 0) && samples != total {
            return Err(
                format!("{id} has {samples} of {total} {name} samples across both runs").into(),
            );
        }
    }
    Ok(())
}

fn percentile(samples: &mut [u64]) -> Option<u64> {
    // Nearest rank, zero based. Avoid floating-point rounding at multiples of 20.
    let index = samples.len().checked_sub(1)? - samples.len() / 20;
    Some(*samples.select_nth_unstable(index).1)
}

fn check_drops(row: &Observation, limit: f64) -> Option<String> {
    let id = &row.id;
    let (Some(frames @ 1..), Some(drops)) = (row.frames, row.drops) else {
        return Some(format!("{id} has missing frame counters"));
    };
    let percent = 100.0 * drops as f64 / (frames as f64 + drops as f64);
    (percent > limit).then(|| format!("{id} run {} dropped {percent:.2}% of frames", row.iteration))
}

// A single long freeze matters even if every other repeat plays perfectly.
fn check_continuity(rows: &[&Observation], limits: &Limits, regressions: &mut Vec<String>) {
    for row in rows {
        for (name, value, limit) in [
            (
                "maxMotionGapMs",
                row.max_motion_gap_ms,
                limits.motion_gap_ms,
            ),
            ("maxSoundGapMs", row.max_sound_gap_ms, limits.sound_gap_ms),
            (
                "bufferingEvents",
                row.buffering_events,
                limits.buffering_events,
            ),
        ] {
            let Some(limit) = limit else { continue };
            let id = &row.id;
            let run = row.iteration;
            match value {
                None => regressions.push(format!("{id} run {run} has no {name}")),
                Some(n) if n as f64 > limit => {
                    regressions.push(format!("{id} run {run} {name} {n} exceeds {limit}"))
                }
                _ => {}
            }
        }
    }
}

fn all(rows: &[&Observation], status: Status) -> bool {
    rows.iter().all(|row| row.status == status)
}

pub fn compare(before: &Report, after: &Report, limits: &Limits) -> Result<Comparison> {
    limits.validate()?;
    before.compatible(after)?;
    let previous = before.cases()?;
    let current = after.cases()?;
    if !previous.keys().eq(current.keys()) {
        return Err("Compare identical case selections".into());
    }
    let mut regressions = Vec::new();
    let mut gains = Vec::new();
    let mut shared = 0;
    let mut baseline = Vec::new();
    let mut candidate = Vec::new();
    for (id, rows) in previous {
        let next = &current[id];
        let passed = all(&rows, Status::Pass);
        let now = all(next, Status::Pass);
        let lost_control = all(&rows, Status::Control) && !all(next, Status::Control);
        if next.iter().any(|r| r.status == Status::Fail) || (passed && !now) || lost_control {
            regressions.push(id.to_owned());
        }
        if !now {
            continue;
        }
        check_continuity(next, limits, &mut regressions);
        if let Some(limit) = limits.drop_percent
            && let Some(problem) = next.iter().find_map(|r| check_drops(r, limit))
        {
            regressions.push(problem);
        }
        if !passed {
            if !lost_control {
                gains.push(id.to_owned());
            }
            continue;
        }
        check_timing_coverage(id, &rows, next)?;
        shared += 1;
        baseline.extend(rows);
        candidate.extend_from_slice(next);
    }
    let measure = |metric: fn(&Observation) -> Option<u64>| {
        let samples = |rows: &[&Observation]| {
            rows.iter()
                .filter_map(|row| metric(row))
                .collect::<Vec<_>>()
        };
        let mut previous = samples(&baseline);
        let mut current = samples(&candidate);
        Pair {
            baseline: percentile(&mut previous),
            candidate: percentile(&mut current),
            baseline_samples: previous.len(),
            candidate_samples: current.len(),
        }
    };
    let p95 = Timings {
        first_frame_ms: measure(|r| r.first_frame_ms),
        ready_ms: measure(|r| r.ready_ms),
        seek_ms: measure(|r| r.seek_ms),
    };
    p95.first_frame_ms
        .check("firstFrameMs", limits.first_frame_ms, &mut regressions);
    p95.ready_ms
        .check("readyMs", limits.ready_ms, &mut regressions);
    p95.seek_ms
        .check("seekMs", limits.seek_ms, &mut regressions);
    Ok(Comparison {
        regressions,
        gains,
        shared,
        p95,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn baseline() -> Value {
        json!({
            "finished":true, "key":"test", "browser":"chrome", "version":"159",
            "jobs":1, "repeat":1,"total":3,
            "results":[
                {"id":"a","iteration":1,"status":"pass","readyMs":50,"seekMs":30},
                {"id":"b","iteration":1,"status":"pass","readyMs":500,"seekMs":200},
                {"id":"c","iteration":1,"status":"unsupported"}
            ]
        })
    }

    fn evaluate(before: Value, after: Value, limits: Limits) -> Result<Comparison> {
        compare(
            &serde_json::from_value(before)?,
            &serde_json::from_value(after)?,
            &limits,
        )
    }

    fn repeat(report: &mut Value) {
        report["repeat"] = json!(2);
        report["total"] = json!(6);
        let rows = report["results"].as_array_mut().unwrap();
        for mut row in rows.clone() {
            row["iteration"] = json!(2);
            rows.push(row);
        }
    }

    #[test]
    fn lost_support_flaky_repeats_and_new_codecs_do_not_skew_latency() {
        let mut candidate = baseline();
        candidate["results"][0]["readyMs"] = json!(75);
        candidate["results"][2]["status"] = json!("pass");
        repeat(&mut candidate);
        candidate["results"][4]["status"] = json!("unsupported");
        let result = evaluate(
            baseline(),
            candidate,
            Limits {
                ready_ms: Some(70.),
                seek_ms: Some(30.),
                ..Limits::default()
            },
        )
        .unwrap();
        assert_eq!(result.shared, 1);
        assert_eq!(result.p95.ready_ms.baseline, Some(50));
        assert_eq!(result.p95.ready_ms.candidate, Some(75));
        assert_eq!(result.p95.ready_ms.baseline_samples, 1);
        assert_eq!(result.p95.ready_ms.candidate_samples, 2);
        assert_eq!(result.gains, ["c"]);
        assert_eq!(
            result.regressions,
            ["b", "readyMs p95 exceeds budget or has no samples"]
        );
    }

    #[test]
    fn reject_incomplete_or_incomparable_runs() {
        for (field, value) in [
            ("jobs", json!(4)),
            ("finished", json!(false)),
            ("finished", json!("")),
            ("total", json!(2)),
            ("key", json!("new")),
            ("repeat", json!(2)),
            ("browser", json!("firefox")),
            ("version", json!("160")),
            ("version", Value::Null),
            ("software", json!(true)),
            ("installed", json!(true)),
            ("mode", json!("cadence")),
            ("soakSeconds", json!(60)),
        ] {
            let mut candidate = baseline();
            candidate[field] = value;
            assert!(
                evaluate(baseline(), candidate, Limits::default()).is_err(),
                "{field}"
            );
        }
        let mut candidate = baseline();
        candidate["results"][0]["id"] = json!("different");
        assert!(evaluate(baseline(), candidate, Limits::default()).is_err());
    }

    #[test]
    fn omitted_software_switch_means_automatic_selection() {
        let mut candidate = baseline();
        candidate["software"] = json!(false);
        assert!(evaluate(baseline(), candidate, Limits::default()).is_ok());
    }

    #[test]
    fn dropping_the_slowest_measurement_cannot_improve_p95() {
        let mut candidate = baseline();
        candidate["results"][1]["readyMs"] = Value::Null;
        let error = evaluate(
            baseline(),
            candidate,
            Limits {
                ready_ms: Some(100.),
                ..Limits::default()
            },
        )
        .err()
        .unwrap();
        assert!(error.to_string().contains("b has 1 of 2 readyMs"));
    }

    #[test]
    fn optional_timings_must_cover_the_same_cases_and_every_repeat() {
        let mut before = baseline();
        // Only a has a picture. Only b has a timed seek.
        before["results"][0]["firstFrameMs"] = json!(90);
        before["results"][0]["seekMs"] = Value::Null;
        let mut after = before.clone();
        repeat(&mut after);
        let result = evaluate(before.clone(), after.clone(), Limits::default()).unwrap();
        assert_eq!(result.p95.first_frame_ms.baseline_samples, 1);
        assert_eq!(result.p95.first_frame_ms.candidate_samples, 2);
        assert_eq!(result.p95.seek_ms.candidate_samples, 2);
        for (index, metric) in [(3, "firstFrameMs"), (4, "seekMs")] {
            let mut partial = after.clone();
            partial["results"][index][metric] = Value::Null;
            assert!(evaluate(before.clone(), partial.clone(), Limits::default()).is_err());
            assert!(evaluate(partial, before.clone(), Limits::default()).is_err());
        }
        // Equal aggregate sample counts could still describe different cases.
        after["results"][0]["firstFrameMs"] = Value::Null;
        after["results"][3]["firstFrameMs"] = Value::Null;
        after["results"][1]["firstFrameMs"] = json!(10);
        after["results"][4]["firstFrameMs"] = json!(10);
        assert!(evaluate(before, after, Limits::default()).is_err());
    }

    #[test]
    fn require_each_iteration_exactly_once_even_when_workers_finish_out_of_order() {
        let mut candidate = baseline();
        repeat(&mut candidate);
        candidate["results"].as_array_mut().unwrap().reverse();
        assert!(evaluate(baseline(), candidate.clone(), Limits::default()).is_ok());
        for iteration in [0, 1, 3] {
            candidate["results"][0]["iteration"] = json!(iteration);
            assert!(evaluate(baseline(), candidate.clone(), Limits::default()).is_err());
        }
    }

    #[test]
    fn broken_controls_are_regressions_even_if_playback_succeeds() {
        let mut before = baseline();
        before["results"][0]["status"] = json!("control");
        let mut after = baseline();
        after["results"][2]["status"] = json!("fail");
        let result = evaluate(before, after, Limits::default()).unwrap();
        assert_eq!(result.regressions, ["a", "c"]);
        assert!(result.gains.is_empty());
    }

    #[test]
    fn drop_percentage_counts_presented_and_dropped_frames() {
        let mut candidate = baseline();
        for row in candidate["results"].as_array_mut().unwrap() {
            row["frames"] = json!(99);
            row["drops"] = json!(1);
        }
        let run = |percent| {
            evaluate(
                baseline(),
                candidate.clone(),
                Limits {
                    drop_percent: Some(percent),
                    ..Limits::default()
                },
            )
        };
        assert!(run(1.).unwrap().regressions.is_empty());
        assert_eq!(
            run(0.).unwrap().regressions,
            [
                "a run 1 dropped 1.00% of frames",
                "b run 1 dropped 1.00% of frames"
            ]
        );
        for invalid in [-1., 101., f64::NAN] {
            assert!(run(invalid).is_err());
        }
    }

    #[test]
    fn first_frame_budget_is_independent_of_readiness() {
        let mut before = baseline();
        before["results"][0]["firstFrameMs"] = json!(100);
        before["results"][1]["firstFrameMs"] = json!(600);
        let mut candidate = before.clone();
        candidate["results"][0]["firstFrameMs"] = json!(120);
        candidate["results"][1]["firstFrameMs"] = json!(800);
        let result = evaluate(
            before,
            candidate,
            Limits {
                first_frame_ms: Some(700.),
                ready_ms: Some(600.),
                ..Limits::default()
            },
        )
        .unwrap();
        assert_eq!(result.p95.first_frame_ms.candidate, Some(800));
        assert_eq!(
            result.regressions,
            ["firstFrameMs p95 exceeds budget or has no samples"]
        );
    }

    #[test]
    fn missing_metrics_cannot_pass_a_budget() {
        let mut candidate = baseline();
        for row in candidate["results"].as_array_mut().unwrap() {
            row["seekMs"] = Value::Null;
        }
        let result = evaluate(
            candidate.clone(),
            candidate,
            Limits {
                seek_ms: Some(10.),
                drop_percent: Some(0.),
                ..Limits::default()
            },
        )
        .unwrap();
        assert_eq!(result.p95.seek_ms.candidate, None);
        assert_eq!(
            result.regressions,
            [
                "a has missing frame counters",
                "b has missing frame counters",
                "seekMs p95 exceeds budget or has no samples"
            ]
        );
    }

    #[test]
    fn live_continuity_budgets_check_each_repeat_and_require_measurements() {
        let mut candidate = baseline();
        for row in candidate["results"].as_array_mut().unwrap() {
            row["maxMotionGapMs"] = json!(200);
            row["maxSoundGapMs"] = json!(150);
            row["bufferingEvents"] = json!(0);
        }
        repeat(&mut candidate);
        let budget = || Limits {
            motion_gap_ms: Some(200.),
            sound_gap_ms: Some(150.),
            buffering_events: Some(0.),
            ..Limits::default()
        };
        assert!(
            evaluate(baseline(), candidate.clone(), budget())
                .unwrap()
                .regressions
                .is_empty()
        );
        candidate["results"][3]["maxMotionGapMs"] = json!(201);
        candidate["results"][4]["maxSoundGapMs"] = Value::Null;
        candidate["results"][4]["bufferingEvents"] = json!(2);
        let result = evaluate(baseline(), candidate, budget()).unwrap();
        assert_eq!(
            result.regressions,
            [
                "a run 2 maxMotionGapMs 201 exceeds 200",
                "b run 2 has no maxSoundGapMs",
                "b run 2 bufferingEvents 2 exceeds 0",
            ]
        );
        for invalid in [0.1, -1., f64::NAN, f64::INFINITY] {
            assert!(
                Limits {
                    buffering_events: Some(invalid),
                    ..budget()
                }
                .validate()
                .is_err()
            );
        }
    }

    #[test]
    fn nearest_rank_on_each_side_of_a_twenty_sample_boundary() {
        for (length, expected) in [(19, 21), (20, 20), (21, 20)] {
            let mut samples: Vec<_> = (1..=21).rev().take(length).collect();
            assert_eq!(percentile(&mut samples), Some(expected));
        }
    }
}
