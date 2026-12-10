use zeron_proto::HarnessId;

use super::LaunchError;

pub fn check_args(_id: HarnessId, _text: &str) -> Result<Vec<String>, LaunchError> {
    Err(LaunchError::new("unsupported"))
}
