//! `Gdra.exe --worker`: one task, then exit. It reads the task from stdin, answers on stdout (see `ipc`) and never opens
//! a window, except for the file dialog it is asked for. Everything that needs much memory or may crash runs here.
pub mod batch;
mod clipboard;
mod dialog;
mod preview;
mod scan;

use crate::{domain::{output::Replace, reason::Reason, undo::{self, Undo}}, ipc::{self, FromWorker, Task, ToWorker, MAX_ITEMS}, media::{ffmpeg, info, install}};
use std::{io::{self, Read, Write}, path::PathBuf, process::exit, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc}};

pub const ARG: &str = "--worker";
/// Exit codes: a panic (as in the scan worker), and input or output that broke off.
const PANICKED: i32 = 4;
const BAD_PIPE: i32 = 5;

/// Runs the task; the result is the exit code.
pub fn main() -> i32 {
    // Else only one thread would end, and the resident would wait for its answer.
    std::panic::set_hook(Box::new(|_| exit(PANICKED)));
    let Ok(Some(Input { task, items, replace, undo, mut made })) = read_task(&mut io::stdin().lock()) else { return BAD_PIPE };
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let (ask, asked) = mpsc::channel();
    std::thread::spawn(move || {
        // Only a preview is sent more, so for the others this ends when the resident closes the pipe or dies.
        while let Ok(Some(ToWorker::Settings(s))) = ToWorker::read(&mut io::stdin()) { if ask.send(s).is_err() { break; } }
        stop.store(true, Ordering::Relaxed);
    });
    let out = Mutex::new(io::stdout());
    let send = |m: FromWorker| {
        let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
        if m.write(&mut *out).and_then(|()| out.flush()).is_err() { exit(BAD_PIPE); }
    };
    match task {
        Task::Batch(work) => batch::run(&work, &items, replace.as_ref(), &cancel, &send),
        Task::Info(path) => {
            let field = |(section, name, value): info::Field| send(FromWorker::Field([section.into(), name.into(), value]));
            info::read(&path).into_iter().for_each(field);
            if info::is_media(&path) { info::media(&path, &cancel).into_iter().for_each(field); }
        }
        Task::Scan(s) => scan::run(&s, &items, &cancel, &send),
        Task::Pick(p) => dialog::pick(&p).into_iter().for_each(|p| send(FromWorker::Picked(p))),
        Task::Clipboard(folder) => match clipboard::save(&folder) {
            Some(Ok(output)) => send(FromWorker::Done { item: 0, output }),
            Some(Err(detail)) => send(FromWorker::Failed { item: 0, reason: Reason::parse(&detail).0, detail }),
            None => {} // nothing on it that can be a file
        },
        Task::Preview(path, area) => {
            batch::set_threads();
            preview::run(&path, area, &asked, &send);
        }
        Task::Ffmpeg { install } => {
            let found = if install { install::install(&|s| send(FromWorker::Step(s)), &cancel).map(Some) } else { Ok(ffmpeg::find()) };
            match found {
                Ok(tools) => if let Some(folder) = tools.as_ref().and_then(|t| t.ffmpeg.parent()) { send(FromWorker::Ffmpeg { own: tools.as_ref().is_some_and(|t| t.source == ffmpeg::Source::Gdra), folder: folder.into() }); },
                Err(detail) => send(FromWorker::Failed { item: 0, reason: Reason::Internal, detail }), // the text says it
            }
        }
        Task::Undo => {
            for (i, u) in undo.iter().enumerate() {
                send(match undo::apply(u) {
                    Ok(()) => FromWorker::Done { item: i as u32, output: u.output().into() },
                    Err((reason, detail)) => FromWorker::Failed { item: i as u32, reason, detail },
                });
            }
            // Windows refuses to remove a folder with something in it, but not a link to one. The deepest first: then those above may be empty.
            made.sort_by_key(|f| std::cmp::Reverse(f.components().count()));
            for folder in made.iter().filter(|f| std::fs::symlink_metadata(f).is_ok_and(|m| m.is_dir())) { let _ = std::fs::remove_dir(folder); }
        }
    }
    send(FromWorker::End);
    0
}

struct Input { task: Task, items: Vec<crate::domain::context::Item>, replace: Option<Replace>, undo: Vec<Undo>, made: Vec<PathBuf> }

/// Everything up to `Go`. `None` when the resident went away first.
fn read_task(r: &mut impl Read) -> io::Result<Option<Input>> {
    let bad = || io::Error::from(io::ErrorKind::InvalidData);
    let Some(ToWorker::Task(task)) = ToWorker::read(r)? else { return Err(bad()) };
    let (mut items, mut keep, mut undo, mut made) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    loop {
        match ToWorker::read(r)? {
            None => return Ok(None),
            Some(ToWorker::Item(path, kind)) if items.len() < MAX_ITEMS => items.push(ipc::item(path, kind)),
            // Every input and at most one result of each.
            Some(ToWorker::Keep(path)) if keep.len() < 2 * MAX_ITEMS => keep.push(path),
            Some(ToWorker::Undo(u)) if undo.len() < MAX_ITEMS => undo.push(u),
            Some(ToWorker::Made(folder)) if made.len() < MAX_ITEMS => made.push(folder),
            Some(ToWorker::Go) => break,
            Some(_) => return Err(bad()),
        }
    }
    let replace = if keep.is_empty() { None } else { Replace::new(&keep) };
    Ok(Some(Input { task, items, replace, undo, made }))
}
