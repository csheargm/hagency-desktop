//! Trusted provider-account proof for the installation-level owner registry.
use super::{ManagementRuntime, NativeError, NativeManagement, failure};
use hagency_store::{
    management::Permission,
    owner_resources::{OwnerOctosProfile, VerifiedProviderAccount},
};

/// What a pool's resource is observed as before its grant is enrolled: the
/// provider account a Codex or Claude resource runs on, or the owner's Octos
/// profile, which is a local budget boundary and never an account proof.
pub(in crate::console::native) enum ResourceWitness {
    Account(VerifiedProviderAccount),
    Octos(OwnerOctosProfile),
}

impl NativeManagement {
    /// The credential one shared Claude launch runs on. The caller is the
    /// shared executor, whose session holds `ExecuteManagedAgents` and nothing
    /// else, so that is the permission asked for here: asking for the two
    /// provider permissions refused every real launch with
    /// `management_access_required`.
    pub(super) async fn shared_claude_credential(
        &self, paths: &crate::console::owner_provider::ProviderPaths,
        until: std::time::Instant,
    ) -> Result<hagency_runtime::claude::account::SharedCredential, NativeError> {
        let _guard = self.owner.0.calls.lock().await;
        let (context, session) = self.authorized().await?;
        session
            .authorize(&context, Permission::ExecuteManagedAgents)
            .map_err(super::management::store_error)?;
        let deadline = until.min(session.valid_until())
            .min(std::time::Instant::now() + std::time::Duration::from_secs(30));
        let credential = crate::console::owner_provider::claude_identity::observe_for_launch(paths, deadline)
            .await.map_err(|e| failure(e.status, e.code))?;
        let (fresh, live) = self.authorized().await?;
        if fresh != context { return Err(failure(401, "management_scope_changed")); }
        live.authorize(&context, Permission::ExecuteManagedAgents)
            .map_err(super::management::store_error)?;
        Ok(credential)
    }
    /// Obtain a short-lived, non-deserializable identity from an already
    /// connected provider. This does not enroll a resource, merge old ledgers,
    /// approve capacity or initiate provider login. Claude reuses its selected
    /// native OAuth credential transiently for the fixed provider profile API;
    /// neither the credential nor public account metadata leaves the adapter.
    /// The native host must still obtain owner consent for registry enrollment.
    pub async fn verified_provider_account(
        &self,
        runtime: ManagementRuntime,
    ) -> Result<VerifiedProviderAccount, NativeError> {
        self.verified_provider_account_inner(runtime, false).await
    }

    async fn verified_provider_account_inner(
        &self,
        runtime: ManagementRuntime,
        fresh_proof: bool,
    ) -> Result<VerifiedProviderAccount, NativeError> {
        let _guard = self.owner.0.calls.lock().await;
        let (context, session) = self.authorized().await?;
        for permission in [Permission::ReadProviders, Permission::ConnectProviders] {
            session
                .authorize(&context, permission)
                .map_err(|_| failure(403, "management_permission_required"))?;
        }
        if runtime == ManagementRuntime::Octos {
            return Err(failure(409, "provider_identity_unavailable"));
        }
        let cookie = self.owner.0.cookie.lock().await.clone();
        let raw_cookie = cookie
            .strip_prefix("hagency_console=")
            .ok_or_else(|| failure(401, "owner_authorization_required"))?;
        let result = crate::console::owner_provider::identity::verify_runtime_proof(
            &self.owner.0.host.console,
            raw_cookie,
            match runtime {
                ManagementRuntime::Claude => hagency_agent_local::runtime::Kind::Claude,
                ManagementRuntime::Antigravity => hagency_agent_local::runtime::Kind::Antigravity,
                ManagementRuntime::Codex => hagency_agent_local::runtime::Kind::Codex,
                ManagementRuntime::Octos => hagency_agent_local::runtime::Kind::Octos,
            },
            fresh_proof,
        )
        .await;
        let (fresh, live) = self.authorized().await?;
        if fresh != context {
            return Err(failure(401, "management_scope_changed"));
        }
        for permission in [Permission::ReadProviders, Permission::ConnectProviders] {
            live.authorize(&context, permission)
                .map_err(|_| failure(403, "management_permission_required"))?;
        }
        let (proof, deadline) = result.map_err(|error| failure(error.status, error.code))?;
        if std::time::Instant::now() >= deadline {
            return Err(failure(409, "provider_identity_unavailable"));
        }
        Ok(proof)
    }
}

impl NativeManagement {
    /// The resource's provider account, or for Octos its profile, observed
    /// under the same owner permissions before and after.
    pub(super) async fn verified_resource_witness(
        &self,
        registry: &hagency_store::owner_resources::OwnerResourceRegistry,
        profile: hagency_store::owner_resources::ProfileAuthority,
        runtime: ManagementRuntime,
        resource: String,
        revision: String,
    ) -> Result<ResourceWitness, NativeError> {
        if runtime != ManagementRuntime::Octos {
            return self
                .verified_resource_provider_account(registry, profile, runtime, resource, revision)
                .await
                .map(ResourceWitness::Account);
        }
        let _guard = self.owner.0.calls.lock().await;
        let (context, session) = self.authorized().await?;
        for p in [Permission::ReadProviders, Permission::ConnectProviders] {
            session.authorize(&context, p).map_err(super::management::store_error)?;
        }
        let result = self
            .octos_resource_profile(&context, &session, registry, profile, resource, revision)
            .await;
        let (fresh, live) = self.authorized().await?;
        if fresh != context {
            return Err(failure(401, "management_scope_changed"));
        }
        for p in [Permission::ReadProviders, Permission::ConnectProviders] {
            live.authorize(&context, p).map_err(super::management::store_error)?;
        }
        result.map(ResourceWitness::Octos)
    }
    pub(super) async fn verified_resource_provider_account(
        &self,
        registry: &hagency_store::owner_resources::OwnerResourceRegistry,
        profile: hagency_store::owner_resources::ProfileAuthority,
        runtime: ManagementRuntime,
        resource: String,
        revision: String,
    ) -> Result<VerifiedProviderAccount, NativeError> {
        // A pool bound to a retired separate Codex sign-in folder is refused,
        // never observed as the owner's own account.
        registry.check_sign_in(profile,resource,revision).await.map_err(super::management::store_error)?;
        if !matches!(runtime, ManagementRuntime::Claude | ManagementRuntime::Antigravity) {
            return self.verified_provider_account_inner(runtime, true).await;
        }
        // Claude and Antigravity resources have no separate sign-in folder:
        // they use the owner's connected local configuration.
        let _guard=self.owner.0.calls.lock().await;
        let (context,session)=self.authorized().await?;
        for p in [Permission::ReadProviders,Permission::ConnectProviders] {session.authorize(&context,p).map_err(super::management::store_error)?;}
        let result=if runtime==ManagementRuntime::Antigravity {
            self.antigravity_resource_proof(&context,&session).await
        } else {
            self.claude_resource_proof(&context,&session).await
        };
        let (fresh,live)=self.authorized().await?;
        if fresh!=context {return Err(failure(401,"management_scope_changed"));}
        for p in [Permission::ReadProviders,Permission::ConnectProviders] {live.authorize(&context,p).map_err(super::management::store_error)?;}
        result
    }
}

impl NativeManagement {
    #[cfg(feature="resource-adoption")]
    #[cfg(any(unix, test))]
    async fn original_quota_paths(
        &self, context:&hagency_store::management::HostContext,
    )->Result<super::super::owner_provider::ProviderPaths,NativeError> {
        let device=self.owner.0.host.console.authorized_device().await
            .map_err(crate::console::proof_refused(failure, 401, "owner_authorization_required"))?;
        device.bearer().map_err(|_|failure(401,"owner_authorization_required"))?;
        self.check_observation_device(context,&device)?;
        // Same authenticated original profile and saved provider selection as
        // legacy-resource execution. No resource-supplied path or ambient-home
        // fallback: a shared home requires the existing explicit choice file.
        super::super::owner_provider::paths(self.owner.0.host.state_directory(),
            device.origin(),device.issuer(),device.subject(),device.owner_mxid())
            .map_err(|e|failure(e.status,e.code))
    }

    /// Daemon-only read observation of the current local resource's quota, on
    /// the owner's own Codex home that the owner chose to connect. Never opens
    /// an ambient home.
    #[cfg(any(unix, test))]
    pub(crate) async fn refresh_resource_quota(
        &self, resource:&hagency_store::management::ResourceSummary,
    )->Result<(),NativeError> {
        #[cfg(not(feature="resource-adoption"))]
        {let _=resource;Err(failure(409,"provider_identity_unavailable"))}
        #[cfg(feature="resource-adoption")]
        {
            if resource.framework!="codex" {return Err(failure(409,"provider_identity_unavailable"));}
            let telemetry=self.owner.telemetry();
            telemetry.forget_current_account(&resource.id);
            // A background read must not hold the global command mutex.
            // Sign-in and session gates are rechecked after the bounded probe;
            // provider TaskCustody owns child cleanup during owner shutdown.
            let (context,session)=self.authorized().await?;
            let (registry,profile)=session.resource_observation_registry(&context).map_err(super::management::store_error)?;
            registry.check_sign_in(profile.clone(),resource.id.clone(),resource.revision.clone()).await
                .map_err(super::management::store_error)?;
            let original=self.original_quota_paths(&context).await?;
            let deadline=session.valid_until().min(std::time::Instant::now()+std::time::Duration::from_secs(30));
            #[cfg(test)]
            let fixture=self.owner.0.codex_executable.lock().unwrap().clone();
            #[cfg(test)]
            let executable=match fixture {Some(path)=>path,None=>super::super::owner_provider::executable().await.map_err(|e|failure(e.status,e.code))?};
            #[cfg(not(test))]
            let executable=super::super::owner_provider::executable().await.map_err(|e|failure(e.status,e.code))?;
            let (observation,proof)=super::super::owner_provider::managed::inspect_original_quota(&original,&self.owner.0.host.console.0.owner_provider,&executable,deadline).await
                .map_err(|e|failure(e.status,e.code))?;
            let (fresh,live)=self.authorized().await?;
            if fresh!=context {return Err(failure(401,"management_scope_changed"));}
            for permission in [Permission::ReadResources,Permission::ReadProviders] {live.authorize(&context,permission).map_err(super::management::store_error)?;}
            let current=self.original_quota_paths(&context).await?;
            if original.home!=current.home || original.codex_home!=current.codex_home
                || original.shared!=current.shared || original.credential_ref!=current.credential_ref {
                return Err(failure(409,"provider_account_changed"));
            }
            registry.check_sign_in(profile.clone(),resource.id.clone(),resource.revision.clone()).await
                .map_err(super::management::store_error)?;
            // Read-only canonical binding rejects a different stable account,
            // revoked access, or changed definition even if the probe itself
            // observed internally consistent provider metadata.
            let binding=registry.verify_provider_resource(profile,resource.id.clone(),proof).await
                .map_err(super::management::store_error)?;
            if binding.resource_revision()!=resource.revision {return Err(failure(409,"management_resource_source_changed"));}
            if std::time::Instant::now()>=deadline {return Err(failure(409,"provider_identity_unavailable"));}
            telemetry.observe_codex_quota(&resource.id,observation).map_err(|_|failure(503,"provider_telemetry_unavailable"))?;
            Ok(())
        }
    }
}
