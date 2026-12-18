//! Optional second opinion from the OS antivirus. Calls are serialised: each one starts a scanner process.
use std::{path::{Path, PathBuf}, process::Command, sync::Mutex};

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn run(exe: &Path, args: &[&std::ffi::OsStr]) -> Option<i32> {
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut cmd = Command::new(exe);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash per file
    }
    cmd.output().ok()?.status.code()
}

pub fn defender_exe() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("ProgramFiles")?).join("Windows Defender").join("MpCmdRun.exe");
    p.exists().then_some(p)
}

/// `Some(true)` = threat found, `Some(false)` = clean, `None` = not installed or the scan failed.
pub fn defender(path: &Path) -> Option<bool> {
    let exe = defender_exe()?;
    let path = std::path::absolute(path).ok()?;
    // Exit codes: 0 no threat, 2 threat found. -DisableRemediation: report only, the app quarantines itself.
    match run(&exe, &["-Scan".as_ref(), "-ScanType".as_ref(), "3".as_ref(), "-File".as_ref(), path.as_os_str(), "-DisableRemediation".as_ref()])? {
        0 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

/// First ClamAV client found on PATH (daemon client preferred: it is much faster per file).
pub fn clamav_exe() -> Option<PathBuf> {
    ["clamdscan", "clamscan"].into_iter().map(PathBuf::from).find(|exe| run(exe, &["--version".as_ref()]) == Some(0))
}

/// Exit codes: 0 clean, 1 virus found, 2 error.
pub fn clamav(path: &Path) -> Option<bool> {
    let exe = clamav_exe()?;
    match run(&exe, &["--no-summary".as_ref(), path.as_os_str()])? { 0 => Some(false), 1 => Some(true), _ => None }
}
