//! Per-account persistence for locally imported (unsigned) OctoSense mini-apps.
//!
//! Each saved import stores a frozen copy of the admitted bundle under the
//! account's private data directory together with the reviewed metadata
//! (`manifest.id`, `version`, `capabilities`, `bundle_blake3`, full directory
//! `blake3` digest, original source folder path, and approved Matrix room).
//! Re-opening verifies every byte and bound field before launching; tampering
//! on disk fails closed and requires re-importing and reviewing the bundle.
use super::package::{Package, copy_bundle_dir};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const STORE_VERSION: u32 = 1;
const INDEX_FILE: &str = "index.json";
const BUNDLES_DIR: &str = "bundles";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedApp {
    pub id: String,
    pub name: String,
    pub version: String,
    pub source_path: String,
    pub room: Option<String>,
    pub capabilities: Vec<String>,
    pub bundle_blake3: String,
    pub snapshot_digest: String,
    pub bundle_key: String,
    pub updated_at_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct StoreIndex {
    version: u32,
    apps: Vec<ImportedApp>,
}

fn account_dir(base: &Path, account: &str) -> PathBuf {
    let key = blake3::hash(account.as_bytes()).to_hex().to_string();
    base.join("miniapps/local_imports").join(key)
}

fn bundle_key_for(app_id: &str) -> String {
    blake3::hash(app_id.as_bytes()).to_hex().to_string()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

fn sort_apps(apps: &mut [ImportedApp]) {
    apps.sort_by(|a, b| {
        b.updated_at_ms
            .cmp(&a.updated_at_ms)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn read_index(base: &Path, account: &str) -> StoreIndex {
    let path = account_dir(base, account).join(INDEX_FILE);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return StoreIndex {
            version: STORE_VERSION,
            apps: Vec::new(),
        };
    };
    let Ok(mut index) = serde_json::from_str::<StoreIndex>(&raw) else {
        return StoreIndex {
            version: STORE_VERSION,
            apps: Vec::new(),
        };
    };
    if index.version != STORE_VERSION {
        return StoreIndex {
            version: STORE_VERSION,
            apps: Vec::new(),
        };
    }
    sort_apps(&mut index.apps);
    index
}

fn write_index(base: &Path, account: &str, index: &StoreIndex) -> Result<(), String> {
    use std::io::Write;
    let dir = account_dir(base, account);
    std::fs::create_dir_all(&dir).map_err(|_| "Could not create local mini-app store")?;
    let path = dir.join(INDEX_FILE);
    let temporary = dir.join(format!("index.{}.tmp", uuid::Uuid::new_v4()));
    let payload = serde_json::to_vec_pretty(index).map_err(|_| "Could not encode local mini-app store")?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut file = options.open(&temporary)?;
        file.write_all(&payload)?;
        file.sync_all()?;
        std::fs::rename(&temporary, &path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(|_| "Could not save local mini-app import".into())
}

pub fn list(account: &str) -> Vec<ImportedApp> {
    list_in(&crate::app_data_dir(), account)
}

pub fn get(account: &str, app_id: &str) -> Option<ImportedApp> {
    get_in(&crate::app_data_dir(), account, app_id)
}

pub fn save(
    account: &str,
    package: &Package,
    source_path: &Path,
    room: Option<&str>,
) -> Result<ImportedApp, String> {
    save_in(&crate::app_data_dir(), account, package, source_path, room)
}

pub fn load(account: &str, app_id: &str, snapshots: &Path) -> Result<(ImportedApp, Package), String> {
    load_in(&crate::app_data_dir(), account, app_id, snapshots)
}

pub fn touch(account: &str, app_id: &str) -> Result<(), String> {
    touch_in(&crate::app_data_dir(), account, app_id)
}

pub fn remove(account: &str, app_id: &str) -> Result<bool, String> {
    remove_in(&crate::app_data_dir(), account, app_id)
}

pub(crate) fn list_in(base: &Path, account: &str) -> Vec<ImportedApp> {
    read_index(base, account).apps
}

pub(crate) fn get_in(base: &Path, account: &str, app_id: &str) -> Option<ImportedApp> {
    read_index(base, account)
        .apps
        .into_iter()
        .find(|entry| entry.id == app_id)
}

pub(crate) fn save_in(
    base: &Path,
    account: &str,
    package: &Package,
    source_path: &Path,
    room: Option<&str>,
) -> Result<ImportedApp, String> {
    if package.builtin_id().is_some() || package.is_verified() {
        return Err("Only local unsigned imports can be saved here".into());
    }
    if crate::system_apps::is_reserved(&package.manifest.id) {
        return Err("This app id belongs to Rinx's built-in catalog".into());
    }
    let normalized_room = match room.map(str::trim).filter(|r| !r.is_empty()) {
        Some(room_id) => Some(
            ruma::RoomId::parse(room_id)
                .map_err(|_| "Invalid Matrix room ID")?
                .to_string(),
        ),
        None => None,
    };

    let snapshot_digest = octosense_app_contract::digest_dir(&package.root)?;
    let bundle_key = bundle_key_for(&package.manifest.id);
    let bundles_dir = account_dir(base, account).join(BUNDLES_DIR);
    std::fs::create_dir_all(&bundles_dir).map_err(|e| e.to_string())?;

    let staging = bundles_dir.join(format!("{bundle_key}.{}.tmp", uuid::Uuid::new_v4()));
    std::fs::create_dir(&staging).map_err(|e| e.to_string())?;
    let copy_result = copy_bundle_dir(&package.root, &staging).and_then(|()| {
        let copied_digest = octosense_app_contract::digest_dir(&staging)?;
        if copied_digest != snapshot_digest {
            return Err("Imported bundle changed while saving".into());
        }
        Ok(())
    });
    if let Err(error) = copy_result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }

    let destination = bundles_dir.join(&bundle_key);
    let backup = bundles_dir.join(format!("{bundle_key}.{}.old", uuid::Uuid::new_v4()));
    let had_previous = destination.exists();
    if had_previous {
        if let Err(error) = std::fs::rename(&destination, &backup) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error.to_string());
        }
    }
    if let Err(error) = std::fs::rename(&staging, &destination) {
        let _ = std::fs::remove_dir_all(&staging);
        if had_previous {
            let _ = std::fs::rename(&backup, &destination);
        }
        return Err(error.to_string());
    }

    let mut index = read_index(base, account);
    index.version = STORE_VERSION;
    index.apps.retain(|existing| existing.id != package.manifest.id);
    let record = ImportedApp {
        id: package.manifest.id.clone(),
        name: package.manifest.name.clone(),
        version: package.manifest.version.clone(),
        source_path: source_path.to_string_lossy().into_owned(),
        room: normalized_room,
        capabilities: package.manifest.capabilities.clone(),
        bundle_blake3: package.manifest.integrity.bundle_blake3.clone(),
        snapshot_digest,
        bundle_key,
        updated_at_ms: now_ms(),
    };
    index.apps.push(record.clone());
    sort_apps(&mut index.apps);

    if let Err(error) = write_index(base, account, &index) {
        let _ = std::fs::remove_dir_all(&destination);
        if had_previous {
            let _ = std::fs::rename(&backup, &destination);
        }
        return Err(error);
    }
    if had_previous {
        let _ = std::fs::remove_dir_all(&backup);
    }
    Ok(record)
}

pub(crate) fn load_in(
    base: &Path,
    account: &str,
    app_id: &str,
    snapshots: &Path,
) -> Result<(ImportedApp, Package), String> {
    let entry = get_in(base, account, app_id)
        .ok_or_else(|| "Saved local mini app was not found".to_string())?;
    if crate::system_apps::is_reserved(&entry.id) {
        return Err("This app id belongs to Rinx's built-in catalog".into());
    }
    let expected_key = bundle_key_for(&entry.id);
    if entry.bundle_key != expected_key {
        return Err("Saved local import record is invalid; import and review it again.".into());
    }
    let bundle_dir = account_dir(base, account).join(BUNDLES_DIR).join(&entry.bundle_key);
    if !bundle_dir.is_dir() {
        return Err("Saved local mini-app files are missing; import and review it again.".into());
    }
    let package = Package::load_in(&bundle_dir, snapshots)?;
    let actual_digest = octosense_app_contract::digest_dir(&package.root)?;
    if package.manifest.id != entry.id
        || package.manifest.version != entry.version
        || package.manifest.capabilities != entry.capabilities
        || package.manifest.integrity.bundle_blake3 != entry.bundle_blake3
        || actual_digest != entry.snapshot_digest
    {
        return Err("Saved local import changed on disk; import and review it again.".into());
    }
    Ok((entry, package))
}

pub(crate) fn touch_in(base: &Path, account: &str, app_id: &str) -> Result<(), String> {
    let mut index = read_index(base, account);
    let Some(entry) = index.apps.iter_mut().find(|entry| entry.id == app_id) else {
        return Ok(());
    };
    entry.updated_at_ms = now_ms();
    sort_apps(&mut index.apps);
    write_index(base, account, &index)
}

pub(crate) fn remove_in(base: &Path, account: &str, app_id: &str) -> Result<bool, String> {
    let mut index = read_index(base, account);
    let before = index.apps.len();
    let mut removed_keys = Vec::new();
    index.apps.retain(|entry| {
        if entry.id == app_id {
            removed_keys.push(entry.bundle_key.clone());
            false
        } else {
            true
        }
    });
    if index.apps.len() == before {
        return Ok(false);
    }
    write_index(base, account, &index)?;
    let bundles_dir = account_dir(base, account).join(BUNDLES_DIR);
    for key in removed_keys {
        if key == bundle_key_for(app_id) {
            let _ = std::fs::remove_dir_all(bundles_dir.join(key));
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example_bundle() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/miniapps/matrix-octos-script")
    }

    #[test]
    fn saved_local_imports_persist_per_account_and_survive_source_deletion() {
        let base = tempfile::tempdir().unwrap();
        let source_temp = tempfile::tempdir().unwrap();
        let source_copy = source_temp.path().join("demo-bundle");
        std::fs::create_dir(&source_copy).unwrap();
        copy_bundle_dir(&example_bundle(), &source_copy).unwrap();

        let snapshots = base.path().join("snapshots");
        let package = Package::load_in(&source_copy, &snapshots).unwrap();
        let saved = save_in(
            base.path(),
            "@alice:example.org",
            &package,
            &source_copy,
            Some("!obs:example.org"),
        )
        .unwrap();
        assert_eq!(saved.id, "matrix-octos-script");
        assert_eq!(saved.room.as_deref(), Some("!obs:example.org"));
        assert_eq!(saved.source_path, source_copy.to_string_lossy());

        // Account isolation: Bob sees none of Alice's saved imports.
        assert!(list_in(base.path(), "@bob:example.org").is_empty());
        assert_eq!(list_in(base.path(), "@alice:example.org").len(), 1);

        // Removing the original source folder does not break reopening the frozen saved bundle.
        std::fs::remove_dir_all(&source_copy).unwrap();
        let (loaded_entry, loaded_pkg) =
            load_in(base.path(), "@alice:example.org", "matrix-octos-script", &snapshots).unwrap();
        assert_eq!(loaded_entry.room.as_deref(), Some("!obs:example.org"));
        assert_eq!(loaded_pkg.manifest.id, "matrix-octos-script");
        assert!(loaded_pkg.script);

        // Removing deletes both index entry and stored frozen bundle.
        assert!(remove_in(base.path(), "@alice:example.org", "matrix-octos-script").unwrap());
        assert!(list_in(base.path(), "@alice:example.org").is_empty());
        assert!(!account_dir(base.path(), "@alice:example.org")
            .join(BUNDLES_DIR)
            .join(&saved.bundle_key)
            .exists());
    }

    #[test]
    fn tampered_saved_local_import_is_rejected_on_load() {
        let base = tempfile::tempdir().unwrap();
        let snapshots = base.path().join("snapshots");
        let source = example_bundle();
        let package = Package::load_in(&source, &snapshots).unwrap();
        let saved = save_in(base.path(), "@alice:example.org", &package, &source, None).unwrap();

        let stored_script = account_dir(base.path(), "@alice:example.org")
            .join(BUNDLES_DIR)
            .join(&saved.bundle_key)
            .join("main.splash");
        std::fs::write(&stored_script, "Label {text: \"Tampered\"}").unwrap();

        let err = load_in(base.path(), "@alice:example.org", &saved.id, &snapshots)
            .err()
            .expect("tampered frozen bundle must be rejected");
        assert!(!err.is_empty());
    }

    #[test]
    fn reimporting_same_app_id_updates_room_and_source_in_place() {
        let base = tempfile::tempdir().unwrap();
        let snapshots = base.path().join("snapshots");
        let source = example_bundle();
        let package = Package::load_in(&source, &snapshots).unwrap();

        save_in(base.path(), "@alice:example.org", &package, &source, Some("!old:example.org")).unwrap();
        save_in(base.path(), "@alice:example.org", &package, &source, Some("!new:example.org")).unwrap();

        let entries = list_in(base.path(), "@alice:example.org");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].room.as_deref(), Some("!new:example.org"));
    }
}
