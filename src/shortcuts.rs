//! What happens after a shortcut, a drag to the wheel or a button of a notice: ask Explorer, open the wheel, start the
//! job, say what became of it. Runs on the thread of the resident; slow questions go to a thread or worker of their own,
//! whose answers come back through `later`.
use crate::{app::{Act, App, Choose, host, jobs::{News, Status}}, domain::{context::{FileContext, FileKind, Item}, menu, modules, reason::Reason, registry::{self, Descriptor, Op}},
    ipc::{FromWorker, Pick, PickKind, Task}, resident, ui::{dialog::{Confirm, Quarantined, SetShortcut}, editor::Editor, ffmpeg::Prompt, i18n::Lang, info::FileInfo, notice::{self, Notice}, season::Season, wheel::Config, wheel_window as wheel, window::{self, Kind}},
    win::{WM_WORK, hooks::{Hooks, Record, Signal, Want}, keys::{self, Combo, Shortcut}, shell::{self, Found, Query}, system, verb::Call}};
use std::{cell::{Cell, RefCell}, path::PathBuf, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed}, mpsc}};
use windows::Win32::{Foundation::{HWND, LPARAM, WPARAM}, UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer}};

/// Explorer gets this long to say what is selected; after that nothing is.
const PATIENCE: u32 = 2000;
/// A job that ends within this time shows only its result.
const QUICK: u32 = 1000;
/// How long "Waiting" is told before the notice of the job that runs is back.
const TOLD: u32 = 4000;
/// Timers of the hidden window: one for Explorer, and one for each job from `JOBS` on.
const EXPLORER: usize = 1;
const JOBS: usize = 0x100;

type Then = Box<dyn FnOnce(Found)>;

thread_local! {
    static HOOKS: RefCell<Hooks> = RefCell::default();
    /// What the shortcut dialog is open for.
    static RECORD: Cell<Record> = const { Cell::new(Record::No) };
    /// Who waits for Explorer, with the number of the question. A new question takes its place.
    static WAITING: RefCell<Option<(u32, Then)>> = const { RefCell::new(None) };
    static ASKED: Cell<u32> = const { Cell::new(0) };
    /// Number of the drag over the wheel, and what was dropped before its files were known.
    static DRAG: Cell<u32> = const { Cell::new(0) };
    static DROPPED: RefCell<Vec<(u32, Descriptor)>> = const { RefCell::new(Vec::new()) };
    /// The job in the notice that was opened last.
    static SHOWN: Cell<Option<u64>> = const { Cell::new(None) };
    /// The running job whose notice had to give way to another and comes back.
    static BACK: Cell<Option<u64>> = const { Cell::new(None) };
    /// A file dialog is open or on its way.
    static CHOOSING: Cell<bool> = const { Cell::new(false) };
    /// Files that stand for the selection and for the answer of a file dialog in an isolated run, which has neither.
    static PICK: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// The hidden window of the resident.
static MAIN: AtomicIsize = AtomicIsize::new(0);
type Work = Box<dyn FnOnce() + Send>;
static LATER: Mutex<Vec<Work>> = Mutex::new(Vec::new());

fn main_window() -> HWND { HWND(MAIN.load(Relaxed) as _) }

/// Runs `f` on the thread of the resident, soon. For all threads.
fn later(f: impl FnOnce() + Send + 'static) {
    LATER.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(f));
    // SAFETY: only posts.
    unsafe { let _ = PostMessageW(Some(main_window()), WM_WORK, WPARAM(0), LPARAM(0)); }
}

/// `pick`: see `PICK`.
pub fn start(main: HWND, pick: Vec<PathBuf>) {
    MAIN.store(main.0 as isize, Relaxed);
    PICK.set(pick);
    set_hooks();
}

pub fn stop() {
    HOOKS.with_borrow_mut(Hooks::stop);
    wheel::close();
}

/// After the commands of the pages: takes in answers and the news of the jobs.
pub fn work() {
    let answers = std::mem::take(&mut *LATER.lock().unwrap_or_else(|e| e.into_inner()));
    for f in answers { f(); }
    let looks_at_many = || window::app(|a| a.images.is_adding() || a.scan.is_running());
    let before = looks_at_many();
    for news in window::app(App::poll).unwrap_or_default() {
        match news {
            News::Began(id) => started(id),
            News::Ended(id) => { stop_timer(JOBS + id as usize); say(Notice::Job(id)); }
            News::Undone(u) => say(Notice::Undone(u)),
        }
    }
    if before == Some(true) && looks_at_many() == Some(false) { system::free_heaps(); }
    tell_of_quarantine();
    if window::app(|a| a.needs_ffmpeg() && !a.ffmpeg.is_getting()) == Some(true) && window::find(Prompt::KEY).is_none() { let _ = window::open(Prompt::spec(), Box::new(Prompt::default())); }
    window::update_all();
}

pub fn timer(id: usize) {
    stop_timer(id);
    if id == EXPLORER {
        if let Some((_, then)) = WAITING.take() { then(Found::default()); }
    } else if id >= JOBS {
        let id = (id - JOBS) as u64;
        // Not under the pointer: the user may be about to press a button of the other one.
        if BACK.get() == Some(id) && window::is_pointed_at(Notice::KEY) { return start_timer(JOBS + id as usize, QUICK); }
        if window::app(|a| a.jobs.list.iter().any(|j| j.id == id && j.status.active())) == Some(true) { say(Notice::Job(id)); }
    }
}

fn start_timer(id: usize, ms: u32) {
    // SAFETY: a timer of our own window; nothing is called back from here.
    unsafe { SetTimer(Some(main_window()), id, ms, None); }
}
fn stop_timer(id: usize) {
    // SAFETY: as above.
    unsafe { let _ = KillTimer(Some(main_window()), id); }
}

/// Installs or removes the hooks as the settings and the shortcut dialog need them.
pub fn set_hooks() {
    if resident::is_isolated() { return; } // a hook sees what the user types, also from an invisible desktop
    let Some(mut want) = window::app(|a| want(a)) else { return };
    want.dialog = window::find(SetShortcut::KEY).map(|w| (w, RECORD.get()));
    HOOKS.with_borrow_mut(|h| h.set(main_window(), &want));
}

fn want(app: &App) -> Want {
    let s = app.store.settings();
    let mut combos = keys::parse(s.get("hotkeys"));
    if !app.module_on("files") { combos[Shortcut::Clipboard as usize] = Combo::OFF; }
    Want { combos, trigger: s.int("trigger"), wheel: app.module_on("wheel"), dialog: None }
}

/// Asks about files that went to quarantine, or says so in a notice while the main window is not in sight.
pub fn tell_of_quarantine() {
    if window::find(Quarantined::KEY).is_some() { return; }
    let Some((count, first, told)) = window::app(|a| { let news = a.scan.news(); Some((news.len(), notice::name(&news.first()?.original), a.scan.told)) }).flatten() else { return };
    if window::is_shown("main") { let _ = window::open(Quarantined::spec(), Box::new(Quarantined)); return; }
    if told { return; }
    window::app(|a| a.scan.told = true);
    say(Notice::Quarantined(count, first));
}

/// `None`: the wheel key of a drag.
pub fn edit(which: Option<Shortcut>) {
    RECORD.set(if which.is_some() { Record::Shortcut } else { Record::Key });
    let Some(view) = window::app(|a| { a.recorded = None; SetShortcut::new(which, a) }) else { return };
    let _ = window::open(SetShortcut::spec(), Box::new(view));
    set_hooks();
}

pub fn signal(s: Signal) {
    match s {
        Signal::Fired(Shortcut::Wheel) => for_selected(),
        Signal::Fired(Shortcut::Clipboard) => save_clipboard(),
        Signal::Fired(Shortcut::Pause) => {
            let on = !window::app(|a| a.module_on("wheel")).unwrap_or(true);
            window::app(|a| a.set_module("wheel", on));
            say(Notice::Wheel { on });
        }
        Signal::Fired(Shortcut::Open) => resident::show_main(None),
        Signal::Recorded(combo) => { window::app(|a| a.recorded = Some(combo)); window::update_all(); }
        Signal::Open { x, y } => open_wheel((x, y), None),
        Signal::Cycle => wheel::cycle(),
        Signal::Cancel => wheel::close(),
        Signal::DragEnded => wheel::drag_ended(),
    }
}

/// A notice, unless the user wants none.
fn say(n: Notice) {
    let Some((spec, runs)) = window::app(|a| a.store.settings().flag("notifications").then(|| (n.spec(a), a.jobs.list.iter().find(|j| j.status == Status::Running).map(|j| j.id)))).flatten() else { return };
    let job = if let Notice::Job(id) = n { Some(id) } else { None };
    let last = SHOWN.replace(job).filter(|_| window::find(Notice::KEY).is_some());
    // One that the user closed stays away.
    let back = runs.filter(|_| job != runs && (last == runs || BACK.get() == runs));
    BACK.set(back);
    // Just before the other one goes, so that the window does not close and open again.
    if let (Some(id), Kind::Notice { life }) = (back, spec.kind) { start_timer(JOBS + id as usize, life.map_or(TOLD, |l| l.as_millis() as u32 - 100)); }
    let _ = window::open(spec, Box::new(n));
}

// ---- the wheel

fn open_wheel(at: (i32, i32), files: Option<FileContext>) {
    if window::app(|a| a.module_on("wheel")) != Some(true) { return; }
    let plain = window::look().is_some_and(|l| l.1.high_contrast);
    let config = window::app(|a| {
        let season = Season::of(a.store.settings().int("wheel_season"), system::month(), system::is_south());
        Config::of(a, season.filter(|_| !plain))
    });
    let Some(config) = config else { return };
    let _ = wheel::open(at, config, files, examine);
}

/// Asks Explorer; `then` gets the answer, or nothing when there is none in time.
fn ask(q: Query, then: impl FnOnce(Found) + 'static) {
    let n = ASKED.get().wrapping_add(1);
    ASKED.set(n);
    WAITING.set(Some((n, Box::new(then))));
    start_timer(EXPLORER, PATIENCE);
    let asked = shell::ask(q, move |found| later(move || {
        let mine = WAITING.with_borrow_mut(|w| w.take_if(|w| w.0 == n));
        if let Some((_, then)) = mine { stop_timer(EXPLORER); then(found); }
    }));
    if !asked { timer(EXPLORER); }
}

fn for_selected() {
    if wheel::is_open() { return wheel::cycle(); }
    let at = shell::pointer();
    if resident::is_isolated() { return open_wheel(at, Some(FileContext::new(PICK.with_borrow(Vec::clone)))); }
    ask(Query::Picked(shell::front()), move |f| open_wheel(at, Some(f.files)));
}

/// Finds out what the files of a drag are; reading them can take long.
fn examine(paths: Vec<PathBuf>) {
    let n = DRAG.get().wrapping_add(1);
    DRAG.set(n);
    let asked = shell::ask(Query::Examine(paths), move |f| later(move || examined(n, f.files)));
    if !asked { examined(n, FileContext::default()); }
}

fn examined(n: u32, files: FileContext) {
    match DROPPED.with_borrow_mut(|d| d.iter().position(|d| d.0 == n).map(|i| d.swap_remove(i).1)) {
        Some(d) => run(&d, files),
        None => if n == DRAG.get() { wheel::set_files(files); },
    }
}

/// An item of the Explorer menu was chosen. Explorer waits for the end of this, so the rest comes later.
pub fn called(c: Call) {
    later(move || {
        let Some(id) = menu::chosen(&c.verb) else { return };
        // Explorer may still show the menu from before a module went off.
        let action = window::app(|a| modules::ops(|m| a.module_on(m.id)).find(|d| d.id == id)).flatten();
        if action.is_none() && !(id == menu::WHEEL && window::app(|a| a.module_on("wheel")) == Some(true)) { return; }
        let done = move |files| match action { Some(d) => run(&d, files), None => open_wheel(c.at, Some(files)) };
        if !shell::ask(Query::Examine(c.paths), move |f| later(move || done(f.files))) { say(Notice::NoFit("")); }
    });
}

pub fn picked(d: Descriptor, files: Option<FileContext>) {
    match files { Some(f) => run(&d, f), None => DROPPED.with_borrow_mut(|w| w.push((DRAG.get(), d))) }
}

fn run(d: &Descriptor, files: FileContext) {
    if let Err(why) = registry::can_apply(d, &files) { return say(Notice::NoFit(why)); }
    let first = files.items[0].path.clone();
    let lines = |f: fn(&Item) -> String| files.items.iter().map(f).collect::<Vec<_>>().join("\r\n");
    match d.op {
        Op::Info => show_info(files.items[0].clone()),
        Op::Edit(_) => { let _ = window::open(Editor::spec(), Box::new(Editor::new(files))); }
        // The rest reaches the desktop or the clipboard of the user.
        Op::Reveal | Op::Terminal | Op::CopyPath | Op::CopyName | Op::CopyTo | Op::MoveTo if resident::is_isolated() => {}
        Op::Reveal => shell::reveal(&first),
        Op::Terminal => if let Some(folder) = if files.items[0].kind == FileKind::Folder { Some(&*first) } else { first.parent() } { shell::terminal(folder.into()); },
        Op::CopyPath => if shell::copy_text(main_window(), &lines(|i| i.path.display().to_string())) { say(Notice::Copied(("Path copied", "Đã sao chép đường dẫn"))); },
        Op::CopyName => if shell::copy_text(main_window(), &lines(|i| i.name.clone())) { say(Notice::Copied(("Name copied", "Đã sao chép tên"))); },
        Op::CopyTo | Op::MoveTo => {
            let title = window::lang().pick(d.label).trim_end_matches('…').to_string();
            let (d, mut files) = (*d, Some(files));
            in_worker(Task::Pick(Pick { kind: PickKind::Folder, title, owner: 0 }), move |m| if let (FromWorker::Picked(to), Some(files)) = (m, files.take()) { later(move || chosen(&d, files, to)); }, |_| {});
        }
        _ => start_job(d, files, None),
    }
}

pub fn show_info(file: Item) { let _ = window::open(FileInfo::spec(), Box::new(FileInfo::new(file))); }

/// `to`: the folder for Copy to and Move to.
fn chosen(d: &Descriptor, files: FileContext, to: PathBuf) {
    if d.op == Op::MoveTo { let _ = window::open(Confirm::spec(), Box::new(Confirm::Move { files, to })); } else { start_job(d, files, Some(to)); }
}

fn start_job(d: &Descriptor, files: FileContext, to: Option<PathBuf>) {
    let vietnamese = window::lang() == Lang::Vi;
    match window::app(|a| a.run(d, files, to, vietnamese)) {
        Some(Ok(id)) => started(id),
        Some(Err(why)) => say(Notice::NoFit(why)),
        None => {}
    }
}

/// The job gets a notice when it takes longer, and one more when it had to wait and still runs then.
fn started(id: u64) { start_timer(JOBS + id as usize, QUICK); }

/// Runs the failed files of a job as a new one. Another thread looks what they are now.
fn retry(id: u64) {
    let Some((work, files)) = window::app(|a| a.jobs.again(id)).flatten() else { return };
    shell::ask(Query::Examine(files), move |f| later(move || {
        if let Some(id) = window::app(|a| a.submit(work, f.files)).flatten() { started(id); window::update_all(); }
    }));
}

/// Starts a worker whose end nobody waits for; Windows ends it together with Gdra. False when it could not be tried.
fn in_worker(task: Task, each: impl FnMut(FromWorker) + Send + 'static, done: impl FnOnce(Result<(), Reason>) + Send + 'static) -> bool {
    std::env::current_exe().and_then(|exe| host::ask(exe, task, Vec::new(), each, done)).is_ok()
}

// ---- the Images page

/// Opens a file dialog over the main window. One at a time: until it shows, the user could ask again.
pub fn choose(what: Choose) {
    if CHOOSING.replace(true) { return; }
    let take = move |paths: Vec<PathBuf>| {
        CHOOSING.set(false);
        window::app(|a| match what {
            Choose::Output => if let Some(folder) = paths.first().cloned() { a.set_output(Some(folder)); },
            Choose::Images | Choose::Folder => a.add_images(paths.clone()),
            Choose::Report => {}
        });
        if let (Choose::Report, Some(to)) = (what, paths.into_iter().next()) { save_report(to); }
    };
    if resident::is_isolated() { return take(PICK.with_borrow(Vec::clone)); }
    let l = window::lang();
    let title = match what { Choose::Images => l.tr("Add images", "Thêm ảnh"), Choose::Folder => l.tr("Add folder", "Thêm thư mục"), Choose::Output => l.tr("Output folder", "Thư mục kết quả"), Choose::Report => l.tr("Export CSV", "Xuất CSV") };
    let kind = match what { Choose::Images => PickKind::Images, Choose::Folder | Choose::Output => PickKind::Folder, Choose::Report => PickKind::Save("gdra-scan.csv".into()) };
    let owner = window::find("main").map_or(0, |w| w.0 as u64);
    let (tx, rx) = mpsc::channel();
    let each = move |m| if let FromWorker::Picked(p) = m { let _ = tx.send(p); };
    let done = move |end: Result<(), Reason>| {
        let paths = rx.try_iter().collect();
        later(move || {
            // A dialog that broke down leaves its owner disabled.
            if end.is_err() { window::enable("main"); }
            take(paths);
            window::update_all();
        });
    };
    if !in_worker(Task::Pick(Pick { kind, title: title.into(), owner }), each, done) { CHOOSING.set(false); }
}

/// On a thread, because it may be a network drive that is chosen.
fn save_report(to: PathBuf) {
    let Some(text) = window::app(|a| a.scan_report()) else { return };
    let write = move || { let done = std::fs::write(&to, text); later(move || say(Notice::Report(done.map(|()| to).map_err(|e| e.to_string())))); };
    if let Err(e) = std::thread::Builder::new().name("report".into()).spawn(write) { say(Notice::Report(Err(e.to_string()))); }
}

pub fn convert(only_selected: bool) {
    if let Some(id) = window::app(|a| a.convert_images(only_selected)).flatten() { started(id); window::update_all(); }
}

// ---- the clipboard

fn save_clipboard() {
    if resident::is_isolated() { return; } // the clipboard belongs to the user
    ask(Query::Folder(shell::front()), |f| {
        let Some(folder) = f.folder else {
            let keys = window::app(|a| keys::parse(a.store.settings().get("hotkeys"))[Shortcut::Clipboard as usize].caps().join("+")).unwrap_or_default();
            return say(Notice::NoFolder(keys));
        };
        let saved = |n: Notice| later(move || say(n));
        let answered = Arc::new(AtomicBool::new(false));
        let some = answered.clone();
        let each = move |m| {
            some.store(true, Relaxed);
            match m {
                FromWorker::Done { output, .. } => saved(Notice::Saved(output)),
                FromWorker::Failed { reason, detail, .. } => saved(Notice::NotSaved(reason.text(&detail))),
                _ => {}
            }
        };
        let done = move |end: Result<(), Reason>| match end {
            Err(why) => saved(Notice::NotSaved(why.key().into())),
            Ok(()) => if !answered.load(Relaxed) { saved(Notice::NothingToSave) },
        };
        in_worker(Task::Clipboard(folder), each, done);
    });
}

// ---- notices and dialogs

pub fn act(a: Act) {
    match a {
        Act::Undo(id) => { window::app(|a| a.jobs.undo(id)); }
        Act::Cancel(id) => { window::app(|a| a.jobs.cancel(id)); }
        Act::Retry(id) => retry(id),
        Act::ClearHistory => { window::app(|a| a.jobs.clear()); }
        Act::Reveal(path) => if !resident::is_isolated() { shell::reveal(&path); },
        Act::Details => resident::show_main(Some("activity")),
        Act::Audio => resident::show_main(Some("audio")),
        // The clipboard belongs to the user, so an isolated run leaves it alone.
        Act::Copy(text) => if resident::is_isolated() || shell::copy_text(main_window(), &text) { window::app(|a| a.copied = Some(text)); window::update_all(); },
        Act::Start(op, files) => if let Some(d) = registry::all().find(|d| d.id == registry::id_of(op)) { start_job(&Descriptor { op, ..d }, files, None); },
        Act::Move { files, to } => if let Some(d) = registry::all().find(|d| d.op == Op::MoveTo) { start_job(&d, files, Some(to)); },
        Act::StopAndExit => resident::leave(),
        Act::Review => resident::show_main(Some("scan")),
        Act::Restore(stored) => { window::app(|a| a.scan.take_out(&stored, false)); }
        Act::Delete(stored) => { window::app(|a| a.scan.take_out(&stored, true)); }
    }
}

pub fn ask_to_clear() { let _ = window::open(Confirm::spec(), Box::new(Confirm::ClearHistory)); }

pub fn ask_to_take_out(stored: PathBuf, delete: bool) {
    let name = window::app(|a| a.scan.entries.iter().find(|e| e.stored == stored).map(|e| notice::name(&e.original))).flatten();
    if let Some(name) = name { let _ = window::open(Confirm::spec(), Box::new(Confirm::TakeOut { stored, name, delete })); }
}

/// Asks before the exit when a job runs. False when nobody must be asked.
pub fn ask_to_stop() -> bool {
    let l = window::lang();
    let running = window::app(|a| a.jobs.list.iter().find(|j| j.status.active()).map(|j| Confirm::Stop { job: notice::job_title(&j.work, l), done: j.items.len(), all: j.total })).flatten();
    let Some(view) = running else { return false };
    window::open(Confirm::spec(), Box::new(view)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_that_is_off_wants_no_keys() {
        let dir = crate::common::dir("want");
        let mut app = App::open(&dir, PathBuf::new(), Arc::new(|| {}));
        assert_eq!(want(&app).combos[1], Combo { mods: 3, vk: 86 });
        app.set_module("files", false);
        app.set_module("wheel", false);
        assert_eq!((want(&app).combos[1], want(&app).wheel), (Combo::OFF, false));
    }
}
