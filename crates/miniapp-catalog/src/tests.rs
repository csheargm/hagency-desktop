use super::*;
use hub::{Catalog, HubKey};
use serde_json::json;

struct Fixture {
    dir: tempfile::TempDir,
    anchor: HubKey,
    working: HubKey,
    publisher: HubKey,
}
impl Fixture {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            anchor: HubKey::generate(),
            working: HubKey::generate(),
            publisher: HubKey::generate(),
        }
    }
    fn root(&self) -> PathBuf {
        self.dir.path().join("device")
    }
    fn client(&self) -> Client {
        Client::new(
            self.root(),
            Source::Directory(self.dir.path().into()),
            self.anchor.public_hex(),
            "macos",
        )
        .unwrap()
    }
    fn entry(&self, version: &str, capabilities: &[&str]) -> Entry {
        let artifact = format!("artifacts/counter/{version}.bundle");
        let root = self.dir.path().join(&artifact);
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("main.splash"),
            "Label {text: \"A real bundled app\"}",
        )
        .unwrap();
        let mut manifest = AppManifest::parse(
            &json!({"schema":1,"id":"counter","name":"Counter","version":version,
            "integrity":{"bundle_blake3":""},"capabilities":capabilities})
            .to_string(),
        )
        .unwrap();
        fs::write(
            root.join("manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        manifest.integrity.bundle_blake3 = octosense_app_contract::digest_dir(&root).unwrap();
        hub::sign_manifest(&self.publisher, &mut manifest, "test-publisher").unwrap();
        fs::write(
            root.join("manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let entry = Entry {
            manifest,
            listing: None,
            tools: Default::default(),
            artifact: artifact.clone(),
            publisher: "test-publisher".into(),
            publisher_key: self.publisher.public_hex(),
            source: hub::Source {
                repository: "https://example.invalid/counter".into(),
                commit: "test-commit".into(),
            },
            status: hub::Status::Offered,
            admitted: hub::today(),
        };
        self.repack(&entry);
        entry
    }
    fn repack(&self, entry: &Entry) {
        let pack = hub::pack_dir(&self.dir.path().join(&entry.artifact)).unwrap();
        fs::write(
            self.dir
                .path()
                .join(format!("{}.pack.json", entry.artifact)),
            serde_json::to_vec(&pack).unwrap(),
        )
        .unwrap();
    }
    fn publish(&self, seq: u64, entries: Vec<Entry>) {
        self.publish_date(seq, entries, &hub::today());
    }
    fn publish_date(&self, seq: u64, entries: Vec<Entry>, date: &str) {
        let mut catalog = Catalog::new(seq, date, entries);
        self.working
            .sign_catalog(
                &mut catalog,
                &self.anchor.certify(&self.working.public_hex()).unwrap(),
            )
            .unwrap();
        fs::write(
            self.dir.path().join("catalog.json"),
            serde_json::to_vec(&catalog).unwrap(),
        )
        .unwrap();
    }
}
fn consent(snapshot: &Snapshot) -> Consent {
    let app = &snapshot.apps[0];
    Consent {
        id: app.id.clone(),
        entry: app.consent.clone(),
    }
}

#[test]
fn signed_app_installs_opens_and_survives_offline_restart() {
    let f = Fixture::new();
    let entry = f.entry("1", &["storage"]);
    f.publish(1, vec![entry]);
    let mut c = f.client();
    let approval = consent(&c.refresh());
    assert_eq!(
        c.install(&approval).unwrap().apps[0].status,
        Status::Installed
    );
    c.open(&approval).unwrap();
    c.record_open("counter").unwrap();
    drop(c);
    fs::remove_file(f.dir.path().join("catalog.json")).unwrap();
    let mut c = f.client();
    let snapshot = c.refresh();
    assert!(snapshot.warning.is_some());
    assert_eq!(snapshot.recent, ["counter"]);
    c.open(&approval).unwrap();
}
#[test]
fn damaged_download_preserves_previous_version() {
    let f = Fixture::new();
    let old = f.entry("1", &[]);
    f.publish(1, vec![old.clone()]);
    let mut c = f.client();
    let a = consent(&c.refresh());
    c.install(&a).unwrap();
    let next = f.entry("2", &[]);
    f.publish(2, vec![old, next.clone()]);
    fs::write(
        f.dir.path().join(&next.artifact).join("main.splash"),
        "tampered",
    )
    .unwrap();
    f.repack(&next);
    let a = consent(&c.refresh());
    assert!(c.install(&a).is_err());
    assert_eq!(c.store.installed_version("counter").as_deref(), Some("1"));
    assert!(
        fs::read_to_string(c.store.install_dir("counter").join("main.splash"))
            .unwrap()
            .contains("real bundled")
    );
}
#[test]
fn changed_permissions_require_new_consent() {
    let f = Fixture::new();
    let entry = f.entry("1", &[]);
    f.publish(1, vec![entry]);
    let mut c = f.client();
    let a = consent(&c.refresh());
    f.publish(2, vec![f.entry("2", &["matrix.send_message"])]);
    assert!(c.install(&a).unwrap_err().contains("Review"));
    assert!(c.store.installed_version("counter").is_none());
}
#[test]
fn withdrawn_app_cannot_run_or_be_restored_by_catalog_replay() {
    let f = Fixture::new();
    let entry = f.entry("1", &[]);
    f.publish(1, vec![entry.clone()]);
    let old_catalog = fs::read(f.dir.path().join("catalog.json")).unwrap();
    let mut c = f.client();
    let a = consent(&c.refresh());
    c.install(&a).unwrap();
    let mut withdrawn = entry;
    withdrawn.status = hub::Status::Withdrawn("Publisher recalled it".into());
    f.publish(2, vec![withdrawn]);
    c.refresh();
    assert!(c.open(&a).is_err());
    drop(c);
    fs::write(f.dir.path().join("catalog.json"), old_catalog).unwrap();
    let mut c = f.client();
    assert!(c.refresh().warning.is_some());
    assert!(c.open(&a).is_err());
}
#[test]
fn installed_bytes_and_complete_manifest_are_reverified() {
    let f = Fixture::new();
    f.publish(1, vec![f.entry("1", &[])]);
    let mut c = f.client();
    let a = consent(&c.refresh());
    c.install(&a).unwrap();
    let root = c.store.install_dir("counter");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("manifest.json")).unwrap()).unwrap();
    manifest["capabilities"] = json!(["matrix.send_message"]);
    fs::write(
        root.join("manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    assert!(c.open(&a).err().unwrap().contains("manifest differs"));
}
#[test]
fn unsupported_services_remain_visible_and_cannot_install() {
    let f = Fixture::new();
    f.publish(1, vec![f.entry("1", &["mail"])]);
    let mut c = f.client();
    let s = c.refresh();
    assert!(matches!(&s.apps[0].status, Status::Unavailable(e) if e.contains("mail")));
    assert!(c.install(&consent(&s)).is_err());
}
#[test]
fn unknown_anchor_and_changed_signed_catalog_are_rejected() {
    let f = Fixture::new();
    f.publish(1, vec![f.entry("1", &[])]);
    let mut c = Client::new(
        f.root(),
        Source::Directory(f.dir.path().into()),
        HubKey::generate().public_hex(),
        "macos",
    )
    .unwrap();
    assert!(!c.refresh().verified);
    assert!(c.snapshot().apps.is_empty());
    drop(c);
    let mut c = f.client();
    c.refresh();
    let mut json: serde_json::Value =
        serde_json::from_slice(&fs::read(f.dir.path().join("catalog.json")).unwrap()).unwrap();
    json["entries"][0]["manifest"]["name"] = json!("Forged name");
    fs::write(f.dir.path().join("catalog.json"), json.to_string()).unwrap();
    assert_eq!(c.refresh().apps[0].name, "Counter");
}
#[test]
fn old_catalog_blocks_new_installs_but_allows_verified_installed_apps() {
    let f = Fixture::new();
    let entry = f.entry("1", &[]);
    f.publish(1, vec![entry.clone()]);
    let mut c = f.client();
    let a = consent(&c.refresh());
    c.install(&a).unwrap();
    f.publish_date(2, vec![entry], "2020-01-01");
    c.refresh();
    c.open(&a).unwrap();
    assert!(c.install(&a).is_err());
}
#[test]
fn crash_between_replacement_renames_restores_old_bundle() {
    let f = Fixture::new();
    f.publish(1, vec![f.entry("1", &[])]);
    let mut c = f.client();
    let a = consent(&c.refresh());
    c.install(&a).unwrap();
    drop(c);
    let app = f.root().join("counter");
    fs::rename(app.join("bundle"), app.join("bundle.previous")).unwrap();
    f.client().open(&a).unwrap();
    assert!(!app.join("bundle.previous").exists());
}
#[test]
fn pack_paths_and_size_are_bounded_before_unpacking() {
    let mut pack = hub::Pack {
        schema: 1,
        files: Default::default(),
    };
    for name in [
        "../escape",
        "/absolute",
        "a/../../b",
        "a\\b",
        "a/%2e%2e/b",
        "a//b",
    ] {
        pack.files.clear();
        pack.files.insert(name.into(), "".into());
        assert!(validate_pack(&pack).is_err(), "{name}");
    }
    pack.files.clear();
    pack.files
        .insert("main.splash".into(), "a".repeat(MAX_BYTES * 2));
    assert!(validate_pack(&pack).is_err());
}
#[test]
fn removal_clears_library_history_but_leaves_separate_documents() {
    let f = Fixture::new();
    f.publish(1, vec![f.entry("1", &[])]);
    let mut c = f.client();
    let a = consent(&c.refresh());
    c.install(&a).unwrap();
    c.record_open("counter").unwrap();
    let snapshot = c.remove("counter").unwrap();
    assert!(!snapshot.apps[0].installed);
    assert!(snapshot.recent.is_empty());
    assert!(c.remove("../other-account").is_err());
    assert!(c.remove(ARTICLE_ID).is_err());
}

#[test]
fn app_removed_from_catalog_remains_removable_in_the_library() {
    let f = Fixture::new();
    f.publish(1, vec![f.entry("1", &[])]);
    let mut c = f.client();
    let a = consent(&c.refresh());
    c.install(&a).unwrap();
    f.publish(2, vec![]);
    let s = c.refresh();
    assert!(s.apps[0].installed);
    assert!(matches!(s.apps[0].status, Status::Unavailable(_)));
    assert!(c.open(&a).is_err());
    assert!(c.remove("counter").unwrap().apps.is_empty());
}

#[test]
#[ignore = "contacts the production GitHub catalog-v2; run explicitly"]
fn production_catalog_verifies_with_github_provenance_and_installs_app() {
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::production(root.path().into(), "macos").unwrap();
    let snapshot = client.refresh();
    assert!(snapshot.verified, "{:?}", snapshot.warning);
    assert!(snapshot.warning.is_none(), "{:?}", snapshot.warning);
    let seq = client.store.catalog().unwrap().sequence;
    assert!(seq >= 17, "expected catalog-v2 sequence >= 17, got {seq}");
    assert!(
        root.path().join("catalog-v2.json").is_file(),
        "v2 catalog cache must be persisted to catalog-v2.json"
    );
    assert!(
        !root.path().join("catalog.json").exists(),
        "v2 client must never write legacy catalog.json"
    );

    let mut available_count = 0usize;
    let mut unavailable_count = 0usize;
    for app in &snapshot.apps {
        match &app.status {
            Status::Available => {
                available_count += 1;
                println!("AVAILABLE: {} ({}) v{}", app.id, app.name, app.version);
            }
            Status::Unavailable(reason) => {
                unavailable_count += 1;
                println!("UNAVAILABLE: {} ({}) v{} -> {reason}", app.id, app.name, app.version);
            }
            other => {
                println!("OTHER({other:?}): {} ({}) v{}", app.id, app.name, app.version);
            }
        }
    }
    println!(
        "Verified production App Hub v2 (seq={seq}): total={} available={} unavailable={}",
        snapshot.apps.len(),
        available_count,
        unavailable_count
    );
    assert!(available_count >= 1, "expected at least one compatible v2 app");

    // Pick a real compatible v2 app (prefer cameracard), install, verify-open,
    // and verify offline restart from the cached catalog-v2.json.
    let target = snapshot
        .apps
        .iter()
        .find(|a| a.id == "io.github.ymote.cameracard" && matches!(a.status, Status::Available))
        .or_else(|| snapshot.apps.iter().find(|a| matches!(a.status, Status::Available)))
        .expect("compatible v2 app");
    let approval = Consent {
        id: target.id.clone(),
        entry: target.consent.clone(),
    };
    let installed_snap = client.install(&approval).unwrap();
    let installed_app = installed_snap
        .apps
        .iter()
        .find(|a| a.id == target.id)
        .unwrap();
    assert_eq!(installed_app.status, Status::Installed);
    let bundle = client.open(&approval).unwrap();
    bundle.verify(&bundle.root).unwrap();
    println!("Installed and verified live v2 app: {} v{}", target.id, target.version);

    drop(client);
    // Restart offline (no refresh) using only the persisted catalog-v2.json cache.
    let offline = Client::production(root.path().into(), "macos").unwrap();
    assert!(offline.snapshot().verified);
    let reopened = offline.open(&approval).unwrap();
    reopened.verify(&reopened.root).unwrap();
}

#[test]
fn v2_client_isolates_cache_from_legacy_catalog_and_never_falls_back() {
    let f = Fixture::new();
    let entry = f.entry("1.0.0", &["storage"]);
    f.publish(1, vec![entry]);
    let legacy_bytes = fs::read(f.dir.path().join("catalog.json")).unwrap();
    // Seed stale legacy catalog.json into the device root as if upgrading from v1.
    fs::create_dir_all(f.root()).unwrap();
    fs::write(f.root().join("catalog.json"), &legacy_bytes).unwrap();

    let mut c = Client::new_github(f.root(), Source::Directory(f.dir.path().into()), "macos").unwrap();
    let initial = c.snapshot();
    assert!(!initial.verified, "v2 client must ignore legacy catalog.json cache");
    assert!(initial.apps.is_empty());

    // Source only has catalog.json, not catalog-v2.json -> refresh must fail closed, never fall back.
    let refreshed = c.refresh();
    assert!(!refreshed.verified);
    assert!(refreshed.warning.is_some());
    assert!(!f.root().join("catalog-v2.json").exists());

    // Placing a valid legacy Ed25519 catalog at catalog-v2.json must still be refused.
    fs::write(f.dir.path().join("catalog-v2.json"), &legacy_bytes).unwrap();
    let rejected = c.refresh();
    assert!(!rejected.verified);
    assert!(rejected.warning.is_some());
    assert!(!f.root().join("catalog-v2.json").exists());
}

#[test]
fn compatible_allows_github_publisher_and_gates_unimplemented_features_and_capabilities() {
    let commit = "a".repeat(40);
    let github_manifest = |extra_requires: &str, caps: &[&str], attested: bool| {
        let mut github = json!({
            "repository": "example/card",
            "repository_id": "12345",
            "owner_id": "67890",
            "workflow": ".github/workflows/publish-app.yml",
            "tag": "v1.0.0",
            "commit": commit,
        });
        if attested {
            github["attestation"] = json!({"mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json"});
        }
        let mut reqs = vec!["publisher-github-v1"];
        if !extra_requires.is_empty() {
            reqs.push(extra_requires);
        }
        AppManifest::parse(
            &json!({
                "schema": 1,
                "id": "io.github.example.demo",
                "name": "Demo",
                "version": "1.0.0",
                "requires": reqs,
                "integrity": {
                    "bundle_blake3": "b".repeat(64),
                    "github": github
                },
                "capabilities": caps,
                "network": {"hosts": if caps.contains(&"net") { vec!["api.example.com"] } else { vec![] }}
            })
            .to_string(),
        )
        .unwrap()
    };

    assert!(compatible(&github_manifest("", &["storage", "net"], true), "macos", None).is_ok());
    assert!(compatible(&github_manifest("", &[], true), "macos", None).is_ok());
    // Missing attestation fails closed even if capabilities are compatible.
    assert!(compatible(&github_manifest("", &["storage"], false), "macos", None).is_err());

    for feature in [
        "wasm-components-v1",
        "wasm-shared-components-v1",
        "host-api-v1",
        "backend-api-v1",
        "script-tools-v1",
    ] {
        let err = compatible(&github_manifest(feature, &["storage"], true), "macos", None)
            .unwrap_err();
        assert!(err.contains(feature), "{feature}: {err}");
    }

    for cap in ["web", "auth", "github", "wasm", "files", "audio", "sheet"] {
        let err = compatible(&github_manifest("", &[cap], true), "macos", None).unwrap_err();
        assert!(err.contains(cap), "{cap}: {err}");
    }
}

#[test]
fn retired_palpo_is_hidden_and_cannot_be_installed_but_matrix_apps_remain() {
    let f = Fixture::new();
    let retired = f.entry("1", &["palpo.projects.list"]);
    assert!(compatible(&retired.manifest, "macos", Some(&retired)).is_err());
    f.publish(1, vec![retired.clone()]);
    let mut c = f.client();
    assert!(c.refresh().apps.is_empty());
    let approval = Consent {
        id: retired.manifest.id.clone(),
        entry: serde_json::to_string(&retired).unwrap(),
    };
    assert!(c.install(&approval).is_err());
    let ordinary = f.entry("2", &["matrix.profile", "net", "storage"]);
    assert!(compatible(&ordinary.manifest, "macos", Some(&ordinary)).is_ok());
    f.publish(2, vec![ordinary]);
    let snapshot = c.refresh();
    assert_eq!(snapshot.apps.len(), 1);
    c.install(&consent(&snapshot)).unwrap();
    let mut manifest = f.entry("3", &["storage"]).manifest;
    manifest.id = "im.palpo.operations".into();
    assert!(admit_application(&manifest).is_err());
}

#[test]
fn management_requires_verified_builtin_digest_and_never_upgrades_legacy_or_hub_apps() {
    let f = Fixture::new();
    let mut manifest = f.entry("1", &["hagency.session", "hagency.inbox.list"]).manifest;
    manifest.id = octosense_app_contract::hagency::APP_ID.into();
    manifest.requires = vec![octosense_app_contract::hagency::FEATURE.into()];
    manifest.integrity.bundle_blake3 = "a".repeat(64);
    assert!(admit_application(&manifest).is_err());
    assert!(compatible(&manifest, "macos", None).is_err());
    assert!(admit_builtin_management(&manifest, &"a".repeat(64)).is_ok());
    assert!(admit_builtin_management(&manifest, &"b".repeat(64)).is_err());
    manifest.capabilities.push("palpo.fleets.export".into());
    assert!(admit_builtin_management(&manifest, &"a".repeat(64)).is_err());
    manifest.capabilities.pop();
    manifest.requires.clear();
    assert!(admit_builtin_management(&manifest, &"a".repeat(64)).is_err());
}

#[test]
fn library_lock_excludes_concurrent_clients_and_recovers_after_release() {
    let f = Fixture::new();
    let first = f.client();
    let second = Client::new(
        f.root(),
        Source::Directory(f.dir.path().into()),
        f.anchor.public_hex(),
        "macos",
    );
    let err = second.err().expect("second client must fail on held .lock");
    assert_eq!(err, "Another Rinx window is using this app library");
    drop(first);
    let recovered = f.client();
    drop(recovered);
}

#[test]
fn builtin_article_editor_survives_recent_history_snapshot_and_restart() {
    let f = Fixture::new();
    let mut c = f.client();
    let snap = c.record_open(ARTICLE_ID).unwrap();
    assert_eq!(snap.recent, [ARTICLE_ID]);
    drop(c);
    let c = f.client();
    assert_eq!(c.snapshot().recent, [ARTICLE_ID]);
}
