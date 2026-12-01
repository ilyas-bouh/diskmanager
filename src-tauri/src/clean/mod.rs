pub mod delete;
pub mod discover;
pub mod rules;
pub mod safety;

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::{
    error::{AppError, AppResult, FailureKind},
    platform,
    progress::{events, Throttle},
    scan::tree::ScanIssue,
    state::AppState,
};
use delete::{Failure, FailureCounts, Sink};
use discover::{Findings, Sample, Target};
use rules::{Risk, Rule, RuleInfo};
use safety::Guard;

/// Result of a discovery pass, kept in state so a later clean deletes exactly
/// what the user previewed, not whatever a fresh walk happens to find.
pub struct CleanScan {
    pub entries: Vec<(Rule, Findings)>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanScanOptions {
    /// Restrict to these rules; `None` runs every applicable rule.
    pub rule_ids: Option<Vec<String>>,
    /// Folders to search for project build artifacts.
    #[serde(default)]
    pub artifact_roots: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleSummary {
    pub rule: RuleInfo,
    pub present: bool,
    pub bytes: u64,
    pub files: u64,
    pub locations: u32,
    pub skipped_recent: u64,
    pub samples: Vec<Sample>,
    pub issues: Vec<ScanIssue>,
    pub issue_count: u64,
    /// Needs admin and we are not elevated: totals are likely incomplete and
    /// deletion will mostly fail with "permission denied".
    pub limited_by_elevation: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanScanProgressEvent {
    pub scan_id: u64,
    pub completed: u32,
    pub total: u32,
    pub summary: RuleSummary,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanScanDoneEvent {
    pub scan_id: u64,
    pub rules: Vec<RuleSummary>,
    pub total_bytes: u64,
    pub elapsed_ms: u64,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanRequest {
    pub scan_id: u64,
    pub rule_ids: Vec<String>,
    pub dry_run: bool,
    /// Must be true for any Expert rule to run. The UI sets it only after a
    /// separate confirmation, so a stray click on "Clean" can't wipe projects.
    #[serde(default)]
    pub allow_expert: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleOutcome {
    pub rule_id: String,
    pub files: u64,
    pub bytes: u64,
    pub failed: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanReport {
    pub job_id: u64,
    pub dry_run: bool,
    pub files: u64,
    pub bytes: u64,
    pub dirs_removed: u64,
    pub failures: Vec<Failure>,
    pub failure_counts: FailureCounts,
    pub rules: Vec<RuleOutcome>,
    pub elapsed_ms: u64,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanProgressEvent {
    pub job_id: u64,
    pub processed: u64,
    pub total: u64,
    pub files: u64,
    pub bytes: u64,
    pub failed: u64,
    pub dry_run: bool,
}

fn summarize(rule: &Rule, f: &Findings, elevated: bool) -> RuleSummary {
    RuleSummary {
        rule: rule.into(),
        present: f.present,
        bytes: f.bytes,
        files: f.files,
        locations: f.targets.len() as u32,
        skipped_recent: f.skipped_recent,
        samples: f.samples.clone(),
        issues: f.issues.clone(),
        issue_count: f.issue_count,
        limited_by_elevation: rule.needs_admin && !elevated,
    }
}

pub fn rule_catalog() -> Vec<RuleInfo> {
    rules::builtin().iter().map(RuleInfo::from).collect()
}

/// Discovers cleanable files on a background thread.
///
/// Rules run one after another; each rule's walk is itself parallel on the
/// shared walk pool, and finishing rules stream to the UI as they complete.
pub fn spawn_scan(app: AppHandle, scan_id: u64, opts: CleanScanOptions, cancel: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name(format!("clean-scan-{scan_id}"))
        .spawn(move || {
            let started = Instant::now();
            let elevated = platform::is_elevated();
            let guard = Guard::from_env();
            let artifact_roots: Vec<PathBuf> =
                opts.artifact_roots.iter().map(PathBuf::from).collect();

            let selected: Vec<Rule> = rules::builtin()
                .into_iter()
                .filter(|r| {
                    opts.rule_ids
                        .as_ref()
                        .is_none_or(|ids| ids.iter().any(|i| i == r.id))
                })
                .filter(|r| {
                    !matches!(r.source, rules::Source::ProjectArtifacts)
                        || !artifact_roots.is_empty()
                })
                .collect();

            let total = selected.len() as u32;
            let mut entries = Vec::with_capacity(selected.len());
            let mut summaries = Vec::with_capacity(selected.len());
            for (i, rule) in selected.into_iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let findings = discover::discover(&rule, &artifact_roots, &guard, &cancel);
                let summary = summarize(&rule, &findings, elevated);
                let _ = app.emit(
                    events::CLEAN_SCAN_PROGRESS,
                    CleanScanProgressEvent {
                        scan_id,
                        completed: i as u32 + 1,
                        total,
                        summary: summary.clone(),
                    },
                );
                summaries.push(summary);
                entries.push((rule, findings));
            }

            let state = app.state::<AppState>();
            state.finish_job(scan_id);
            let cancelled = cancel.load(Ordering::Relaxed);
            let total_bytes = summaries.iter().map(|s| s.bytes).sum();
            state
                .clean_scans
                .lock()
                .expect("clean lock")
                .insert(scan_id, Arc::new(CleanScan { entries }));
            let _ = app.emit(
                events::CLEAN_SCAN_DONE,
                CleanScanDoneEvent {
                    scan_id,
                    rules: summaries,
                    total_bytes,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    cancelled,
                },
            );
        })
        .expect("spawn clean scan thread");
}

/// Runs a clean (or dry run) synchronously; call from a blocking task.
pub fn run(
    app: &AppHandle,
    job_id: u64,
    scan: &CleanScan,
    req: &CleanRequest,
    cancel: &AtomicBool,
) -> AppResult<CleanReport> {
    let started = Instant::now();
    let chosen: Vec<&(Rule, Findings)> = scan
        .entries
        .iter()
        .filter(|(r, _)| req.rule_ids.iter().any(|id| id == r.id))
        .collect();

    if let Some((r, _)) = chosen
        .iter()
        .find(|(r, _)| r.risk == Risk::Expert && !req.allow_expert)
    {
        return Err(AppError::Protected(format!(
            "'{}' is an expert rule and needs explicit opt-in",
            r.name
        )));
    }

    let guard = Guard::from_env();
    let sink = Sink::default();
    let total: u64 = chosen.iter().map(|(_, f)| f.files).sum();
    let throttle = Throttle::default();
    let emit = |sink: &Sink| {
        let _ = app.emit(
            events::CLEAN_PROGRESS,
            CleanProgressEvent {
                job_id,
                processed: sink.processed.load(Ordering::Relaxed),
                total,
                files: sink.files.load(Ordering::Relaxed),
                bytes: sink.bytes.load(Ordering::Relaxed),
                failed: sink.failure_total(),
                dry_run: req.dry_run,
            },
        );
    };
    emit(&sink);
    let tick = || {
        if throttle.ready() {
            emit(&sink);
        }
    };

    let mut outcomes = Vec::with_capacity(chosen.len());
    for (rule, findings) in chosen {
        let mut acc = delete::Outcome::default();
        for target in &findings.targets {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let o = match target {
                Target::Files(t) => {
                    delete::run_target(t, &guard, req.dry_run, cancel, &sink, &tick)
                }
                Target::RecycleBin { bytes, items } => {
                    recycle_bin(*bytes, *items, req.dry_run, &sink)
                }
            };
            acc.files += o.files;
            acc.bytes += o.bytes;
            acc.failed += o.failed;
        }
        outcomes.push(RuleOutcome {
            rule_id: rule.id.into(),
            files: acc.files,
            bytes: acc.bytes,
            failed: acc.failed,
        });
    }
    emit(&sink);

    let (failures, failure_counts) = sink.take_failures();
    Ok(CleanReport {
        job_id,
        dry_run: req.dry_run,
        files: sink.files.load(Ordering::Relaxed),
        bytes: sink.bytes.load(Ordering::Relaxed),
        dirs_removed: sink.dirs_removed.load(Ordering::Relaxed),
        failures,
        failure_counts,
        rules: outcomes,
        elapsed_ms: started.elapsed().as_millis() as u64,
        cancelled: cancel.load(Ordering::Relaxed),
    })
}

fn recycle_bin(bytes: u64, items: u64, dry_run: bool, sink: &Sink) -> delete::Outcome {
    use std::sync::atomic::Ordering::Relaxed;
    sink.processed.fetch_add(items, Relaxed);
    if !dry_run {
        if let Err(e) = platform::empty_recycle_bin() {
            sink.fail(
                std::path::Path::new("Recycle Bin"),
                FailureKind::Other,
                e.to_string(),
            );
            return delete::Outcome {
                failed: items,
                ..Default::default()
            };
        }
    }
    sink.files.fetch_add(items, Relaxed);
    sink.bytes.fetch_add(bytes, Relaxed);
    delete::Outcome {
        files: items,
        bytes,
        failed: 0,
    }
}
