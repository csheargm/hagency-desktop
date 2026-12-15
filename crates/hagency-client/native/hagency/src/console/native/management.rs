//! Embedded resource management. No HTTP request, listener or browser assets.
use super::{NativeError, NativeOwner, failure};
use crate::console::owned_agents::profile_identity;
use hagency_store::management as service;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

fn paginate_accounts(page:&mut service::AccountInventory,after:Option<&str>)->Result<(),NativeError> {
    if page.accounts.len()>256 {return Err(failure(503,"management_capacity"));}
    page.accounts.sort_by(|a,b|a.id.cmp(&b.id));
    if page.accounts.windows(2).any(|w|w[0].id==w[1].id) {return Err(failure(409,"management_revision_conflict"));}
    if let Some(after)=after {page.accounts.retain(|row|row.id.as_str()>after);}
    if page.accounts.len()>16 {
        page.accounts.truncate(16);
        page.next_after=page.accounts.last().map(|row|row.id.clone());
    } else {page.next_after=None;}
    Ok(())
}

#[cfg(test)]
mod account_page_tests {
    use super::*;
    #[test]
    fn locked_management_store_is_not_a_registry_handoff() {
        let locked = store_error(hagency_store::Error::Locked);
        assert_eq!((locked.status, locked.code.as_str()), (503, "management_unavailable"));
    }
    fn page(ids:&[String])->service::AccountInventory {
        service::AccountInventory {protocol:service::PROTOCOL,observed_at_ms:1,account:None,resources:vec![],next_after:None,
            accounts:ids.iter().map(|id|service::AccountSummary {id:id.clone(),kind:"local_configuration",runtime:"octos".into(),state:"active".into(),ordinal:None,revision:None,profile:None,readiness:"unknown",identity_key:None,resource_count:0}).collect()}
    }
    #[test]
    fn merged_account_pages_neither_drop_nor_repeat_profiles() {
        let mut ids=(0..40).map(|n|if n%2==0 {format!("account_octos_{n:02}")} else {format!("account_{n:02}")}).collect::<Vec<_>>();
        ids.reverse();let mut expected=ids.clone();expected.sort();
        let mut seen=Vec::new();let mut after=None;
        loop {let mut value=page(&ids);paginate_accounts(&mut value,after.as_deref()).unwrap();
            assert!(value.accounts.len()<=16);
            if let Some(next)=&value.next_after {assert_eq!(value.accounts.last().map(|r|&r.id),Some(next));}
            seen.extend(value.accounts.into_iter().map(|r|r.id));
            match value.next_after {Some(next)=>after=Some(next),None=>break}
        }
        assert_eq!(seen,expected);
        ids.push(ids[0].clone());assert_eq!(paginate_accounts(&mut page(&ids),None).unwrap_err().code,"management_revision_conflict");
    }
}

#[cfg(test)]
#[path = "management_shutdown_tests.rs"]
mod shutdown_tests;
#[cfg(all(test, feature = "resource-adoption"))]
#[path = "management_server_only_tests.rs"]
mod server_only_tests;

/// The Rinx host constructs this from its reviewed package lease, never from
/// Splash arguments. Each instance retains its exact permission set and epoch.
pub struct ManagementPackage {
    pub digest: String,
    pub instance: u64,
    pub account_epoch: u64,
    pub permissions: Vec<service::Permission>,
}

#[derive(Clone)]
enum ManagementStore {
    Server(service::ServerManagementJournal),
    #[cfg(feature = "resource-adoption")]
    Current(Box<hagency_store::owner_resources::adoption::CurrentManagementStore>),
}
impl ManagementStore {
    async fn shutdown(&self) -> Result<(), hagency_store::Error> {
        match self {
            Self::Server(journal) => journal.shutdown().await,
            #[cfg(feature = "resource-adoption")]
            Self::Current(store) => store.shutdown().await,
        }
    }
    fn session(
        &self,
        context: service::HostContext,
        permissions: impl IntoIterator<Item = service::Permission>,
        expires: Instant,
    ) -> Result<service::Session, hagency_store::Error> {
        match self {
            Self::Server(journal) => {
                service::Session::new_server(journal.clone(), context, permissions, expires)
            }
            #[cfg(feature = "resource-adoption")]
            Self::Current(store) => {
                service::Session::new_current(store.as_ref().clone(), context, permissions, expires)
            }
        }
    }
}
#[derive(Default)]
pub(super) struct Registry {
    retired: AtomicBool,
    store: tokio::sync::Mutex<Option<ManagementStore>>,
    drain: tokio::sync::Mutex<Drain>,
    sessions: Mutex<Vec<service::WeakManagementAuthority>>,
    pub(super) mutations: tokio::sync::Mutex<()>,
    /// What this owner last told the server about its ledger database.
    pub(super) ledger: tokio::sync::Mutex<super::allocation_transport::LedgerDeclaration>,
}

#[derive(Default)]
enum Drain {
    #[default]
    Idle,
    Running(tokio::task::JoinHandle<Result<(), DrainFailure>>),
    Finished(Result<(), DrainFailure>),
}

#[derive(Clone, Copy)]
enum DrainFailure {
    Unknown,
    Unavailable,
}

impl Registry {
    pub(super) async fn has_store(&self) -> bool {
        self.ensure_live().is_ok() && self.store.lock().await.is_some()
    }
    #[cfg(feature = "resource-adoption")]
    pub(super) async fn install_current(
        &self,
        store: hagency_store::owner_resources::adoption::CurrentManagementStore,
    ) -> Result<(), NativeError> {
        let mut current = self.store.lock().await;
        self.ensure_live()?;
        if current.is_some() || !store.is_live() {
            return Err(failure(409, "management_backing_changed"));
        }
        *current = Some(ManagementStore::Current(Box::new(store)));
        Ok(())
    }
    #[cfg(feature = "resource-adoption")]
    pub(super) async fn current_ready(&self) -> bool {
        self.ensure_live().is_ok()
            && matches!(self.store.lock().await.as_ref(),Some(ManagementStore::Current(store)) if store.is_live())
    }
    #[cfg(feature = "resource-adoption")]
    pub(super) async fn matches_current(
        &self,
        registry: &hagency_store::owner_resources::OwnerResourceRegistry,
        profile: &str,
        account: &str,
    ) -> bool {
        let current = self.store.lock().await;
        self.ensure_live().is_ok()
            && matches!(current.as_ref(),Some(ManagementStore::Current(store)) if store.is_live() && store.matches_registry(registry) && store.matches_profile(profile,account))
    }
    fn ensure_live(&self) -> Result<(), NativeError> {
        if self.retired.load(Ordering::Acquire) {
            return Err(failure(401, "management_access_required"));
        }
        Ok(())
    }
    pub(super) fn retire(&self) {
        self.retired.store(true, Ordering::Release);
        if let Ok(mut sessions) = self.sessions.lock() {
            for session in sessions.drain(..) {
                session.retire();
            }
        }
    }
    #[cfg(test)]
    pub(super) fn live_scope_count(&self) -> usize {
        self.sessions
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.is_live())
            .count()
    }
    fn remember(&self, session: service::Session) -> Result<(), NativeError> {
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| failure(503, "management_unavailable"))?;
        if self.retired.load(Ordering::Acquire) {
            session.retire();
            return Err(failure(401, "owner_authorization_required"));
        }
        sessions.retain(service::WeakManagementAuthority::is_live);
        if sessions.len() >= 16 {
            session.retire();
            tracing::warn!(
                origin = "host",
                live = sessions.len(),
                limit = 16,
                code = "management_capacity",
                "No management session is free"
            );
            return Err(failure(503, "management_capacity"));
        }
        sessions.push(session.authority().downgrade());
        Ok(())
    }
    /// Retain one original shutdown attempt across cancelled and concurrent
    /// callers. A positive result is the domain worker's acknowledgement after
    /// repository drop, not proof that every runtime/provider writer stopped.
    /// Migration must separately drain those writers and reacquire source locks.
    /// A timed-out/closed attempt remains failed even if the channel later closes.
    pub(super) async fn drain(&self) -> Result<(), NativeError> {
        self.retire();
        let mut drain = self.drain.lock().await;
        if matches!(*drain, Drain::Idle) {
            let store = self.store.lock().await;
            *drain = match store.as_ref() {
                None => Drain::Finished(Ok(())),
                Some(store) => {
                    let store = store.clone();
                    // Keep the task in the registry before the next await. A
                    // dropped caller cannot lose its acknowledgement receiver.
                    Drain::Running(tokio::spawn(async move {
                        store.shutdown().await.map_err(|error| match error {
                            hagency_store::Error::OutcomeUnknown => DrainFailure::Unknown,
                            _ => DrainFailure::Unavailable,
                        })
                    }))
                }
            };
        }
        if let Drain::Running(task) = &mut *drain {
            let result = task.await.unwrap_or(Err(DrainFailure::Unknown));
            *drain = Drain::Finished(result);
        }
        let Drain::Finished(result) = *drain else {
            unreachable!("shutdown task retained until completion")
        };
        drop(drain);
        if result.is_ok() {
            self.store.lock().await.take();
        }
        result.map_err(|error| match error {
            DrainFailure::Unknown => failure(409, "management_drain_outcome_unknown"),
            DrainFailure::Unavailable => failure(503, "management_drain_unavailable"),
        })
    }
}

#[derive(Default)]
struct PackageSessions {
    /// The embedding package's fixed lifetime, independent of renewable SDK tokens.
    deadline: Option<Instant>,
    current: Option<(service::HostContext, service::Session)>,
    issued: Vec<service::WeakManagementAuthority>,
}
impl PackageSessions {
    fn restrict_deadline(&mut self, until: Instant) -> Instant {
        let deadline = self.deadline.map_or(until, |prior| prior.min(until));
        if self.deadline != Some(deadline) {
            self.retire();
            self.deadline = Some(deadline);
        }
        deadline
    }
    fn retire(&mut self) {
        if let Some((_, current)) = self.current.take() {
            current.retire();
        }
        for authority in self.issued.drain(..) {
            authority.retire();
        }
    }
    /// The session a new operation runs under: the cached one while it still
    /// serves, else one that `issue` makes. `bound` is the end of everything
    /// the session may not outlive: the proof of identity and the package's
    /// and the controller's deadlines.
    fn session_until(
        &mut self,
        context: &service::HostContext,
        bound: Instant,
        now: Instant,
        issue: impl FnOnce(Instant) -> Result<service::Session, NativeError>,
    ) -> Result<service::Session, NativeError> {
        let expires = bound.min(now + SESSION_TERM);
        if let Some((_, session)) = &self.current
            && session.is_live()
            && session_serves(session.valid_until(), expires, bound, now)
        {
            return Ok(session.clone());
        }
        // A fresh operation uses the current authenticated deadline. Drop only
        // the cache's strong reference; queued/in-flight copies keep their own
        // unchanged deadline and remain revocable through the weak handles.
        self.current.take();
        let session = issue(expires)?;
        self.issued.push(session.authority().downgrade());
        self.current = Some((context.clone(), session.clone()));
        Ok(session)
    }
}

/// The longest a management session lasts, whatever the proof behind it.
const SESSION_TERM: Duration = Duration::from_secs(60);
/// How long a session cut to `SESSION_TERM` serves new operations before the
/// next one is issued.
const SESSION_REUSE: Duration = Duration::from_secs(30);

/// Whether the cached session serves an operation that may run until
/// `expires`, the nearer of `bound` and `SESSION_TERM` from `now`.
///
/// While `bound` is the nearer end, every call under one proof of identity
/// computes the same end and shares the session; a new proof gets a new one.
/// When the term is the nearer end (a proof longer than the term, as under a
/// two-minute authorization window), the end moves with the clock, no two
/// calls agree, and each would issue a session of its own until the sixteen
/// that the registry admits are all alive. Such a session is kept for
/// `SESSION_REUSE` instead: it ends no later than `bound` allows, and at
/// least the rest of its term is left to the operation.
fn session_serves(session_until: Instant, expires: Instant, bound: Instant, now: Instant) -> bool {
    session_until == expires
        || (session_until <= bound && session_until + SESSION_REUSE >= now + SESSION_TERM)
}

pub struct NativeManagement {
    pub(super) owner: NativeOwner,
    package: ManagementPackage,
    store: ManagementStore,
    profile: String,
    retired: AtomicBool,
    // Session renewal is serialized but resource reads/writes remain on the
    // bounded domain worker. The UI thread never opens or queries SQLite.
    session: Mutex<PackageSessions>,
    controller_lifetime: Mutex<Option<Arc<dyn Fn() -> Option<Instant> + Send + Sync>>>,
}
impl Drop for NativeManagement {
    fn drop(&mut self) {
        self.retired.store(true, Ordering::Release);
        if let Ok(current) = self.session.get_mut() {
            current.retire();
        }
    }
}

impl NativeOwner {
    pub async fn management(
        &self,
        package: ManagementPackage,
    ) -> Result<Arc<NativeManagement>, NativeError> {
        self.0.management.ensure_live()?;
        self.sync_management_matrix().await?;
        let device = self
            .0
            .host
            .console
            .authorized_device()
            .await
            .map_err(crate::console::proof_refused(failure, 401, "owner_authorization_required"))?;
        device
            .bearer()
            .map_err(|_| failure(401, "owner_authorization_required"))?;
        if device.origin() != self.0.expected_origin || device.owner_mxid() != self.0.expected_owner
        {
            return Err(failure(401, "matrix_account_mismatch"));
        }
        let profile = profile_identity(
            device.origin(),
            device.issuer(),
            device.subject(),
            device.owner_mxid(),
        )
        .map_err(|_| failure(401, "management_profile_mismatch"))?;
        // Validate package context before any filesystem operation.
        service::HostContext::new(
            device.owner_mxid().into(),
            package.account_epoch,
            package.digest.clone(),
            package.instance,
            device.device_id().into(),
            device.generation(),
        )
        .map_err(store_error)?;
        let store = {
            let mut current = self.0.management.store.lock().await;
            self.0.management.ensure_live()?;
            if current.is_none() {
                self.require_regular_mode()?;
                let root = self
                    .0
                    .host
                    .console
                    .0
                    .server_login
                    .state_directory()
                    .ok_or(failure(503, "management_state_unavailable"))?;
                let origin = device.origin().to_owned();
                let issuer = device.issuer().to_owned();
                let subject = device.subject().to_owned();
                let owner = device.owner_mxid().to_owned();
                let store = tokio::task::spawn_blocking(move || {
                    // Derive the same authenticated profile key as the owner
                    // engine. Resource reads must not initialize the unrelated
                    // personal-agent SQLite file or race its startup worker.
                    let profile = profile_identity(&origin, &issuer, &subject, &owner)
                        .map_err(|_| failure(401, "management_profile_mismatch"))?;
                    let owners = root.join("owned-agent-owners");
                    hagency_store::private::directory(&owners).map_err(store_error)?;
                    let directory = owners.join(format!("management_{profile}"));
                    // Server management owns only its private journal. A resource
                    // profile is installed explicitly by the canonical initializer.
                    service::ServerManagementJournal::open(&directory, &profile, &owner)
                        .map(ManagementStore::Server).map_err(store_error)
                })
                .await
                .map_err(|_| failure(503, "management_state_unavailable"))??;
                self.0.management.ensure_live()?;
                device
                    .bearer()
                    .map_err(|_| failure(401, "owner_authorization_required"))?;
                *current = Some(store);
            }
            let store = current.as_ref().unwrap();
            #[cfg(feature = "resource-adoption")]
            if let ManagementStore::Current(adopted) = store
                && !adopted.matches_profile(&profile, device.owner_mxid())
            {
                return Err(failure(401, "management_profile_mismatch"));
            }
            store.clone()
        };
        let manager = Arc::new(NativeManagement {
            owner: self.clone(),
            package,
            store,
            profile,
            retired: AtomicBool::new(false),
            session: Default::default(),
            controller_lifetime: Default::default(),
        });
        manager.authorized().await?;
        Ok(manager)
    }
}

impl NativeManagement {
    pub(super) async fn current_setup_journal(&self) -> Result<service::ServerManagementJournal,NativeError> {
        let (context,session)=self.authorized().await?;
        session.authorize(&context,service::Permission::ReadResources).map_err(store_error)?;
        match &self.store {
            ManagementStore::Server(journal) => Ok(journal.clone()),
            #[cfg(feature="resource-adoption")]
            ManagementStore::Current(_) => Err(failure(409,"empty_device_already_active")),
        }
    }
    /// Keep a read-only provider selection bound to the already authorized
    /// management context without exposing package or profile internals.
    #[cfg(feature="resource-adoption")]
    pub(super) fn check_observation_device(
        &self, context:&service::HostContext, device:&crate::console::AuthorizedDevice,
    )->Result<(),NativeError> {
        let expected=service::HostContext::new(device.owner_mxid().into(),
            self.package.account_epoch,self.package.digest.clone(),self.package.instance,
            device.device_id().into(),device.generation()).map_err(store_error)?;
        if self.is_retired() || &expected!=context
            || device.origin()!=self.owner.0.expected_origin
            || profile_identity(device.origin(),device.issuer(),device.subject(),device.owner_mxid())
                .map_err(|_|failure(401,"management_profile_mismatch"))?!=self.profile {
            return Err(failure(401,"management_scope_changed"));
        }
        Ok(())
    }

    /// Bind once to the hosting controller. Renewal only affects future
    /// sessions; issued writer authorities retain their original deadlines.
    pub fn bind_controller_lifetime(&self, lifetime: Arc<dyn Fn() -> Option<Instant> + Send + Sync>) -> Result<(), NativeError> {
        let mut bound = self.controller_lifetime.lock().map_err(|_| failure(503,"management_unavailable"))?;
        if bound.is_some() || lifetime().is_none_or(|until| until <= Instant::now()) {
            return Err(failure(401,"management_scope_changed"));
        }
        *bound = Some(lifetime);
        Ok(())
    }

    /// The end of the authority this package acts under: the proof of its
    /// device, its own deadline and its controller's. A management session
    /// ends sooner and is taken again for every step.
    pub(super) fn authority_end(
        &self,
        device: &crate::console::AuthorizedDevice,
    ) -> Result<Instant, NativeError> {
        let package = self
            .session
            .lock()
            .map_err(|_| failure(503, "management_unavailable"))?
            .deadline;
        self.bounded(device.valid_until(), package)
    }
    fn bounded(&self, proof: Instant, package: Option<Instant>) -> Result<Instant, NativeError> {
        let mut bound = proof;
        if let Some(deadline) = package { bound = bound.min(deadline); }
        if let Some(deadline) = self.controller_deadline()? { bound = bound.min(deadline); }
        Ok(bound)
    }
    fn controller_deadline(&self) -> Result<Option<Instant>, NativeError> {
        let bound = self.controller_lifetime.lock().map_err(|_| failure(503,"management_unavailable"))?;
        match bound.as_ref() {
            None => Ok(None),
            Some(lifetime) => lifetime().filter(|until| *until > Instant::now()).map(Some)
                .ok_or_else(|| failure(401,"management_scope_changed")),
        }
    }
    /// Only shortens authority. Existing queued scopes are fenced before any
    /// later operation can receive a session with this package deadline.
    pub fn restrict_to_deadline(&self, until: Instant) -> Result<(), NativeError> {
        let mut current = self.session.lock().map_err(|_| failure(503, "management_unavailable"))?;
        let deadline = current.restrict_deadline(until);
        if deadline <= Instant::now() || self.retired.load(Ordering::Acquire) {
            return Err(failure(401, "management_scope_changed"));
        }
        Ok(())
    }
    /// The server-facing name of the owner database whose mutation numbers
    /// this manager's receipts carry. Only a current profile has one.
    pub(super) fn ledger_id(&self) -> Option<String> {
        #[cfg(feature = "resource-adoption")]
        if let ManagementStore::Current(store) = &self.store {
            return Some(store.ledger_id());
        }
        None
    }
    /// See `OwnerResourceRegistry::ledger_created_empty`.
    pub(super) fn ledger_created_empty(&self) -> bool {
        #[cfg(feature = "resource-adoption")]
        if let ManagementStore::Current(store) = &self.store {
            return store.ledger_created_empty();
        }
        false
    }
    /// See `OwnerResourceRegistry::ledger_reports_undeclared`.
    pub(super) fn ledger_reports_undeclared(&self) -> Result<(), NativeError> {
        #[cfg(feature = "resource-adoption")]
        if let ManagementStore::Current(store) = &self.store {
            return store.ledger_reports_undeclared().map_err(store_error);
        }
        Ok(())
    }
    pub(super) fn account_enrollment_ready(&self)->bool {
        #[cfg(feature="resource-adoption")]
        {matches!(&self.store,ManagementStore::Current(_))}
        #[cfg(not(feature="resource-adoption"))]
        {false}
    }


    /// Irreversible package or owner retirement. Expired renewable sessions are
    /// not retirement, and a false result does not replace current authorization.
    pub fn is_retired(&self) -> bool {
        self.retired_reason().is_some()
    }
    /// Which retirement applies, for the boundary log only.
    fn retired_reason(&self) -> Option<&'static str> {
        if self.retired.load(Ordering::Acquire) {
            Some("package_retired")
        } else if self.controller_deadline().is_err() {
            Some("controller_deadline")
        } else if self.owner.0.management.retired.load(Ordering::Acquire) {
            Some("owner_management_retired")
        } else if self.session.lock().map_or(true, |current| current.deadline.is_some_and(|until| Instant::now() >= until)) {
            Some("session_deadline")
        } else {
            None
        }
    }
    pub(super) async fn authorized(
        &self,
    ) -> Result<(service::HostContext, service::Session), NativeError> {
        self.authorized_for_cookie(None).await
    }

    pub(super) async fn authorized_for_cookie(
        &self, expected_cookie: Option<&str>,
    ) -> Result<(service::HostContext, service::Session), NativeError> {
        let (context, session, _) = self.authorized_device_for_cookie(expected_cookie).await?;
        Ok((context, session))
    }
    /// The permissions and the device credential have the same authenticated origin and deadline.
    pub(super) async fn authorized_device_for_cookie(
        &self, expected_cookie: Option<&str>,
    ) -> Result<(service::HostContext, service::Session, crate::console::AuthorizedDevice), NativeError> {
        if let Some(reason) = self.retired_reason() {
            return Err(authorization_failed(reason, failure(401, "management_access_required")));
        }
        self.owner
            .sync_management_matrix()
            .await
            .map_err(|error| authorization_failed("matrix_sync", error))?;
        // Renewal may reuse a cached device grant; each management boundary
        // still requires the SDK's current account/token source.
        let cookie = self.owner.0.cookie.lock().await.clone();
        let raw = cookie
            .strip_prefix("hagency_console=")
            .ok_or_else(|| failure(401, "owner_authorization_required"))?;
        if expected_cookie.is_some_and(|expected| expected != raw) {
            return Err(failure(401, "management_scope_changed"));
        }
        self.owner
            .0
            .host
            .console
            .0
            .server_login
            .check_matrix_source(raw)
            .await
            .map_err(|code| {
                authorization_failed("matrix_source", failure(
                    if code.ends_with("unavailable") {
                        503
                    } else {
                        401
                    },
                    code,
                ))
            })?;
        if let Some(reason) = self.retired_reason() {
            return Err(authorization_failed(reason, failure(401, "management_access_required")));
        }
        let device = self
            .owner
            .0
            .host
            .console
            .authorized_device()
            .await
            .map_err(|error| authorization_failed("device", device_failure(error)))?;
        device
            .bearer()
            .map_err(|_| authorization_failed("device_bearer", failure(401, "owner_authorization_required")))?;
        if device.origin() != self.owner.0.expected_origin
            || device.owner_mxid() != self.owner.0.expected_owner
        {
            return Err(authorization_failed("account", failure(401, "matrix_account_mismatch")));
        }
        if profile_identity(
            device.origin(),
            device.issuer(),
            device.subject(),
            device.owner_mxid(),
        )
        .map_err(|_| failure(401, "management_profile_mismatch"))?
            != self.profile
        {
            return Err(failure(401, "management_profile_mismatch"));
        }
        let context = service::HostContext::new(
            device.owner_mxid().into(),
            self.package.account_epoch,
            self.package.digest.clone(),
            self.package.instance,
            device.device_id().into(),
            device.generation(),
        )
        .map_err(store_error)?;
        let mut current = self
            .session
            .lock()
            .map_err(|_| failure(503, "management_unavailable"))?;
        if self.retired.load(Ordering::Acquire) {
            return Err(failure(401, "management_access_required"));
        }
        if current
            .current
            .as_ref()
            .is_some_and(|(old, _)| *old != context)
        {
            current.retire();
        }
        current
            .issued
            .retain(service::WeakManagementAuthority::is_live);
        let bound = self.bounded(device.valid_until(), current.deadline)?;
        let session = current.session_until(&context, bound, Instant::now(), |expires| {
            let session = self
                .store
                .session(
                    context.clone(),
                    self.package.permissions.iter().copied(),
                    expires,
                )
                .map_err(store_error)?;
            self.owner.0.management.remember(session.clone())?;
            Ok(session)
        })?;
        Ok((context, session, device))
    }
    /// The check of the authority a call ran under, made after the call.
    ///
    /// When the call's change is made (`committed`), what is left is to
    /// confirm that this authority still stands. A check that cannot be made
    /// now is not an answer, so it is made again for a while, and only then
    /// is the outcome called unknown. A refusal is final at once.
    pub(super) async fn authorized_after(
        &self,
        committed: bool,
    ) -> Result<(service::HostContext, service::Session), NativeError> {
        if !committed {
            return self.authorized().await;
        }
        check_after_change(patience_after_change(), || self.authorized())
            .await
            .map_err(|_| failure(409, "management_outcome_unknown"))
    }
    pub(super) async fn finish<T>(
        &self,
        original: &service::HostContext,
        result: Result<T, hagency_store::Error>,
        mutation: bool,
    ) -> Result<T, NativeError> {
        let (current, _) = self.authorized_after(mutation && result.is_ok()).await?;
        if current != *original {
            return Err(if mutation && result.is_ok() {
                failure(409, "management_outcome_unknown")
            } else {
                failure(401, "management_scope_changed")
            });
        }
        result.map_err(store_error)
    }
    pub async fn resources(
        &self,
        query: service::ResourceQuery,
    ) -> Result<service::ResourcePage, NativeError> {
        let (context, session) = self.authorized().await?;
        let result = session.resources(&context, query).await;
        self.finish(&context, result, false).await
    }
    pub async fn account_inventory(&self, query: service::AccountInventoryQuery) -> Result<service::AccountInventory, NativeError> {
        query.validate().map_err(store_error)?;
        let (context, session) = self.authorized().await?;
        if query.id.as_deref() == Some(super::claude_account::ACCOUNT) {
            return self.claude_account_detail(&context, &session, query.after).await;
        }
        if query.id.as_deref() == Some(super::antigravity_account::ACCOUNT) {
            return self.antigravity_account_detail(&context, &session, query.after).await;
        }
        if query.id.as_deref() == Some(super::codex_account::ACCOUNT) {
            return self.codex_account_detail(&context, &session, query.after).await;
        }
        if let Some(id)=query.id.as_deref() {
            if super::octos_account::is_octos_account(id) {
                return self.octos_account_detail(&context,&session,id,query.after).await;
            }
            let result=session.account_inventory(&context,query).await;
            return self.finish(&context,result,false).await;
        }
        // Virtual local configurations and stored accounts share one ordered
        // cursor. Read all bounded stored pages before merging: otherwise an
        // inserted profile could advance past unseen stored accounts.
        let after=query.after;
        let mut cursor=after.clone();
        let mut all=Vec::new();
        let mut observed_at_ms=None;
        for _ in 0..32 {
            let result=session.account_inventory(&context,service::AccountInventoryQuery{id:None,after:cursor.clone()}).await;
            let page=self.finish(&context,result,false).await?;
            observed_at_ms.get_or_insert(page.observed_at_ms);
            let next=page.next_after;
            if next.as_ref().is_some_and(|id|page.accounts.last().map(|r|&r.id)!=Some(id) || cursor.as_ref()==Some(id)) {
                return Err(failure(409,"management_revision_conflict"));
            }
            all.extend(page.accounts);
            if all.len()>256 {return Err(failure(503,"management_capacity"));}
            if let Some(next)=next {cursor=Some(next);} else {cursor=None;break;}
        }
        if cursor.is_some() {return Err(failure(503,"management_capacity"));}
        let mut claude_page=service::AccountInventory {protocol:service::PROTOCOL,observed_at_ms:observed_at_ms.unwrap_or_default(),accounts:Vec::new(),account:None,resources:Vec::new(),next_after:None};
        let mut codex_page=service::AccountInventory {protocol:service::PROTOCOL,observed_at_ms:observed_at_ms.unwrap_or_default(),accounts:Vec::new(),account:None,resources:Vec::new(),next_after:None};
        let mut antigravity_page=service::AccountInventory {protocol:service::PROTOCOL,observed_at_ms:observed_at_ms.unwrap_or_default(),accounts:Vec::new(),account:None,resources:Vec::new(),next_after:None};
        let (_, _, _, octos) = tokio::join!(
            self.add_claude_account(&context,&session,&mut claude_page,true),
            self.add_codex_account(&context,&session,&mut codex_page),
            self.add_antigravity_account(&context,&session,&mut antigravity_page,true),
            self.octos_accounts(&context,&session),
        );
        let octos = octos?;
        let mut page=service::AccountInventory {protocol:service::PROTOCOL,observed_at_ms:observed_at_ms.unwrap_or_default(),accounts:all,account:None,resources:Vec::new(),next_after:None};
        if !claude_page.accounts.is_empty() {
            page.accounts.extend(claude_page.accounts);
            page.accounts.retain(|row| !(row.kind == "resource_binding" && row.runtime == "claude"));
        }
        if !codex_page.accounts.is_empty() {
            page.accounts.extend(codex_page.accounts);
            page.accounts.retain(|row| !(row.kind == "resource_binding" && row.runtime == "codex"));
        }
        if !antigravity_page.accounts.is_empty() {
            page.accounts.extend(antigravity_page.accounts);
            page.accounts.retain(|row| !(row.kind == "resource_binding" && row.runtime == "antigravity"));
        }
        page.accounts.extend(octos);
        paginate_accounts(&mut page,after.as_deref())?;
        let (fresh, live) = self.authorized().await?;
        if fresh != context {return Err(failure(401, "management_scope_changed"));}
        live.authorize(&context, service::Permission::ReadAccounts).map_err(store_error)?;
        Ok(page)
    }
    pub async fn resource_detail(
        &self,
        query: service::ResourceDetailQuery,
    ) -> Result<service::ResourceDetail, NativeError> {
        query.validate().map_err(store_error)?;
        let (context, session) = self.authorized().await?;
        let result = session.resource_detail(&context, query).await;
        self.finish(&context, result, false).await
    }
    pub async fn publish_resource(&self,input:service::PublishResource)
        -> Result<hagency_store::ResourcePublicationResult,NativeError> {
        input.validate().map_err(store_error)?;
        let intent=service::Intent::new(service::IntentOperation::PublishResource,input.command_id.clone(),&input).map_err(store_error)?;
        self.with_intent(intent,self.publish_resource_now(input)).await
    }
    async fn publish_resource_now(&self,input:service::PublishResource)
        -> Result<hagency_store::ResourcePublicationResult,NativeError> {
        let (context,session)=self.authorized().await?;
        let result=session.publish_resource(&context,input).await;
        self.finish(&context,result,true).await
    }
    pub fn retire(&self) {
        // Package closure is local and must not log the human out of Matrix.
        // Marking the package permanently retired is handled below as well as
        // fencing its current session, so a later queued call cannot renew it.
        self.retired.store(true, Ordering::Release);
        if let Ok(mut current) = self.session.lock() {
            current.retire();
        }
    }
}

/// Closed codes for a refused monthly-maximum amendment; nothing was written.
pub(super) fn ceiling_refusal_code(
    reason: hagency_store::management::CeilingAmendmentRefusal,
) -> &'static str {
    use hagency_store::management::CeilingAmendmentRefusal as Refusal;
    match reason {
        Refusal::NotAvailable => "management_ceiling_amendment_not_available",
        Refusal::ClearRefused => "management_ceiling_clear_refused",
        Refusal::Unchanged => "management_ceiling_unchanged",
        Refusal::BelowCommitments => "management_ceiling_below_commitments",
        Refusal::UsageUnsettled => "management_ceiling_usage_unsettled",
    }
}

pub(super) fn store_error(error: hagency_store::Error) -> NativeError {
    use hagency_store::Error;
    let (status, code) = match error {
        Error::LocalAuthority => (401, "management_access_required"),
        // The code of every other end of an activity lease: a decision, and
        // the run ends as it ends at the lease's counted end.
        Error::ActivityLeaseEnded => (409, "shared_execution_expired"),
        Error::ResourceSetupRequired => (409, "device_setup_required"),
        Error::Invalid(_) => (400, "invalid_management_arguments"),
        Error::NotFound => (404, "management_not_found"),
        Error::Conflict => (409, "management_revision_conflict"),
        Error::WorkspaceInspectionRequired => (409, "management_workspace_inspection_required"),
        Error::WorkspaceActive => (409, "management_workspace_active"),
        Error::StoppedNotResolvable => (409, "management_stopped_not_resolvable"),
        Error::StoppedReviewExpired => (409, "management_stopped_review_expired"),
        Error::OperatorTaskRevisionChanged => (409, "management_task_revision_changed"),
        Error::ResourceNameRevisionChanged => (409, "management_resource_name_changed"),
        Error::ResourceEditRevisionChanged => (409, "management_resource_edit_changed"),
        Error::ResourceConfigurationSourceChanged => (409, "management_resource_source_changed"),
        Error::ResourceEditNotAvailable => (409, "management_resource_edit_not_available"),
        Error::CeilingAmendmentRefused(reason) => (409, ceiling_refusal_code(reason)),
        Error::State => (409, "management_resource_in_use"),
        Error::ManagementChangeCancelled => (409, "management_change_cancelled"),
        Error::Unqualified => (409, "management_model_unqualified"),
        Error::Capacity | Error::Busy => (503, "management_capacity"),
        Error::OutcomeUnknown => (409, "management_outcome_unknown"),
        _ => (503, "management_unavailable"),
    };
    failure(status, code)
}

impl NativeManagement {
    /// Profile authority and owner-resource registry for native accounting
    /// declarations (owner reconciliation of interrupted calls). Valid until
    /// the current management session ends; refused without local custody.
    pub(super) async fn owner_profile_registry(
        &self,
        permission: service::Permission,
    ) -> Result<
        (
            hagency_store::owner_resources::ProfileAuthority,
            hagency_store::owner_resources::OwnerResourceRegistry,
        ),
        NativeError,
    > {
        let (context, session) = self.authorized().await?;
        session
            .authorize(&context, permission)
            .map_err(|_| failure(403, "management_permission_required"))?;
        let deadline = session.valid_until();
        let device = self
            .owner
            .0
            .host
            .console
            .authorized_device()
            .await
            .map_err(crate::console::proof_refused(failure, 401, "owner_authorization_required"))?;
        let profile = hagency_store::owner_resources::ProfileAuthority::new(
            self.profile.clone(),
            device.owner_mxid().into(),
            deadline,
        )
        .map_err(store_error)?;
        #[cfg(feature = "resource-adoption")]
        if let ManagementStore::Current(store) = &self.store {
            let registry = store
                .native_owner_cleanup_registry(&profile)
                .map_err(store_error)?;
            return Ok((profile, registry));
        }
        let _ = profile;
        Err(failure(409, "owner_local_custody_required"))
    }
}

#[cfg(test)]
#[path = "management_scope_tests.rs"]
mod scope_tests;

#[cfg(feature = "shared-intake")]
impl NativeManagement {
    pub(super) async fn owner_stop_transport(
        &self,
    ) -> Result<
        (
            super::shared_execution::SharedExecutionTransport,
            hagency_store::owner_resources::OwnerResourceRegistry,
        ),
        NativeError,
    > {
        let (context, session) = self.authorized().await?;
        session
            .authorize(&context, service::Permission::ChangeAgentRunControl)
            .map_err(|_| failure(403, "management_permission_required"))?;
        let deadline = session.valid_until();
        let gate: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(move || {
            session
                .authorize(&context, service::Permission::ChangeAgentRunControl)
                .is_ok()
        });
        let device = self
            .owner
            .0
            .host
            .console
            .authorized_device()
            .await
            .map_err(crate::console::proof_refused(failure, 401, "owner_authorization_required"))?;
        let profile = hagency_store::owner_resources::ProfileAuthority::new(
            self.profile.clone(),
            device.owner_mxid().into(),
            deadline,
        )
        .map_err(store_error)?
        .with_native_gate({
            let gate = gate.clone();
            move || gate()
        })
        .map_err(store_error)?;
        #[cfg(feature = "resource-adoption")]
        let registry = match &self.store {
            ManagementStore::Current(s) => s
                .native_owner_cleanup_registry(&profile)
                .map_err(store_error)?,
            _ => return Err(failure(409, "owner_stop_local_custody_required")),
        };
        #[cfg(not(feature = "resource-adoption"))]
        {
            let _ = profile;
            return Err(failure(409, "owner_stop_local_custody_required"));
        }
        #[cfg(feature = "resource-adoption")]
        {
            self.owner
                .current_profile_selection(registry.clone())
                .await?
                .check_owner_stop(&self.owner)
                .await?;
            let manager = self
                .owner
                .management(ManagementPackage {
                    digest: self.package.digest.clone(),
                    instance: self.package.instance,
                    account_epoch: self.package.account_epoch,
                    permissions: vec![service::Permission::ChangeAgentRunControl],
                })
                .await?;
            if !gate() {
                manager.retire();
                return Err(failure(401, "management_scope_changed"));
            }
            Ok((
                super::shared_execution::SharedExecutionTransport::owner_stop_only(manager, gate),
                registry,
            ))
        }
    }
}

#[cfg(test)]
mod package_deadline_tests {
    use super::*;
    #[test]
    fn shortening_host_deadline_fences_previously_queued_writer_authority_and_cannot_extend() {
        let context = service::HostContext::new("@owner:test".into(), 1, "a".repeat(64), 1, "device".into(), 1).unwrap();
        let authority = service::ManagementAuthority::new(context.clone(), [service::Permission::ReadResources], Instant::now()+Duration::from_secs(60)).unwrap();
        let mut sessions = PackageSessions { issued:vec![authority.downgrade()], ..Default::default() };
        assert!(authority.authorize(&context, service::Permission::ReadResources).is_ok());
        let deadline=Instant::now()+Duration::from_secs(10);
        assert_eq!(sessions.restrict_deadline(deadline),deadline);
        assert!(authority.authorize(&context, service::Permission::ReadResources).is_err());
        assert_eq!(sessions.restrict_deadline(deadline+Duration::from_secs(60)),deadline);
        assert_eq!(sessions.deadline,Some(deadline));
    }
}

/// A device proof that could not be had. One the server could not be asked
/// for is temporary and says nothing about the sign-in; a clock ahead of the
/// server's is decided and named, as at every step that needs the proof
/// (`crate::console::without_proof`); any other is a refusal.
pub(super) fn device_failure(error: crate::console::Error) -> NativeError {
    if matches!(error, crate::console::Error::Unavailable) {
        failure(503, "matrix_authorization_unavailable")
    } else if matches!(error, crate::console::Error::ClockAhead) {
        let (status, code) = crate::console::CLOCK_AHEAD_FAILURE;
        failure(status, code)
    } else {
        failure(401, "owner_authorization_required")
    }
}
/// Whether an authority check failed without an answer (`NativeError::said`):
/// it could not be asked, as without a free session, or it was asked and
/// nothing came back. Such a check says nothing about the authority. That
/// the scope was replaced is an answer to this check, as every refusal is.
pub(super) fn unanswered(error: &NativeError) -> bool {
    matches!(error.said(), super::Said::NotAsked | super::Said::NoAnswer)
}
/// The pause before an unanswered authority check is made again.
pub(super) const UNANSWERED_CHECK_GAP: Duration = Duration::from_millis(500);
/// How long a change that is already made waits for an unanswered check of
/// its authority: the time a running task gives the same check to settle.
const UNANSWERED_CHECK_PATIENCE: Duration = Duration::from_secs(20);
/// How long a check made before anything was sent is asked again when it
/// goes unanswered. It is short: the caller still holds what it came with,
/// and a longer outage is the caller's to wait out or to report.
pub(super) const UNSENT_CHECK_PATIENCE: Duration = Duration::from_secs(5);
/// The end of the time one command gives its checks after its change.
pub(super) fn patience_after_change() -> Instant {
    Instant::now() + UNANSWERED_CHECK_PATIENCE
}
/// Makes an authority check for a caller whose change is already made, and
/// makes it again until `patience` while it goes unanswered. Any other
/// result, a refusal included, is returned at once.
///
/// A command takes `patience` once and gives it to every check it makes:
/// what waits behind the command waits that long once, not once per check.
pub(super) async fn check_after_change<T, F>(
    patience: Instant,
    check: impl Fn() -> F,
) -> Result<T, NativeError>
where
    F: std::future::Future<Output = Result<T, NativeError>>,
{
    loop {
        match check().await {
            Err(error)
                if unanswered(&error) && Instant::now() + UNANSWERED_CHECK_GAP < patience =>
            {
                tracing::info!(code = %error.code, "Management authority check after a change retrying");
                tokio::time::sleep(UNANSWERED_CHECK_GAP).await;
            }
            checked => return checked,
        }
    }
}
/// Which authorization step failed, for diagnosis: several steps share one
/// returned code. Stage names and codes only; never identifiers.
fn authorization_failed(stage: &'static str, error: NativeError) -> NativeError {
    tracing::info!(stage, code = %error.code, "Management authorization failed");
    error
}
