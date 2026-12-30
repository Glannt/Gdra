//! The folder of a test in %TEMP%, deleted when the test ends, also when it fails. The unit tests in src use it, too.
use std::{ops::Deref, path::{Path, PathBuf}};

pub struct Dir(PathBuf);
impl Deref for Dir { type Target = PathBuf; fn deref(&self) -> &PathBuf { &self.0 } }
impl AsRef<Path> for Dir { fn as_ref(&self) -> &Path { &self.0 } }
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

/// An empty one. `name` is different for all that exist at the same time in one process.
pub fn dir(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("gdra-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}
