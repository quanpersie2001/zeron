use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::lock;

pub trait SecretStore: Send + Sync {
    fn get(&self, agent: &str, name: &str) -> std::io::Result<Option<String>>;
    fn set(&self, agent: &str, name: &str, value: &str) -> std::io::Result<()>;
    fn delete(&self, agent: &str, name: &str) -> std::io::Result<()>;
}

static PLATFORM_STORE: AtomicBool = AtomicBool::new(false);

pub fn use_platform_store() {
    PLATFORM_STORE.store(true, Ordering::Relaxed);
}

#[cfg_attr(test, allow(dead_code))]
pub(super) fn for_device(device_root: &Path, device_id: &str) -> Arc<dyn SecretStore> {
    #[cfg(target_os = "macos")]
    if PLATFORM_STORE.load(Ordering::Relaxed)
        && !crate::runner::is_cloud_platform()
        && !device_id.trim().is_empty()
    {
        if keychain::signed() {
            tracing::info!("agent secrets are kept in the Keychain");
            return Arc::new(Keychain::new(device_id));
        }
        tracing::info!(
            "agent secrets are kept in agent-secrets.json because this Zeron has no signing identity"
        );
    }
    #[cfg(not(target_os = "macos"))]
    let _ = device_id;
    Arc::new(FileStore::new(device_root))
}

const FILE_NAME: &str = "agent-secrets.json";
const VERSION: u32 = 1;

type Agents = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Default, Serialize, Deserialize)]
struct SecretFile {
    version: u32,
    #[serde(default)]
    agents: Agents,
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

pub struct FileStore {
    path: PathBuf,
    writes: Mutex<()>,
}

impl FileStore {
    pub fn new(device_root: &Path) -> Self {
        Self {
            path: device_root.join(FILE_NAME),
            writes: Mutex::new(()),
        }
    }

    fn read(&self) -> std::io::Result<SecretFile> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(SecretFile {
                    version: VERSION,
                    ..Default::default()
                });
            }
            Err(error) => return Err(error),
        };
        let file: SecretFile = serde_json::from_slice(&bytes).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "agent secrets file could not be parsed",
            )
        })?;
        if file.version > VERSION {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "agent secrets file was saved by a newer Zeron",
            ));
        }
        Ok(file)
    }

    fn change(&self, change: impl FnOnce(&mut Agents) -> bool) -> std::io::Result<()> {
        let _write = lock(&self.writes);
        let mut file = self.read()?;
        if !change(&mut file.agents) {
            return Ok(());
        }
        file.version = VERSION;
        file.agents.retain(|_, vars| !vars.is_empty());
        let parent = self
            .path
            .parent()
            .ok_or_else(|| std::io::Error::other("agent secrets path has no parent"))?;
        std::fs::create_dir_all(parent)?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(".agent-secrets-").suffix(".tmp");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o600));
        }
        let mut temp = builder.tempfile_in(parent)?;
        let mut bytes = serde_json::to_vec_pretty(&file).map_err(std::io::Error::other)?;
        bytes.push(b'\n');
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.path).map_err(|error| error.error)?;
        Ok(())
    }
}

impl SecretStore for FileStore {
    fn get(&self, agent: &str, name: &str) -> std::io::Result<Option<String>> {
        Ok(self
            .read()?
            .agents
            .get(agent)
            .and_then(|vars| vars.get(name))
            .cloned())
    }

    fn set(&self, agent: &str, name: &str, value: &str) -> std::io::Result<()> {
        self.change(|agents| {
            agents
                .entry(agent.to_string())
                .or_default()
                .insert(name.to_string(), value.to_string());
            true
        })
    }

    fn delete(&self, agent: &str, name: &str) -> std::io::Result<()> {
        self.change(|agents| {
            agents
                .get_mut(agent)
                .is_some_and(|vars| vars.remove(name).is_some())
        })
    }
}

#[cfg(target_os = "macos")]
pub struct Keychain {
    scope: String,
}

#[cfg(target_os = "macos")]
impl Keychain {
    pub fn new(scope: &str) -> Self {
        Self {
            scope: scope.to_string(),
        }
    }

    fn account(&self, agent: &str, name: &str) -> String {
        format!("{}/{agent}/{name}", self.scope)
    }
}

#[cfg(target_os = "macos")]
mod keychain {
    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::{CFData, CFDataRef};
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::string::{CFString, CFStringRef};
    use std::ffi::c_void;
    use std::sync::OnceLock;

    use super::{Keychain, SecretStore};

    const SERVICE: &str = "Zeron agent settings";
    const ERR_SEC_SUCCESS: i32 = 0;
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
    const ERR_SEC_AUTH_FAILED: i32 = -25293;
    const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;
    const SIGNING_INFORMATION: u32 = 1 << 1;

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecClass: CFStringRef;
        static kSecClassGenericPassword: CFStringRef;
        static kSecAttrService: CFStringRef;
        static kSecAttrAccount: CFStringRef;
        static kSecValueData: CFStringRef;
        static kSecReturnData: CFStringRef;
        static kSecMatchLimit: CFStringRef;
        static kSecMatchLimitOne: CFStringRef;
        static kSecUseAuthenticationUI: CFStringRef;
        static kSecUseAuthenticationUIFail: CFStringRef;
        fn SecItemCopyMatching(query: CFDictionaryRef, result: *mut CFTypeRef) -> i32;
        fn SecItemAdd(attributes: CFDictionaryRef, result: *mut CFTypeRef) -> i32;
        fn SecItemUpdate(query: CFDictionaryRef, attributes: CFDictionaryRef) -> i32;
        fn SecItemDelete(query: CFDictionaryRef) -> i32;
        static kSecCodeInfoCertificates: CFStringRef;
        fn SecCodeCopySelf(flags: u32, code: *mut *const c_void) -> i32;
        fn SecCodeCopyStaticCode(code: *const c_void, flags: u32, out: *mut *const c_void) -> i32;
        fn SecCodeCopySigningInformation(
            code: *const c_void,
            flags: u32,
            information: *mut CFDictionaryRef,
        ) -> i32;
    }

    pub(super) fn signed() -> bool {
        static SIGNED: OnceLock<bool> = OnceLock::new();
        *SIGNED.get_or_init(|| unsafe {
            let mut code = std::ptr::null();
            if SecCodeCopySelf(0, &mut code) != ERR_SEC_SUCCESS || code.is_null() {
                return false;
            }
            let code = CFType::wrap_under_create_rule(code as CFTypeRef);
            let mut on_disk = std::ptr::null();
            if SecCodeCopyStaticCode(code.as_CFTypeRef(), 0, &mut on_disk) != ERR_SEC_SUCCESS
                || on_disk.is_null()
            {
                return false;
            }
            let on_disk = CFType::wrap_under_create_rule(on_disk as CFTypeRef);
            let mut information = std::ptr::null();
            if SecCodeCopySigningInformation(
                on_disk.as_CFTypeRef(),
                SIGNING_INFORMATION,
                &mut information,
            ) != ERR_SEC_SUCCESS
                || information.is_null()
            {
                return false;
            }
            let information: CFDictionary<CFType, CFType> =
                CFDictionary::wrap_under_create_rule(information);
            information
                .find(key(kSecCodeInfoCertificates))
                .and_then(|certificates| certificates.downcast::<core_foundation::array::CFArray>())
                .is_some_and(|certificates| !certificates.is_empty())
        })
    }

    fn key(name: CFStringRef) -> CFType {
        unsafe { CFString::wrap_under_get_rule(name) }.as_CFType()
    }

    fn item(account: &str, extra: &[(CFStringRef, CFType)]) -> CFDictionary<CFType, CFType> {
        let mut pairs = vec![
            (unsafe { key(kSecClass) }, unsafe {
                key(kSecClassGenericPassword)
            }),
            (
                unsafe { key(kSecAttrService) },
                CFString::new(SERVICE).as_CFType(),
            ),
            (
                unsafe { key(kSecAttrAccount) },
                CFString::new(account).as_CFType(),
            ),
        ];
        pairs.extend(
            extra
                .iter()
                .map(|(name, value)| (key(*name), value.clone())),
        );
        CFDictionary::from_CFType_pairs(&pairs)
    }

    fn no_prompt() -> (CFStringRef, CFType) {
        unsafe { (kSecUseAuthenticationUI, key(kSecUseAuthenticationUIFail)) }
    }

    pub(super) fn failed(action: &str, status: i32) -> std::io::Error {
        match status {
            ERR_SEC_INTERACTION_NOT_ALLOWED | ERR_SEC_AUTH_FAILED => std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "the Keychain is locked or doesn't let this Zeron {action} its items (OSStatus {status})"
                ),
            ),
            _ => std::io::Error::other(format!("Keychain {action} failed (OSStatus {status})")),
        }
    }

    impl SecretStore for Keychain {
        fn get(&self, agent: &str, name: &str) -> std::io::Result<Option<String>> {
            let query = item(
                &self.account(agent, name),
                &[
                    unsafe { (kSecReturnData, CFBoolean::true_value().as_CFType()) },
                    unsafe { (kSecMatchLimit, key(kSecMatchLimitOne)) },
                    no_prompt(),
                ],
            );
            let mut result: CFTypeRef = std::ptr::null();
            match unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut result) } {
                ERR_SEC_SUCCESS if !result.is_null() => {
                    let data = unsafe { CFData::wrap_under_create_rule(result as CFDataRef) };
                    String::from_utf8(data.bytes().to_vec())
                        .map(Some)
                        .map_err(|_| {
                            std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                "Keychain item is not text",
                            )
                        })
                }
                ERR_SEC_ITEM_NOT_FOUND => Ok(None),
                status => Err(failed("read", status)),
            }
        }

        fn set(&self, agent: &str, name: &str, value: &str) -> std::io::Result<()> {
            let data = CFData::from_buffer(value.as_bytes()).as_CFType();
            let update =
                CFDictionary::from_CFType_pairs(&[(unsafe { key(kSecValueData) }, data.clone())]);
            let account = self.account(agent, name);
            let query = item(&account, &[no_prompt()]);
            for _ in 0..2 {
                match unsafe {
                    SecItemUpdate(query.as_concrete_TypeRef(), update.as_concrete_TypeRef())
                } {
                    ERR_SEC_SUCCESS => return Ok(()),
                    ERR_SEC_ITEM_NOT_FOUND => {}
                    status => return Err(failed("write", status)),
                }
                let add = item(&account, &[unsafe { (kSecValueData, data.clone()) }]);
                match unsafe { SecItemAdd(add.as_concrete_TypeRef(), std::ptr::null_mut()) } {
                    ERR_SEC_SUCCESS => return Ok(()),
                    ERR_SEC_DUPLICATE_ITEM => continue,
                    status => return Err(failed("write", status)),
                }
            }
            Err(failed("write", ERR_SEC_DUPLICATE_ITEM))
        }

        fn delete(&self, agent: &str, name: &str) -> std::io::Result<()> {
            let query = item(&self.account(agent, name), &[no_prompt()]);
            match unsafe { SecItemDelete(query.as_concrete_TypeRef()) } {
                ERR_SEC_SUCCESS | ERR_SEC_ITEM_NOT_FOUND => Ok(()),
                status => Err(failed("delete", status)),
            }
        }
    }
}

#[cfg(test)]
#[derive(Default)]
pub struct MemoryStore {
    values: Mutex<BTreeMap<(String, String), String>>,
}

#[cfg(test)]
impl MemoryStore {
    pub fn value(&self, agent: &str, name: &str) -> Option<String> {
        lock(&self.values)
            .get(&(agent.to_string(), name.to_string()))
            .cloned()
    }

    pub fn len(&self) -> usize {
        lock(&self.values).len()
    }
}

#[cfg(test)]
impl SecretStore for MemoryStore {
    fn get(&self, agent: &str, name: &str) -> std::io::Result<Option<String>> {
        Ok(self.value(agent, name))
    }

    fn set(&self, agent: &str, name: &str, value: &str) -> std::io::Result<()> {
        lock(&self.values).insert((agent.to_string(), name.to_string()), value.to_string());
        Ok(())
    }

    fn delete(&self, agent: &str, name: &str) -> std::io::Result<()> {
        lock(&self.values).remove(&(agent.to_string(), name.to_string()));
        Ok(())
    }
}

#[cfg(test)]
pub fn memory_for(device_root: &Path) -> Arc<MemoryStore> {
    static STORES: Mutex<BTreeMap<PathBuf, Arc<MemoryStore>>> = Mutex::new(BTreeMap::new());
    lock(&STORES)
        .entry(device_root.to_path_buf())
        .or_default()
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_store_keeps_values_by_agent_and_name() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FileStore::new(tmp.path());
        assert_eq!(store.get("pi", "TOKEN").unwrap(), None);
        store.set("pi", "TOKEN", "file-store-secret").unwrap();
        store.set("codex", "TOKEN", "other-agent-secret").unwrap();
        let reopened = FileStore::new(tmp.path());
        assert_eq!(
            reopened.get("pi", "TOKEN").unwrap().as_deref(),
            Some("file-store-secret")
        );
        reopened.delete("pi", "TOKEN").unwrap();
        reopened.delete("pi", "MISSING").unwrap();
        assert_eq!(reopened.get("pi", "TOKEN").unwrap(), None);
        assert_eq!(
            reopened.get("codex", "TOKEN").unwrap().as_deref(),
            Some("other-agent-secret")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_file_store_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        FileStore::new(tmp.path())
            .set("pi", "TOKEN", "owner-only-secret")
            .unwrap();
        let mode = std::fs::metadata(tmp.path().join(FILE_NAME))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_file_store_that_does_not_parse_is_not_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE_NAME);
        std::fs::write(&path, b"not json").unwrap();
        let store = FileStore::new(tmp.path());
        assert!(store.get("pi", "TOKEN").is_err());
        assert!(store.set("pi", "TOKEN", "kept-out-secret").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"not json");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn keychain_items_are_kept_apart_by_data_directory() {
        assert_eq!(
            Keychain::new("device-a").account("pi", "TOKEN"),
            "device-a/pi/TOKEN"
        );
        assert_ne!(
            Keychain::new("device-a").account("pi", "TOKEN"),
            Keychain::new("device-b").account("pi", "TOKEN")
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_build_without_a_signing_identity_keeps_secrets_in_the_file() {
        assert!(!keychain::signed());
        let tmp = tempfile::tempdir().unwrap();
        use_platform_store();
        for_device(tmp.path(), "test-device")
            .set("pi", "TOKEN", "unsigned-build-secret")
            .unwrap();
        assert_eq!(
            FileStore::new(tmp.path())
                .get("pi", "TOKEN")
                .unwrap()
                .as_deref(),
            Some("unsigned-build-secret")
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_keychain_that_wont_let_zeron_in_says_so() {
        for status in [-25308, -25293] {
            let error = keychain::failed("read", status);
            assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
            assert!(error.to_string().contains("locked"), "{error}");
        }
        assert_eq!(
            keychain::failed("read", -1).kind(),
            std::io::ErrorKind::Other
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "touches this computer's Keychain"]
    fn the_keychain_keeps_a_value_live() {
        let agent = format!("zeron-test-{}", std::process::id());
        let store = Keychain::new(&format!("zeron-test-scope-{}", std::process::id()));
        store.set(&agent, "TOKEN", "live-keychain-first").unwrap();
        store.set(&agent, "TOKEN", "live-keychain-second").unwrap();
        let value = store.get(&agent, "TOKEN");
        store.delete(&agent, "TOKEN").unwrap();
        assert_eq!(value.unwrap().as_deref(), Some("live-keychain-second"));
        assert_eq!(store.get(&agent, "TOKEN").unwrap(), None);
    }
}
