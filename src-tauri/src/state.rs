use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};

use crate::{
    clean::CleanScan,
    error::{AppError, AppResult},
    scan::tree::Tree,
};

/// Shared state managed by Tauri. Finished results are kept behind `Arc` so a
/// command can clone the handle and drop the lock before doing real work.
#[derive(Default)]
pub struct AppState {
    next_id: AtomicU64,
    pub trees: Mutex<HashMap<u64, Arc<Tree>>>,
    pub clean_scans: Mutex<HashMap<u64, Arc<CleanScan>>>,
    jobs: Mutex<HashMap<u64, Arc<AtomicBool>>>,
}

impl AppState {
    /// Registers a background job and returns its id plus cancel flag.
    pub fn start_job(&self) -> (u64, Arc<AtomicBool>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let flag = Arc::new(AtomicBool::new(false));
        self.jobs
            .lock()
            .expect("jobs lock")
            .insert(id, Arc::clone(&flag));
        (id, flag)
    }

    pub fn finish_job(&self, id: u64) {
        self.jobs.lock().expect("jobs lock").remove(&id);
    }

    /// Returns false if the job already finished.
    pub fn cancel_job(&self, id: u64) -> bool {
        match self.jobs.lock().expect("jobs lock").get(&id) {
            Some(flag) => {
                flag.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    pub fn tree(&self, id: u64) -> AppResult<Arc<Tree>> {
        self.trees
            .lock()
            .expect("tree lock")
            .get(&id)
            .cloned()
            .ok_or(AppError::UnknownScan(id))
    }

    pub fn clean_scan(&self, id: u64) -> AppResult<Arc<CleanScan>> {
        self.clean_scans
            .lock()
            .expect("clean lock")
            .get(&id)
            .cloned()
            .ok_or(AppError::UnknownScan(id))
    }
}
