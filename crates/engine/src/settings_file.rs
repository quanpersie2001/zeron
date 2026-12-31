//! The small owner-only JSON files behind the agent settings.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// With serde(default), an omitted field means no edit, null clears it.
pub(crate) fn text_patch<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

/// Files that are there but couldn't be read: nothing may be saved over them.
static UNREADABLE: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Problem {
    SetAside { path: PathBuf },
    Unreadable { path: PathBuf },
}

/// What the user should be told about this settings file, if anything.
pub(crate) fn problem(path: &Path) -> Option<Problem> {
    if unreadable(path) {
        return Some(Problem::Unreadable {
            path: path.to_path_buf(),
        });
    }
    let bad = path.with_extension("json.bad");
    bad.exists().then_some(Problem::SetAside { path: bad })
}

fn unreadable(path: &Path) -> bool {
    lock(&UNREADABLE).contains(path)
}

fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut tries = 0;
    loop {
        tries += 1;
        match std::fs::read(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound && tries < 3 => {
                std::thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// A file that `parse` can't use (damaged, or written by a newer Zeron) is kept
/// as `<name>.bad` and the settings start empty. One that can't be read stays
/// where it is, and saving is refused until a restart reads it.
pub(crate) fn load<T: Default>(path: &Path, parse: impl FnOnce(&[u8]) -> Option<T>) -> T {
    match read(path) {
        Ok(bytes) => {
            if let Some(value) = parse(&bytes) {
                return value;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "couldn't read settings");
            lock(&UNREADABLE).insert(path.to_path_buf());
            return T::default();
        }
    }
    let mut bad = path.with_extension("json.bad");
    let mut n = 0;
    while bad.symlink_metadata().is_ok() {
        n += 1;
        bad = path.with_extension(format!("json.bad.{n}"));
    }
    match std::fs::rename(path, &bad) {
        Ok(()) => tracing::warn!(path = %bad.display(), "unusable settings were moved aside"),
        Err(error) => {
            lock(&UNREADABLE).insert(path.to_path_buf());
            tracing::warn!(path = %path.display(), %error, "unusable settings stay in place")
        }
    }
    T::default()
}

/// Writes atomically, readable by the owner only.
pub(crate) fn save(path: &Path, value: &impl serde::Serialize) -> std::io::Result<()> {
    if unreadable(path) {
        return Err(std::io::Error::other(
            "the settings file couldn't be read, so it isn't overwritten",
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("settings path has no parent"))?;
    std::fs::create_dir_all(parent)?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".settings-").suffix(".tmp");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o600));
    }
    let mut temp = builder.tempfile_in(parent)?;
    let mut bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(bytes: &[u8]) -> Option<u32> {
        serde_json::from_slice(bytes).ok()
    }

    #[test]
    fn saves_owner_only_and_moves_an_unusable_file_aside() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("some.json");
        assert_eq!(load(&path, number), 0);
        save(&path, &7).unwrap();
        assert_eq!(load(&path, number), 7);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(load(&path, number), 0);
        assert!(!path.exists());
        assert_eq!(
            std::fs::read(tmp.path().join("some.json.bad")).unwrap(),
            b"not json"
        );
    }

    #[test]
    fn an_earlier_bad_file_is_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("some.json");
        for text in ["first", "second"] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(load(&path, number), 0);
        }
        let read = |name: &str| std::fs::read_to_string(tmp.path().join(name)).unwrap();
        assert_eq!(read("some.json.bad"), "first");
        assert_eq!(read("some.json.bad.1"), "second");
    }

    #[cfg(unix)]
    #[test]
    fn unusable_settings_that_cannot_be_moved_are_not_overwritten() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("settings");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("some.json");
        std::fs::write(&path, "newer-format").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        assert_eq!(load(&path, number), 0);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(save(&path, &7).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "newer-format");
        assert!(matches!(problem(&path), Some(Problem::Unreadable { .. })));
    }

    #[test]
    fn a_file_that_cant_be_read_stays_and_is_not_saved_over() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("some.json");
        std::fs::create_dir(&path).unwrap();
        assert_eq!(load(&path, number), 0);
        assert!(path.is_dir());
        assert!(!tmp.path().join("some.json.bad").exists());
        std::fs::remove_dir(&path).unwrap();
        assert!(save(&path, &7).is_err());
        assert_eq!(
            problem(&path),
            Some(Problem::Unreadable { path: path.clone() })
        );
    }
}
