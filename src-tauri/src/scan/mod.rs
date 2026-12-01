pub mod query;
pub mod tree;

use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{
    error::ErrorPayload,
    progress::{events, Throttle},
    state::AppState,
};
use tree::{ScanIssue, Tree, WalkProgress};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeProgressEvent {
    pub scan_id: u64,
    #[serde(flatten)]
    pub progress: WalkProgress,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeSummary {
    pub scan_id: u64,
    pub root_path: String,
    pub total_bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub node_count: u64,
    pub errors: u64,
    pub error_samples: Vec<ScanIssue>,
    pub elapsed_ms: u64,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeDoneEvent {
    pub scan_id: u64,
    pub summary: Option<TreeSummary>,
    pub error: Option<ErrorPayload>,
}

impl TreeSummary {
    fn from_tree(scan_id: u64, t: &Tree) -> Self {
        let root = &t.nodes[0];
        Self {
            scan_id,
            root_path: t.root_path.display().to_string(),
            total_bytes: root.size,
            files: root.files,
            dirs: root.dirs,
            node_count: t.nodes.len() as u64,
            errors: t.errors,
            error_samples: t.error_samples.clone(),
            elapsed_ms: t.elapsed_ms,
            cancelled: t.cancelled,
        }
    }
}

/// Runs a tree scan on a dedicated OS thread and reports through events.
///
/// A plain thread (not the async runtime) because the walk is blocking I/O for
/// potentially minutes; jwalk fans the actual directory reads out to rayon.
pub fn spawn(app: AppHandle, scan_id: u64, root: PathBuf, cancel: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name(format!("tree-scan-{scan_id}"))
        .spawn(move || {
            let throttle = Throttle::default();
            let result = tree::build_tree(&root, &cancel, |p, current| {
                if throttle.ready() {
                    let mut progress = p.clone();
                    progress.current_path = current();
                    let _ = app.emit(
                        events::TREE_PROGRESS,
                        TreeProgressEvent {
                            scan_id,
                            progress,
                            elapsed_ms: throttle.elapsed_ms(),
                        },
                    );
                }
            });

            let state = app.state::<AppState>();
            state.finish_job(scan_id);
            let done = match result {
                Ok(tree) => {
                    let summary = TreeSummary::from_tree(scan_id, &tree);
                    state
                        .trees
                        .lock()
                        .expect("tree lock")
                        .insert(scan_id, Arc::new(tree));
                    TreeDoneEvent {
                        scan_id,
                        summary: Some(summary),
                        error: None,
                    }
                }
                Err(e) => TreeDoneEvent {
                    scan_id,
                    summary: None,
                    error: Some(e.into()),
                },
            };
            let _ = app.emit(events::TREE_DONE, done);
        })
        .expect("spawn scan thread");
}
