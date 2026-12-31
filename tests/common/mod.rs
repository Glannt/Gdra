//! The folder of a test in %TEMP%, deleted when the test ends, also when it fails. The unit tests in src use it, too.
use std::{ops::Deref, path::{Path, PathBuf}, sync::Mutex};

pub struct Dir(PathBuf);
impl Deref for Dir { type Target = PathBuf; fn deref(&self) -> &PathBuf { &self.0 } }
impl AsRef<Path> for Dir { fn as_ref(&self) -> &Path { &self.0 } }
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        *open -= 1;
        if *open == 0 { let _ = std::fs::remove_dir_all(bin()); }
    }
}

/// Folders of this process that are there. The last one takes the bin with it.
static OPEN: Mutex<usize> = Mutex::new(0);
/// Takes the place of the Recycle Bin of the user (debug builds, see `undo::recycle`), also for the workers.
pub fn bin() -> PathBuf { std::env::temp_dir().join(format!("gdra-bin-{}", std::process::id())) }

/// An empty one. `name` is different for all that exist at the same time in one process.
pub fn dir(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("gdra-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    *OPEN.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    // SAFETY: Windows guards its environment with a lock, and every test sets the same value.
    unsafe { std::env::set_var("GDRA_TEST_BIN", bin()); }
    Dir(d)
}
