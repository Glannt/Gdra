//! Test-decode in a separate, limited process (docs §3.6). The app runs itself as
//! `<exe> --scan-worker <file>`; on Windows the child sits in a Job Object (memory cap, no child processes,
//! killed with the job). A crash or a timeout means the file attacks the decoder.
//! The worker also runs the LSB steganalysis (§3.8) since it already has the pixels.
use std::{io::{Read, Write}, path::Path, process::{Command, Stdio}, sync::{Condvar, Mutex}, time::{Duration, Instant}};

pub const WORKER_ARG: &str = "--scan-worker";
/// Exit codes of a worker that finished normally.
const OK: i32 = 0;
const DECODE_ERROR: i32 = 3;
const PANICKED: i32 = 4;

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Decoded; `stego` is the chi-square p-value of LSB embedding (None when not measured).
    Decoded { stego: Option<f64> },
    /// The decoder rejected the file cleanly (damaged or over the decoder's own limits).
    Rejected(String),
    /// The decoder panicked: a bug, not necessarily an attack.
    Panicked,
    /// Crashed or ran past the timeout.
    Abnormal(String),
    /// Reached the memory cap, as an honest huge image also does: says nothing about the file.
    NoMemory,
    /// The worker could not be started.
    Unavailable(String),
}

#[derive(Debug, Clone)]
pub struct Limits { pub memory: usize, pub timeout: Duration }
impl Default for Limits { fn default() -> Self { Self { memory: 2 << 30, timeout: Duration::from_secs(20) } } }

/// At most this many workers at once: each may use `Limits::memory`.
struct Slots { free: Mutex<usize>, cv: Condvar }
static SLOTS: Slots = Slots { free: Mutex::new(2), cv: Condvar::new() };

pub fn check(exe: &Path, file: &Path, limits: &Limits, test_mode: Option<&str>) -> Outcome {
    let mut free = SLOTS.free.lock().unwrap_or_else(|e| e.into_inner());
    while *free == 0 { free = SLOTS.cv.wait(free).unwrap_or_else(|e| e.into_inner()); }
    *free -= 1;
    drop(free);
    let out = run(exe, file, limits, test_mode);
    *SLOTS.free.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    SLOTS.cv.notify_one();
    out
}

fn run(exe: &Path, file: &Path, limits: &Limits, test_mode: Option<&str>) -> Outcome {
    let mut cmd = Command::new(exe);
    cmd.arg(WORKER_ARG).arg(file).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(m) = test_mode { cmd.env("PIXELFORGE_WORKER_TEST", m); }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = match cmd.spawn() { Ok(c) => c, Err(e) => return Outcome::Unavailable(e.to_string()) };
    // The worker waits for one byte on stdin, so it is inside the job before it touches the file.
    #[cfg(windows)]
    let job = match job::confine(&child, limits.memory, 1) {
        Ok(j) => j,
        Err(e) => { let _ = child.kill(); return Outcome::Unavailable(e); }
    };
    // shortcut: no memory cap outside Windows (needs setrlimit via libc); the timeout still applies.
    let _ = child.stdin.take().map(|mut s| s.write_all(b"g"));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > limits.timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Outcome::Abnormal(format!("no result after {} s", limits.timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Outcome::Unavailable(e.to_string()),
        }
    };
    let mut out = String::new();
    if let Some(mut s) = child.stdout.take() { let _ = s.read_to_string(&mut out); }
    // One allocation over the cap fails without raising the peak: then the Rust runtime says so before it aborts.
    #[cfg(windows)]
    if !matches!(status.code(), Some(OK | DECODE_ERROR | PANICKED)) {
        let mut said = Vec::new();
        if let Some(s) = child.stderr.take() { let _ = s.take(4096).read_to_end(&mut said); }
        if job.peak_memory() >= limits.memory / 10 * 9 || said.starts_with(b"memory allocation of") { return Outcome::NoMemory; }
    }
    match status.code() {
        Some(OK) => Outcome::Decoded { stego: out.lines().find_map(|l| l.strip_prefix("stego ")?.trim().parse().ok()) },
        Some(DECODE_ERROR) => Outcome::Rejected(out.trim().chars().take(200).collect()),
        Some(PANICKED) => Outcome::Panicked,
        Some(c) => Outcome::Abnormal(format!("exit code 0x{:08X}", c as u32)),
        None => Outcome::Abnormal("killed by a signal".into()),
    }
}

/// Entry point of `<exe> --scan-worker <file>`; returns the process exit code.
pub fn worker_main(file: &Path) -> i32 {
    let _ = std::io::stdin().read(&mut [0u8; 1]); // go signal: the parent has applied the limits
    #[cfg(debug_assertions)]
    if let Ok(mode) = std::env::var("PIXELFORGE_WORKER_TEST") {
        // Debug builds only: simulate a hostile file so the parent's handling can be tested.
        match mode.as_str() {
            "hang" => std::thread::sleep(Duration::from_secs(3600)),
            "crash" => std::process::abort(),
            "oom" => { let v = vec![1u8; 512 << 20]; std::hint::black_box(&v); } // over the 256 MB test cap, under any real RAM limit
            // Many small blocks, given up just under the cap: only the job's peak tells.
            "oom-slow" => { let v: Vec<_> = (0..240).map(|_| vec![1u8; 1 << 20]).collect(); std::hint::black_box(&v); std::process::exit(-1); }
            _ => {}
        }
    }
    std::panic::set_hook(Box::new(|_| {}));
    let result = std::panic::catch_unwind(|| crate::engine::decoder::decode(file));
    match result {
        Ok(Ok(img)) => {
            let lossless = matches!(file.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
                Some("png" | "bmp" | "tif" | "tiff" | "tga" | "qoi" | "gif"));
            if lossless { println!("stego {}", super::stego::lsb_chi_square(&img.to_rgb8())); }
            OK
        }
        Ok(Err(e)) => { println!("{e:#}"); DECODE_ERROR }
        Err(_) => PANICKED,
    }
}

#[cfg(windows)]
pub(crate) mod job {
    use windows_sys::Win32::{Foundation::{CloseHandle, HANDLE}, System::{JobObjects::*, Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE}}};

    /// Closing the handle kills the worker (KILL_ON_JOB_CLOSE), so a leaked child cannot outlive the scan.
    pub struct Job(HANDLE);
    impl Drop for Job { fn drop(&mut self) { unsafe { CloseHandle(self.0); } } }

    impl Job {
        /// Kills every process in the job and waits (up to 2 s) until they are gone, so their open files can be
        /// deleted right after. Needed for shims (Chocolatey/Scoop): killing the shim alone leaves the real exe running.
        /// Waits on the processes themselves: the job counts a process as gone before Windows has closed its files.
        pub fn kill_all(&self) {
            #[repr(C)]
            struct Ids { list: JOBOBJECT_BASIC_PROCESS_ID_LIST, more: [usize; 15] } // 16 ids: over every process limit set here
            // SAFETY: the query writes at most `size_of::<Ids>()` bytes into `ids` and says how many ids it wrote.
            unsafe {
                let mut ids: Ids = std::mem::zeroed();
                QueryInformationJobObject(self.0, JobObjectBasicProcessIdList, &mut ids as *mut _ as *mut _, std::mem::size_of::<Ids>() as u32, std::ptr::null_mut());
                let first = &raw const ids.list.ProcessIdList as *const usize;
                let processes: Vec<HANDLE> = (0..(ids.list.NumberOfProcessIdsInList as usize).min(16))
                    .map(|i| OpenProcess(PROCESS_SYNCHRONIZE, 0, first.add(i).read() as u32)).filter(|h| !h.is_null()).collect();
                TerminateJobObject(self.0, 1);
                let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
                for h in processes {
                    WaitForSingleObject(h, until.saturating_duration_since(std::time::Instant::now()).as_millis() as u32);
                    CloseHandle(h);
                }
            }
        }
    }

    impl Job {
        /// The most memory one process of the job has had, in bytes.
        pub fn peak_memory(&self) -> usize {
            // SAFETY: the buffer is the struct this query fills, with its size.
            unsafe {
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                QueryInformationJobObject(self.0, JobObjectExtendedLimitInformation, &mut info as *mut _ as *mut _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32, std::ptr::null_mut());
                info.PeakProcessMemoryUsed
            }
        }
    }

    /// Total and free memory of this PC, in bytes.
    pub fn ram() -> (u64, u64) {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: the struct says its own size, as the call asks for.
        unsafe {
            let mut m: MEMORYSTATUSEX = std::mem::zeroed();
            m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            GlobalMemoryStatusEx(&mut m);
            (m.ullTotalPhys, m.ullAvailPhys)
        }
    }

    pub fn confine(child: &std::process::Child, memory: usize, max_processes: u32) -> Result<Job, String> {
        use std::os::windows::io::AsRawHandle;
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() { return Err("CreateJobObject failed".into()); }
            let job = Job(job);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
            info.BasicLimitInformation.ActiveProcessLimit = max_processes;
            info.ProcessMemoryLimit = memory;
            let ok = SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
            if ok == 0 { return Err("SetInformationJobObject failed".into()); }
            if AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) == 0 { return Err("AssignProcessToJobObject failed".into()); }
            Ok(job)
        }
    }
}
