//! Explorer and the clipboard: what is selected, which folder is in front, what is dragged, and the small file actions
//! that need no worker.
use super::{hooks::Class, wide};
use crate::domain::context::FileContext;
use std::{ffi::OsString, os::windows::{ffi::OsStringExt, process::CommandExt}, path::{Path, PathBuf}, process::Command, sync::atomic::{AtomicUsize, Ordering::Relaxed}};
use windows::{Win32::{Foundation::{HANDLE, HWND, POINT}, System::{
        Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, DVASPECT_CONTENT, FORMATETC, IDataObject, IDispatch, IServiceProvider, TYMED_HGLOBAL},
        DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock}, Ole::{CF_HDROP, CF_UNICODETEXT, ReleaseStgMedium}, Variant::VARIANT},
    UI::{Shell::*, WindowsAndMessaging::{FindWindowExW, GetCursorPos, GetForegroundWindow}}}, core::{Interface, Result, w}};

pub fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: `p` lives on this stack.
    unsafe { let _ = GetCursorPos(&mut p); }
    (p.x, p.y)
}

/// A question that Explorer or a slow disk may take long to answer.
pub enum Query {
    /// See `picked`; the number is that of the window in front.
    Picked(isize),
    Folder(isize),
    /// What these files are.
    Examine(Vec<PathBuf>),
}

#[derive(Default)]
pub struct Found { pub files: FileContext, pub folder: Option<PathBuf> }

/// Answers on a thread of its own, which then calls `done`. False when it could not be asked: too many threads wait
/// for an Explorer that does not answer.
pub fn ask(q: Query, done: impl FnOnce(Found) + Send + 'static) -> bool {
    static WAITING: AtomicUsize = AtomicUsize::new(0);
    const MOST: usize = 4;
    let run = move || {
        let found = match q {
            Query::Picked(front) => Found { files: FileContext::new(picked(front)), folder: None },
            Query::Folder(front) => Found { folder: folder(front), ..Found::default() },
            Query::Examine(paths) => Found { files: FileContext::new(paths), folder: None },
        };
        WAITING.fetch_sub(1, Relaxed);
        done(found);
    };
    if WAITING.fetch_add(1, Relaxed) < MOST && std::thread::Builder::new().name("shell".into()).spawn(run).is_ok() { return true; }
    WAITING.fetch_sub(1, Relaxed);
    false
}

/// The window the user works in, for the two questions below.
pub fn front() -> isize {
    // SAFETY: asks for a handle.
    unsafe { GetForegroundWindow() }.0 as isize
}

/// Files selected in the Explorer window `front` or on the desktop, else the files that were copied.
fn picked(front: isize) -> Vec<PathBuf> {
    let selected = in_view(front, |v| {
        // SAFETY: plain COM calls.
        unsafe {
            let items: IShellItemArray = v.Items(SVGIO_SELECTION)?;
            Ok((0..items.GetCount()?).filter_map(|i| path_of(&items.GetItemAt(i).ok()?)).collect::<Vec<_>>())
        }
    });
    selected.filter(|s| !s.is_empty()).unwrap_or_else(copied)
}

/// The folder in the Explorer window `front`, or the desktop.
fn folder(front: isize) -> Option<PathBuf> {
    // SAFETY: plain COM calls.
    in_view(front, |v| unsafe { v.GetFolder().map(|i| path_of(&i)) }).flatten().filter(|p| p.is_dir())
}

pub(super) fn path_of(item: &IShellItem) -> Option<PathBuf> {
    // SAFETY: the name is ours to free, once it is copied.
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?; // fails for the Recycle Bin and other places without files
        let path = OsString::from_wide(name.as_wide()).into();
        CoTaskMemFree(Some(name.0.cast()));
        Some(path)
    }
}

/// Runs `f` on the list of files that `front` shows. `None` when it is not a window of Explorer. No COM object may leave
/// `f`: COM ends with this call.
fn in_view<T>(front: isize, f: impl FnOnce(IFolderView) -> Result<T>) -> Option<T> {
    let class = Class::of(HWND(front as _));
    if !class.is_folder() && !class.is_desktop() { return None; }
    let view = || -> Result<Option<IFolderView>> {
        // SAFETY: plain COM calls; every interface is released before CoUninitialize below.
        unsafe {
            let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
            let browser = |d: IDispatch| d.cast::<IServiceProvider>()?.QueryService::<IShellBrowser>(&SID_STopLevelBrowser);
            let browser = if class.is_desktop() {
                Some(browser(all.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &VARIANT::default(), SWC_DESKTOP, &mut 0, SWFO_NEEDDISPATCH)?)?)
            } else {
                // Each tab is an entry of its own with the same window. The tab the user sees is the first child; before
                // Windows 11 there is no such child and one entry for each window.
                let tab = FindWindowExW(Some(HWND(front as _)), None, w!("ShellTabWindowClass"), None).ok();
                (0..all.Count()?).filter_map(|i| all.Item(&VARIANT::from(i)).ok())
                    .filter(|d| d.cast::<IWebBrowserApp>().and_then(|a| a.HWND()).is_ok_and(|h| h.0 == front))
                    .filter_map(|d| browser(d).ok()).find(|b| tab.is_none_or(|t| b.GetWindow().is_ok_and(|w| w == t)))
            };
            browser.map(|b| b.QueryActiveShellView()?.cast()).transpose()
        }
    };
    // SAFETY: balanced below.
    let entered = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let answer = view().ok().flatten().and_then(|v| f(v).ok());
    if entered { unsafe { CoUninitialize(); } }
    answer
}

/// The paths of a list of files as Explorer drags or copies it.
fn paths(list: HDROP) -> Vec<PathBuf> {
    // SAFETY: the list stays valid during this call; each buffer is as long as said.
    unsafe {
        (0..DragQueryFileW(list, u32::MAX, None)).map(|i| {
            let mut name = vec![0; DragQueryFileW(list, i, None) as usize + 1];
            let n = DragQueryFileW(list, i, Some(&mut name)) as usize;
            OsString::from_wide(&name[..n]).into()
        }).collect()
    }
}

/// What a drag carries; nothing when it is not files.
pub fn dragged(data: &IDataObject) -> Vec<PathBuf> {
    let format = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    // SAFETY: the answer is of the kind asked for, and freed after its use.
    unsafe {
        let Ok(mut medium) = data.GetData(&format) else { return Vec::new() };
        let list = paths(HDROP(medium.u.hGlobal.0));
        ReleaseStgMedium(&mut medium);
        list
    }
}

/// Files copied in Explorer. Read only after the user pressed the wheel shortcut.
fn copied() -> Vec<PathBuf> {
    // SAFETY: the list belongs to the clipboard, which is open while it is read.
    unsafe {
        if OpenClipboard(None).is_err() { return Vec::new(); }
        let list = GetClipboardData(CF_HDROP.0 as u32).map_or_else(|_| Vec::new(), |h| paths(HDROP(h.0)));
        let _ = CloseClipboard();
        list
    }
}

/// Puts `text` on the clipboard. True when Windows took it.
pub fn copy_text(owner: HWND, text: &str) -> bool {
    let units = wide(text);
    // SAFETY: the memory has room for all units; Windows owns it once `SetClipboardData` took it.
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&units[..])) else { return false };
        std::ptr::copy_nonoverlapping(units.as_ptr(), GlobalLock(memory).cast(), units.len());
        let _ = GlobalUnlock(memory);
        if OpenClipboard(Some(owner)).is_err() { return false; } // these few bytes are lost then
        let taken = EmptyClipboard().is_ok() && SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0))).is_ok();
        let _ = CloseClipboard();
        taken
    }
}

/// Shows the file selected in its folder.
pub fn reveal(path: &Path) { let _ = Command::new("explorer").arg("/select,").arg(path).spawn(); }

/// Windows Terminal, or the old console where it is missing. On a thread, because Windows looks for the folder before it
/// starts a program in it.
pub fn terminal(folder: PathBuf) {
    const NEW_CONSOLE: u32 = 0x10;
    // The folder is not an argument: Terminal takes what follows a ";" in its name for another command.
    let start = move || if Command::new("wt").args(["-d", "."]).current_dir(&folder).spawn().is_err() { let _ = Command::new("cmd").current_dir(&folder).creation_flags(NEW_CONSOLE).spawn(); };
    let _ = std::thread::Builder::new().name("terminal".into()).spawn(start);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::DROPFILES;

    #[test]
    fn a_list_of_files_reads_back_with_odd_names() {
        let names = [r"D:\Ảnh\a b.png", r"C:\x;y.txt"];
        let mut bytes = vec![0_u8; size_of::<DROPFILES>()];
        bytes[0] = size_of::<DROPFILES>() as u8; // where the names begin
        bytes[size_of::<DROPFILES>() - 4] = 1; // they are UTF-16
        bytes.extend(names.iter().flat_map(|n| wide(n)).chain([0]).flat_map(u16::to_le_bytes));
        // SAFETY: the memory has room for `bytes`.
        let list = unsafe {
            let m = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(m).cast(), bytes.len());
            let _ = GlobalUnlock(m);
            HDROP(m.0)
        };
        assert_eq!(paths(list), names.map(PathBuf::from));
        unsafe { DragFinish(list); }
    }

    /// Only asks the real desktop; needs one, so it is not for a build server.
    #[test]
    #[ignore = "asks the Explorer of whoever is at the PC"]
    fn explorer_answers() {
        use windows::Win32::{System::{ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2}, Threading::GetCurrentProcess}, UI::WindowsAndMessaging::{FindWindowW, IsWindowVisible}};
        let memory = || unsafe {
            let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
            GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb).unwrap();
            [m.PrivateWorkingSetSize, m.PrivateUsage].map(|b| b as f64 / 1048576.0)
        };
        let desktop = unsafe { FindWindowW(w!("Progman"), None) }.unwrap().0 as isize;
        println!("before: {:.2?} MB (private working set, private bytes)", memory());
        for n in [1, 20] {
            let t = std::time::Instant::now();
            for _ in 0..n { std::thread::spawn(move || { assert!(folder(desktop).is_some_and(|p| p.is_dir())); in_view(desktop, |v| unsafe { v.ItemCount(SVGIO_SELECTION) }).unwrap(); }).join().unwrap(); }
            println!("after {n} more: {:.2?} MB, {:.0} ms each", memory(), t.elapsed().as_secs_f64() * 1000.0 / n as f64);
        }
        if let Ok(w) = unsafe { FindWindowW(w!("CabinetWClass"), None) } && unsafe { IsWindowVisible(w) }.as_bool() { assert!(in_view(w.0 as isize, |v| unsafe { v.ItemCount(SVGIO_ALLVIEW) }).is_some(), "the tab in front was not found"); println!("an open window answers, too"); }
    }

    #[test]
    fn a_window_of_another_program_is_not_asked() {
        assert_eq!(folder(0), None);
    }
}
