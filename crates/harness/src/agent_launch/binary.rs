use std::path::PathBuf;

use super::LaunchError;

pub fn check_binary(_text: &str) -> Result<Option<PathBuf>, LaunchError> {
    Err(LaunchError::new("unsupported"))
}
