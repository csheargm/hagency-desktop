//! Verifies that first-device cross-signing bootstrap runs only after this device's own
//! `/keys/upload` has landed on the homeserver, so strict servers (such as Palpo) never reject
//! `/keys/upload` with HTTP 400 (`Unknown signing key in uploaded device keys.`).
use super::{
    CrossSigningBootstrapOutcome, bootstrap_cross_signing_if_device_uploaded,
    default_encryption_settings,
};
use matrix_sdk::{Client, config::SyncSettings};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex as StdMutex},
    time::Duration,
};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate, matchers::any};

const USER: &str = "@alice:example.org";

#[derive(Clone, Copy)]
enum SignatureFailure {
    Http,
    PerKey,
}

#[derive(Default)]
struct StrictHome {
    devices: BTreeMap<String, Value>,
    master: Option<Value>,
    self_signing: Option<Value>,
    user_signing: Option<Value>,
    backup: Option<Value>,
    account_data: BTreeMap<String, Value>,
    rejected_uploads: usize,
    signing_uploads: usize,
    fail_next_signing_upload: usize,
    signature_failure: Option<SignatureFailure>,
    requests: Vec<String>,
}

impl StrictHome {
    fn has_known_signing_key(&self, key_id: &str) -> bool {
        let in_cross = [&self.master, &self.self_signing, &self.user_signing]
            .into_iter()
            .flatten()
            .any(|key| key["keys"].get(key_id).is_some());
        in_cross
            || self
                .devices
                .values()
                .any(|dev| dev["keys"].get(key_id).is_some())
    }
}

#[derive(Clone, Default)]
struct StrictPalpoHomeserver(Arc<StdMutex<StrictHome>>);

fn merge_signatures(target: &mut Value, signed: &Value) {
    let Some(new) = signed["signatures"].as_object() else {
        return;
    };
    for (user, keys) in new {
        for (key, signature) in keys.as_object().into_iter().flatten() {
            target["signatures"][user][key] = signature.clone();
        }
    }
}

impl Respond for StrictPalpoHomeserver {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut home = self.0.lock().unwrap();
        let path = request.url.path().to_owned();
        let method = request.method.as_str().to_owned();
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        home.requests.push(format!(
            "{method} {}",
            path.rsplit("/v3/").next().unwrap_or(&path)
        ));
        let ok = |value: Value| ResponseTemplate::new(200).set_body_json(value);
        let missing = || {
            ResponseTemplate::new(404)
                .set_body_json(json!({"errcode": "M_NOT_FOUND", "error": "Not found"}))
        };

        if path.ends_with("/sync") {
            return ok(json!({"next_batch": "s1"}));
        }
        if path.ends_with("/keys/upload") {
            if let Some(device) = body.get("device_keys").filter(|keys| keys.is_object()) {
                let id = device["device_id"].as_str().unwrap().to_owned();
                let own_ed25519 = format!("ed25519:{id}");
                if let Some(user_sigs) = device["signatures"][USER].as_object() {
                    for sig_key_id in user_sigs.keys() {
                        if sig_key_id == &own_ed25519 {
                            continue;
                        }
                        if !home.has_known_signing_key(sig_key_id) {
                            home.rejected_uploads += 1;
                            return ResponseTemplate::new(400).set_body_json(json!({
                                "errcode": "M_INVALID_PARAM",
                                "error": "Unknown signing key in uploaded device keys."
                            }));
                        }
                    }
                }
                home.devices.insert(id, device.clone());
            }
            return ok(json!({"one_time_key_counts": {"signed_curve25519": 50}}));
        }
        if path.ends_with("/keys/device_signing/upload") {
            if home.fail_next_signing_upload > 0 {
                home.fail_next_signing_upload -= 1;
                // Use a non-UIAA 403 rather than 5xx so `matrix-sdk`'s default HTTP retry policy
                // does not silently consume `fail_next_signing_upload` inside a single `send()`.
                return ResponseTemplate::new(403).set_body_json(json!({
                    "errcode": "M_FORBIDDEN",
                    "error": "Refused"
                }));
            }
            home.signing_uploads += 1;
            home.master = Some(body["master_key"].clone());
            home.self_signing = Some(body["self_signing_key"].clone());
            home.user_signing = Some(body["user_signing_key"].clone());
            return ok(json!({}));
        }
        if path.ends_with("/keys/signatures/upload") {
            if matches!(home.signature_failure, Some(SignatureFailure::Http)) {
                return ResponseTemplate::new(403).set_body_json(json!({
                    "errcode": "M_FORBIDDEN", "error": "Signature upload refused"
                }));
            }
            let mut failures = serde_json::Map::new();
            let entries: Vec<(String, Value)> = body[USER]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            for (target_id, signed) in entries {
                let all_signers_known = signed["signatures"][USER]
                    .as_object()
                    .is_some_and(|sigs| sigs.keys().all(|id| home.has_known_signing_key(id)));
                if !all_signers_known
                    || matches!(home.signature_failure, Some(SignatureFailure::PerKey))
                {
                    failures.insert(
                        target_id,
                        json!({"errcode": "M_INVALID_SIGNATURE", "error": "Unknown signing key"}),
                    );
                    continue;
                }
                if let Some(device) = signed["device_id"].as_str() {
                    if let Some(known) = home.devices.get_mut(device) {
                        merge_signatures(known, &signed);
                    } else {
                        failures.insert(
                            target_id,
                            json!({"errcode": "M_INVALID_SIGNATURE", "error": "Unknown target device key"}),
                        );
                    }
                } else if let Some(master) = home.master.as_mut() {
                    merge_signatures(master, &signed);
                } else {
                    failures.insert(
                        target_id,
                        json!({"errcode": "M_INVALID_SIGNATURE", "error": "Unknown target cross-signing key"}),
                    );
                }
            }
            let failure_body = if failures.is_empty() {
                json!({})
            } else {
                json!({ USER: failures })
            };
            return ok(json!({ "failures": failure_body }));
        }
        if path.ends_with("/keys/query") {
            let mut reply = json!({"failures": {}, "device_keys": {USER: home.devices}});
            for (name, key) in [
                ("master_keys", &home.master),
                ("self_signing_keys", &home.self_signing),
                ("user_signing_keys", &home.user_signing),
            ] {
                if let Some(key) = key {
                    reply[name] = json!({USER: key});
                }
            }
            return ok(reply);
        }
        if path.ends_with("/room_keys/version") && method == "POST" {
            home.backup = Some(body);
            return ok(json!({"version": "1"}));
        }
        if path.ends_with("/room_keys/version") && method == "GET" {
            return match &home.backup {
                Some(info) => ok(json!({
                    "algorithm": info["algorithm"],
                    "auth_data": info["auth_data"],
                    "count": 0,
                    "etag": "1",
                    "version": "1"
                })),
                None => missing(),
            };
        }
        if let Some((_, kind)) = path.split_once("/account_data/") {
            if method == "PUT" {
                home.account_data.insert(kind.to_owned(), body);
                return ok(json!({}));
            }
            return home
                .account_data
                .get(kind)
                .cloned()
                .map(ok)
                .unwrap_or_else(missing);
        }
        missing()
    }
}

async fn build_device(server: &MockServer, store_dir: &Path, device_id: &str) -> Client {
    let client = Client::builder()
        .sqlite_store(store_dir, Some("fixture-passphrase"))
        .with_encryption_settings(default_encryption_settings())
        .http_client(
            matrix_sdk::reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap(),
        )
        .homeserver_url(server.uri())
        .server_versions([matrix_sdk::ruma::api::MatrixVersion::V1_11])
        .build()
        .await
        .unwrap();
    client
        .matrix_auth()
        .restore_session(
            serde_json::from_value(json!({
                "access_token": "fixture",
                "user_id": USER,
                "device_id": device_id,
            }))
            .unwrap(),
            Default::default(),
        )
        .await
        .unwrap();
    client
        .encryption()
        .wait_for_e2ee_initialization_tasks()
        .await;
    client
}

#[tokio::test]
async fn first_device_uploads_device_keys_before_cross_signing_under_strict_key_validation() {
    let home = StrictPalpoHomeserver::default();
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(home.clone())
        .mount(&server)
        .await;

    let first_store = tempfile::tempdir().unwrap();
    let first = build_device(&server, first_store.path(), "FIRST").await;

    // Before the first sync has uploaded `device_keys`, cross-signing must wait rather than
    // signing `device_keys` with an unuploaded `self_signing_key`.
    assert_eq!(
        bootstrap_cross_signing_if_device_uploaded(&first)
            .await
            .unwrap(),
        CrossSigningBootstrapOutcome::WaitingForDeviceKeys
    );
    {
        let state = home.0.lock().unwrap();
        assert_eq!(state.rejected_uploads, 0, "{:#?}", state.requests);
        assert_eq!(state.signing_uploads, 0, "{:#?}", state.requests);
    }

    first
        .sync_once(SyncSettings::default().timeout(Duration::ZERO))
        .await
        .unwrap();
    {
        let state = home.0.lock().unwrap();
        assert_eq!(state.rejected_uploads, 0, "{:#?}", state.requests);
        assert!(state.devices.contains_key("FIRST"));
    }

    assert_eq!(
        bootstrap_cross_signing_if_device_uploaded(&first)
            .await
            .unwrap(),
        CrossSigningBootstrapOutcome::Bootstrapped
    );
    {
        let state = home.0.lock().unwrap();
        assert_eq!(state.rejected_uploads, 0, "{:#?}", state.requests);
        assert_eq!(state.signing_uploads, 1, "{:#?}", state.requests);
        assert!(state.master.is_some() && state.self_signing.is_some());
    }
    assert!(
        crate::settings::crypto_settings::device_signed_on_server(&first)
            .await
            .unwrap()
    );
    assert!(
        first
            .encryption()
            .cross_signing_status()
            .await
            .is_some_and(|status| status.is_complete())
    );

    // Subsequent syncs are idempotent and do not re-upload cross-signing keys.
    assert_eq!(
        bootstrap_cross_signing_if_device_uploaded(&first)
            .await
            .unwrap(),
        CrossSigningBootstrapOutcome::ServerIdentityPresent
    );
    let master_before = home.0.lock().unwrap().master.clone();

    // A second device signing into the same account uploads its own device keys cleanly and leaves
    // the existing account identity untouched.
    let second_store = tempfile::tempdir().unwrap();
    let second = build_device(&server, second_store.path(), "SECOND").await;
    second
        .sync_once(SyncSettings::default().timeout(Duration::ZERO))
        .await
        .unwrap();
    assert_eq!(
        bootstrap_cross_signing_if_device_uploaded(&second)
            .await
            .unwrap(),
        CrossSigningBootstrapOutcome::ServerIdentityPresent
    );
    {
        let state = home.0.lock().unwrap();
        assert_eq!(state.rejected_uploads, 0, "{:#?}", state.requests);
        assert_eq!(state.signing_uploads, 1, "{:#?}", state.requests);
        assert!(state.devices.contains_key("SECOND"));
        assert_eq!(state.master, master_before);
    }
}

#[tokio::test]
async fn interrupted_local_cross_signing_identity_finishes_uploading_on_retry() {
    let home = StrictPalpoHomeserver::default();
    home.0.lock().unwrap().fail_next_signing_upload = 1;
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(home.clone())
        .mount(&server)
        .await;

    let store = tempfile::tempdir().unwrap();
    let client = build_device(&server, store.path(), "RECOVER").await;
    client
        .sync_once(SyncSettings::default().timeout(Duration::ZERO))
        .await
        .unwrap();

    // First attempt generates and persists `private_identity` locally, then hits a transient
    // failure on `/keys/device_signing/upload`.
    assert!(
        bootstrap_cross_signing_if_device_uploaded(&client)
            .await
            .is_err()
    );
    assert!(
        client
            .encryption()
            .cross_signing_status()
            .await
            .is_some_and(|status| status.is_complete())
    );
    assert!(home.0.lock().unwrap().master.is_none());

    // Next attempt sees that the server still lacks `master_keys` / `self_signing_keys` and
    // finishes uploading the existing local cross-signing identity and device signature.
    assert_eq!(
        bootstrap_cross_signing_if_device_uploaded(&client)
            .await
            .unwrap(),
        CrossSigningBootstrapOutcome::Bootstrapped
    );
    assert_eq!(home.0.lock().unwrap().rejected_uploads, 0);
    assert!(
        crate::settings::crypto_settings::device_signed_on_server(&client)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn device_signature_repair_retries_until_the_server_confirms_the_signature() {
    let home = StrictPalpoHomeserver::default();
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(home.clone())
        .mount(&server)
        .await;
    let store = tempfile::tempdir().unwrap();
    let client = build_device(&server, store.path(), "REPAIR").await;
    client
        .sync_once(SyncSettings::default().timeout(Duration::ZERO))
        .await
        .unwrap();

    // The SDK accepts an HTTP 200 with per-key failures. Neither the original
    // upload nor the immediate repair reaches the server in this attempt.
    home.0.lock().unwrap().signature_failure = Some(SignatureFailure::PerKey);
    assert!(
        bootstrap_cross_signing_if_device_uploaded(&client)
            .await
            .is_err()
    );
    let master = home.0.lock().unwrap().master.clone().unwrap();
    assert!(
        !crate::settings::crypto_settings::device_signed_on_server(&client)
            .await
            .unwrap()
    );

    // A non-2xx response and a per-key failure both need another attempt
    // even when the local copy of our device already appears signed.
    for failure in [SignatureFailure::Http, SignatureFailure::PerKey] {
        home.0.lock().unwrap().signature_failure = Some(failure);
        assert!(
            bootstrap_cross_signing_if_device_uploaded(&client)
                .await
                .is_err()
        );
        assert!(
            !crate::settings::crypto_settings::device_signed_on_server(&client)
                .await
                .unwrap()
        );
    }
    home.0.lock().unwrap().signature_failure = None;
    assert_eq!(
        bootstrap_cross_signing_if_device_uploaded(&client)
            .await
            .unwrap(),
        CrossSigningBootstrapOutcome::DeviceSignatureRepaired
    );
    assert!(
        crate::settings::crypto_settings::device_signed_on_server(&client)
            .await
            .unwrap()
    );
    assert_eq!(
        bootstrap_cross_signing_if_device_uploaded(&client)
            .await
            .unwrap(),
        CrossSigningBootstrapOutcome::ServerIdentityPresent
    );
    let state = home.0.lock().unwrap();
    assert_eq!(state.signing_uploads, 1);
    assert_eq!(state.master.as_ref(), Some(&master));
}
