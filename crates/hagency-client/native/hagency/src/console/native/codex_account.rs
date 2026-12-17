//! The owner's own Codex sign-in as the account a pool is made from, as the
//! owner's Claude Code configuration is. Hagency does not sign in to Codex:
//! the owner signs in with the Codex CLI and connects that local account for
//! local Agents. Its pools run on whichever account that sign-in is at the
//! time, and each check of one observes it again. No path, credential or model
//! is accepted from a caller.
use super::{
    AccountInventory, AccountModelQuery, AccountSummary, NamespaceEnrollment, NativeError,
    NativeManagement, ResourceQuery, failure, management::store_error,
};
use crate::console::owner_provider::{self, ProviderPaths, ProviderStatus};
use hagency_store::{
    management::{HostContext, Permission, Session},
    owner_resources::OwnerResourceReceipt,
};
use serde_json::{Value, json};
use std::time::Instant;

/// One Codex sign-in per computer user: the one its CLI uses.
pub(super) const ACCOUNT: &str = "account_codex";
const KIND: &str = "local_configuration";

fn revision(paths: &ProviderPaths) -> Result<String, NativeError> {
    // Which home is connected, not what is in it: the sign-in itself is
    // observed by each call that uses it.
    hagency_core::canonical::digest(
        &json!({"version":1,"account":ACCOUNT,"selection":paths.credential_ref}),
    )
    .map_err(|_| failure(503, "management_unavailable"))
}

impl NativeManagement {
    /// The owner's own Codex home, once connected for local Agents. A separate
    /// sign-in folder is not the owner's own Codex and is never used here.
    async fn codex_paths(&self, context: &HostContext) -> Result<ProviderPaths, NativeError> {
        #[cfg(not(feature = "resource-adoption"))]
        {
            let _ = context;
            Err(failure(409, "device_setup_required"))
        }
        #[cfg(feature = "resource-adoption")]
        {
            let console = &self.owner.0.host.console;
            let device = console
                .authorized_device()
                .await
                .map_err(crate::console::proof_refused(
                    failure,
                    401,
                    "owner_authorization_required",
                ))?;
            device
                .bearer()
                .map_err(|_| failure(401, "owner_authorization_required"))?;
            self.check_observation_device(context, &device)?;
            let root = console
                .0
                .server_login
                .state_directory()
                .ok_or_else(|| failure(503, "provider_directory_unavailable"))?;
            let paths = owner_provider::paths(
                &root,
                device.origin(),
                device.issuer(),
                device.subject(),
                device.owner_mxid(),
            )
            .map_err(|error| failure(error.status, error.code))?;
            if !paths.shared {
                return Err(failure(409, "provider_profile_mismatch"));
            }
            #[cfg(test)]
            let has_fixture = self.owner.0.codex_executable.lock().unwrap().is_some();
            #[cfg(not(test))]
            let has_fixture = false;
            if !has_fixture {
                owner_provider::installed_executable().map_err(|error| failure(error.status, error.code))?;
            }
            Ok(paths)
        }
    }

    async fn codex_executable(&self) -> Result<std::path::PathBuf, NativeError> {
        #[cfg(test)]
        if let Some(path) = self.owner.0.codex_executable.lock().unwrap().clone() {
            return Ok(path);
        }
        owner_provider::executable().await.map_err(|error| failure(error.status, error.code))
    }

    /// The connected home as the caller last saw it, or `provider_account_changed`.
    async fn codex_current(
        &self,
        context: &HostContext,
        expected_revision: &str,
    ) -> Result<ProviderPaths, NativeError> {
        let paths = self.codex_paths(context).await?;
        if revision(&paths)? != expected_revision {
            return Err(failure(409, "provider_account_changed"));
        }
        Ok(paths)
    }

    /// The owner connecting another home meanwhile is another account.
    async fn codex_unchanged(
        &self,
        context: &HostContext,
        paths: &ProviderPaths,
    ) -> Result<(), NativeError> {
        let current = self.codex_paths(context).await?;
        if current.home != paths.home
            || current.codex_home != paths.codex_home
            || current.credential_ref != paths.credential_ref
        {
            return Err(failure(409, "provider_account_changed"));
        }
        Ok(())
    }

    /// The models the owner's own Codex offers now. The caller holds the
    /// command lane and has checked its own permission.
    async fn codex_catalog(
        &self,
        context: &HostContext,
        expected_revision: &str,
    ) -> Result<ProviderStatus, NativeError> {
        let paths = self.codex_current(context, expected_revision).await?;
        let executable = self.codex_executable().await?;
        let catalog = owner_provider::managed::inspect_original_models(
            &paths,
            &self.owner.0.host.console.0.owner_provider,
            &executable,
        )
        .await
        .map_err(|error| failure(error.status, error.code))?;
        self.codex_unchanged(context, &paths).await?;
        Ok(catalog)
    }

    /// The account and models of the owner's own Codex, observed now from one
    /// unchanged sign-in.
    #[cfg(feature = "resource-adoption")]
    async fn codex_observation(
        &self,
        context: &HostContext,
        expected_revision: &str,
        deadline: Instant,
    ) -> Result<(hagency_store::owner_resources::VerifiedProviderAccount, ProviderStatus), NativeError> {
        let paths = self.codex_current(context, expected_revision).await?;
        let executable = self.codex_executable().await?;
        let observed = owner_provider::managed::inspect_original_resource(
            &paths,
            &self.owner.0.host.console.0.owner_provider,
            &executable,
            deadline,
            true,
        )
        .await
        .map_err(|error| failure(error.status, error.code))?;
        self.codex_unchanged(context, &paths).await?;
        Ok(observed)
    }

    async fn codex_account(&self, context: &HostContext, pools: u64) -> Option<AccountSummary> {
        if !self.account_enrollment_ready() {
            return None;
        }
        // Not connected for local Agents: there is no such account to show.
        let paths = self.codex_paths(context).await.ok()?;
        let revision = revision(&paths).ok()?;
        Some(AccountSummary {
            id: ACCOUNT.into(),
            kind: KIND,
            runtime: "codex".into(),
            state: "active".into(),
            ordinal: None,
            revision: Some(revision),
            profile: None,
            readiness: "unknown",
            identity_key: None,
            resource_count: pools,
        })
    }

    /// The account list names the owner's own Codex once it is connected. Its
    /// pools appear under it, not as unnamed associations.
    pub(super) async fn add_codex_account(
        &self,
        context: &HostContext,
        session: &Session,
        page: &mut AccountInventory,
    ) {
        if !self.account_enrollment_ready() || self.codex_paths(context).await.is_err() {
            return;
        }
        let pools = self.framework_resource_count(context, session, "codex").await;
        if let Some(account) = self.codex_account(context, pools).await {
            page.accounts.insert(0, account);
            page.accounts
                .retain(|row| !(row.kind == "resource_binding" && row.runtime == "codex"));
        }
    }

    /// `after` continues the list of this account's pools.
    pub(super) async fn codex_account_detail(
        &self,
        context: &HostContext,
        session: &Session,
        after: Option<String>,
    ) -> Result<AccountInventory, NativeError> {
        session
            .authorize(context, Permission::ReadAccounts)
            .map_err(store_error)?;
        let pools = self.framework_resource_count(context, session, "codex").await;
        let account = self
            .codex_account(context, pools)
            .await
            .ok_or_else(|| failure(404, "management_not_found"))?;
        self.framework_account_detail(context, session, account, "codex", after)
            .await
    }

    pub(super) async fn codex_account_models(
        &self,
        input: AccountModelQuery,
    ) -> Result<Value, NativeError> {
        // Bound concurrent provider children per owner; check authority after waiting.
        let _guard = self.owner.0.calls.lock().await;
        let (context, session) = self.authorized().await?;
        session
            .authorize(&context, Permission::ReadAccountModels)
            .map_err(store_error)?;
        let paths = self.codex_current(&context, &input.expected_revision).await?;
        let executable = self.codex_executable().await?;
        let cache_key =
            super::probe_cache::codex_models_key(&paths, &input.expected_revision, &executable);
        let cached = self
            .owner
            .0
            .provider_probe_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get_codex_models(&cache_key, Instant::now());
        if let Some(provider) = cached {
            return Ok(json!({"protocol":hagency_store::management::PROTOCOL,"accountId":input.account_id,
                "revision":input.expected_revision,"enrollmentReady":self.account_enrollment_ready(),
                "provider":provider}));
        }
        let observed = self.codex_catalog(&context, &input.expected_revision).await;
        let (fresh, live) = self.authorized().await?;
        if fresh != context {
            return Err(failure(401, "management_scope_changed"));
        }
        live.authorize(&context, Permission::ReadAccountModels)
            .map_err(store_error)?;
        let projected = super::resource_onboarding::projection("codex", &json!(observed?));
        let provider = json!({"runtime":"codex","connected":true,"models":projected["models"]});
        self.owner
            .0
            .provider_probe_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .put_codex_models(cache_key, provider.clone(), Instant::now());
        Ok(json!({"protocol":hagency_store::management::PROTOCOL,"accountId":input.account_id,
            "revision":input.expected_revision,"enrollmentReady":self.account_enrollment_ready(),
            "provider":provider}))
    }

    /// The owner confirmed this model and monthly maximum in the native
    /// review. The pool is bound to the account observed here, not to one
    /// observed when the models were listed.
    pub(super) async fn enroll_codex_resource(
        &self,
        input: NamespaceEnrollment,
        confirmed_until: Instant,
    ) -> Result<OwnerResourceReceipt, NativeError> {
        #[cfg(not(feature = "resource-adoption"))]
        {
            let _ = (input, confirmed_until);
            Err(failure(409, "device_setup_required"))
        }
        #[cfg(feature = "resource-adoption")]
        {
            let _guard = self.owner.0.calls.lock().await;
            let (context, session) = self.authorized().await?;
            let (registry, profile) = session
                .namespace_enrollment_registry(&context)
                .map_err(store_error)?;
            if Instant::now() >= confirmed_until {
                return Err(failure(403, "provider_confirmation_expired"));
            }
            let deadline = session
                .valid_until()
                .min(confirmed_until)
                .min(Instant::now() + owner_provider::managed::RESOURCE_IDENTITY_TIMEOUT);
            let observed = self
                .codex_observation(&context, &input.account.expected_revision, deadline)
                .await;
            let (fresh, live) = self.authorized().await?;
            if fresh != context {
                return Err(failure(401, "management_scope_changed"));
            }
            live.authorize(&context, Permission::EnrollResources)
                .map_err(store_error)?;
            let (proof, catalog) = observed?;
            super::account_enrollment::validate_model(&input, &json!(catalog))?;
            if Instant::now() >= confirmed_until {
                return Err(failure(403, "provider_confirmation_expired"));
            }
            let consent = registry
                .prepare_enrollment(
                    profile,
                    input.command_id,
                    proof,
                    input.model,
                    input.reasoning,
                    input.monthly_tokens,
                    deadline,
                )
                .map_err(store_error)?;
            let result = consent.approve().await;
            self.finish(&context, result, true).await
        }
    }
}

impl NativeManagement {
    /// How many pools of one coding agent there are, as far as eight pages go.
    pub(super) async fn framework_resource_count(
        &self,
        context: &HostContext,
        session: &Session,
        framework: &str,
    ) -> u64 {
        let mut count = 0u64;
        let mut after = String::new();
        for _ in 0..8 {
            let query = ResourceQuery {
                after: after.clone(),
                framework: Some(framework.into()),
                ..Default::default()
            };
            let Ok(page) = session.resources(context, query).await else {
                break;
            };
            count += page.resources.len() as u64;
            match page.next_after {
                Some(next) => after = next,
                None => break,
            }
        }
        count
    }

    /// A local configuration and one page of its pools.
    pub(super) async fn framework_account_detail(
        &self,
        context: &HostContext,
        session: &Session,
        account: AccountSummary,
        framework: &str,
        after: Option<String>,
    ) -> Result<AccountInventory, NativeError> {
        let query = ResourceQuery {
            after: after.unwrap_or_default(),
            framework: Some(framework.into()),
            ..Default::default()
        };
        // A package that may not read resources still sees the account.
        let (resources, next_after) = session
            .resources(context, query)
            .await
            .map(|page| (page.resources, page.next_after))
            .unwrap_or_default();
        let observed_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
            .ok_or_else(|| failure(503, "management_unavailable"))?;
        let page = AccountInventory {
            protocol: hagency_store::management::PROTOCOL,
            observed_at_ms,
            accounts: Vec::new(),
            account: Some(account),
            resources,
            next_after,
        };
        self.finish(context, Ok(page), false).await
    }
}
