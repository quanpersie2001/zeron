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
pub(super) fn for_device(device_root: &Path) -> Arc<dyn SecretStore> {
    #[cfg(target_os = "macos")]
    if PLATFORM_STORE.load(Ordering::Relaxed) && !crate::runner::is_cloud_platform() {
        return Arc::new(Keychain);
    }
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
pub struct Keychain;

#[cfg(target_os = "macos")]
mod keychain {
    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::{CFData, CFDataRef};
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::string::{CFString, CFStringRef};

    use super::{Keychain, SecretStore};

    const SERVICE: &str = "Zeron agent settings";
    const ERR_SEC_SUCCESS: i32 = 0;
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;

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
    }

    fn key(name: CFStringRef) -> CFType {
        unsafe { CFString::wrap_under_get_rule(name) }.as_CFType()
    }

    fn item(
        agent: &str,
        name: &str,
        extra: &[(CFStringRef, CFType)],
    ) -> CFDictionary<CFType, CFType> {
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
                CFString::new(&format!("{agent}/{name}")).as_CFType(),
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

    fn failed(action: &str, status: i32) -> std::io::Error {
        std::io::Error::other(format!("Keychain {action} failed (OSStatus {status})"))
    }

    impl SecretStore for Keychain {
        fn get(&self, agent: &str, name: &str) -> std::io::Result<Option<String>> {
            let query = item(
                agent,
                name,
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
            let query = item(agent, name, &[no_prompt()]);
            for _ in 0..2 {
                match unsafe {
                    SecItemUpdate(query.as_concrete_TypeRef(), update.as_concrete_TypeRef())
                } {
                    ERR_SEC_SUCCESS => return Ok(()),
                    ERR_SEC_ITEM_NOT_FOUND => {}
                    status => return Err(failed("write", status)),
                }
                let add = item(agent, name, &[unsafe { (kSecValueData, data.clone()) }]);
                match unsafe { SecItemAdd(add.as_concrete_TypeRef(), std::ptr::null_mut()) } {
                    ERR_SEC_SUCCESS => return Ok(()),
                    ERR_SEC_DUPLICATE_ITEM => continue,
                    status => return Err(failed("write", status)),
                }
            }
            Err(failed("write", ERR_SEC_DUPLICATE_ITEM))
        }

        fn delete(&self, agent: &str, name: &str) -> std::io::Result<()> {
            let query = item(agent, name, &[no_prompt()]);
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
    #[ignore = "touches this computer's Keychain"]
    fn the_keychain_keeps_a_value_live() {
        let agent = format!("zeron-test-{}", std::process::id());
        let store = Keychain;
        store.set(&agent, "TOKEN", "live-keychain-first").unwrap();
        store.set(&agent, "TOKEN", "live-keychain-second").unwrap();
        let value = store.get(&agent, "TOKEN");
        store.delete(&agent, "TOKEN").unwrap();
        assert_eq!(value.unwrap().as_deref(), Some("live-keychain-second"));
        assert_eq!(store.get(&agent, "TOKEN").unwrap(), None);
    }
}
