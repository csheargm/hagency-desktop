//! The device's side of the catalog: verify, list, install, remove, and
//! refuse to run what has been withdrawn. Refusal-first, as App Hub's own
//! device client: a catalog that does not verify is not a catalog, and a
//! bundle whose bytes do not match its entry is never installed.
use super::github_catalog::{self, component_identity_and_status};
use super::index::{About, Catalog, Entry, Status, CATALOG_SCHEMA};
use super::publishers::CatalogPublishers;
use super::signing::{verify_catalog, PublisherKeys};
use octosense_app_contract::{
    admit_digest, check_reserved_id, digest_dir, policy, verify_manifest, AppManifest, AppPolicy,
    HostLimits, SignatureVerifier, MANIFEST_FILE,
};
use std::path::{Path, PathBuf};

/// How stale a held catalog may be before installs stop. Running apps are
/// unaffected: a device kept offline must not become a place a withdrawal
/// never reaches.
pub const CATALOG_FRESHNESS_DAYS: u64 = 14;

/// Days from a catalog's `published` date (ISO 8601, date part) to `today`.
/// None when either date does not parse: an unreadable date is stale.
pub fn days_between(published: &str, today: &str) -> Option<u64> {
    fn ordinal(date: &str) -> Option<i64> {
        let mut parts = date.get(..10)?.split('-');
        let y: i64 = parts.next()?.parse().ok()?;
        let m: i64 = parts.next()?.parse().ok()?;
        let d: i64 = parts.next()?.parse().ok()?;
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return None;
        }
        let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * m + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        Some(era * 146_097 + doe)
    }
    let a = ordinal(published)?;
    let b = ordinal(today)?;
    Some((b - a).max(0) as u64)
}

/// A catalog that verified, with the text it verified as.
#[derive(Clone)]
struct Held {
    catalog: Catalog,
    json: String,
    signing_bytes: Vec<u8>,
}

#[derive(Clone)]
pub struct Store {
    /// The anchor this build trusts.
    anchor_public_hex: String,
    /// Where installed apps live: one directory per app id.
    app_data_root: PathBuf,
    limits: HostLimits,
    held: Option<Held>,
    github_catalog_required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    Installable,
    Installed { version: String },
    /// Installed, but the catalog no longer offers this version.
    Withdrawn { reason: String },
}

#[derive(Clone, Debug)]
pub struct Listing {
    pub app_id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    /// From the manifest: what the app will be allowed to do.
    pub permissions: Vec<String>,
    /// What the publisher wrote, as far as Rinx shows it. None without a
    /// listing, or with one Rinx cannot read ([`Entry::about`] says why).
    pub about: Option<About>,
    /// The hub's artifact path for this version, relative to the catalog.
    pub artifact: String,
    pub availability: Availability,
}

impl Store {
    pub fn new(anchor_public_hex: &str, app_data_root: &Path, limits: HostLimits) -> Self {
        Store {
            anchor_public_hex: anchor_public_hex.to_string(),
            app_data_root: app_data_root.to_path_buf(),
            limits,
            held: None,
            github_catalog_required: false,
        }
    }

    /// Select the GitHub-attested v2 channel. Legacy documents are refused even
    /// before this store has seen its first valid v2 catalog.
    pub fn with_github_catalog(mut self) -> Self {
        self.github_catalog_required = true;
        self.held = None;
        self
    }

    /// Clone this store's authenticated catalog and trust mode for an isolated
    /// staging install root.
    pub fn for_install_root(&self, app_data_root: &Path) -> Self {
        let mut staged = self.clone();
        staged.app_data_root = app_data_root.to_path_buf();
        staged
    }

    /// Accept a catalog if it verifies and is not older than the one held.
    /// The sequence check stops a replayed catalog un-withdrawing an app.
    pub fn accept_catalog(&mut self, json: &str) -> Result<(), String> {
        let (catalog, signing_bytes) = if self.github_catalog_required {
            let verified = github_catalog::verify_document(json.as_bytes())?;
            let signing_bytes = verified.catalog().signing_bytes()?;
            (verified.into_catalog(), signing_bytes)
        } else {
            let value: serde_json::Value =
                serde_json::from_str(json).map_err(|e| format!("catalog is not valid: {e}"))?;
            let schema = value.get("schema").and_then(serde_json::Value::as_u64);
            if schema != Some(u64::from(CATALOG_SCHEMA)) {
                return Err(format!(
                    "catalog schema {} is not {CATALOG_SCHEMA}",
                    value.get("schema").cloned().unwrap_or_default()
                ));
            }
            verify_catalog(&value, &self.anchor_public_hex)?;
            let signing_bytes = super::index::signing_bytes_of(&value)?;
            let catalog: Catalog =
                serde_json::from_value(value).map_err(|e| format!("catalog is not valid: {e}"))?;
            if catalog
                .entries
                .iter()
                .any(|e| e.manifest.integrity.github.is_some())
            {
                CatalogPublishers::from_catalog(&catalog)?;
            }
            (catalog, signing_bytes)
        };
        self.accept_authenticated_catalog(catalog, json.to_string(), signing_bytes)
    }

    fn accept_authenticated_catalog(
        &mut self,
        catalog: Catalog,
        json: String,
        signing_bytes: Vec<u8>,
    ) -> Result<(), String> {
        if catalog.schema != CATALOG_SCHEMA {
            return Err(format!(
                "catalog schema {} is not {CATALOG_SCHEMA}",
                catalog.schema
            ));
        }
        if let Some(held) = &self.held {
            if catalog.sequence < held.catalog.sequence {
                return Err(format!(
                    "refusing catalog {} older than the one held ({})",
                    catalog.sequence, held.catalog.sequence
                ));
            }
            if catalog.sequence == held.catalog.sequence && signing_bytes != held.signing_bytes {
                return Err("The Hub changed an existing catalog sequence".into());
            }
            if self.github_catalog_required {
                verify_history_extension(&held.catalog, &catalog)?;
            }
        }
        self.held = Some(Held {
            catalog,
            json,
            signing_bytes,
        });
        Ok(())
    }

    pub fn catalog(&self) -> Option<&Catalog> {
        self.held.as_ref().map(|h| &h.catalog)
    }

    /// The held catalog's text, exactly as it verified.
    pub fn catalog_json(&self) -> Option<&str> {
        self.held.as_ref().map(|h| h.json.as_str())
    }

    /// The bytes the held catalog's signature covers.
    pub fn catalog_signing_bytes(&self) -> Option<&[u8]> {
        self.held.as_ref().map(|h| h.signing_bytes.as_slice())
    }

    /// How old the held catalog is on `today` (ISO date). None without one.
    pub fn catalog_age_days(&self, today: &str) -> Option<u64> {
        let catalog = self.catalog()?;
        Some(days_between(&catalog.published, today).unwrap_or(u64::MAX))
    }

    /// Whether installs are allowed on `today`: a catalog must be held and
    /// within the freshness window.
    pub fn installs_allowed(&self, today: &str) -> Result<(), String> {
        match self.catalog_age_days(today) {
            None => Err("no catalog has been accepted".into()),
            Some(age) if age > CATALOG_FRESHNESS_DAYS => Err(format!(
                "the catalog is {age} days old; installs pause until the hub is reachable again"
            )),
            Some(_) => Ok(()),
        }
    }

    /// Everything to show, newest entry per app, with what is installed.
    pub fn listings(&self) -> Vec<Listing> {
        let Some(catalog) = self.catalog() else {
            return Vec::new();
        };
        let mut out: Vec<Listing> = Vec::new();
        // Newest entry per app: the catalog appends, so walk it backwards.
        for entry in catalog.entries.iter().rev() {
            if out.iter().any(|l| l.app_id == entry.app_id()) {
                continue;
            }
            let installed = self.installed_version(entry.app_id());
            let availability = match (&entry.status, installed) {
                (Status::Withdrawn(reason), _) => Availability::Withdrawn { reason: reason.clone() },
                (_, Some(version)) => Availability::Installed { version },
                (_, None) => Availability::Installable,
            };
            out.push(Listing {
                app_id: entry.app_id().to_string(),
                name: entry.manifest.name.clone(),
                version: entry.version().to_string(),
                publisher: entry.publisher.clone(),
                permissions: entry.permissions_summary(),
                about: entry.about().ok().flatten(),
                artifact: entry.artifact.clone(),
                availability,
            });
        }
        out
    }

    /// The publisher keys the held catalog carries. The catalog is signed,
    /// so they are as trustworthy as the catalog itself.
    pub fn publisher_keys(&self) -> PublisherKeys {
        let mut keys = PublisherKeys::new();
        if let Some(catalog) = self.catalog() {
            for entry in &catalog.entries {
                if !entry.publisher_key.is_empty() {
                    keys = keys.with(&entry.publisher, &entry.publisher_key);
                }
            }
        }
        keys
    }

    /// The newest entry for an app.
    pub fn entry(&self, app_id: &str) -> Option<&Entry> {
        self.catalog()?.entries.iter().rev().find(|e| e.app_id() == app_id)
    }

    /// The catalog's entry for exactly this version of an app.
    pub fn release(&self, app_id: &str, version: &str) -> Result<&Entry, String> {
        let catalog = self.catalog().ok_or("no catalog has been accepted")?;
        let mut matches = catalog
            .entries
            .iter()
            .filter(|e| e.app_id() == app_id && e.version() == version);
        let entry = matches.next().ok_or_else(|| {
            format!("{app_id} {version} is not in the verified catalog; refresh the App Hub")
        })?;
        if matches.next().is_some() {
            return Err(format!(
                "{app_id} {version} has ambiguous catalog entries; refresh the App Hub"
            ));
        }
        Ok(entry)
    }

    pub fn install_dir(&self, app_id: &str) -> PathBuf {
        self.app_data_root.join(app_id).join("bundle")
    }

    /// The installed version, read from the app's own copy of its manifest.
    pub fn installed_version(&self, app_id: &str) -> Option<String> {
        let json = std::fs::read_to_string(self.install_dir(app_id).join(MANIFEST_FILE)).ok()?;
        AppManifest::parse(&json).ok().map(|m| m.version)
    }

    /// Admit a bundle unpacked at `staged`, then move it into place. Returns
    /// what the app will be allowed to do.
    ///
    /// The order matters: the entry must offer this version, the staged
    /// bytes must hash to what the entry says, the manifest must be the
    /// entry's manifest, and only then does the policy resolve.
    pub fn install_staged(
        &self,
        app_id: &str,
        staged: &Path,
        verifier: &dyn SignatureVerifier,
        today: &str,
    ) -> Result<AppPolicy, String> {
        self.installs_allowed(today)?;
        if app_id.starts_with("os.") {
            return Err(format!("{app_id} names a system app, which no store may install"));
        }
        check_reserved_id(app_id)?;
        let entry = self
            .entry(app_id)
            .ok_or_else(|| format!("{app_id} is not in the catalog"))?;
        if let Status::Withdrawn(reason) = &entry.status {
            return Err(format!("{app_id} has been withdrawn: {reason}"));
        }
        let digest = digest_dir(staged)?;
        if !digest.eq_ignore_ascii_case(&entry.manifest.integrity.bundle_blake3) {
            return Err(format!(
                "the downloaded bundle hashes to {digest}, the catalog says {}",
                entry.manifest.integrity.bundle_blake3
            ));
        }
        let staged_manifest = std::fs::read_to_string(staged.join(MANIFEST_FILE))
            .map_err(|e| format!("the bundle has no manifest: {e}"))?;
        let staged_manifest = AppManifest::parse(&staged_manifest)?;
        if !same_manifest(&staged_manifest, &entry.manifest)? {
            return Err("the bundle's manifest is not the one the catalog admitted".into());
        }
        verify_manifest(&entry.manifest, verifier)?;
        admit_digest(&staged_manifest, &digest, &self.publisher_keys())?;
        let policy = policy::resolve(&entry.manifest, &self.limits)?;

        let target = self.install_dir(app_id);
        if target.exists() {
            std::fs::remove_dir_all(&target)
                .map_err(|e| format!("cannot replace the installed app: {e}"))?;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        copy_tree(staged, &target)?;
        Ok(policy)
    }

    /// Remove an app and everything stored under its directory.
    pub fn remove(&self, app_id: &str) -> Result<(), String> {
        let dir = self.app_data_root.join(app_id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("cannot remove {app_id}: {e}"))?;
        }
        Ok(())
    }

    /// May this installed app run right now? The installed version must be
    /// offered by the verified catalog (a withdrawal of it stops it; a newer
    /// offered version does not), and its installed manifest, digest and
    /// signature/provenance must still verify.
    pub fn may_run(&self, app_id: &str) -> Result<AppPolicy, String> {
        if self.catalog().is_none() {
            return Err("no catalog has been accepted".into());
        }
        let installed = self
            .installed_version(app_id)
            .ok_or_else(|| format!("{app_id} is not installed"))?;
        let entry = self.release(app_id, &installed)?;
        if let Status::Withdrawn(reason) = &entry.status {
            return Err(format!("{app_id} was withdrawn: {reason}"));
        }
        let bundle = self.install_dir(app_id);
        let text = std::fs::read_to_string(bundle.join(MANIFEST_FILE))
            .map_err(|e| format!("the installed bundle has no manifest: {e}"))?;
        let local = AppManifest::parse(&text)?;
        if !same_manifest(&local, &entry.manifest)? {
            return Err("Installed manifest differs from the verified catalog".into());
        }
        admit_digest(&local, &digest_dir(&bundle)?, &self.publisher_keys())?;
        policy::resolve(&entry.manifest, &self.limits)
    }
}

/// A newer authenticated v2 catalog may withdraw history, never erase, reorder
/// or rewrite it to reset a locally recorded publisher identity.
fn verify_history_extension(held: &Catalog, next: &Catalog) -> Result<(), String> {
    verify_component_history(held, next)?;
    let mut cursor = 0;
    for previous in &held.entries {
        let Some((offset, entry)) = next.entries[cursor..]
            .iter()
            .enumerate()
            .find(|(_, e)| e.app_id() == previous.app_id() && e.version() == previous.version())
        else {
            return Err("v2 catalog removes or reorders recorded publisher history".into());
        };
        cursor += offset + 1;
        let mut allowed = previous.clone();
        if matches!(
            (&previous.status, &entry.status),
            (Status::Offered, Status::Withdrawn(reason))
                if !reason.trim().is_empty() && reason.len() <= 4096
        ) {
            allowed.status = entry.status.clone();
        }
        if serde_json::to_value(&allowed).map_err(|e| e.to_string())?
            != serde_json::to_value(entry).map_err(|e| e.to_string())?
        {
            return Err("v2 catalog rewrites recorded publisher history".into());
        }
    }
    Ok(())
}

/// Every component version held stays, in order, unchanged except for a
/// withdrawal with a non-empty reason.
fn verify_component_history(held: &Catalog, next: &Catalog) -> Result<(), String> {
    let mut cursor = 0;
    for previous in &held.components {
        let (prev_id, prev_ver, prev_status) = component_identity_and_status(previous)?;
        let mut matched = None;
        for (offset, candidate) in next.components[cursor..].iter().enumerate() {
            let (cand_id, cand_ver, cand_status) = component_identity_and_status(candidate)?;
            if cand_id == prev_id && cand_ver == prev_ver {
                matched = Some((offset, candidate, cand_status));
                break;
            }
        }
        let Some((offset, entry, entry_status)) = matched else {
            return Err("v2 catalog removes or reorders recorded component history".into());
        };
        cursor += offset + 1;
        let mut allowed = previous.clone();
        if matches!(
            (&prev_status, &entry_status),
            (Status::Offered, Status::Withdrawn(reason))
                if !reason.trim().is_empty() && reason.len() <= 4096
        ) {
            if let Some(obj) = allowed.as_object_mut() {
                obj.insert(
                    "status".into(),
                    serde_json::to_value(&entry_status).map_err(|e| e.to_string())?,
                );
            }
        }
        if &allowed != entry {
            return Err("v2 catalog rewrites recorded component history".into());
        }
    }
    Ok(())
}

fn same_manifest(a: &AppManifest, b: &AppManifest) -> Result<bool, String> {
    Ok(serde_json::to_value(a).map_err(|e| e.to_string())?
        == serde_json::to_value(b).map_err(|e| e.to_string())?)
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let target = to.join(entry.file_name());
        if kind.is_symlink() {
            return Err("a bundle may not hold a symlink".into());
        }
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::{sign_manifest, HubKey, Source as EntrySource};
    use serde_json::json;

    fn signed_legacy(sequence: u64, anchor: &HubKey, working: &HubKey, entries: Vec<Entry>) -> String {
        let mut catalog = Catalog::new(sequence, &crate::hub::today(), entries);
        working
            .sign_catalog(&mut catalog, &anchor.certify(&working.public_hex()).unwrap())
            .unwrap();
        serde_json::to_string(&catalog).unwrap()
    }

    fn sample_entry(app_id: &str, version: &str, publisher: &HubKey, bundle_dir: &Path) -> Entry {
        std::fs::create_dir_all(bundle_dir).unwrap();
        std::fs::write(bundle_dir.join("main.splash"), format!("Label{{text:\"{version}\"}}")).unwrap();
        let mut manifest = AppManifest::parse(
            &json!({
                "schema": 1,
                "id": app_id,
                "name": "Sample",
                "version": version,
                "integrity": {"bundle_blake3": ""}
            })
            .to_string(),
        )
        .unwrap();
        manifest.integrity.bundle_blake3 = digest_dir(bundle_dir).unwrap();
        sign_manifest(publisher, &mut manifest, "pub-a").unwrap();
        std::fs::write(
            bundle_dir.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        Entry {
            manifest,
            listing: None,
            tools: Vec::new(),
            artifact: format!("artifacts/{app_id}-{version}.bundle"),
            publisher: "pub-a".into(),
            publisher_key: publisher.public_hex(),
            source: EntrySource {
                repository: "https://github.com/example/sample".into(),
                commit: "a".repeat(40),
            },
            status: Status::Offered,
            admitted: "2026-12-05".into(),
        }
    }

    #[test]
    fn v2_required_rejects_valid_legacy_even_before_first_success() {
        let dir = tempfile::tempdir().unwrap();
        let anchor = HubKey::generate();
        let working = HubKey::generate();
        let legacy = signed_legacy(3, &anchor, &working, vec![]);
        let mut store =
            Store::new(&anchor.public_hex(), dir.path(), HostLimits::default()).with_github_catalog();
        assert!(store.accept_catalog(&legacy).is_err());
        assert!(store
            .accept_catalog(
                r#"{"schema":2,"kind":"github-attested-catalog","catalog":"e30=","attestation":{}}"#
            )
            .is_err());
        assert!(store.accept_catalog(&legacy).is_err());
        assert!(store.catalog().is_none());
    }

    #[test]
    fn authenticated_catalogs_cannot_roll_back_or_equivocate_at_a_sequence() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new("", dir.path(), HostLimits::default()).with_github_catalog();
        let current = Catalog::new(5, "2026-12-05", vec![]);
        let sb = current.signing_bytes().unwrap();
        store
            .accept_authenticated_catalog(current.clone(), "{}".into(), sb.clone())
            .unwrap();
        store
            .accept_authenticated_catalog(current, "{}".into(), sb)
            .unwrap();
        let older = Catalog::new(4, "2026-12-05", vec![]);
        let older_sb = older.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(older, "{}".into(), older_sb)
            .is_err());
        let equiv = Catalog::new(5, "2026-12-06", vec![]);
        let equiv_sb = equiv.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(equiv, "{}".into(), equiv_sb)
            .is_err());
        assert_eq!(store.catalog().unwrap().sequence, 5);
    }

    #[test]
    fn v2_history_cannot_be_removed_rewritten_reordered_or_reoffered() {
        let dir = tempfile::tempdir().unwrap();
        let publisher = HubKey::generate();
        let e1 = sample_entry("example.one", "1.0.0", &publisher, &dir.path().join("b1"));
        let e2 = sample_entry("example.two", "1.0.0", &publisher, &dir.path().join("b2"));
        let base = Catalog::new(10, "2026-12-05", vec![e1, e2]);
        let mut store = Store::new("", dir.path(), HostLimits::default()).with_github_catalog();
        let base_sb = base.signing_bytes().unwrap();
        store
            .accept_authenticated_catalog(base.clone(), "{}".into(), base_sb)
            .unwrap();

        let mut next = base.clone();
        next.sequence += 1;

        let mut removed = next.clone();
        removed.entries.remove(0);
        let sb = removed.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(removed, "{}".into(), sb)
            .is_err());

        let mut swapped = next.clone();
        swapped.entries.swap(0, 1);
        let sb = swapped.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(swapped, "{}".into(), sb)
            .is_err());

        let mut rewritten = next.clone();
        rewritten.entries[0].publisher = "attacker".into();
        let sb = rewritten.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(rewritten, "{}".into(), sb)
            .is_err());

        // Empty withdrawal reason is refused.
        let mut blank_withdraw = next.clone();
        blank_withdraw.entries[0].status = Status::Withdrawn("   ".into());
        let sb = blank_withdraw.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(blank_withdraw, "{}".into(), sb)
            .is_err());

        // Non-empty withdrawal is allowed, but re-offering is refused.
        next.entries[0].status = Status::Withdrawn("Security recall".into());
        let sb = next.signing_bytes().unwrap();
        store
            .accept_authenticated_catalog(next.clone(), "{}".into(), sb)
            .unwrap();

        let mut reoffered = next.clone();
        reoffered.sequence += 1;
        reoffered.entries[0].status = Status::Offered;
        let sb = reoffered.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(reoffered, "{}".into(), sb)
            .is_err());
    }

    #[test]
    fn v2_component_history_cannot_be_removed_rewritten_reordered_or_reoffered() {
        let dir = tempfile::tempdir().unwrap();
        let comp = |id: &str| {
            json!({
                "component": {"id": id, "version": "1.0.0", "wasm_blake3": "a".repeat(64)},
                "status": {"state": "offered"}
            })
        };
        let mut base = Catalog::new(5, "2026-12-05", vec![]);
        base.components = vec![comp("org.example.one"), comp("org.example.two")];
        let mut store = Store::new("", dir.path(), HostLimits::default()).with_github_catalog();
        let sb = base.signing_bytes().unwrap();
        store
            .accept_authenticated_catalog(base.clone(), "{}".into(), sb)
            .unwrap();

        let mut next = base.clone();
        next.sequence += 1;

        let mut removed = next.clone();
        removed.components.remove(0);
        let sb = removed.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(removed, "{}".into(), sb)
            .is_err());

        let mut swapped = next.clone();
        swapped.components.swap(0, 1);
        let sb = swapped.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(swapped, "{}".into(), sb)
            .is_err());

        let mut rewritten = next.clone();
        rewritten.components[0]["component"]["wasm_blake3"] = json!("b".repeat(64));
        let sb = rewritten.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(rewritten, "{}".into(), sb)
            .is_err());

        next.components[0]["status"] = json!({"state": "withdrawn", "reason": "Buggy"});
        let sb = next.signing_bytes().unwrap();
        store
            .accept_authenticated_catalog(next.clone(), "{}".into(), sb)
            .unwrap();

        let mut reoffered = next.clone();
        reoffered.sequence += 1;
        reoffered.components[0]["status"] = json!({"state": "offered"});
        let sb = reoffered.signing_bytes().unwrap();
        assert!(store
            .accept_authenticated_catalog(reoffered, "{}".into(), sb)
            .is_err());
    }

    #[test]
    fn staged_install_retains_authenticated_state_and_v2_requirement() {
        let dir = tempfile::tempdir().unwrap();
        let anchor = HubKey::generate();
        let working = HubKey::generate();
        let mut original =
            Store::new(&anchor.public_hex(), dir.path(), HostLimits::default()).with_github_catalog();
        let cat = Catalog::new(5, &crate::hub::today(), vec![]);
        let sb = cat.signing_bytes().unwrap();
        original
            .accept_authenticated_catalog(cat, "{}".into(), sb)
            .unwrap();
        let staging = dir.path().join("staging");
        let mut staged = original.for_install_root(&staging);
        assert!(staged.github_catalog_required);
        assert_eq!(staged.catalog().unwrap().sequence, 5);
        assert!(staged
            .accept_catalog(&signed_legacy(6, &anchor, &working, vec![]))
            .is_err());
    }

    #[test]
    fn may_run_allows_older_offered_release_and_blocks_withdrawn_older_release() {
        let dir = tempfile::tempdir().unwrap();
        let anchor = HubKey::generate();
        let working = HubKey::generate();
        let publisher = HubKey::generate();
        let b1 = dir.path().join("src-1.1.0");
        let b2 = dir.path().join("src-1.1.1");
        let e1 = sample_entry("example.demo", "1.1.0", &publisher, &b1);
        let e2 = sample_entry("example.demo", "1.1.1", &publisher, &b2);

        let device = dir.path().join("device");
        let mut store = Store::new(&anchor.public_hex(), &device, HostLimits::default());
        store
            .accept_catalog(&signed_legacy(1, &anchor, &working, vec![e1.clone()]))
            .unwrap();
        store
            .install_staged("example.demo", &b1, &store.publisher_keys(), &crate::hub::today())
            .unwrap();
        assert!(store.may_run("example.demo").is_ok());

        // Newer version 1.1.1 is offered while 1.1.0 remains offered -> installed 1.1.0 still runs.
        store
            .accept_catalog(&signed_legacy(
                2,
                &anchor,
                &working,
                vec![e1.clone(), e2.clone()],
            ))
            .unwrap();
        assert!(store.may_run("example.demo").is_ok());

        // Installed 1.1.0 is withdrawn even though 1.1.1 is offered -> installed 1.1.0 is blocked.
        let mut e1_withdrawn = e1;
        e1_withdrawn.status = Status::Withdrawn("Vulnerable version".into());
        store
            .accept_catalog(&signed_legacy(
                3,
                &anchor,
                &working,
                vec![e1_withdrawn, e2],
            ))
            .unwrap();
        assert!(store
            .may_run("example.demo")
            .unwrap_err()
            .contains("withdrawn"));
    }
}
