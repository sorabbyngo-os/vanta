//! Persistent, default-deny application permission decisions.
//!
//! Location grants are keyed by Vanta application ID. A process identity
//! alone never grants permission; callers must resolve the process to an
//! application and then obtain an explicit grant from this store.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const STORE_VERSION: u32 = 1;
const FILE_NAME: &str = "location-permissions.json";

/// GeoClue accuracy levels, matching org.freedesktop.GeoClue2 enums.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u32)]
pub enum AccuracyLevel {
    None = 0,
    Country = 1,
    City = 2,
    Neighborhood = 3,
    Street = 4,
    Exact = 5,
}

impl AccuracyLevel {
    pub fn from_raw(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Country),
            2 => Some(Self::City),
            3 => Some(Self::Neighborhood),
            4 => Some(Self::Street),
            5 => Some(Self::Exact),
            _ => None,
        }
    }

    pub fn as_raw(self) -> u32 {
        self as u32
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocationGrant {
    /// Maximum accuracy explicitly approved by the user.
    pub maximum_accuracy_level: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoreFile {
    version: u32,
    applications: BTreeMap<String, LocationGrant>,
}

impl Default for StoreFile {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            applications: BTreeMap::new(),
        }
    }
}

#[derive(Debug)]
pub enum PermissionError {
    Io(io::Error),
    InvalidData(String),
    InvalidApplicationId,
    InvalidAccuracyLevel(u32),
}

impl std::fmt::Display for PermissionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "permission store I/O error: {error}"),
            Self::InvalidData(error) => write!(f, "invalid permission store: {error}"),
            Self::InvalidApplicationId => write!(f, "invalid application ID"),
            Self::InvalidAccuracyLevel(level) => {
                write!(f, "invalid location accuracy level: {level}")
            }
        }
    }
}

impl std::error::Error for PermissionError {}

impl From<io::Error> for PermissionError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Debug, Clone)]
pub struct PermissionStore {
    path: PathBuf,
}

struct StoreWriteLock {
    _file: fs::File,
}

impl PermissionStore {
    /// Open the standard per-user Vanta permission store.
    pub fn open_default() -> Result<Self, PermissionError> {
        let base = config_directory().ok_or_else(|| {
            PermissionError::InvalidData("cannot determine the user configuration directory".into())
        })?;

        Self::open(base.join("security").join(FILE_NAME))
    }

    /// Open a store at an explicit path. Useful for tests and controlled
    /// integration environments.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, PermissionError> {
        Ok(Self { path: path.into() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock_writes(&self) -> Result<StoreWriteLock, PermissionError> {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let parent = self.path.parent().ok_or_else(|| {
            PermissionError::InvalidData("permission path has no parent directory".into())
        })?;

        fs::create_dir_all(parent)?;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;

        let file_name = self.path.file_name().ok_or_else(|| {
            PermissionError::InvalidData("permission path has no filename".into())
        })?;

        let lock_path = parent.join(format!(".{}.lock", file_name.to_string_lossy()));

        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .mode(0o600)
            .open(lock_path)?;

        fs::set_permissions(
            parent.join(format!(".{}.lock", file_name.to_string_lossy())),
            fs::Permissions::from_mode(0o600),
        )?;

        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if result != 0 {
            return Err(PermissionError::Io(io::Error::last_os_error()));
        }

        Ok(StoreWriteLock { _file: file })
    }

    /// Return the approved maximum accuracy, or None when there is no grant.
    ///
    /// Missing files and missing application entries deny access.
    /// Corrupt or unsupported files return an error and must also be treated
    /// as denied by callers.
    pub fn grant_for(
        &self,
        application_id: &str,
    ) -> Result<Option<AccuracyLevel>, PermissionError> {
        validate_application_id(application_id)?;

        let data = self.read_store()?;
        let Some(grant) = data.applications.get(application_id) else {
            return Ok(None);
        };

        let level = AccuracyLevel::from_raw(grant.maximum_accuracy_level).ok_or(
            PermissionError::InvalidAccuracyLevel(grant.maximum_accuracy_level),
        )?;

        if level == AccuracyLevel::None {
            return Ok(None);
        }

        Ok(Some(level))
    }

    /// Check a request against an explicit grant.
    ///
    /// Returns the maximum accuracy the caller may use. The result is capped
    /// at the requested level; no grant always returns None.
    pub fn authorize(
        &self,
        application_id: &str,
        requested_accuracy: u32,
    ) -> Result<Option<AccuracyLevel>, PermissionError> {
        let requested = AccuracyLevel::from_raw(requested_accuracy)
            .ok_or(PermissionError::InvalidAccuracyLevel(requested_accuracy))?;

        if requested == AccuracyLevel::None {
            return Ok(None);
        }

        let Some(granted) = self.grant_for(application_id)? else {
            return Ok(None);
        };

        Ok(Some(std::cmp::min(granted, requested)))
    }

    /// Create or replace an explicit location grant.
    pub fn grant(
        &self,
        application_id: &str,
        maximum_accuracy: u32,
    ) -> Result<(), PermissionError> {
        validate_application_id(application_id)?;

        let level = AccuracyLevel::from_raw(maximum_accuracy)
            .ok_or(PermissionError::InvalidAccuracyLevel(maximum_accuracy))?;

        if level == AccuracyLevel::None {
            return Err(PermissionError::InvalidAccuracyLevel(maximum_accuracy));
        }

        let _lock = self.lock_writes()?;
        let mut data = self.read_store()?;
        data.applications.insert(
            application_id.to_owned(),
            LocationGrant {
                maximum_accuracy_level: level.as_raw(),
            },
        );

        self.write_store(&data)
    }

    /// Remove a grant. The application returns to the default-deny state.
    pub fn revoke(&self, application_id: &str) -> Result<(), PermissionError> {
        validate_application_id(application_id)?;

        let _lock = self.lock_writes()?;
        let mut data = self.read_store()?;
        data.applications.remove(application_id);
        self.write_store(&data)
    }

    /// List explicitly granted applications.
    pub fn grants(&self) -> Result<Vec<(String, AccuracyLevel)>, PermissionError> {
        let data = self.read_store()?;

        data.applications
            .into_iter()
            .map(|(id, grant)| {
                validate_application_id(&id)?;
                let level = AccuracyLevel::from_raw(grant.maximum_accuracy_level).ok_or(
                    PermissionError::InvalidAccuracyLevel(grant.maximum_accuracy_level),
                )?;
                if level == AccuracyLevel::None {
                    return Err(PermissionError::InvalidAccuracyLevel(0));
                }
                Ok((id, level))
            })
            .collect()
    }

    fn read_store(&self) -> Result<StoreFile, PermissionError> {
        let contents = match fs::read(&self.path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(StoreFile::default());
            }
            Err(error) => return Err(error.into()),
        };

        let data: StoreFile = serde_json::from_slice(&contents)
            .map_err(|error| PermissionError::InvalidData(error.to_string()))?;

        if data.version != STORE_VERSION {
            return Err(PermissionError::InvalidData(format!(
                "unsupported store version {}",
                data.version
            )));
        }

        for (id, grant) in &data.applications {
            validate_application_id(id)?;
            if AccuracyLevel::from_raw(grant.maximum_accuracy_level)
                .is_none_or(|level| level == AccuracyLevel::None)
            {
                return Err(PermissionError::InvalidAccuracyLevel(
                    grant.maximum_accuracy_level,
                ));
            }
        }

        Ok(data)
    }

    fn write_store(&self, data: &StoreFile) -> Result<(), PermissionError> {
        let parent = self.path.parent().ok_or_else(|| {
            PermissionError::InvalidData("permission path has no parent directory".into())
        })?;

        fs::create_dir_all(parent)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
        }

        let bytes = serde_json::to_vec_pretty(data)
            .map_err(|error| PermissionError::InvalidData(error.to_string()))?;

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| PermissionError::InvalidData(error.to_string()))?
            .as_nanos();

        let temporary = parent.join(format!(".{FILE_NAME}.{}-{nonce}.tmp", std::process::id()));

        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        let mut file = options.open(&temporary)?;
        let write_result = (|| -> io::Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&temporary, &self.path)?;
            fsync_directory(parent)?;
            Ok(())
        })();

        if write_result.is_err() {
            let _ = fs::remove_file(&temporary);
        }

        write_result.map_err(PermissionError::Io)
    }
}

fn validate_application_id(id: &str) -> Result<(), PermissionError> {
    if id.is_empty()
        || id.len() > 255
        || id.starts_with('.')
        || id.ends_with('.')
        || !id.contains('.')
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(PermissionError::InvalidApplicationId);
    }

    Ok(())
}

fn config_directory() -> Option<PathBuf> {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .map(|base| base.join("vanta"))
}

fn fsync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        fs::File::open(path)?.sync_all()
    }

    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();

            let path = env::temp_dir().join(format!(
                "vanta-permissions-test-{}-{nonce}",
                std::process::id()
            ));

            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn store(&self) -> PermissionStore {
            PermissionStore::open(self.0.join(FILE_NAME)).unwrap()
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_store_denies_by_default() {
        let directory = TestDirectory::new();
        let store = directory.store();

        assert_eq!(store.grant_for("org.example.Maps").unwrap(), None);
        assert_eq!(store.authorize("org.example.Maps", 5).unwrap(), None);
    }

    #[test]
    fn explicit_grant_authorizes_only_up_to_its_accuracy() {
        let directory = TestDirectory::new();
        let store = directory.store();

        store.grant("org.example.Maps", 3).unwrap();

        assert_eq!(
            store.authorize("org.example.Maps", 5).unwrap(),
            Some(AccuracyLevel::Neighborhood)
        );
        assert_eq!(
            store.authorize("org.example.Maps", 2).unwrap(),
            Some(AccuracyLevel::City)
        );
    }

    #[test]
    fn revocation_returns_application_to_default_deny() {
        let directory = TestDirectory::new();
        let store = directory.store();

        store.grant("org.example.Maps", 5).unwrap();
        store.revoke("org.example.Maps").unwrap();

        assert_eq!(store.grant_for("org.example.Maps").unwrap(), None);
    }

    #[test]
    fn corrupt_store_fails_closed() {
        let directory = TestDirectory::new();
        let store = directory.store();

        fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        fs::write(store.path(), b"{not valid json").unwrap();

        assert!(store.authorize("org.example.Maps", 5).is_err());
    }

    #[test]
    fn invalid_accuracy_is_rejected() {
        let directory = TestDirectory::new();
        let store = directory.store();

        assert!(store.grant("org.example.Maps", 99).is_err());
        assert!(store.authorize("org.example.Maps", 99).is_err());
    }

    #[test]
    fn invalid_application_ids_are_rejected() {
        let directory = TestDirectory::new();
        let store = directory.store();

        assert!(store.grant("../untrusted", 2).is_err());
        assert!(store.grant("", 2).is_err());
        assert!(store.grant("not-an-app-id", 2).is_err());
    }

    #[test]
    fn grants_are_persistent_across_store_instances() {
        let directory = TestDirectory::new();
        let first = directory.store();

        first.grant("org.example.Maps", 4).unwrap();

        let second = directory.store();
        assert_eq!(
            second.grant_for("org.example.Maps").unwrap(),
            Some(AccuracyLevel::Street)
        );
    }
}
