//! Undo (SPEC S13): only when the output is still exactly what we made. Created files go to the Recycle Bin
//! (recoverable); moves go back only if the original name is still free.
use super::{reason::Reason, registry::Op};
use std::{io::{self, ErrorKind}, path::{Path, PathBuf}, time::SystemTime};

/// Enough to undo safely later: the file must still be exactly what we produced.
#[derive(Debug, Clone, PartialEq)]
pub enum Undo {
    /// A file or folder we created: goes to the Recycle Bin.
    Created { path: PathBuf, size: u64, modified: Option<SystemTime> },
    /// A move we made: goes back to `from` if that name is still free.
    Moved { from: PathBuf, to: PathBuf, size: u64, modified: Option<SystemTime> },
}

impl Undo {
    /// What undo takes away.
    pub fn output(&self) -> &Path { match self { Self::Created { path, .. } => path, Self::Moved { to, .. } => to } }

    /// For an operation that has just turned `input` into `output`.
    pub fn after(op: Option<Op>, input: &Path, output: &Path) -> Self {
        let m = std::fs::metadata(output).ok();
        let (size, modified) = (m.as_ref().map_or(0, |m| m.len()), m.and_then(|m| m.modified().ok()));
        match op {
            Some(Op::MoveTo) => Self::Moved { from: input.to_path_buf(), to: output.to_path_buf(), size, modified },
            _ => Self::Created { path: output.to_path_buf(), size, modified },
        }
    }
}

fn same(path: &Path, size: u64, modified: Option<SystemTime>) -> Result<(), (Reason, String)> {
    match std::fs::metadata(path) {
        Ok(m) if (m.is_dir() || m.len() == size) && m.modified().ok() == modified => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Err((Reason::Gone, e.to_string())),
        _ => Err((Reason::Changed, format!("{} changed; left as is", name(path)))),
    }
}

/// The error also says whether the file was changed, is gone, or something else stopped it.
pub fn apply(u: &Undo) -> Result<(), (Reason, String)> {
    let other = |e: String| (Reason::parse(&e).0, e);
    match u {
        Undo::Created { path, size, modified } => {
            same(path, *size, *modified)?;
            recycle(path, true).map_err(other)
        }
        Undo::Moved { from, to, size, modified } => {
            same(to, *size, *modified)?;
            super::output::rename_no_replace(to, from).map_err(|e| if e.kind() == ErrorKind::AlreadyExists { (Reason::NameTaken, e.to_string()) } else { other(e.to_string()) })
        }
    }
}

fn name(p: &Path) -> String { p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()) }

/// Moves a file or folder to the Recycle Bin. Where there is none (USB sticks, network drives, switched off) or the
/// item does not fit, it is deleted for good with `or_delete`, else refused and left alone.
pub fn recycle(path: &Path, or_delete: bool) -> Result<(), String> {
    use windows::{core::HSTRING, Win32::{Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, WIN32_ERROR}, System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED}, UI::Shell::*}};
    let run = || -> windows::core::Result<bool> {
        // SAFETY: plain COM calls; every interface is released before CoUninitialize below.
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            op.SetOperationFlags(FOF_NO_UI | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE)?;
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(std::path::absolute(path)?.as_path()), None)?;
            op.DeleteItem(&item, &IFileOperationProgressSink::from(OnlyRecycle { or_delete }))?;
            op.PerformOperations()?;
            Ok(!op.GetAnyOperationsAborted()?.as_bool())
        }
    };
    let entered = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let done = run();
    if entered { unsafe { CoUninitialize() }; }
    match done {
        Ok(true) if std::fs::symlink_metadata(path).is_err() => Ok(()),
        Ok(_) => Err(format!("Recycle Bin refused {}", name(path))),
        Err(e) => {
            // The shell has numbers of its own for the usual causes.
            let number = match e.code() {
                COPYENGINE_E_SHARING_VIOLATION_SRC | COPYENGINE_E_SHARING_VIOLATION_DEST => Some(ERROR_SHARING_VIOLATION),
                COPYENGINE_E_ACCESS_DENIED_SRC | COPYENGINE_E_ACCESS_DENIED_DEST => Some(ERROR_ACCESS_DENIED),
                code => WIN32_ERROR::from_error(&code.into()),
            };
            let why = number.map_or_else(|| format!("code {:#x}", e.code().0), |n| io::Error::from_raw_os_error(n.0 as i32).to_string());
            Err(format!("Recycle Bin refused {}: {why}", name(path)))
        }
    }
}

/// Windows tells only this callback whether an item will be recycled or deleted for good.
#[windows::core::implement(windows::Win32::UI::Shell::IFileOperationProgressSink)]
struct OnlyRecycle { or_delete: bool }

#[allow(non_snake_case)] // names of the COM interface
mod sink {
    use windows::{core::{Ref, Result, HRESULT, PCWSTR}, Win32::{Foundation::E_ABORT, UI::Shell::{IFileOperationProgressSink_Impl, IShellItem, TSF_DELETE_RECYCLE_IF_POSSIBLE}}};

    impl IFileOperationProgressSink_Impl for super::OnlyRecycle_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
            if self.or_delete || flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 != 0 { Ok(()) } else { Err(E_ABORT.into()) }
        }
        fn StartOperations(&self) -> Result<()> { Ok(()) }
        fn FinishOperations(&self, _: HRESULT) -> Result<()> { Ok(()) }
        fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
        fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
        fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
        fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
        fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
        fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
        fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
        fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
        fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
        fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> { Ok(()) }
        fn ResetTimer(&self) -> Result<()> { Ok(()) }
        fn PauseTimer(&self) -> Result<()> { Ok(()) }
        fn ResumeTimer(&self) -> Result<()> { Ok(()) }
    }
}
