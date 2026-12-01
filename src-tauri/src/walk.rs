//! Shared thread pool for directory walking.
//!
//! jwalk on rayon's global pool aborts with a "pool busy" error if the pool is
//! saturated for more than a second, which happens as soon as a tree scan and
//! a cleaner scan overlap, or when a walk is started from inside a `par_iter`.
//! A dedicated pool, only ever driven from our own scan threads, avoids that and
//! bounds total I/O concurrency no matter how many scans are running.

use std::sync::{Arc, OnceLock};

use jwalk::Parallelism;
use rayon::{ThreadPool, ThreadPoolBuilder};

fn pool() -> Arc<ThreadPool> {
    static POOL: OnceLock<Arc<ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        // Directory reads mostly wait on the disk/NTFS, so oversubscribing the
        // cores helps on SSDs; the cap keeps HDD seek thrash and memory sane.
        let threads = (cores * 2).clamp(4, 24);
        Arc::new(
            ThreadPoolBuilder::new()
                .num_threads(threads)
                .thread_name(|i| format!("walk-{i}"))
                .build()
                .expect("build walk pool"),
        )
    })
    .clone()
}

pub fn parallelism() -> Parallelism {
    // No busy timeout: callers are never pool threads, so there is always
    // eventually a free worker and waiting is correct.
    Parallelism::RayonExistingPool {
        pool: pool(),
        busy_timeout: None,
    }
}
