//! The Windows file dialog. It loads some 8 MB of shell code for good, so it runs in a worker, never in the resident.
use crate::{domain::conversion::SUPPORTED_EXTENSIONS, ipc::{Pick, PickKind}};
use std::{os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{core::{w, Result, HSTRING, PCWSTR}, Win32::{Foundation::HWND, System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED},
    UI::Shell::{Common::COMDLG_FILTERSPEC, FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH}}};

/// The chosen paths; none when the user cancels.
pub fn pick(p: &Pick) -> Vec<PathBuf> { show(p).unwrap_or_default() }

fn show(p: &Pick) -> Result<Vec<PathBuf>> {
    let file = |item: IShellItem| -> Result<PathBuf> {
        // SAFETY: the name is ours to free, once it is copied.
        unsafe {
            let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = std::ffi::OsString::from_wide(name.as_wide()).into();
            CoTaskMemFree(Some(name.as_ptr().cast()));
            Ok(path)
        }
    };
    let images = HSTRING::from(SUPPORTED_EXTENSIONS.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";"));
    // SAFETY: plain COM calls on this thread. The strings outlive the calls, and the paths are ours to free. COM is left
    // to the end of the process, which is next.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        if let PickKind::Save(name) = &p.kind {
            let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL)?;
            let end = name.rsplit_once('.').map_or("", |n| n.1);
            let (label, end, pattern) = (HSTRING::from(end.to_uppercase()), HSTRING::from(end), HSTRING::from(format!("*.{end}")));
            d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM)?; // asks by itself before a file is replaced
            d.SetTitle(&HSTRING::from(&p.title))?;
            d.SetFileName(&HSTRING::from(name))?;
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(label.as_ptr()), pszSpec: PCWSTR(pattern.as_ptr()) }])?;
            d.SetDefaultExtension(&end)?;
            d.Show(Some(HWND(p.owner as *mut _)))?;
            return Ok(vec![file(d.GetResult()?)?]);
        }
        let folder = p.kind == PickKind::Folder;
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | if folder { FOS_PICKFOLDERS } else { FOS_ALLOWMULTISELECT })?;
        d.SetTitle(&HSTRING::from(&p.title))?;
        if !folder { d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(images.as_ptr()), pszSpec: PCWSTR(images.as_ptr()) }, COMDLG_FILTERSPEC { pszName: w!("*.*"), pszSpec: w!("*.*") }])?; }
        d.Show(Some(HWND(p.owner as *mut _)))?; // an error also when the user cancels
        let picked = d.GetResults()?;
        (0..picked.GetCount()?).map(|i| file(picked.GetItemAt(i)?)).collect()
    }
}
