//! The small owner-only JSON files behind the agent settings.

use std::io::Write;
use std::path::Path;

/// A file that `parse` can't use (damaged, or written by a newer Zeron) is kept
/// as `<name>.bad` and the settings start empty.
pub(crate) fn load<T: Default>(path: &Path, parse: impl FnOnce(&[u8]) -> Option<T>) -> T {
    match std::fs::read(path) {
        Ok(bytes) => {
            if let Some(value) = parse(&bytes) {
                return value;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(error) => tracing::warn!(path = %path.display(), %error, "couldn't read settings"),
    }
    let bad = path.with_extension("json.bad");
    match std::fs::rename(path, &bad) {
        Ok(()) => tracing::warn!(path = %bad.display(), "unusable settings were moved aside"),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "unusable settings stay in place")
        }
    }
    T::default()
}

/// Writes atomically, readable by the owner only.
pub(crate) fn save(path: &Path, value: &impl serde::Serialize) -> std::io::Result<()> {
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
}
