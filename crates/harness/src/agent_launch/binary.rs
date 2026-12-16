use std::path::{Path, PathBuf};

use super::LaunchError;

pub fn binary_path(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let path = crate::executable::expand_home(text);
    path.is_absolute().then_some(path)
}

pub fn launchable_file(path: &Path) -> bool {
    path.is_absolute() && path.is_file() && launchable(path)
}

pub fn check_binary(text: &str) -> Result<Option<PathBuf>, LaunchError> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let Some(path) = binary_path(text) else {
        return Err(LaunchError::new("not_absolute"));
    };
    if !path.is_file() {
        return Err(LaunchError::new("not_found"));
    }
    if !launchable(&path) {
        return Err(LaunchError::new("not_executable"));
    }
    Ok(Some(path))
}

#[cfg(unix)]
fn launchable(path: &Path) -> bool {
    crate::executable::runnable(path) && !crate::executable::is_lazy_installer(path)
}

#[cfg(not(unix))]
fn launchable(path: &Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            crate::executable::LAUNCHABLE_WINDOWS_EXTENSIONS
                .iter()
                .any(|candidate| extension.eq_ignore_ascii_case(candidate))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn executable(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn binary_path_trims_and_requires_an_absolute_path() {
        let temp = tempfile::tempdir().unwrap();
        let absolute = temp.path().join("agent");
        assert_eq!(
            binary_path(&format!("  {}  ", absolute.display())),
            Some(absolute)
        );
        for text in ["", " \t\n", "agent", "bin/agent", "./agent"] {
            assert_eq!(binary_path(text), None, "{text}");
        }
    }

    #[test]
    fn binary_path_expands_home() {
        const MARKER: &str = "ZERON_AGENT_LAUNCH_HOME_TEST";
        if std::env::var_os(MARKER).is_none() {
            let home = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "agent_launch::binary::tests::binary_path_expands_home",
                    "--nocapture",
                ])
                .env(MARKER, "1")
                .env("HOME", home.path())
                .env("USERPROFILE", home.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        assert_eq!(binary_path("  ~/agent  "), Some(home.join("agent")));
        assert_eq!(binary_path("~"), Some(home));
    }

    #[test]
    fn an_empty_binary_name_means_no_override() {
        assert_eq!(check_binary(""), Ok(None));
        assert_eq!(check_binary(" \t\n"), Ok(None));
    }

    #[test]
    fn relative_paths_and_bare_names_are_not_absolute() {
        for text in ["agent", "bin/agent", "./agent"] {
            assert_eq!(
                check_binary(text).unwrap_err().code,
                "not_absolute",
                "{text}"
            );
        }
    }

    #[test]
    fn missing_files_and_directories_are_not_found() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("missing");
        assert_eq!(
            check_binary(missing.to_str().unwrap()).unwrap_err().code,
            "not_found"
        );
        assert_eq!(
            check_binary(temp.path().to_str().unwrap())
                .unwrap_err()
                .code,
            "not_found"
        );
    }

    #[cfg(unix)]
    #[test]
    fn spaces_around_an_executable_path_are_trimmed() {
        let temp = tempfile::tempdir().unwrap();
        let path = executable(temp.path(), "agent", "#!/bin/sh\n");
        assert_eq!(
            check_binary(&format!("  {}  ", path.display())),
            Ok(Some(path))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_executable_keeps_its_symlink_path() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let target = executable(temp.path(), "target", "#!/bin/sh\n");
        let link = temp.path().join("link");
        symlink(target, &link).unwrap();
        assert_eq!(check_binary(link.to_str().unwrap()), Ok(Some(link)));
    }

    #[cfg(unix)]
    #[test]
    fn unix_files_without_execute_permission_are_not_executable() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("agent");
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        assert_eq!(
            check_binary(path.to_str().unwrap()).unwrap_err().code,
            "not_executable"
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_lazy_installers_are_not_executable() {
        let temp = tempfile::tempdir().unwrap();
        let path = executable(
            temp.path(),
            "agent",
            "#!/bin/sh\n# ascii-lazy-harness pi\nexec lazy-run pi \"$@\"\n",
        );
        assert_eq!(
            check_binary(path.to_str().unwrap()).unwrap_err().code,
            "not_executable"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_requires_a_launchable_extension() {
        let temp = tempfile::tempdir().unwrap();
        let command = temp.path().join("agent.CmD");
        std::fs::write(&command, "@echo off\r\n").unwrap();
        assert_eq!(check_binary(command.to_str().unwrap()), Ok(Some(command)));
        for name in ["agent.ps1", "agent"] {
            let path = temp.path().join(name);
            std::fs::write(&path, "not launchable").unwrap();
            assert_eq!(
                check_binary(path.to_str().unwrap()).unwrap_err().code,
                "not_executable"
            );
        }
    }
}
