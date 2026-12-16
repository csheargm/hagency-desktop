//! GitHub-attested catalog v2 provenance, strictly separate from the legacy
//! Ed25519 channel.
//!
//! Devices authorize one compiled workflow identity in
//! `OctoSense-org/OctoSense-App-Hub`. Sigstore verifies certificates and
//! transparency evidence offline against the embedded public-good trust root;
//! this module checks all 11 authenticated GitHub OIDC Fulcio claims, the exact
//! DSSE in-toto SLSA v1 subject and workflow predicate, and catalog publisher
//! continuity.
use super::index::{Catalog, Status, CATALOG_SCHEMA};
use super::publishers::CatalogPublishers;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sigstore_trust_root::{SigstoreInstance, TrustedRoot};
use sigstore_types::{Bundle, MediaType, SignatureContent};
use sigstore_verify::{VerificationPolicy, Verifier};
use std::collections::BTreeSet;

pub const MAX_CATALOG_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_PROOF_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_DOCUMENT_BYTES: usize = 14 * 1024 * 1024;
pub const CATALOG_SUBJECT: &str = "catalog-v2.payload.json";
pub const GITHUB_ISSUER: &str = "https://token.actions.githubusercontent.com";
pub const GITHUB_WORKFLOW: &str = "https://github.com/OctoSense-org/OctoSense-App-Hub/.github/workflows/publish-catalog.yml@refs/heads/main";
const REPOSITORY: &str = "https://github.com/OctoSense-org/OctoSense-App-Hub";
const OWNER: &str = "https://github.com/OctoSense-org";
const REPOSITORY_ID: &str = "1378439410";
const OWNER_ID: &str = "328148893";
const ENVIRONMENT: &str = "app-hub-catalog";
const MAX_ENTRIES: usize = 4096;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    schema: u32,
    kind: String,
    /// Base64 preserves the exact attested file bytes, including whitespace.
    catalog: String,
    attestation: serde_json::Value,
}

/// A catalog whose payload bytes and approved GitHub workflow provenance both
/// verified offline. Private fields prevent forging a verified result.
pub struct VerifiedCatalog {
    catalog: Catalog,
    digest: String,
}

impl VerifiedCatalog {
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }
    pub fn sha256(&self) -> &str {
        &self.digest
    }
    pub(crate) fn into_catalog(self) -> Catalog {
        self.catalog
    }
}

pub(crate) fn component_identity_and_status(
    entry: &serde_json::Value,
) -> Result<(String, String, Status), String> {
    let id = entry
        .pointer("/component/id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or("catalog component entry is missing component.id")?;
    let version = entry
        .pointer("/component/version")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or("catalog component entry is missing component.version")?;
    let status: Status = serde_json::from_value(
        entry
            .get("status")
            .cloned()
            .ok_or("catalog component entry is missing status")?,
    )
    .map_err(|_| "catalog component entry has invalid status")?;
    Ok((id.to_string(), version.to_string(), status))
}

fn parse_catalog_structure(bytes: &[u8]) -> Result<Catalog, String> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err("catalog exceeds byte limit".into());
    }
    let catalog: Catalog =
        serde_json::from_slice(bytes).map_err(|e| format!("catalog payload is invalid JSON: {e}"))?;
    if catalog.schema != CATALOG_SCHEMA || catalog.key.is_some() || catalog.signature.is_some() {
        return Err(
            "GitHub catalog payload must use schema 1 without a legacy key or signature".into(),
        );
    }
    if catalog.entries.len() > MAX_ENTRIES {
        return Err("catalog exceeds entry limit".into());
    }
    let mut versions = BTreeSet::new();
    for entry in &catalog.entries {
        if !versions.insert((entry.app_id(), entry.version())) {
            return Err("catalog repeats an app version".into());
        }
    }
    if catalog.components.len() > MAX_ENTRIES {
        return Err("catalog exceeds component limit".into());
    }
    let mut component_versions = BTreeSet::new();
    for component in &catalog.components {
        let (id, version, _) = component_identity_and_status(component)?;
        if !component_versions.insert((id, version)) {
            return Err("catalog repeats a component version".into());
        }
    }
    Ok(catalog)
}

fn require_claim(actual: Option<&str>, expected: &str, label: &str) -> Result<(), String> {
    if actual != Some(expected) {
        return Err(format!("GitHub catalog has unauthorized {label}"));
    }
    Ok(())
}

fn authorize_claims(claims: &sigstore_verify::crypto::FulcioCiClaims) -> Result<(), String> {
    for (actual, expected, name) in [
        (
            claims.build_signer_uri.as_deref(),
            GITHUB_WORKFLOW,
            "signer workflow",
        ),
        (
            claims.source_repository_uri.as_deref(),
            REPOSITORY,
            "repository",
        ),
        (
            claims.source_repository_identifier.as_deref(),
            REPOSITORY_ID,
            "repository id",
        ),
        (
            claims.source_repository_owner_uri.as_deref(),
            OWNER,
            "owner",
        ),
        (
            claims.source_repository_owner_identifier.as_deref(),
            OWNER_ID,
            "owner id",
        ),
        (
            claims.source_repository_ref.as_deref(),
            "refs/heads/main",
            "source ref",
        ),
        (
            claims.build_config_uri.as_deref(),
            GITHUB_WORKFLOW,
            "workflow",
        ),
        (
            claims.build_trigger.as_deref(),
            "workflow_dispatch",
            "trigger",
        ),
        (
            claims.runner_environment.as_deref(),
            "github-hosted",
            "runner",
        ),
        (
            claims.source_repository_visibility_at_signing.as_deref(),
            "public",
            "visibility",
        ),
        (
            claims.deployment_environment.as_deref(),
            ENVIRONMENT,
            "deployment environment",
        ),
    ] {
        require_claim(actual, expected, name)?;
    }
    Ok(())
}

pub(crate) fn verify_proof(
    payload: &[u8],
    bundle: &Bundle,
    root: &TrustedRoot,
    policy: &VerificationPolicy,
) -> Result<sigstore_verify::VerificationResult, String> {
    if bundle.media_type != MediaType::Bundle0_3 {
        return Err("catalog requires a Sigstore v0.3 bundle".into());
    }
    let verifier = Verifier::new(root).map_err(|_| "catalog trust root is invalid")?;
    let result = verifier
        .verify(payload, bundle, policy)
        .map_err(|_| "catalog attestation cryptographic verification failed")?;
    if !result.certificate_verified()
        || !result.sct_verified()
        || !result.tlog_verified()
        || !result.identity_policy_checked()
    {
        return Err("catalog attestation was not fully verified".into());
    }
    Ok(result)
}

fn verify_subject(bundle: &Bundle, digest: &str) -> Result<(), String> {
    let SignatureContent::DsseEnvelope(envelope) = &bundle.content else {
        return Err("catalog requires an in-toto attestation".into());
    };
    let statement: serde_json::Value = serde_json::from_slice(envelope.payload.as_bytes())
        .map_err(|_| "invalid signed statement")?;
    authorize_statement(&statement, digest)
}

fn authorize_statement(statement: &serde_json::Value, digest: &str) -> Result<(), String> {
    if statement.get("_type").and_then(|v| v.as_str()) != Some("https://in-toto.io/Statement/v1")
        || statement.get("predicateType").and_then(|v| v.as_str())
            != Some("https://slsa.dev/provenance/v1")
    {
        return Err("unexpected catalog attestation statement type".into());
    }
    let subjects = statement
        .get("subject")
        .and_then(|v| v.as_array())
        .ok_or("missing catalog subject")?;
    if subjects.len() != 1
        || subjects[0].get("name").and_then(|v| v.as_str()) != Some(CATALOG_SUBJECT)
        || subjects[0]
            .pointer("/digest/sha256")
            .and_then(|v| v.as_str())
            != Some(digest)
    {
        return Err("attestation subject does not name the exact catalog bytes".into());
    }
    for (pointer, expected) in [
        ("/predicate/runDetails/builder/id", GITHUB_WORKFLOW),
        (
            "/predicate/buildDefinition/buildType",
            "https://actions.github.io/buildtypes/workflow/v1",
        ),
        (
            "/predicate/buildDefinition/externalParameters/workflow/repository",
            REPOSITORY,
        ),
        (
            "/predicate/buildDefinition/externalParameters/workflow/ref",
            "refs/heads/main",
        ),
        (
            "/predicate/buildDefinition/externalParameters/workflow/path",
            ".github/workflows/publish-catalog.yml",
        ),
        (
            "/predicate/buildDefinition/internalParameters/github/event_name",
            "workflow_dispatch",
        ),
        (
            "/predicate/buildDefinition/internalParameters/github/repository_id",
            REPOSITORY_ID,
        ),
        (
            "/predicate/buildDefinition/internalParameters/github/repository_owner_id",
            OWNER_ID,
        ),
        (
            "/predicate/buildDefinition/internalParameters/github/runner_environment",
            "github-hosted",
        ),
    ] {
        if statement.pointer(pointer).and_then(|v| v.as_str()) != Some(expected) {
            return Err("catalog attestation has an unauthorized workflow predicate".into());
        }
    }
    Ok(())
}

/// Verify exact catalog payload bytes and their public Sigstore proof offline,
/// then verify publisher ownership continuity and per-entry proofs.
pub fn verify_parts(payload: &[u8], proof: &[u8]) -> Result<VerifiedCatalog, String> {
    let catalog = parse_catalog_structure(payload)?;
    if proof.len() > MAX_PROOF_BYTES {
        return Err("catalog proof exceeds byte limit".into());
    }
    let bundle: Bundle =
        serde_json::from_slice(proof).map_err(|_| "invalid Sigstore catalog bundle")?;
    let root = TrustedRoot::from_embedded(SigstoreInstance::PublicGood)
        .map_err(|_| "catalog trust snapshot is invalid")?;
    let policy = VerificationPolicy::new(GITHUB_WORKFLOW, GITHUB_ISSUER);
    let result = verify_proof(payload, &bundle, &root, &policy)?;
    authorize_claims(
        &result
            .certificate()
            .ok_or("missing verified signing certificate")?
            .ci_claims,
    )?;
    let digest = hex::encode(Sha256::digest(payload));
    verify_subject(&bundle, &digest)?;
    CatalogPublishers::from_catalog(&catalog)?;
    Ok(VerifiedCatalog { catalog, digest })
}

/// Read only the explicit v2 envelope. Invalid v2 never falls back to legacy.
pub fn verify_document(document: &[u8]) -> Result<VerifiedCatalog, String> {
    if document.len() > MAX_DOCUMENT_BYTES {
        return Err("catalog document exceeds byte limit".into());
    }
    let envelope: Envelope =
        serde_json::from_slice(document).map_err(|_| "invalid GitHub catalog envelope")?;
    if envelope.schema != 2 || envelope.kind != "github-attested-catalog" {
        return Err("GitHub catalog requires its v2 envelope".into());
    }
    if envelope.catalog.len() > MAX_CATALOG_BYTES.div_ceil(3) * 4 {
        return Err("catalog payload exceeds byte limit".into());
    }
    let payload = STANDARD
        .decode(&envelope.catalog)
        .map_err(|_| "invalid catalog byte encoding")?;
    let proof = serde_json::to_vec(&envelope.attestation).map_err(|_| "invalid catalog proof")?;
    verify_parts(&payload, &proof)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_authenticated_github_claim_is_required() {
        let mut claims = sigstore_verify::crypto::FulcioCiClaims::default();
        claims.build_signer_uri = Some(GITHUB_WORKFLOW.into());
        claims.source_repository_uri = Some(REPOSITORY.into());
        claims.source_repository_identifier = Some(REPOSITORY_ID.into());
        claims.source_repository_owner_uri = Some(OWNER.into());
        claims.source_repository_owner_identifier = Some(OWNER_ID.into());
        claims.source_repository_ref = Some("refs/heads/main".into());
        claims.build_config_uri = Some(GITHUB_WORKFLOW.into());
        claims.build_trigger = Some("workflow_dispatch".into());
        claims.runner_environment = Some("github-hosted".into());
        claims.source_repository_visibility_at_signing = Some("public".into());
        claims.deployment_environment = Some(ENVIRONMENT.into());
        assert!(authorize_claims(&claims).is_ok());
        for i in 0..11 {
            let mut broken = claims.clone();
            let field = match i {
                0 => &mut broken.build_signer_uri,
                1 => &mut broken.source_repository_uri,
                2 => &mut broken.source_repository_identifier,
                3 => &mut broken.source_repository_owner_uri,
                4 => &mut broken.source_repository_owner_identifier,
                5 => &mut broken.source_repository_ref,
                6 => &mut broken.build_config_uri,
                7 => &mut broken.build_trigger,
                8 => &mut broken.runner_environment,
                9 => &mut broken.source_repository_visibility_at_signing,
                _ => &mut broken.deployment_environment,
            };
            *field = Some("untrusted".into());
            assert!(authorize_claims(&broken).is_err(), "claim {i}");
        }
    }

    #[test]
    fn attested_statement_must_name_one_exact_subject_and_workflow() {
        let digest = "a".repeat(64);
        let statement = serde_json::json!({
            "_type": "https://in-toto.io/Statement/v1",
            "subject": [{"name": CATALOG_SUBJECT, "digest": {"sha256": digest}}],
            "predicateType": "https://slsa.dev/provenance/v1",
            "predicate": {
                "runDetails": {"builder": {"id": GITHUB_WORKFLOW}},
                "buildDefinition": {
                    "buildType": "https://actions.github.io/buildtypes/workflow/v1",
                    "externalParameters": {
                        "workflow": {
                            "repository": REPOSITORY,
                            "ref": "refs/heads/main",
                            "path": ".github/workflows/publish-catalog.yml"
                        }
                    },
                    "internalParameters": {
                        "github": {
                            "event_name": "workflow_dispatch",
                            "repository_id": REPOSITORY_ID,
                            "repository_owner_id": OWNER_ID,
                            "runner_environment": "github-hosted"
                        }
                    }
                }
            }
        });
        assert!(authorize_statement(&statement, &digest).is_ok());
        for pointer in [
            "/subject/0/name",
            "/subject/0/digest/sha256",
            "/predicateType",
            "/_type",
            "/predicate/runDetails/builder/id",
            "/predicate/buildDefinition/externalParameters/workflow/repository",
            "/predicate/buildDefinition/externalParameters/workflow/ref",
            "/predicate/buildDefinition/internalParameters/github/repository_id",
        ] {
            let mut bad = statement.clone();
            *bad.pointer_mut(pointer).unwrap() = "wrong".into();
            assert!(authorize_statement(&bad, &digest).is_err(), "{pointer}");
        }
        let mut multiple = statement.clone();
        multiple["subject"]
            .as_array_mut()
            .unwrap()
            .push(statement["subject"][0].clone());
        assert!(authorize_statement(&multiple, &digest).is_err());
    }

    #[test]
    fn unsigned_unknown_oversize_and_legacy_documents_cannot_enter_v2() {
        for bytes in [
            b"{}".as_slice(),
            br#"{"schema":2,"kind":"github-attested-catalog","catalog":"e30=","attestation":{}}"#,
            br#"{"schema":1,"sequence":0,"published":"2026-10-08","entries":[]}"#,
        ] {
            assert!(verify_document(bytes).is_err());
        }
        assert!(verify_document(&vec![b' '; MAX_DOCUMENT_BYTES + 1]).is_err());
    }
}
