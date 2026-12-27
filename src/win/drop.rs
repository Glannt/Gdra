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

#[implement(IDropTarget)]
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
    use std::cell::RefCell;
    use windows::{Win32::{System::Ole::DROPEFFECT_MOVE, UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName}}, core::HSTRING};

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
}
