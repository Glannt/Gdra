//! Lets files be dropped on a window of ours.
use super::shell;
use std::path::PathBuf;
use windows::{Win32::{Foundation::{HWND, POINTL}, System::{Com::IDataObject, SystemServices::MODIFIERKEYS_FLAGS,
    Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop, RevokeDragDrop}}}, core::{Ref, Result, implement}};

/// What the window does with a drag. A point is on the screen, in pixels.
#[derive(Clone, Copy)]
pub struct Events {
    /// It came over the window with these files; none when it carries something else.
    pub enter: fn(Vec<PathBuf>),
    /// True when a drop at this point would do something.
    pub over: fn((i32, i32)) -> bool,
    pub leave: fn(),
    /// Only after `over` said yes.
    pub dropped: fn(Vec<PathBuf>),
}

/// Files can be dropped until this goes, which must be before the window does.
pub struct Accept(HWND);

/// For a window of this thread. `None` when Windows refuses.
pub fn accept(window: HWND, events: Events) -> Option<Accept> {
    // SAFETY: plain calls; `Accept` takes both back.
    unsafe {
        OleInitialize(None).ok()?;
        if RegisterDragDrop(window, &IDropTarget::from(Target(events))).is_err() { OleUninitialize(); return None; }
    }
    Some(Accept(window))
}

impl Drop for Accept {
    // SAFETY: made by `accept` on this thread.
    fn drop(&mut self) { unsafe { let _ = RevokeDragDrop(self.0); OleUninitialize(); } }
}

// Not agile: COM would call an agile object on the thread of the caller, and these events belong to that of the window.
#[implement(IDropTarget, Agile = false)]
struct Target(Events);

impl Target_Impl {
    /// Tells the source what a drop would do. Never "move": then Explorer would delete the files.
    fn over(&self, p: &POINTL, effect: *mut DROPEFFECT) -> bool {
        let yes = (self.0.over)((p.x, p.y));
        // SAFETY: OLE gives a valid pointer.
        unsafe {
            let allowed = *effect;
            let ours = if allowed.contains(DROPEFFECT_COPY) { DROPEFFECT_COPY } else { allowed & DROPEFFECT_LINK };
            *effect = if yes { ours } else { DROPEFFECT_NONE };
        }
        yes
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        (self.0.enter)(data.as_ref().map(shell::dragged).unwrap_or_default());
        self.over(p, effect);
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> { self.over(p, effect); Ok(()) }
    fn DragLeave(&self) -> Result<()> { (self.0.leave)(); Ok(()) }
    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        if self.over(p, effect) { (self.0.dropped)(data.as_ref().map(shell::dragged).unwrap_or_default()); } else { (self.0.leave)(); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, sync::Mutex, thread::ThreadId};
    use windows::{Win32::{Foundation::{HGLOBAL, LPARAM, WPARAM}, System::{Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, IStream, MSHCTX_INPROC, MSHCTX_LOCAL, MSHLFLAGS_NORMAL, STREAM_SEEK_SET, Marshal::{CoMarshalInterface, CoUnmarshalInterface}, StructuredStorage::CreateStreamOnHGlobal}, Ole::DROPEFFECT_MOVE, Threading::GetCurrentThreadId},
        UI::{Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName}, WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, WM_QUIT}}}, core::{HSTRING, Interface}};

    thread_local! { static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) }; }
    fn seen(what: String) { SEEN.with_borrow_mut(|s| s.push(what)); }

    /// The calls OLE makes, with a list of files made by the shell. No pointer and no window take part.
    #[test]
    fn a_drag_is_followed_and_never_moves_the_files() {
        let file = std::env::temp_dir().join(format!("gdra-drop-{}.png", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let events = Events { enter: |f| seen(format!("enter {}", f.len())), over: |p| p.0 > 0, leave: || seen("leave".into()), dropped: |f| seen(format!("drop {}", f[0].extension().unwrap().display())) };
        let effects = unsafe {
            OleInitialize(None).unwrap();
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(&*file), None).unwrap();
            let data: IDataObject = item.BindToHandler(None, &BHID_DataObject).unwrap();
            drop(item);
            let target = IDropTarget::from(Target(events));
            let mut effects = Vec::new();
            for (x, allowed) in [(5, DROPEFFECT_COPY | DROPEFFECT_MOVE), (-5, DROPEFFECT_COPY), (5, DROPEFFECT_MOVE)] {
                let mut e = allowed;
                target.DragEnter(&data, MODIFIERKEYS_FLAGS(0), POINTL { x, y: 0 }, &mut e).unwrap();
                effects.push(e);
                e = allowed;
                target.Drop(&data, MODIFIERKEYS_FLAGS(0), POINTL { x, y: 0 }, &mut e).unwrap();
            }
            drop((target, data));
            OleUninitialize();
            effects
        };
        std::fs::remove_file(file).unwrap();
        assert_eq!(effects, [DROPEFFECT_COPY, DROPEFFECT_NONE, DROPEFFECT_NONE]);
        assert_eq!(SEEN.take(), ["enter 1", "drop png", "enter 1", "leave", "enter 1", "drop png"]);
    }

    /// COM brings a call from another apartment to the thread of the window, whose state the events use.
    #[test]
    fn a_call_from_another_thread_arrives_on_the_thread_of_the_window() {
        static CALLED_ON: Mutex<Option<ThreadId>> = Mutex::new(None);
        for context in [MSHCTX_INPROC, MSHCTX_LOCAL] { // for a thread of this process, and as Explorer gets it
            let events = Events { enter: |_| (), over: |_| false, leave: || *CALLED_ON.lock().unwrap() = Some(std::thread::current().id()), dropped: |_| () };
            let called = unsafe {
                OleInitialize(None).unwrap();
                let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).unwrap();
                CoMarshalInterface(&stream, &IDropTarget::IID, &IDropTarget::from(Target(events)), context.0 as u32, None, MSHLFLAGS_NORMAL.0 as u32).unwrap();
                stream.Seek(0, STREAM_SEEK_SET, None).unwrap();
                let (stream, us) = (stream.into_raw() as usize, GetCurrentThreadId());
                let caller = std::thread::spawn(move || {
                    CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
                    let stream = IStream::from_raw(stream as _); // a stream on memory works on every thread
                    let called = CoUnmarshalInterface::<_, IDropTarget>(&stream).and_then(|t| t.DragLeave());
                    drop(stream);
                    CoUninitialize();
                    let _ = PostThreadMessageW(us, WM_QUIT, WPARAM(0), LPARAM(0));
                    called
                });
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
                OleUninitialize();
                caller.join().unwrap()
            };
            called.unwrap();
            assert_eq!(CALLED_ON.lock().unwrap().take(), Some(std::thread::current().id()), "{context:?}");
        }
    }
}
