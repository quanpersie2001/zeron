use zeron_proto::HarnessId;

use super::LaunchError;

pub fn check_env_name(_id: HarnessId, _name: &str) -> Result<(), LaunchError> {
    Err(LaunchError::new("unsupported"))
}

pub fn check_env_value(_value: &str) -> Result<(), LaunchError> {
    Err(LaunchError::new("unsupported"))
}
