//! `~/.swag` home directory.
//!
//! Resolution order:
//! 1. `$SWAG_HOME` when set, non-empty and absolute (tests / power users);
//! 2. Unix: `$HOME/.swag`, falling back to `$XDG_DATA_HOME/swag` and
//!    `$XDG_CONFIG_HOME/swag` when `$HOME` is unset;
//! 3. Windows: `%USERPROFILE%\.swag`, falling back to `%APPDATA%\swag` and
//!    `%LOCALAPPDATA%\swag`.
//!
//! `$HOME` (or `%USERPROFILE%`) always wins over XDG so an existing home is
//! never moved out from under a user who upgrades swag.
//!
//! The home holds `projects.json` and `templates.json`, written atomically
//! (write `<file>.tmp` + `rename`) so a crash never leaves half-written JSON,
//! and mutated under a [`lock`] so concurrent `swag` runs cannot lose updates.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::error::{Error, Result};

/// Name of the projects registry file inside the home directory.
pub const PROJECTS_FILE: &str = "projects.json";
/// Name of the custom templates registry file inside the home directory.
pub const TEMPLATES_FILE: &str = "templates.json";

/// How long [`lock`] keeps retrying before giving up.
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
/// A lock file older than this is considered abandoned (crashed process).
const LOCK_STALE_AFTER: Duration = Duration::from_secs(60);
/// Delay between lock acquisition attempts.
const LOCK_RETRY: Duration = Duration::from_millis(25);

/// First non-empty environment variable among `names` that yields an absolute
/// `<value>/<leaf>` path.
fn env_dir(names: &[&str], leaf: &str) -> Option<PathBuf> {
    for name in names {
        if let Ok(value) = std::env::var(name) {
            let value = value.trim();
            if !value.is_empty() {
                let path = PathBuf::from(value).join(leaf);
                if path.is_absolute() {
                    return Some(path);
                }
            }
        }
    }
    None
}

/// Resolve the swag home directory (see module docs).
pub fn swag_home() -> Result<PathBuf> {
    if let Ok(dir) = std::env::var("SWAG_HOME") {
        let dir = dir.trim();
        if !dir.is_empty() {
            let path = PathBuf::from(dir);
            // A relative SWAG_HOME resolves differently for every invocation,
            // scattering registries across the filesystem.
            if !path.is_absolute() {
                return Err(Error::HomeNotFound(format!(
                    "SWAG_HOME must be an absolute path, got '{dir}'"
                )));
            }
            return Ok(path);
        }
    }
    let found = if cfg!(windows) {
        env_dir(&["USERPROFILE", "APPDATA", "LOCALAPPDATA"], ".swag")
            .or_else(|| env_dir(&["APPDATA", "LOCALAPPDATA"], "swag"))
    } else {
        env_dir(&["HOME"], ".swag")
            .or_else(|| env_dir(&["XDG_DATA_HOME", "XDG_CONFIG_HOME"], "swag"))
    };
    found.ok_or_else(|| Error::HomeNotFound("set the SWAG_HOME environment variable".to_string()))
}

/// Held for the duration of a registry read-modify-write cycle.
pub struct Lock {
    path: PathBuf,
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Take an exclusive advisory lock on `<home>/<name>.lock`.
///
/// Implemented with `create_new` (atomic on every platform, no extra deps):
/// the lock file is created by the winner and removed on drop. A file older
/// than [`LOCK_STALE_AFTER`] is treated as abandoned and reclaimed, so a
/// crashed `swag` can never wedge the registries.
pub fn lock(name: &str) -> Result<Lock> {
    let home = ensure_home()?;
    let path = home.join(format!("{name}.lock"));
    let deadline = SystemTime::now() + LOCK_TIMEOUT;
    loop {
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                let _ = writeln!(file, "{}", std::process::id());
                return Ok(Lock { path });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if is_stale(&path) {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                if SystemTime::now() >= deadline {
                    return Err(Error::CommandFailed(format!(
                        "timed out waiting for the '{}' registry lock (delete '{}' if no other swag run is active)",
                        name,
                        path.display()
                    )));
                }
                std::thread::sleep(LOCK_RETRY);
            }
            Err(e) => {
                return Err(Error::Io {
                    context: format!("could not lock '{}'", path.display()),
                    source: e,
                });
            }
        }
    }
}

/// Whether an existing lock file has been abandoned.
fn is_stale(path: &Path) -> bool {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age > LOCK_STALE_AFTER)
}

/// Path of the projects registry file.
pub fn projects_path() -> Result<PathBuf> {
    Ok(swag_home()?.join(PROJECTS_FILE))
}

/// Path of the custom templates registry file.
pub fn templates_path() -> Result<PathBuf> {
    Ok(swag_home()?.join(TEMPLATES_FILE))
}

/// Create the home directory if it does not exist.
pub fn ensure_home() -> Result<PathBuf> {
    let home = swag_home()?;
    fs::create_dir_all(&home).map_err(|e| Error::Io {
        context: format!("could not create swag home '{}'", home.display()),
        source: e,
    })?;
    Ok(home)
}

/// Serialize `value` as pretty JSON and write it atomically to `path`.
pub fn write_json_atomic<T: serde::Serialize>(path: &std::path::Path, value: &T) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    fs::create_dir_all(parent).map_err(|e| Error::Io {
        context: format!("could not create '{}'", parent.display()),
        source: e,
    })?;
    let rendered = serde_json::to_string_pretty(value)
        .map_err(|e| Error::Internal(format!("could not render JSON: {e}")))?;
    // `<file>.tmp` beside the target (same filesystem → rename is atomic).
    let tmp = path.with_file_name(format!(
        "{}.tmp",
        path.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "swag".to_string())
    ));
    let mut file = fs::File::create(&tmp).map_err(|e| Error::Io {
        context: format!("could not write '{}'", tmp.display()),
        source: e,
    })?;
    file.write_all(rendered.as_bytes()).map_err(|e| Error::Io {
        context: format!("could not write '{}'", tmp.display()),
        source: e,
    })?;
    // Flush the data before renaming, then flush the directory entry so the
    // rename itself survives a crash (atomic vs torn writes is not enough).
    file.sync_all().map_err(|e| Error::Io {
        context: format!("could not flush '{}'", tmp.display()),
        source: e,
    })?;
    drop(file);
    fs::rename(&tmp, path).map_err(|e| Error::Io {
        context: format!("could not write '{}'", path.display()),
        source: e,
    })?;
    #[cfg(unix)]
    if let Ok(dir) = fs::File::open(parent) {
        let _ = dir.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_env_lock::ENV_LOCK;

    fn with_home(tag: &str, body: impl FnOnce(PathBuf)) {
        let _guard = ENV_LOCK.lock().unwrap();
        let old = std::env::var("SWAG_HOME").ok();
        let target = std::env::temp_dir().join(format!(
            "swag-home-test-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        unsafe { std::env::set_var("SWAG_HOME", &target) };
        body(target.clone());
        let _ = fs::remove_dir_all(&target);
        unsafe {
            match old {
                Some(v) => std::env::set_var("SWAG_HOME", v),
                None => std::env::remove_var("SWAG_HOME"),
            }
        }
    }

    #[test]
    fn swag_home_env_override_wins() {
        with_home("override", |target| {
            assert_eq!(swag_home().unwrap(), target);
        });
    }

    #[test]
    fn rejects_relative_swag_home() {
        let _guard = ENV_LOCK.lock().unwrap();
        let old = std::env::var("SWAG_HOME").ok();
        unsafe { std::env::set_var("SWAG_HOME", "relative/swag") };
        let err = swag_home().unwrap_err();
        assert!(matches!(err, Error::HomeNotFound(_)), "{err:?}");
        assert!(err.to_string().contains("absolute"), "{err}");
        unsafe {
            match old {
                Some(v) => std::env::set_var("SWAG_HOME", v),
                None => std::env::remove_var("SWAG_HOME"),
            }
        }
    }

    #[test]
    fn lock_is_exclusive_and_released_on_drop() {
        with_home("lock", |_target| {
            let first = lock("projects").expect("first lock");
            assert!(lock("projects").is_err(), "second lock must time out");
            drop(first);
            assert!(lock("projects").is_ok(), "lock must be released");
        });
    }

    #[test]
    fn lock_reclaims_abandoned_files() {
        with_home("stale", |target| {
            fs::create_dir_all(&target).unwrap();
            let path = target.join("projects.lock");
            fs::write(&path, "1234\n").unwrap();
            // Backdate the file past the staleness threshold.
            let old = SystemTime::now() - Duration::from_secs(120);
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(old)
                .unwrap();
            let recovered = lock("projects").expect("stale lock must be reclaimed");
            drop(recovered);
            assert!(!path.exists(), "lock removed on drop");
        });
    }

    #[test]
    fn atomic_write_leaves_no_temp_file() {
        with_home("atomic", |target| {
            let path = target.join("registry.json");
            write_json_atomic(&path, &vec!["a", "b"]).unwrap();
            let names: Vec<String> = fs::read_dir(&target)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert_eq!(names, vec!["registry.json".to_string()], "{names:?}");
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                "[\n  \"a\",\n  \"b\"\n]"
            );
        });
    }
}
