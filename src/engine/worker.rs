use rayon::prelude::*;
use std::{path::PathBuf, sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc::{self, Receiver}}};
use crate::{domain::output::Replace, engine::pipeline, models::conversion::ConversionSettings};

#[derive(Debug)]
pub enum WorkerEvent { Started(PathBuf), Skipped(PathBuf), Finished { input: PathBuf, result: Result<pipeline::Done, String> }, AllDone }

pub struct ConversionTask { pub receiver: Receiver<WorkerEvent>, pub cancel: Arc<AtomicBool> }

/// `replace`: results may take the place of earlier ones (never of an input).
pub fn start(paths: Vec<PathBuf>, settings: ConversionSettings, replace: bool, worker_count: usize) -> ConversionTask {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = Arc::clone(&cancel);
    std::thread::spawn(move || {
        let replace = if replace { Replace::new(&paths) } else { None };
        let pool = rayon::ThreadPoolBuilder::new().num_threads(worker_count.max(1)).build();
        if let Ok(pool) = pool {
            pool.install(|| paths.par_iter().for_each(|path| {
                if cancel_worker.load(Ordering::Relaxed) { let _ = tx.send(WorkerEvent::Skipped(path.clone())); return; }
                let _ = tx.send(WorkerEvent::Started(path.clone()));
                let result = pipeline::convert(path, &settings, replace.as_ref()).map_err(|e| format!("{e:#}"));
                let _ = tx.send(WorkerEvent::Finished { input: path.clone(), result });
            }));
        }
        let _ = tx.send(WorkerEvent::AllDone);
    });
    ConversionTask { receiver: rx, cancel }
}
