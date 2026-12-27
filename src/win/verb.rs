//! The menu "Gdra" of Explorer: writes and removes its registry keys (`domain::menu` says which), and is the COM object
//! that Explorer calls when an item was chosen: once, with all selected files.
use super::{shell::path_of, wide};
use crate::domain::menu::{Key, Place, Value};
use std::{cell::{Cell, RefCell}, collections::HashSet, ffi::c_void, path::PathBuf, rc::Rc};
use windows::{Win32::{Foundation::{CLASS_E_NOAGGREGATION, E_INVALIDARG, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, POINT, WIN32_ERROR},
    System::{Com::{CLSCTX_LOCAL_SERVER, CLSIDFromString, COINIT_APARTMENTTHREADED, CoInitializeEx, CoRegisterClassObject, CoRevokeClassObject, CoUninitialize, IClassFactory, IClassFactory_Impl, REGCLS_MULTIPLEUSE, StructuredStorage::IPropertyBag},
        Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetKeyValueW}},
    UI::Shell::{IExecuteCommand, IExecuteCommand_Impl, IInitializeCommand, IInitializeCommand_Impl, IObjectWithSelection, IObjectWithSelection_Impl, IShellItemArray, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify}},
    core::{BOOL, GUID, HSTRING, IUnknown, Interface, PCWSTR, Ref, Result, implement}};

/// Explorer hides the menu from 101 files on, but any program can call.
pub const MOST: usize = 1000;

// ---- registry

/// Puts `keys` in the place of all keys of the menu. After an error none of them is left.
pub fn write(place: &Place, keys: &[Key]) -> Result<()> { put(place.base, &place.roots(), keys) }
/// Removes the menu, and keys above it that are empty then.
pub fn remove(place: &Place) -> Result<()> { clear(place.base, &place.roots()) }
/// The menu is there exactly like this.
pub fn is_written(place: &Place, keys: &[Key]) -> bool { is_there(&place.roots(), keys) }
/// What Windows starts for a click.
pub fn command(place: &Place) -> Option<String> { text(&place.server(), "") }

/// Makes Explorer read the menu again.
pub fn tell_explorer() {
    // SAFETY: only says that file types changed.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None); }
}

fn put(base: &str, roots: &[String], keys: &[Key]) -> Result<()> {
    clear(base, roots)?;
    for k in keys { for (name, value) in &k.values {
        if let Err(e) = set(&k.path, name, value) { let _ = clear(base, roots); return Err(e); }
    } }
    Ok(())
}

fn clear(base: &str, roots: &[String]) -> Result<()> {
    for r in roots {
        // SAFETY: the name ends in 0. It is never empty, which would mean all of HKEY_CURRENT_USER.
        let e = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(r)) };
        if e != ERROR_FILE_NOT_FOUND { e.ok()?; }
        // Those that others use have other keys or a value.
        let mut above = r.as_str();
        while let Some((parent, _)) = above.rsplit_once('\\').filter(|(p, _)| p.len() > base.len()) {
            // SAFETY: as above. A key with keys in it stays, whatever happened in between.
            if !is_empty(parent) || unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(parent)) } != ERROR_SUCCESS { break; }
            above = parent;
        }
    }
    Ok(())
}

fn is_there(roots: &[String], keys: &[Key]) -> bool {
    let same = |k: &Key| k.values.iter().all(|(name, value)| match value { Value::Text(t) => text(&k.path, name).as_ref() == Some(t), Value::Number(n) => number(&k.path, name) == Some(*n) });
    roots.iter().all(|r| keys.iter().any(|k| k.path.starts_with(r)) == open(r, |_| ()).is_some()) && keys.iter().all(same)
}

fn set(path: &str, name: &str, value: &Value) -> Result<()> {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    // SAFETY: each length is that of the value, for a text with its closing 0.
    unsafe {
        match value {
            Value::Text(t) => { let t = wide(t); RegSetKeyValueW(HKEY_CURRENT_USER, &path, &name, REG_SZ.0, Some(t.as_ptr().cast()), size_of_val(&t[..]) as u32) }
            Value::Number(n) => RegSetKeyValueW(HKEY_CURRENT_USER, &path, &name, REG_DWORD.0, Some((&raw const *n).cast()), 4),
        }
    }.ok()
}

fn open<T>(path: &str, f: impl FnOnce(HKEY) -> T) -> Option<T> {
    let mut key = HKEY::default();
    // SAFETY: closed after its use.
    unsafe {
        RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut key).ok().ok()?;
        let r = f(key);
        let _ = RegCloseKey(key);
        Some(r)
    }
}

fn is_empty(path: &str) -> bool {
    let (mut keys, mut values) = (0, 0);
    // SAFETY: both numbers live on this stack.
    let asked = open(path, |k| unsafe { RegQueryInfoKeyW(k, None, None, None, Some(&mut keys), None, None, Some(&mut values), None, None, None, None) });
    asked == Some(ERROR_SUCCESS) && keys + values == 0
}

fn text(path: &str, name: &str) -> Option<String> {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    let mut size = 0;
    // SAFETY: the second call gets as many bytes as the first said, or fails when the value grew in between.
    unsafe {
        let get = |to: Option<*mut c_void>, size: &mut u32| -> WIN32_ERROR { RegGetValueW(HKEY_CURRENT_USER, &path, &name, RRF_RT_REG_SZ, None, to, Some(size)) };
        get(None, &mut size).ok().ok()?;
        let mut t = vec![0_u16; (size as usize).div_ceil(2)];
        get(Some(t.as_mut_ptr().cast()), &mut size).ok().ok()?;
        t.truncate((size as usize / 2).saturating_sub(1));
        Some(String::from_utf16_lossy(&t))
    }
}

fn number(path: &str, name: &str) -> Option<u32> {
    let (mut n, mut size) = (0_u32, 4);
    // SAFETY: `n` has the 4 bytes that `size` promises.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some((&raw mut n).cast()), Some(&mut size)) }.ok().ok()?;
    Some(n)
}

// ---- the COM server

/// An item was chosen. Nothing in it is trusted: any program can make this call.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Call {
    /// Name of the registry key of the item.
    pub verb: String,
    /// Where the menu was, on the screen.
    pub at: (i32, i32),
    /// Each once.
    pub paths: Vec<PathBuf>,
}

/// Explorer can call until this goes. For a thread with a message loop.
pub struct Server(u32);

impl Drop for Server {
    // SAFETY: made by `serve` on this thread.
    fn drop(&mut self) { unsafe { let _ = CoRevokeClassObject(self.0); CoUninitialize(); } }
}

/// Answers for `place` on this thread. Explorer waits while `f` runs, so that must be short.
pub fn serve(place: &Place, f: impl Fn(Call) + 'static) -> Result<Server> {
    // SAFETY: COM is left again on an error, else by `Server`.
    unsafe {
        let id = CLSIDFromString(&HSTRING::from(place.clsid))?;
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        CoRegisterClassObject(&id, &IClassFactory::from(Factory(Rc::new(f))), CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE).map(Server).inspect_err(|_| CoUninitialize())
    }
}

// Not agile: COM would call an agile object on threads of its own, and these belong to the thread of `serve`.
#[implement(IClassFactory, Agile = false)]
struct Factory(Rc<dyn Fn(Call)>);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, id: *const GUID, to: *mut *mut c_void) -> Result<()> {
        if !outer.is_null() { return Err(CLASS_E_NOAGGREGATION.into()); }
        let verb = IExecuteCommand::from(Verb { call: self.0.clone(), files: RefCell::default(), name: RefCell::default(), at: Cell::default() });
        // SAFETY: COM gives valid pointers.
        unsafe { verb.query(id, to).ok() }
    }
    fn LockServer(&self, _: BOOL) -> Result<()> { Ok(()) }
}

/// One click on an item. COM calls it only on the thread of `serve`.
#[implement(IExecuteCommand, IInitializeCommand, IObjectWithSelection, Agile = false)]
struct Verb { call: Rc<dyn Fn(Call)>, files: RefCell<Option<IShellItemArray>>, name: RefCell<String>, at: Cell<(i32, i32)> }

impl IInitializeCommand_Impl for Verb_Impl {
    fn Initialize(&self, name: &PCWSTR, _: Ref<'_, IPropertyBag>) -> Result<()> {
        if name.is_null() { return Err(E_INVALIDARG.into()); }
        // SAFETY: COM copied the name, which ends in 0, into this process.
        self.name.replace(unsafe { name.to_string() }.map_err(|_| E_INVALIDARG)?);
        Ok(())
    }
}

impl IObjectWithSelection_Impl for Verb_Impl {
    fn SetSelection(&self, files: Ref<'_, IShellItemArray>) -> Result<()> { self.files.replace(files.cloned()); Ok(()) }
    fn GetSelection(&self, id: *const GUID, to: *mut *mut c_void) -> Result<()> {
        let files = self.files.borrow().clone().ok_or(E_INVALIDARG)?;
        // SAFETY: COM gives valid pointers.
        unsafe { files.query(id, to).ok() }
    }
}

impl IExecuteCommand_Impl for Verb_Impl {
    fn SetKeyState(&self, _: u32) -> Result<()> { Ok(()) }
    fn SetParameters(&self, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn SetPosition(&self, at: &POINT) -> Result<()> { self.at.set((at.x, at.y)); Ok(()) }
    fn SetShowWindow(&self, _: i32) -> Result<()> { Ok(()) }
    fn SetNoShowUI(&self, _: BOOL) -> Result<()> { Ok(()) }
    fn SetDirectory(&self, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn Execute(&self) -> Result<()> {
        let files = self.files.take().ok_or(E_INVALIDARG)?;
        let mut seen = HashSet::new();
        // SAFETY: plain COM calls.
        let paths = unsafe {
            let n = files.GetCount()?;
            if n as usize > MOST { return Err(E_INVALIDARG.into()); }
            // An item without a path is no file, such as one inside a zip.
            (0..n).filter_map(|i| path_of(&files.GetItemAt(i).ok()?)).filter(|p| seen.insert(p.clone())).collect()
        };
        (self.call)(Call { verb: self.name.take(), at: self.at.get(), paths });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::menu::PLACE;
    use windows::Win32::System::Registry::RegEnumKeyExW;

    /// A copy of the classes far from the real ones, gone after the test, also after a panic.
    struct Root(String);
    impl Root {
        fn new(test: &str) -> Self { Self(format!(r"Software\GdraTest.{test}.{}", std::process::id())) }
        fn move_here(&self, p: &str) -> String { p.replace(r"Software\Classes", &format!(r"{}\Classes", self.0)) }
        fn base(&self) -> String { self.move_here(PLACE.base) }
        fn roots(&self) -> Vec<String> { PLACE.roots().iter().map(|r| self.move_here(r)).collect() }
        fn keys(&self, exe: &str, off: &str) -> Vec<Key> { PLACE.keys(exe, "", true, |m| m != off).into_iter().map(|k| Key { path: self.move_here(&k.path), ..k }).collect() }
        fn all(&self) -> Vec<String> { let mut out = Vec::new(); walk(&self.0, &mut out); out }
    }
    impl Drop for Root {
        fn drop(&mut self) {
            unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0)); }
            assert!(open(&self.0, |_| ()).is_none() || std::thread::panicking(), "{} is left", self.0);
        }
    }
    fn walk(path: &str, out: &mut Vec<String>) {
        let names = open(path, |k| (0..).map_while(|i| {
            let (mut name, mut len) = ([0_u16; 256], 256);
            unsafe { RegEnumKeyExW(k, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) }.ok().ok()?;
            Some(String::from_utf16_lossy(&name[..len as usize]))
        }).collect::<Vec<_>>());
        for n in names.unwrap_or_default() { let p = format!(r"{path}\{n}"); out.push(p.clone()); walk(&p, out); }
    }

    #[test]
    fn the_menu_comes_and_goes_and_leaves_the_keys_of_others() {
        let r = Root::new("menu");
        let (base, roots) = (r.base(), r.roots());
        let other = |p: &str| format!(r"{base}\{p}");
        for p in [r"*\shell\Share", r"SystemFileAssociations\.png\shell\Gdra2", r"SystemFileAssociations\.jpg", r"CLSID\{0}"] { set(&other(p), "", &Value::Text("theirs".into())).unwrap(); }
        set(&other(r"Directory\shell"), "", &Value::Text("only a value".into())).unwrap();
        let before = r.all();

        let keys = r.keys(r"C:\a b\Gdra.exe", "");
        assert!(!is_there(&roots, &keys) && is_there(&roots, &[]));
        put(&base, &roots, &keys).unwrap();
        assert!(is_there(&roots, &keys) && !is_there(&roots, &[]));
        assert_eq!(text(&other(&format!(r"CLSID\{}\LocalServer32", PLACE.clsid)), "").as_deref(), Some(r#""C:\a b\Gdra.exe""#));
        let paths: HashSet<String> = r.all().into_iter().collect();
        assert!(keys.iter().all(|k| paths.contains(&k.path)));

        clear(&base, &roots).unwrap();
        assert_eq!(r.all(), before);
        assert_eq!(text(&other(r"Directory\shell"), "").as_deref(), Some("only a value"));
        clear(&base, &roots).unwrap(); // when it is gone already
        assert_eq!(r.all(), before);
    }

    #[test]
    fn another_path_language_or_module_is_noticed_and_leaves_nothing_old() {
        let r = Root::new("moved");
        let (base, roots) = (r.base(), r.roots());
        let old = r.keys(r"C:\old\Gdra.exe", "");
        put(&base, &roots, &old).unwrap();
        for new in [r.keys(r"D:\new\Gdra.exe", ""), r.keys(r"D:\new\Gdra.exe", "images")] {
            assert!(!is_there(&roots, &new));
            put(&base, &roots, &new).unwrap();
            assert!(is_there(&roots, &new));
        }
        assert!(!r.all().iter().any(|k| k.contains(".png") || k.contains("Menu.Image")), "of the module that is off");
        // A text or number that someone changed.
        let new = r.keys(r"D:\new\Gdra.exe", "images");
        let line = new.iter().find(|k| k.values.iter().any(|v| v.0 == "CommandFlags")).unwrap();
        set(&line.path, "CommandFlags", &Value::Number(1)).unwrap();
        assert!(!is_there(&roots, &new));
        clear(&base, &roots).unwrap();
        assert_eq!(r.all(), [r.base()]);
    }

    #[test]
    fn an_error_leaves_no_half_menu() {
        let r = Root::new("half");
        let mut keys = r.keys(r"C:\Gdra.exe", "");
        keys.insert(40, Key { path: format!(r"{}\{}", r.base(), "x".repeat(300)), values: vec![("", Value::Number(1))] }); // too long a name
        assert!(put(&r.base(), &r.roots(), &keys).is_err());
        assert_eq!(r.all(), [r.base()]);
    }
}
