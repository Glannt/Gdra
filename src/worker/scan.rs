//! Looks for hidden code in images and moves dangerous ones to quarantine.
use super::batch;
use crate::{domain::context::Item, ipc::{Found, FromWorker, Scan, Verdict}, security::{self, Options, quarantine, sandbox}};
use rayon::prelude::*;
use std::sync::{Mutex, atomic::{AtomicBool, Ordering::Relaxed}};

/// Files are read whole, so those from here on take turns.
const LARGE: u64 = 64 << 20;

pub fn run(task: &Scan, items: &[Item], cancel: &AtomicBool, send: &(impl Fn(FromWorker) + Sync)) {
    batch::set_threads();
    let opts = Options {
        blocklist: security::load_blocklist(&task.dir.join("blocklist.txt")).into(), defender: task.defender, clamav: task.clamav, deep: task.deep,
        sandbox: std::env::current_exe().ok(), sandbox_limits: sandbox::Limits::default(), worker_test: None,
    };
    let large = Mutex::new(());
    items.par_iter().enumerate().for_each(|(i, item)| {
        if cancel.load(Relaxed) { return; }
        send(FromWorker::Started(i as u32));
        #[cfg(debug_assertions)]
        batch::misbehave(item);
        let _turn = std::fs::metadata(&item.path).is_ok_and(|m| m.len() >= LARGE).then(|| large.lock().unwrap_or_else(|e| e.into_inner()));
        let report = security::scan(&item.path, &opts);
        let stored = if report.verdict == security::Verdict::Malicious { quarantine::quarantine(&item.path, &report, &task.dir.join("quarantine")).ok().map(|e| e.stored) } else { None };
        let verdict = match report.verdict {
            security::Verdict::Malicious => Verdict::Dangerous,
            security::Verdict::Suspicious => Verdict::Suspicious,
            security::Verdict::Clean => if report.is_incomplete() { Verdict::NotScanned } else { Verdict::Clean },
        };
        let reasons = report.findings.into_iter().map(|f| (f.en.into(), f.vi.into(), f.detail)).collect();
        send(FromWorker::Scanned { item: i as u32, found: Found { verdict, score: report.score, sha256: report.sha256, reasons, stored } });
    });
}
