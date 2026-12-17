use super::super::allocation_transport::{AllocationTransport, Operation, Scope};
use super::*;
use crate::console::server_login::OwnerError;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::Weak;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PollVersion { Legacy, Claude, Octos, Antigravity }
pub(in crate::console::native) struct ServerOperation(Box<Action>, PollVersion);
pub(super) enum Action {
    SessionRoute { id: String, input: SharedSessionRouteInput },
    /// The shared project folder of the space a room belongs to, if any.
    RoomProjectFolder { room: String },
    Crypto(super::e2ee::CryptoAction),
    ApprovalRegister {
        authority: SharedActivityRef,
        work: SharedWorkItem,
        id: String,
        request: Value,
        remaining_ms: u64,
    },
    ApprovalTake {
        authority: SharedActivityRef,
        id: String,
        digest: String,
    },
    #[cfg(feature = "shared-budget-execution")]
    BudgetDemand(Box<super::budget_demand_io::BudgetDemandAction>),
    #[cfg(feature = "shared-budget-execution")]
    Budget(Box<super::budget_io::AttemptAction>),
    #[cfg(feature = "shared-budget-execution")]
    BudgetWork(Box<super::budget_work_io::WorkAction>),
    Context(Box<super::context_io::ContextAction>),
    Demand(Box<super::demand_io::DemandAction>),
    Attempt(Box<super::attempt_io::AttemptAction>),
    Poll {
        after: Option<String>,
    },
    Recover {
        id: String,
        digest: String,
        observation: Option<String>,
    },
    Process {
        id: String,
        input: SharedProcessInput,
    },
    Renew(SharedActivityRenewInput),
    WorkPoll(SharedActivityRef),
    WorkAck(SharedWorkInput),
    WorkStart(SharedWorkInput),
    WorkRecover {
        id: String,
        input: SharedWorkRecoverInput,
    },
    WorkResult {
        id: String,
        input: Box<SharedWorkResultUpload>,
    },
}
impl ServerOperation {
    #[cfg(test)]
    pub(in crate::console::native) fn protocol_test_poll() -> Self {
        Self::new(Action::Poll { after: None }).expect("valid sealed worker poll")
    }

    fn new(action: Action) -> Result<Self, NativeError> {
        match &action {
            Action::SessionRoute { id, input } => {
                super::super::key(id)?;
                input.validate().map_err(store)?;
            }
            Action::RoomProjectFolder { room } => {
                if !crate::console::space_folder::room_id(room) {
                    return Err(invalid());
                }
            }
            Action::Crypto(_) => {}
            Action::ApprovalRegister {
                authority,
                work,
                id,
                request,
                remaining_ms,
            } => {
                authority.validate().map_err(store)?;
                work.validate().map_err(store)?;
                super::super::key(id)?;
                if *remaining_ms == 0
                    || *remaining_ms > 120_000
                    || serde_json::to_vec(request).map_or(true, |v| v.len() > 64 * 1024)
                {
                    return Err(invalid());
                }
            }
            Action::ApprovalTake {
                authority,
                id,
                digest,
            } => {
                authority.validate().map_err(store)?;
                super::super::key(id)?;
                hash(digest)?;
            }
            #[cfg(feature = "shared-budget-execution")]
            Action::BudgetDemand(a) => a.validate()?,
            #[cfg(feature = "shared-budget-execution")]
            Action::Budget(a) => a.validate()?,
            #[cfg(feature = "shared-budget-execution")]
            Action::BudgetWork(a) => a.validate()?,
            Action::Context(a) => a.validate()?,
            Action::Attempt(a) => a.validate()?,
            Action::Demand(a) => a.validate()?,
            Action::Poll { after: Some(v) } => super::super::key(v)?,
            Action::Poll { after: None } => {}
            Action::Recover {
                id,
                digest,
                observation,
            } => {
                super::super::key(id)?;
                hash(digest)?;
                if let Some(v) = observation {
                    super::super::key(v)?;
                }
            }
            Action::Process { id, input } => {
                super::super::key(id)?;
                hash(&input.command_digest)?;
                hash(&input.token)?;
            }
            Action::Renew(v) => {
                v.authority.validate().map_err(store)?;
                super::super::key(&v.renewal_id)?;
            }
            Action::WorkPoll(v) => v.validate().map_err(store)?,
            Action::WorkAck(v) | Action::WorkStart(v) => {
                v.authority.validate().map_err(store)?;
                super::super::key(&v.work_id)?;
                hash(&v.work_digest)?;
            }
            Action::WorkRecover { id, input } => {
                super::super::key(id)?;
                hash(&input.work_digest)?;
                hash(&input.runtime_command_digest)?;
                if let Some(v) = &input.observation_id {
                    super::super::key(v)?;
                }
            }
            Action::WorkResult { id, input } => {
                super::super::key(id)?;
                hash(&input.work_digest)?;
                hash(&input.token)?;
            }
        }
        Ok(Self(Box::new(action), PollVersion::Legacy))
    }
    pub(in crate::console::native) fn request(
        self,
    ) -> Result<(reqwest::Method, String, Option<Value>), OwnerError> {
        if matches!(&*self.0,Action::Demand(a) if matches!(&**a,super::demand_io::DemandAction::Discovery))
        {
            return Ok((
                reqwest::Method::GET,
                "/hagency/api/v1/discovery".into(),
                None,
            ));
        }
        if let Action::RoomProjectFolder { room } = &*self.0 {
            let path = crate::console::space_folder::lookup_path(room).ok_or(OwnerError {
                status: 400,
                code: "invalid_shared_execution_payload".into(),
            })?;
            return Ok((reqwest::Method::GET, path, None));
        }
        let read = matches!(&*self.0,Action::Demand(a) if matches!(&**a,super::demand_io::DemandAction::Control{..}));
        let (mut path, body) = match *self.0 {
            Action::SessionRoute { id, input } => (format!("runtime/{id}/session-route"), json!(input)),
            // Answered by the read above; never a shared-execution upload.
            Action::RoomProjectFolder { .. } => {
                return Err(OwnerError { status: 400, code: "invalid_shared_execution_payload".into() });
            }
            Action::Crypto(v) => v.body(),
            Action::ApprovalRegister {
                authority,
                work,
                id,
                request,
                remaining_ms,
            } => (
                "approvals/register".into(),
                // The person who sent the message answers. The owner is not
                // asked and the server does not show the request to them.
                json!({"authority":authority,"workId":work.id,"workDigest":digest(&work).map_err(|_|OwnerError{status:400,code:"invalid_shared_work".into()})?,"id":id,"request":request,"remainingMs":remaining_ms,"requesterDecides":true}),
            ),
            Action::ApprovalTake {
                authority,
                id,
                digest,
            } => (
                "approvals/take".into(),
                json!({"authority":authority,"id":id,"digest":digest}),
            ),
            #[cfg(feature = "shared-budget-execution")]
            Action::BudgetDemand(a) => a.body(),
            #[cfg(feature = "shared-budget-execution")]
            Action::Budget(a) => a.body(),
            #[cfg(feature = "shared-budget-execution")]
            Action::BudgetWork(a) => a.body(),
            Action::Context(a) => a.body(),
            Action::Attempt(a) => a.body(),
            Action::Demand(a) => a.body(),
            Action::Poll { after } => ("runtime/poll".into(), json!({"after":after})),
            Action::Recover {
                id,
                digest,
                observation,
            } => (
                format!("runtime/{id}/recover"),
                json!({"commandDigest":digest,"observationId":observation}),
            ),
            Action::Process { id, input } => (format!("runtime/{id}/result"), json!(input)),
            Action::Renew(input) => ("activity/renew".into(), json!(input)),
            Action::WorkPoll(authority) => ("work/poll".into(), json!({"authority":authority})),
            Action::WorkAck(input) => ("work/ack".into(), json!(input)),
            Action::WorkStart(input) => ("work/start".into(), json!(input)),
            Action::WorkRecover { id, input } => (format!("work/{id}/recover"), json!(input)),
            Action::WorkResult { id, input } => (format!("work/{id}/result"), json!(input)),
        };
        if serde_json::to_vec(&body).map_or(true, |v| {
            v.len()
                > if path.starts_with("approvals/") {
                    96 * 1024
                } else if path.contains("work/") && path.ends_with("/result") {
                    64 * 1024
                } else {
                    16 * 1024
                }
        }) {
            return Err(OwnerError {
                status: 400,
                code: "invalid_shared_execution_payload".into(),
            });
        }
        if matches!(
                path.as_str(),
                "runtime/poll"
                    | "attempts/poll"
                    | "budget-attempts/poll"
                    | "demands/poll"
                    | "budget-demands/poll"
            )
        {
            match self.1 {
                PollVersion::Legacy => {},
                PollVersion::Claude => path.push_str("-v4"),
                PollVersion::Octos => path.push_str("-v5"),
                PollVersion::Antigravity => path.push_str("-v6"),
            }
        }
        Ok((
            if read {
                reqwest::Method::GET
            } else {
                reqwest::Method::POST
            },
            format!("/hagency/api/v1/management/shared-execution/{path}"),
            if read { None } else { Some(body) },
        ))
    }
}
/// Current SDK-owned scopes are reacquired per operation; a retained runtime
/// does not retain a strong NativeOwner cycle or stale authentication lease.
#[derive(Clone)]
pub(super) struct Io {
    permission: Permission,
    manager: Weak<NativeManagement>,
    host_gate: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    provider_gate: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    claude_discovery: Arc<tokio::sync::Mutex<Option<(Instant, PollVersion)>>>,
    pub(super) project_folders: crate::console::space_folder::KnownFolders,
    #[cfg(test)]
    pub(super) crypto_fixture: Option<Arc<super::e2ee::CryptoFixture>>,
    /// Where tests keep space project folders; tests never use the real home.
    #[cfg(test)]
    pub(super) project_root: Option<std::path::PathBuf>,
}
pub(super) struct Bound {
    permission: Permission,
    pub transport: AllocationTransport,
    pub scope: Scope,
    provider_gate: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    claude_discovery: Arc<tokio::sync::Mutex<Option<(Instant, PollVersion)>>>,
}
impl Io {
    pub(super) fn hosting_admission(
        &self,
    ) -> Result<Arc<crate::console::hosting::Admission>, NativeError> {
        let manager = self
            .manager
            .upgrade()
            .ok_or_else(|| failure(409, "shared_execution_closed"))?;
        Ok(manager.owner.0.host.console.hosting_admission())
    }
    pub(super) fn crypto_directory(&self) -> Result<std::path::PathBuf, NativeError> {
        let manager = self
            .manager
            .upgrade()
            .ok_or_else(|| failure(409, "shared_execution_closed"))?;
        let root = manager
            .owner
            .0
            .host
            .console
            .0
            .server_login
            .state_directory()
            .ok_or_else(|| failure(409, "shared_crypto_storage_unavailable"))?
            .join("shared-matrix-devices");
        hagency_store::private::directory(&root).map_err(store)?;
        Ok(root)
    }

    pub fn new(manager: &Arc<NativeManagement>) -> Self {
        Self {
            manager: Arc::downgrade(manager),
            permission: Permission::ExecuteManagedAgents,
            host_gate: None,
            provider_gate: None,
            claude_discovery: Arc::default(),
            project_folders: Default::default(),
            #[cfg(test)]
            crypto_fixture: None,
            #[cfg(test)]
            project_root: None,
        }
    }
    #[cfg(feature = "shared-intake")]
    pub fn for_owner_stop(manager: &Arc<NativeManagement>) -> Self {
        Self {
            permission: Permission::ChangeAgentRunControl,
            ..Self::new(manager)
        }
    }
    pub fn with_provider_gate(&self, gate: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        Self {
            provider_gate: Some(gate),
            ..self.clone()
        }
    }
    pub fn restrict_to_host(&mut self, gate: Arc<dyn Fn() -> bool + Send + Sync>) {
        let prior = self.host_gate.take();
        self.host_gate = Some(Arc::new(move || {
            gate() && prior.as_ref().is_none_or(|p| p())
        }));
    }
    pub async fn bound(&self) -> Result<Bound, NativeError> {
        if self.host_gate.as_ref().is_some_and(|gate| !gate()) {
            return Err(failure(401, "management_scope_changed"));
        }
        let manager = self
            .manager
            .upgrade()
            .ok_or_else(|| failure(409, "shared_execution_closed"))?;
        let mut transport = AllocationTransport::new(manager);
        if let Some(gate) = &self.host_gate {
            transport = transport.restrict_to_host(gate.clone());
        }
        let scope = transport.scope(self.permission).await?;
        Ok(Bound {
            transport,
            scope,
            permission: self.permission,
            provider_gate: self.provider_gate.clone(),
            claude_discovery: self.claude_discovery.clone(),
        })
    }
    pub async fn check(&self, c: &SharedRuntimeCommand) -> Result<(), NativeError> {
        let b = self.bound().await?;
        binding(&b.scope, c, true)?;
        b.check_provider()
    }
    /// The same check from inside a running process. Around each of the
    /// daemon's SDK credential refreshes (every few minutes) the owner's
    /// management boundary briefly reports a changed scope, a lost
    /// authorization or an unknown outcome. Worker steps retry on their next
    /// pass, but a run ended on the first one and its message went unanswered.
    /// Such codes are retried for a short while; a real revocation still ends
    /// the run once they persist. Callers keep the run's cancellation and
    /// activity deadline around this.
    pub async fn check_running(&self, c: &SharedRuntimeCommand) -> Result<(), NativeError> {
        self.check_settled(c, || Ok(())).await
    }
    /// `check_running` for a step of a turn under its activity lease, such as
    /// a room call: each attempt first reads the lease on the wall clock
    /// (`wall_held`), as a proof's does. The turn waits on such a step without
    /// renewing its lease meanwhile. Without the wall-clock check, after a
    /// sleep of the computer a server that did not answer was asked again for
    /// `RUNNING_CHECK_SETTLE`, past the lease's next renewal moment.
    pub(super) async fn check_held(
        &self,
        c: &SharedRuntimeCommand,
        until: Instant,
        wall_end_ms: u64,
    ) -> Result<(), NativeError> {
        self.check_settled(c, || wall_held("check", until, wall_end_ms)).await
    }
    /// `check_held` for a step beside a Codex turn, under the lease in force
    /// at each attempt (`Held`). The lease is renewed beside such a step, so
    /// it ends by the next renewal moment without this check; with it, the
    /// step is not taken under a lease the wall clock has ended.
    pub(super) async fn check_under(
        &self,
        c: &SharedRuntimeCommand,
        held: &Held,
    ) -> Result<(), NativeError> {
        self.check_settled(c, || held.check("check")).await
    }
    async fn check_settled(
        &self,
        c: &SharedRuntimeCommand,
        held: impl Fn() -> Result<(), NativeError>,
    ) -> Result<(), NativeError> {
        let settle = std::time::Instant::now() + RUNNING_CHECK_SETTLE;
        loop {
            held()?;
            match self.check(c).await {
                Err(error) if self.transient(&error) && std::time::Instant::now() < settle => {
                    tracing::info!(code = %error.code, "Shared run authority check retrying");
                    tokio::time::sleep(RETRY_GAP).await;
                }
                result => return result,
            }
        }
    }
    /// `bound` from inside a running process, with the settling of
    /// `check_running`: the idle pass of a turn asks for a scope twice a
    /// second, and one refusal during a credential refresh ended the turn.
    pub async fn bound_running(&self) -> Result<Bound, NativeError> {
        let settle = Instant::now() + RUNNING_CHECK_SETTLE;
        self.settled(settle, || self.bound()).await
    }
    /// `bound_running` for a step of a turn under its activity lease, as
    /// `check_held`: the idle pass of a turn with owner approvals.
    pub(super) async fn bound_held(
        &self,
        until: Instant,
        wall_end_ms: u64,
    ) -> Result<Bound, NativeError> {
        let settle = Instant::now() + RUNNING_CHECK_SETTLE;
        self.settled(settle, || async {
            wall_held("scope", until, wall_end_ms)?;
            self.bound().await
        })
        .await
    }
    /// Runs one authority step of a running process and asks it again, until
    /// `until` (the activity lease, at the latest), while its failure is not a
    /// refusal. The step is run again from its start and may already have
    /// reached the server, so it has to be one whose exact replay is harmless:
    /// it reads, records the same local row under the same id, or uploads
    /// something the server answers again with what it already did.
    pub(super) async fn settled<T, F>(
        &self,
        until: Instant,
        step: impl FnMut() -> F,
    ) -> Result<T, NativeError>
    where
        F: std::future::Future<Output = Result<T, NativeError>>,
    {
        settle(until, |error| self.transient(error), step).await
    }
    /// The proof for a step under an activity lease: a scope, the enrollment
    /// under it, and the store's comparison of both with the lease
    /// (`authorize`, given the end the proof may keep). It is read-only until
    /// it answers. Around a credential refresh the boundary refuses for a
    /// moment; that is waited out while the lease lasts (`settled`) instead of
    /// ending the turn. A real revocation is not retried.
    ///
    /// Each attempt first reads the lease on the wall clock (`wall_held`),
    /// before it asks the server anything. After a sleep of the computer the
    /// lease's counted end `until` still lies ahead, by what was left of the
    /// lease before the sleep. The store reads the wall clock as well, but only
    /// once the server has answered for the scope and the enrollment: a server
    /// that did not answer was asked again until that counted end, and the
    /// turn worked on meanwhile.
    pub(super) async fn lease_proof(
        &self,
        r: &OwnerResourceRegistry,
        command: &SharedRuntimeCommand,
        lease: &SharedActivityLease,
        until: Instant,
        authorize: impl Fn(
            VerifiedManagementEnrollment,
            Instant,
        ) -> Result<VerifiedSharedActivity, hagency_store::Error>,
    ) -> Result<(Bound, VerifiedSharedActivity), NativeError> {
        self.settled(until, || async {
            wall_held("proof", until, lease.expires_at_ms)?;
            let b = self.bound().await?;
            let e = b.enrollment(r, command, true).await?;
            let verified = authorize(e, until.min(b.scope.deadline)).map_err(store)?;
            Ok((b, verified))
        })
        .await
    }
    /// `settled` for a step that no lease bounds: it is asked again for as
    /// long as a running process waits out a check.
    #[cfg(feature = "shared-budget-execution")]
    pub(super) async fn settled_shortly<T, F>(&self, step: impl FnMut() -> F) -> Result<T, NativeError>
    where
        F: std::future::Future<Output = Result<T, NativeError>>,
    {
        self.settled(Instant::now() + RUNNING_CHECK_SETTLE, step).await
    }
    /// An exchange with the server between the poll for work and the start
    /// of its turn: the poll itself, the binding, the acknowledgement and the
    /// context. It runs under the proof in hand. When it gets no answer
    /// (`NativeError::said`) it is asked again under a fresh proof while the
    /// lease lasts, as a check and a renewal are. The server answers each of
    /// these a second time with what it answered or did the first time: a
    /// poll gives the same work until it has started, an acknowledged work is
    /// acknowledged, and a context frozen before is given back as it is.
    ///
    /// Only the exchange goes in `step`. What this host records from its
    /// answer is written once, after it: a refusal of its own records is a
    /// decision, and the store's refusal reads like a replaced scope
    /// (`management_access_required`), which is asked again.
    ///
    /// Before, one such exchange without an answer ended the process, and
    /// with it a message the server had already bound to it. The start of
    /// the turn is not asked again here. The server answers a start it
    /// recorded before with `newlyStarted: false`, which does not say whose
    /// ask made that record, so a start is asked again only by the store's
    /// attempt, within the process that holds it, and only that attempt's
    /// own unanswered ask lets the store take such an answer
    /// (`start_asked_again`).
    ///
    /// `step` takes the proof and keeps it only while it runs, so nothing is
    /// held during the wait.
    ///
    /// For a driver that renews the lease only between its steps (Codex).
    /// One that renews it beside these exchanges uses `asked_again_renewed`.
    pub(super) async fn asked_again<P, T, N, NF, S, SF>(
        &self,
        until: Instant,
        first: P,
        next: N,
        step: S,
    ) -> Result<T, NativeError>
    where
        N: Fn() -> NF,
        NF: std::future::Future<Output = Result<P, NativeError>>,
        S: Fn(P) -> SF,
        SF: std::future::Future<Output = Result<T, NativeError>>,
    {
        ask_again(|error: &NativeError| self.transient(error), |_: &P| None, || false, until, first, next, step).await
    }
    /// `asked_again` for a driver that renews the lease beside these
    /// exchanges: the Claude and Octos drivers poll, bind, acknowledge and
    /// take the context inside `claude_run::authority::Active::wait`. Each
    /// renewal moves the lease's epoch, and the server takes these exchanges
    /// only under the epoch in force (`shared_activity_expired_or_changed`).
    /// So one is refused when a renewal is applied while it is under way.
    /// It is also refused when it goes out under the epoch of a renewal
    /// that the server applied but whose answer this host had not taken
    /// when the step before ended: `wait` then dropped that renewal, and
    /// sends it again beside this step.
    ///
    /// Such a refusal is this process's own doing, not the server's word on
    /// the exchange, so the exchange counts as not asked. After the gap it
    /// is asked again under a fresh proof, if that proof carries a later
    /// epoch than the one `epoch` reads from the proof it was refused
    /// under. While a renewal of this process has no answer yet
    /// (`renewing`, `claude_run::authority::Live::renewing`), the server may
    /// have applied it before this host holds the epoch it moved to, so the
    /// fresh proof waits for that answer, at most until the lease the
    /// exchange was asked under ends (`ask_again`). When the epoch has not
    /// moved, and no renewal of this process was left without its answer,
    /// an owner's stop or the sweep of ended leases refused it, and the
    /// refusal is handed on. It is handed on too when that lease ends before
    /// the renewal's answer comes, as the lease's end would end the run. The
    /// server answers these exchanges again with what it answered the first
    /// time, so asking one again is safe.
    pub(super) async fn asked_again_renewed<P, T, N, NF, S, SF>(
        &self,
        until: Instant,
        first: P,
        epoch: impl Fn(&P) -> u64,
        renewing: impl Fn() -> bool,
        next: N,
        step: S,
    ) -> Result<T, NativeError>
    where
        N: Fn() -> NF,
        NF: std::future::Future<Output = Result<P, NativeError>>,
        S: Fn(P) -> SF,
        SF: std::future::Future<Output = Result<T, NativeError>>,
    {
        ask_again(
            |error: &NativeError| self.transient(error),
            |held: &P| (!self.revoked()).then(|| epoch(held)),
            renewing,
            until,
            first,
            next,
            step,
        )
        .await
    }
    /// The start of a turn, asked under the store's attempt, and asked again
    /// with the same attempt within this process while an ask is not decided
    /// (`ask_start`). `ask` asks once under the proof `held` carries and
    /// gives `held` back with what it got; `again` takes a fresh proof of the
    /// lease in force (`lease_proof`) for the next ask; `again_by` is the
    /// moment after which no ask again begins under the lease `held` carries.
    ///
    /// The server answers a start it recorded before with `newlyStarted:
    /// false`. After an ask of this attempt that got no answer, that record
    /// can only be that ask's: no other process can ask for this work's
    /// start, and the store gives the attempt out once per work, so a restart
    /// has none. The store then issues the call for it, once
    /// (`SharedStartAttempt::asked_again`). Before, such a start was unknown,
    /// and its message, which never ran, had to be sent again.
    ///
    /// This rests on one rule of the server: while the lease is live and an
    /// ask of the start is unanswered, nothing moves the work past started.
    /// An owner's stop, the sweep of ended leases, a new period and a
    /// retired budget each end the activity or fence the work, and the
    /// server refuses the next ask for that before it says whether the start
    /// is new.
    pub(super) async fn start_asked_again<H, T, AF, NF>(
        &self,
        first: H,
        again_by: impl Fn(&H) -> Instant,
        ask: impl Fn(H) -> AF,
        again: impl Fn(H, bool) -> NF,
    ) -> Result<(H, T), NativeError>
    where
        AF: std::future::Future<Output = (H, Result<T, NativeError>)>,
        NF: std::future::Future<Output = Result<H, NativeError>>,
    {
        ask_start(|error| self.transient(error), first, again_by, ask, again).await
    }
    /// Hosting stopping, or this management package retired or expired, is a
    /// real revocation: no retry, the run stops now.
    fn revoked(&self) -> bool {
        self.host_gate.as_ref().is_some_and(|gate| !gate())
            || self
                .manager
                .upgrade()
                .is_none_or(|manager| manager.is_retired())
    }
    /// A boundary failure worth waiting out: one of the shared codes, and not a
    /// real revocation.
    pub(super) fn transient(&self, error: &NativeError) -> bool {
        transient_boundary(error) && !self.revoked()
    }
    /// Uploads one activity renewal. If its reply is lost or a boundary check
    /// fails, the SAME renewal (id and authority) is resubmitted under a fresh
    /// scope until the lease ends: the server returns an already applied
    /// renewal again instead of renewing twice, so the run keeps its lease.
    ///
    /// The lease ends on either clock, as in `lease_end`: at `until`, counted
    /// from its request, or at `wall_end_ms`, its end on the wall clock. The
    /// wall clock is read before each send and before each fresh scope
    /// (`wall_held`). Only it counts a sleep of the computer that falls
    /// between two of these; read on the other clock alone, the renewal was
    /// sent again, and the turn worked on, for as long as the lease had been
    /// left before the sleep. It is also read each second while a renewal is
    /// under way (`wall_looked`): one under way across a sleep gives up within
    /// a second of waking, not at the request's own timeout.
    pub(super) async fn upload_renewal<T: DeserializeOwned>(
        &self,
        mut b: Bound,
        action: impl Fn() -> Action,
        until: Instant,
        wall_end_ms: u64,
    ) -> Result<(Bound, Timed<T>), NativeError> {
        let fresh_scope = || async {
            wall_held("renewal", until, wall_end_ms)?;
            self.bound().await
        };
        loop {
            wall_held("renewal", until, wall_end_ms)?;
            let error = match wall_looked("renewal", until, wall_end_ms, b.upload(action(), until)).await {
                Ok(reply) => return Ok((b, reply)),
                Err(error) => error,
            };
            if !self.transient(&error) || Instant::now() + RETRY_GAP >= until {
                return Err(error);
            }
            tracing::info!(code = %error.code, said = ?error.said(), "Shared activity renewal resubmitting the same renewal");
            // The scope that failed is given back before the wait: a waiter
            // holds no management session.
            drop(b);
            tokio::time::sleep(RETRY_GAP).await;
            b = match fresh_scope().await {
                Ok(fresh) => fresh,
                Err(error) if self.transient(&error) && Instant::now() + RETRY_GAP < until => {
                    tokio::time::sleep(RETRY_GAP).await;
                    fresh_scope().await?
                }
                Err(error) => return Err(error),
            };
        }
    }
}

pub(super) const RETRY_GAP: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether the wall clock says that a lease ending at `wall_end_ms` has
/// ended. It is the clock the store judges the lease by
/// (`authorize_activity`), so that both see a sleep of the computer alike.
fn wall_ended(wall_end_ms: u64) -> bool {
    hagency_store::owner_resources::wall_clock_ms().is_ok_and(|now| now >= wall_end_ms)
}
/// Refuses a step under an activity lease that the wall clock has ended,
/// before the step asks the server anything: as at the lease's counted end,
/// with `shared_execution_expired`, a decision that ends the run. What that
/// counted end still leaves (`counted_left_ms`) tells a sleep of the computer
/// from a lease that ran out awake: only the wall clock counts a sleep.
pub(super) fn wall_held(step: &'static str, until: Instant, wall_end_ms: u64) -> Result<(), NativeError> {
    if !wall_ended(wall_end_ms) {
        return Ok(());
    }
    tracing::warn!(
        step,
        counted_left_ms = until.saturating_duration_since(Instant::now()).as_millis() as u64,
        "An activity lease has ended on the wall clock; the step under it is not taken"
    );
    Err(failure(409, "shared_execution_expired"))
}
/// How often a wait under an activity lease looks at the wall clock. The
/// wait's timers count only awake time. After a sleep through the lease's
/// end, they first fire at its next renewal moment, up to ten seconds of
/// awake time later. Looked at each second, the turn ends within a second
/// of waking.
pub(super) const WALL_LOOK: std::time::Duration = std::time::Duration::from_secs(1);
/// A wait's look at the wall clock: `wall_held` for the turn under the lease,
/// after setting `next`, the moment of the next look. A wait looks when it
/// begins, so a run of short waits looks as often as one long wait does.
pub(super) fn wall_look(next: &mut Instant, until: Instant, wall_end_ms: u64) -> Result<(), NativeError> {
    *next = Instant::now() + WALL_LOOK;
    wall_held("wait", until, wall_end_ms)
}
/// A request under an activity lease with the wall clock read beside it
/// each second, as a wait reads it (`WALL_LOOK`). Its step read the wall
/// clock just before sending, so the first look is a second in. Once that
/// clock has ended the lease, the request is given up with
/// `shared_execution_expired`, as a step under such a lease is refused.
pub(super) async fn wall_looked<T>(
    step: &'static str,
    until: Instant,
    wall_end_ms: u64,
    request: impl std::future::Future<Output = Result<T, NativeError>>,
) -> Result<T, NativeError> {
    tokio::pin!(request);
    let mut look = Instant::now() + WALL_LOOK;
    loop {
        tokio::select! {biased;
            result = &mut request => return result,
            _ = tokio::time::sleep_until(look.into()) => {
                look = Instant::now() + WALL_LOOK;
                wall_held(step, until, wall_end_ms)?;
            }
        }
    }
}
/// The lease a Codex turn holds now, by its ends on both clocks, for the
/// steps that run while the driver renews that lease beside them: the run
/// controls, the delivery of the turn's messages, and the opening of its
/// provider thread. The driver replaces its lease at each renewal and updates
/// this with it, as the Claude driver's watch channel does, so such a step
/// reads the lease in force, not the one it began under.
#[derive(Clone)]
pub(super) struct Held(Arc<std::sync::Mutex<(Instant, u64)>>);
impl Held {
    pub fn new(until: Instant, wall_end_ms: u64) -> Self {
        Self(Arc::new(std::sync::Mutex::new((until, wall_end_ms))))
    }
    /// The ends of the lease a renewal granted.
    pub fn renewed(&self, until: Instant, wall_end_ms: u64) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = (until, wall_end_ms);
    }
    /// `wall_held` under the lease in force now.
    pub fn check(&self, step: &'static str) -> Result<(), NativeError> {
        let (until, wall_end_ms) = *self.0.lock().unwrap_or_else(|e| e.into_inner());
        wall_held(step, until, wall_end_ms)
    }
}
/// What the wall clock leaves of a lease that ends at `wall_end_ms`, for the
/// log; nothing when that clock cannot be read.
pub(super) fn wall_left_ms(wall_end_ms: u64) -> Option<u64> {
    hagency_store::owner_resources::wall_clock_ms()
        .ok()
        .map(|now| wall_end_ms.saturating_sub(now))
}

/// The one line for work that ends before its turn began: the step it ended
/// at and what the failure said (`NativeError::said`). Step names and codes
/// only, never identifiers.
pub(super) fn ended_before_its_turn(stage: &'static str, error: &NativeError) {
    tracing::warn!(
        stage,
        status = error.status,
        code = %error.code,
        said = ?error.said(),
        "Pooled work ended before its turn began"
    );
}

/// The retry rule behind `Io::settled`, apart from `Io` so it can be tested:
/// a failure `transient` accepts is retried after `RETRY_GAP` while one more
/// gap still fits before `until`; any other result is returned as it is.
async fn settle<T, F>(
    until: Instant,
    transient: impl Fn(&NativeError) -> bool,
    mut step: impl FnMut() -> F,
) -> Result<T, NativeError>
where
    F: std::future::Future<Output = Result<T, NativeError>>,
{
    loop {
        match step().await {
            Err(error) if transient(&error) && Instant::now() + RETRY_GAP < until => {
                tracing::info!(code = %error.code, said = ?error.said(), "Shared run authority step retrying");
                tokio::time::sleep(RETRY_GAP).await;
            }
            result => return result,
        }
    }
}

/// How many more times the start of a turn is asked after an ask that was
/// not decided: it has its first ask and at most three more.
pub(super) const START_ASKED_AGAIN: u32 = 3;

/// The rule of `Io::start_asked_again`, apart from `Io` so it can be tested.
///
/// A failure that `transient` accepts was not decided (`NativeError::said`).
/// The start is then asked again after `RETRY_GAP`, at most
/// `START_ASKED_AGAIN` more times, while one more gap fits before
/// `again_by` of the lease the ask was under and within
/// `RUNNING_CHECK_SETTLE` of the first ask. `again_by` is the latest moment
/// of the lease's renewal, which no driver makes while the start is asked
/// (`renewal_due_by`, `context_io::StartLease`); a renewal that falls due
/// within the asks is made before them (`start_renewal_moment`). The
/// line that ends the asks says which of these ended them. `again` takes the
/// proof for it, which reads the lease on the wall clock first, and is told
/// whether the ask before was sent and got no answer (`Said::NoAnswer`):
/// only then may the server's record of the start be that ask's.
///
/// Anything else is returned as it is: an answer, a decided refusal, or the
/// failure of the last ask. After an ask without an answer, a refusal says
/// nothing of whether the work began (a stop or a new period between the
/// asks is refused before the server says whether the start is new), so
/// its outcome is unknown, as when the asks run out. Such a refusal ends
/// the run as any refusal does. No code on this computer reads one as
/// "not started": that the work never began is the server's own record,
/// which it answers with `shared_work_definitively_not_started`, and that
/// code is handed on unchanged too.
///
/// Unlike the exchanges before it (`ask_again`), the start is not asked
/// again when the server refuses the epoch it was asked under
/// (`EPOCH_REPLACED`). No renewal runs beside the start and its issue
/// (`context_io::StartLease`), and a renewal that a step before left
/// unanswered is still due, so it is sent again and answered before the
/// first ask (`claude_run::authority::Active::start_unrenewed`). So this
/// process did not move that epoch, and the refusal is the server's: an
/// owner's stop or the sweep of ended leases.
async fn ask_start<H, T, AF, NF>(
    transient: impl Fn(&NativeError) -> bool,
    first: H,
    again_by: impl Fn(&H) -> Instant,
    ask: impl Fn(H) -> AF,
    again: impl Fn(H, bool) -> NF,
) -> Result<(H, T), NativeError>
where
    AF: std::future::Future<Output = (H, Result<T, NativeError>)>,
    NF: std::future::Future<Output = Result<H, NativeError>>,
{
    let settle = Instant::now() + RUNNING_CHECK_SETTLE;
    let mut held = first;
    let mut asked_again = 0;
    loop {
        let (back, result) = ask(held).await;
        let error = match result {
            Ok(answer) => return Ok((back, answer)),
            Err(error) => error,
        };
        if !transient(&error) {
            return Err(error);
        }
        let renewal = again_by(&back);
        if asked_again == START_ASKED_AGAIN || Instant::now() + RETRY_GAP >= renewal.min(settle) {
            // What ended the asks of a start that got no answer: their number,
            // the renewal of the lease (`again_by`), or their time.
            let stopped_by = if asked_again == START_ASKED_AGAIN {
                "asks"
            } else if renewal < settle {
                "renewal"
            } else {
                "time"
            };
            tracing::warn!(
                code = %error.code,
                said = ?error.said(),
                asked_again,
                stopped_by,
                renewal_in_ms = renewal.saturating_duration_since(Instant::now()).as_millis() as u64,
                "The start of a pooled turn got no answer and is not asked again"
            );
            return Err(error);
        }
        asked_again += 1;
        let said = error.said();
        tracing::info!(code = %error.code, ?said, asked_again, "The start of a pooled turn got no answer; asking again within its process");
        tokio::time::sleep(RETRY_GAP).await;
        held = again(back, said == crate::console::native::Said::NoAnswer).await?;
    }
}

/// The server's refusal of an exchange made under an epoch of the lease
/// that is not the one in force (`require_activity`). This host never makes
/// it; a test that stands in for the server does.
pub(super) const EPOCH_REPLACED: &str = "shared_activity_expired_or_changed";

/// The rule behind `Io::asked_again` and `Io::asked_again_renewed`, apart
/// from `Io` so it can be tested. A failure that `transient` accepts is
/// asked again after `RETRY_GAP` under a fresh proof (`next`), while one
/// more gap fits before `until`. So is a refusal of the epoch the exchange
/// was made under (`EPOCH_REPLACED`), when `epoch` reads one from the proof
/// it was made under and the fresh proof taken after the gap carries a
/// later one: this process's own renewal moved it. Any other result is
/// handed on as it is.
///
/// `renewing` says whether a renewal of this process has been made ready
/// and its answer is not taken yet. The server may have applied it, and
/// moved the epoch, while its answer is lost or held toward its timeout;
/// this host holds the later epoch only once it takes that answer. So the
/// fresh proof is taken once that renewal is answered, looked for a gap at
/// a time, or once no more gap fits before `until`. Taken after one gap
/// only, it still carried the epoch the refusal replaced, and the refusal
/// was handed on as the server's word.
pub(super) async fn ask_again<P, T, N, NF, S, SF>(
    transient: impl Fn(&NativeError) -> bool,
    epoch: impl Fn(&P) -> Option<u64>,
    renewing: impl Fn() -> bool,
    until: Instant,
    first: P,
    next: N,
    step: S,
) -> Result<T, NativeError>
where
    N: Fn() -> NF,
    NF: std::future::Future<Output = Result<P, NativeError>>,
    S: Fn(P) -> SF,
    SF: std::future::Future<Output = Result<T, NativeError>>,
{
    let mut proof = first;
    loop {
        let under = epoch(&proof);
        let error = match step(proof).await {
            Err(error) if Instant::now() + RETRY_GAP < until => error,
            result => return result,
        };
        if transient(&error) {
            tracing::info!(code = %error.code, said = ?error.said(), "Pooled work step before its turn got no answer; asking again");
            tokio::time::sleep(RETRY_GAP).await;
            proof = next().await?;
            continue;
        }
        let replaced = error.code == EPOCH_REPLACED;
        let Some(under) = under.filter(|_| replaced) else {
            return Err(error);
        };
        tokio::time::sleep(RETRY_GAP).await;
        if renewing() {
            tracing::info!(
                code = %error.code,
                refused_under = under,
                "Pooled work step before its turn was refused while a renewal of this process had no answer yet; waiting for that answer"
            );
            while renewing() && Instant::now() + RETRY_GAP < until {
                tokio::time::sleep(RETRY_GAP).await;
            }
        }
        let fresh = next().await?;
        match epoch(&fresh) {
            Some(renewed) if renewed > under => {
                tracing::info!(
                    code = %error.code,
                    refused_under = under,
                    epoch = renewed,
                    "Pooled work step before its turn was refused under the epoch this process's renewal replaced; asking again"
                );
                proof = fresh;
            }
            _ => return Err(error),
        }
    }
}

/// How long a running process waits out a transient authority failure.
const RUNNING_CHECK_SETTLE: std::time::Duration = std::time::Duration::from_secs(20);

/// A failure that was not a refusal (`NativeError::said`): the step could not
/// be asked, its scope was replaced, or it was sent and got no answer. A
/// driver asks such a step again. Every step it does that with reads, or is
/// answered by the server a second time with what it already did.
fn transient_boundary(error: &NativeError) -> bool {
    error.passes()
}
impl Bound {
    /// Preparation only inspects provider configuration. Pin all its checks to
    /// the delivery scope, including its expiry, and the selected launch gates.
    /// A running process still obtains new scopes through its own Io.
    pub(super) fn preparation_check(
        mut self,
        launch: &Io,
        command: SharedRuntimeCommand,
    ) -> super::super::managed_runtime::LiveCheck {
        self.provider_gate = launch.provider_gate.clone();
        let bound = Arc::new(self);
        let command = Arc::new(command);
        Arc::new(move || {
            let b = bound.clone();
            let command = command.clone();
            Box::pin(async move {
                b.transport.check_scope(&b.scope, false).await?;
                binding(&b.scope, &command, true)?;
                b.check_provider()
            })
        })
    }
    fn check_provider(&self) -> Result<(), NativeError> {
        if self.provider_gate.as_ref().is_some_and(|gate| !gate()) {
            return Err(failure(409, "provider_account_changed"));
        }
        Ok(())
    }
    pub async fn demand_discovery(&self) -> Result<super::demand_io::Discovery, NativeError> {
        self.transport
            .request(
                &self.scope,
                Operation::SharedExecution(ServerOperation::new(
                    super::demand_io::DemandAction::Discovery.into(),
                )?),
                false,
            )
            .await
    }

    /// The shared project folder of a Room's space. A plain read, answered
    /// without a server timestamp, like discovery.
    pub async fn room_project_folder(
        &self,
        room: &str,
    ) -> Result<Option<crate::console::space_folder::RoomFolder>, NativeError> {
        let reply: crate::console::space_folder::RoomFolderReply = self
            .transport
            .request(
                &self.scope,
                Operation::SharedExecution(ServerOperation::new(Action::RoomProjectFolder {
                    room: room.into(),
                })?),
                false,
            )
            .await?;
        Ok(reply.project_folder)
    }

    async fn operation(&self, action: Action) -> Result<ServerOperation, NativeError> {
        let poll = match &action {
            Action::Poll { .. } => true,
            Action::Attempt(a) => matches!(**a, super::attempt_io::AttemptAction::Poll { .. }),
            Action::Demand(a) => matches!(**a, super::demand_io::DemandAction::Poll { .. }),
            #[cfg(feature = "shared-budget-execution")]
            Action::Budget(a) => matches!(**a, super::budget_io::AttemptAction::Poll { .. }),
            #[cfg(feature = "shared-budget-execution")]
            Action::BudgetDemand(a) => matches!(
                **a,
                super::budget_demand_io::BudgetDemandAction::Poll { .. }
            ),
            _ => false,
        };
        let mut operation = ServerOperation::new(action)?;
        if poll {
            let mut cached = self.claude_discovery.lock().await;
            let supported = if let Some((at, value)) = *cached
                && at.elapsed() < Duration::from_secs(30)
            {
                value
            } else {
                let supported = match self.demand_discovery().await {
                    Ok(discovery) => {
                        if discovery.capabilities.len() > 64
                            || discovery.capabilities.iter().any(|c| c.len() > 128)
                        {
                            return Err(invalid());
                        }
                        if discovery.capabilities.iter().any(|c| c == "shared-antigravity-execution-v1") {
                            PollVersion::Antigravity
                        } else if cfg!(target_os = "macos") && discovery.capabilities.iter().any(|c| c == "shared-octos-execution-v1") {
                            PollVersion::Octos
                        } else if discovery.capabilities.iter().any(|c| c == "shared-claude-execution-v1") {
                            PollVersion::Claude
                        } else {
                            PollVersion::Legacy
                        }
                    }
                    Err(error) if error.status == 404 => PollVersion::Legacy,
                    Err(error) => return Err(error),
                };
                *cached = Some((Instant::now(), supported));
                supported
            };
            operation.1 = supported;
        }
        Ok(operation)
    }
    fn check_action(&self, action: &Action) -> Result<(), NativeError> {
        if self.permission == Permission::ChangeAgentRunControl
            && !matches!(action,Action::Demand(a) if matches!(&**a,super::demand_io::DemandAction::Stop{..}|super::demand_io::DemandAction::Control{..}|super::demand_io::DemandAction::Discovery))
        {
            return Err(failure(403, "management_permission_required"));
        }
        Ok(())
    }
    pub async fn request<T: DeserializeOwned>(
        &self,
        a: Action,
        uncertain: bool,
    ) -> Result<Timed<T>, NativeError> {
        self.check_action(&a)?;
        self.transport
            .request(
                &self.scope,
                Operation::SharedExecution(self.operation(a).await?),
                uncertain,
            )
            .await
    }
    pub async fn upload<T: DeserializeOwned>(
        &self,
        a: Action,
        until: Instant,
    ) -> Result<Timed<T>, NativeError> {
        self.check_action(&a)?;
        self.transport
            .upload(
                &self.scope,
                Operation::SharedExecution(self.operation(a).await?),
                until,
            )
            .await
    }
    pub async fn enrollment(
        &self,
        r: &OwnerResourceRegistry,
        c: &SharedRuntimeCommand,
        fresh: bool,
    ) -> Result<VerifiedManagementEnrollment, NativeError> {
        binding(&self.scope, c, fresh)?;
        if fresh {
            self.check_provider()?;
        }
        let grant = if let Some(grant) = &c.reserve_command.pool_grant {
            grant.clone()
        } else {
            r.managed_agent_project_history(
                self.scope.profile.clone(),
                self.scope.device.device_id().into(),
                c.reserve_command.allocation_id.clone(),
                c.reserve_command.allocation_receipt_digest.clone(),
            )
            .await
            .map_err(store)?
            .grant_receipt
        };
        if digest(&grant)? != c.reserve_command.grant_receipt_digest {
            return Err(invalid());
        }
        let e = self
            .transport
            .enrollment(&self.scope, &grant, fresh)
            .await?;
        self.transport.check_scope(&self.scope, false).await?;
        if fresh {
            self.check_provider()?;
        }
        Ok(e)
    }
    pub async fn cleanup(
        &self,
        r: &OwnerResourceRegistry,
        c: &SharedRuntimeCommand,
    ) -> Result<ManagedCleanupAuthority, NativeError> {
        let e = self.enrollment(r, c, false).await?;
        let a = r
            .shared_cleanup_authority(e, c.clone())
            .await
            .map_err(store)?;
        self.transport.check_scope(&self.scope, false).await?;
        Ok(a)
    }
    /// Read-only lookup used only for non-executable successor deliveries.
    /// Current scope and immutable command checks still bracket missing history.
    pub async fn find_cleanup(
        &self,
        r: &OwnerResourceRegistry,
        c: &SharedRuntimeCommand,
    ) -> Result<Option<ManagedCleanupAuthority>, NativeError> {
        binding(&self.scope, c, false)?;
        self.transport.check_scope(&self.scope, false).await?;
        let grant = if let Some(grant) = &c.reserve_command.pool_grant {
            grant.clone()
        } else {
            let project = r.find_managed_agent_project_history(
                self.scope.profile.clone(),
                self.scope.device.device_id().into(),
                c.reserve_command.allocation_id.clone(),
                c.reserve_command.allocation_receipt_digest.clone(),
            ).await.map_err(store)?;
            let Some(project) = project else {
                self.transport.check_scope(&self.scope, false).await?;
                return Ok(None);
            };
            project.grant_receipt
        };
        if digest(&grant)? != c.reserve_command.grant_receipt_digest {
            return Err(invalid());
        }
        let enrollment = self.transport.enrollment(&self.scope, &grant, false).await?;
        let result = r.find_shared_cleanup_authority(enrollment, c.clone()).await.map_err(store)?;
        self.transport.check_scope(&self.scope, false).await?;
        Ok(result)
    }
}
pub(super) fn binding(s: &Scope, c: &SharedRuntimeCommand, fresh: bool) -> Result<(), NativeError> {
    c.validate(s.device.owner_mxid()).map_err(store)?;
    if c.reserve_command.executor_device_id != s.device.device_id()
        || c.reserve_command.executor_generation > s.device.generation()
        || (fresh && c.reserve_command.executor_generation != s.device.generation())
    {
        return Err(failure(409, "shared_execution_enrollment_changed"));
    }
    Ok(())
}
/// Extract only the mandatory authenticated server timestamp, then decode the
/// remainder into a closed DTO. No arbitrary server fields survive this step.
pub(super) struct Timed<T> {
    pub value: T,
    pub observed: u64,
}
impl<'de, T: DeserializeOwned> Deserialize<'de> for Timed<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut value = Value::deserialize(d)?;
        let observed = value
            .as_object_mut()
            .and_then(|o| o.remove("observedAtMs"))
            .and_then(|v| v.as_u64())
            .filter(|v| *v > 0 && *v <= hagency_core::JSON_SAFE_MAX)
            .ok_or_else(|| serde::de::Error::custom("invalid observation"))?;
        let value = serde_json::from_value(value).map_err(serde::de::Error::custom)?;
        Ok(Self { value, observed })
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct DeliveryReply {
    pub delivery: Option<SharedRuntimeDelivery>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ActivityReply {
    pub activity: SharedActivityLease,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct WorkReply {
    pub work: Option<SharedWorkItem>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AckReply {
    pub acknowledged: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct TicketReply {
    pub ticket: SharedWorkResultTicket,
}
/// When an activity lease is renewed: ten seconds after it was granted, and
/// no later than twenty seconds before its end, but not sooner than five
/// seconds after the grant. A thirty-second lease is renewed when it always
/// was. One that follows a longer authorization window is renewed as often,
/// so a renewal that gets no answer has the rest of the lease to be asked
/// again. A lease that is shorter than twenty seconds, because its authority
/// ends or because this computer's clock is ahead (`lease_end`), is renewed
/// half-way through it and not at once: at once, each renewal would be due
/// the moment it is answered. The five seconds are for the same reason. A
/// clock that is ahead cuts every lease to the same length, and one a little
/// longer than twenty seconds was renewed each time the moment it was
/// granted.
pub(super) fn renewal_moment(granted: Instant, until: Instant) -> Instant {
    let length = until.saturating_duration_since(granted);
    match length.checked_sub(RENEWAL_LEAD) {
        Some(early) if !early.is_zero() => {
            granted + early.clamp(Duration::from_secs(5), Duration::from_secs(10))
        }
        _ => granted + length / 2,
    }
}
/// How long before its counted end a lease is renewed at the latest
/// (`renewal_moment`).
const RENEWAL_LEAD: Duration = Duration::from_secs(20);
/// The latest moment at which the renewal of a lease is due: twenty seconds
/// before its counted end `until`, or, for a lease too short for that, its
/// renewal moment `renew_at` (`renewal_moment`). While the renewal is held,
/// as it is across the start of a turn, no driver begins an ask again past
/// it (`ask_start`), so that the renewal keeps the rest of the lease to be
/// asked again itself.
pub(super) fn renewal_due_by(renew_at: Instant, until: Instant) -> Instant {
    until
        .checked_sub(RENEWAL_LEAD)
        .map_or(renew_at, |latest| latest.max(renew_at))
}
/// The time the asks of a start take when each comes back at once without
/// an answer: the first ask and `START_ASKED_AGAIN` more, `RETRY_GAP` apart,
/// and one gap more for the asks themselves. Eight seconds.
pub(super) const START_ASKS: Duration = RETRY_GAP.saturating_mul(START_ASKED_AGAIN + 1);
/// When the start of a turn renews its lease before its first ask: at the
/// lease's renewal moment `renew_at`, or earlier, once the latest moment of
/// that renewal (`renewal_due_by`), where the start's asks stop, is less
/// than `START_ASKS` away. Under a lease of thirty seconds or less the two
/// moments are one, ten seconds or less after the grant, and a start begun
/// a second before it was asked once. After the renewal its asks have what
/// the new lease leaves before its own renewal, less the renewal's round
/// trip and the step that begins the start. The lease ends with the
/// session's proof (`lease_end`), which a step takes up to 5 seconds old
/// under a shared Matrix session and up to 20 under the host's own token,
/// so under a thirty-second window it lasts 25 to 30 seconds, or 10 to 30,
/// and leaves five to ten seconds. That fits four asks that come back at
/// once at ten, two or three at five, and at neither a second ask after a
/// first that waits out its fifteen seconds. Under a longer lease the
/// renewal moment comes first, and the asks have their whole time.
pub(super) fn start_renewal_moment(renew_at: Instant, until: Instant) -> Instant {
    let due_by = renewal_due_by(renew_at, until);
    due_by
        .checked_sub(START_ASKS)
        .map_or(renew_at, |early| early.min(renew_at))
}
/// The local end of an activity lease: what the server issued, counted from
/// the moment the request for it was sent, and never past the end of the
/// authority it is held under (`Scope::authority_end`).
///
/// A lease is what a process holds between steps. It is not cut to the scope
/// of the request that brought it, as a ticket is (`window`): each step takes
/// a scope of its own, and that scope ends within a minute. Cut to it, a
/// lease that follows a two-minute window would end after one.
///
/// It also ends no later than the wall clock says, which may only end it
/// earlier. The store reads the same clock (`authorize_activity`). Taken
/// into the end, that clock brings the renewal before it
/// (`renewal_moment`): a computer whose clock is ahead by most of a lease
/// keeps the lease, renewed sooner. Counted from the request alone, the lease
/// was renewed after the wall clock had ended it, and the process ended at
/// its first renewal.
///
/// This is where every driver reads the answer that grants a lease, and the
/// one place that sets the lease's end on the wall clock: `expires_at_ms` is
/// replaced with that end in this computer's terms (`hagency_core::wall_end`),
/// so that every step that reads the wall clock under the lease (`wall_held`
/// before each request, `Held` for the steps beside the turn) and the store's
/// commit gate (`authorize_activity`) hold the same end. A clock behind the
/// server's reads the end the server stated late, by as much as it is behind;
/// held to it, a lease that a sleep ran past was held that much past the
/// server's end. The store reads the value it is given and saves none of it,
/// so no stored record changes.
pub(super) fn lease_end(
    lease: &mut SharedActivityLease,
    observed: u64,
    started: Instant,
    authority_end: Instant,
) -> Result<Instant, NativeError> {
    let wall_now_ms = hagency_store::owner_resources::wall_clock_ms().map_err(store)?;
    let (end, wall_end_ms) = lease_end_at(
        &lease.authority.token,
        lease.expires_at_ms,
        observed,
        started,
        authority_end,
        wall_now_ms,
    )?;
    lease.expires_at_ms = wall_end_ms;
    Ok(end)
}
/// `lease_end`, with the wall clock read at `wall_now_ms`: the lease's end on
/// this computer's monotonic clock, and its end on the wall clock in this
/// computer's terms.
///
/// This is the one place where the wall clock at the request's send is
/// reconstructed rather than recorded: it is taken as the wall clock reads
/// now, less the awake time since the request went out (`started`). The
/// session's proof, an owned Agent's lease and a reply's authorization record
/// it when their request goes out. Recording it here would mean carrying it
/// beside `started` through every driver, from the claim on. A sleep while
/// the request was under way is not seen: the end then lies up to that sleep
/// past the server's on a clock behind it, and never past the end the server
/// stated.
fn lease_end_at(
    token: &str,
    until: u64,
    observed: u64,
    started: Instant,
    authority_end: Instant,
    wall_now_ms: u64,
) -> Result<(Instant, u64), NativeError> {
    hash(token)?;
    let longest = hagency_runtime::owned::LONGEST_ACTIVITY_LEASE.as_millis() as u64;
    let remaining = until
        .checked_sub(observed)
        .filter(|v| *v > 0 && *v <= longest)
        .ok_or_else(invalid)?;
    let now = Instant::now();
    let awake = u64::try_from(now.saturating_duration_since(started).as_millis()).unwrap_or(u64::MAX);
    // The wall clock at the send, reconstructed, not recorded (see above).
    let wall_end_ms = hagency_core::wall_end::held_wall_end_ms(
        until,
        wall_now_ms.saturating_sub(awake),
        Duration::from_millis(remaining),
    );
    // No more than the lease: a clock that is slow gives it more.
    let wall_left = wall_end_ms.saturating_sub(wall_now_ms).min(remaining);
    let wall_end = now + Duration::from_millis(wall_left);
    let end = (started + Duration::from_millis(remaining))
        .min(authority_end)
        .min(wall_end);
    if now >= end {
        return Err(failure(409, "shared_execution_expired"));
    }
    Ok((end, wall_end_ms))
}
pub(super) fn window(
    token: &str,
    until: u64,
    observed: u64,
    started: Instant,
    scope: &Scope,
) -> Result<Instant, NativeError> {
    hash(token)?;
    let remaining = until
        .checked_sub(observed)
        .filter(|v| *v > 0 && *v <= 30_000)
        .ok_or_else(invalid)?;
    let deadline = (started + Duration::from_millis(remaining)).min(scope.deadline);
    if Instant::now() >= deadline {
        return Err(failure(409, "shared_execution_ticket_expired"));
    }
    Ok(deadline)
}

#[cfg(test)]
mod lease_tests {
    use super::*;

    fn end(lease_ms: u64, authority_in: u64) -> Result<Instant, NativeError> {
        let started = Instant::now();
        lease_end_at(
            &"c".repeat(64),
            1_000_000 + lease_ms,
            1_000_000,
            started,
            started + Duration::from_secs(authority_in),
            1_000_000,
        )
        .map(|(end, _)| end)
    }
    /// A lease issued with `lease_ms`, on a computer whose wall clock is
    /// `ahead_ms` ahead of the server's (behind, if negative).
    fn end_ahead(lease_ms: u64, ahead_ms: i64) -> Result<Instant, NativeError> {
        let started = Instant::now();
        lease_end_at(
            &"c".repeat(64),
            1_000_000 + lease_ms,
            1_000_000,
            started,
            started + Duration::from_secs(300),
            1_000_000u64.saturating_add_signed(ahead_ms),
        )
        .map(|(end, _)| end)
    }
    fn secs(until: Instant) -> u64 {
        until.saturating_duration_since(Instant::now()).as_secs()
    }

    /// A lease that follows a two-minute window lasts as long as it was
    /// issued for. The scope of one request ends within a minute; a lease
    /// that ended with it would be half as long.
    #[test]
    fn a_lease_lasts_as_long_as_it_was_issued_for_under_its_authority() {
        assert!((118..=120).contains(&secs(end(120_000, 300).unwrap())));
        assert!((88..=90).contains(&secs(end(90_000, 300).unwrap())));
        assert!((28..=30).contains(&secs(end(30_000, 300).unwrap())));
        // The authority it is held under ends first.
        assert!((98..=100).contains(&secs(end(120_000, 100).unwrap())));
        assert!((8..=10).contains(&secs(end(120_000, 10).unwrap())));
    }

    #[test]
    fn a_lease_longer_than_the_longest_window_is_refused() {
        assert!(end(120_001, 300).is_err());
        assert!(end(0, 300).is_err());
        let started = Instant::now();
        let passed = lease_end_at(&"c".repeat(64), 999_999, 1_000_000, started, started, 1_000_000);
        assert!(passed.is_err());
        // An authority that has ended leaves nothing of the lease.
        assert_eq!(end(30_000, 0).unwrap_err().code, "shared_execution_expired");
    }

    /// The wall clock may only end a lease earlier. A computer whose clock is
    /// behind holds the whole lease. One whose clock is ahead holds what its
    /// clock leaves of it, and renews before that runs out: counted from the
    /// request alone, its renewal came after the store had refused the lease
    /// on the wall clock, and the process ended at its first renewal.
    #[test]
    fn the_wall_clock_only_ends_a_lease_earlier() {
        assert!((28..=30).contains(&secs(end_ahead(30_000, -10_000).unwrap())));
        assert!((118..=120).contains(&secs(end_ahead(120_000, -60_000).unwrap())));
        let started = Instant::now();
        let until = end_ahead(30_000, 20_000).unwrap();
        assert!((8..=10).contains(&secs(until)));
        let renewal = renewal_moment(started, until);
        assert!(renewal < until);
        assert!(renewal <= started + Duration::from_millis(5_500));
        let until = end_ahead(120_000, 100_000).unwrap();
        assert!((18..=20).contains(&secs(until)));
        assert!(renewal_moment(started, until) <= started + Duration::from_secs(10));
        // Ahead by the whole lease: nothing is left of it.
        assert_eq!(end_ahead(30_000, 30_000).unwrap_err().code, "shared_execution_expired");
    }

    /// On a clock behind the server's, the end the server stated reads late
    /// by as much as the clock is behind. Where the answer is read, the
    /// lease's end on the wall clock is put in this computer's terms, and
    /// every reader of that clock under the lease, and the store's commit
    /// gate, holds that end: after a sleep past it the next step under the
    /// lease is refused, where the stated end would have let it go on.
    #[test]
    fn a_clock_behind_the_servers_ends_an_activity_lease_a_sleep_ran_past() {
        let wall = hagency_store::owner_resources::wall_clock_ms().unwrap();
        let started = Instant::now();
        let far = started + Duration::from_secs(300);
        // The server's clock is two minutes ahead of this one, and it grants
        // 120 s.
        let observed = wall + 120_000;
        let mut lease: SharedActivityLease = serde_json::from_value(json!({
            "authority": {"runtimeCommandId": "command-a", "epoch": 1, "token": "c".repeat(64)},
            "commandDigest": "d".repeat(64),
            "processDigest": "e".repeat(64),
            "expiresAtMs": observed + 120_000,
        }))
        .unwrap();
        let until = lease_end(&mut lease, observed, started, far).unwrap();
        // Counted from the request, it is the 120 s granted...
        assert!(until > started + Duration::from_secs(119));
        assert!(until <= started + Duration::from_secs(120));
        // ...and on the wall clock it ends there too, in this computer's
        // terms: what the store and every step beside the turn read.
        let local = lease.expires_at_ms;
        let read = hagency_store::owner_resources::wall_clock_ms().unwrap();
        assert!(local <= read + 120_000, "{}", local.saturating_sub(read));
        assert!(local + 110_000 < observed + 120_000, "{}", local.saturating_sub(wall));
        // An answer read 130 s ago on the wall clock, and then the lid closed:
        // the count, kept on a clock that stops in sleep, has the whole lease
        // to run. The server's end, read on this clock, would hold it 110 s
        // more; its end in this computer's terms has passed.
        let slept = wall - 130_000;
        let stated = slept + 120_000 + 120_000;
        let (until, local) =
            lease_end_at(&"c".repeat(64), stated, slept + 120_000, started, far, slept).unwrap();
        assert!(until > Instant::now() + Duration::from_secs(110));
        assert!(local < wall, "{}", local.saturating_sub(wall));
        let ended = wall_held("proof", until, local).unwrap_err();
        assert_eq!((ended.status, ended.code.as_str()), (409, "shared_execution_expired"));
        assert!(Held::new(until, local).check("control").is_err());
        let mut next = Instant::now();
        assert!(wall_look(&mut next, until, local).is_err());
        assert!(wall_held("proof", until, stated).is_ok());
    }

    #[test]
    fn a_lease_is_renewed_ten_seconds_after_its_grant_whatever_its_length() {
        let granted = Instant::now();
        let after = |ms: u64| granted + Duration::from_millis(ms);
        // Thirty seconds: twenty seconds before the end, the moment before.
        assert_eq!(renewal_moment(granted, after(30_000)), after(10_000));
        // One that follows a longer window is not left until its last moments.
        assert_eq!(renewal_moment(granted, after(120_000)), after(10_000));
        assert_eq!(renewal_moment(granted, after(60_000)), after(10_000));
        // One a little shorter is renewed twenty seconds before its end, as before.
        assert_eq!(renewal_moment(granted, after(25_000)), after(5_000));
        // One shorter still is not renewed sooner than five seconds after
        // its grant: twenty seconds before its end, that was at once.
        assert_eq!(renewal_moment(granted, after(24_000)), after(5_000));
        assert_eq!(renewal_moment(granted, after(20_001)), after(5_000));
        // One that leaves less than that is renewed half-way through, never
        // at once.
        assert_eq!(renewal_moment(granted, after(20_000)), after(10_000));
        assert_eq!(renewal_moment(granted, after(8_000)), after(4_000));
        assert_eq!(renewal_moment(granted, granted), granted);
    }
}

#[cfg(test)]
mod settle_tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn flaky(calls: &AtomicU32, failures: u32, code: &'static str) -> Result<u32, NativeError> {
        let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
        if call <= failures {
            Err(failure(401, code))
        } else {
            Ok(call)
        }
    }

    #[test]
    fn only_the_writer_contention_response_is_retryable_as_writer_contention() {
        assert!(transient_boundary(&failure(503, "domain_writer_busy")));
        assert!(!transient_boundary(&failure(403, "domain_writer_busy")));
        assert!(!transient_boundary(&failure(503, "shared_room_send_authority_changed")));
    }

    /// The store's word that the wall clock has ended a lease is a decision,
    /// and its run ends as at the lease's counted end. Read as a replaced
    /// scope, the code the store gave it before, it was waited out while the
    /// other clock still counted: after a sleep of the computer, a turn worked
    /// on for as long as its lease had been left before the sleep.
    #[test]
    fn a_lease_the_wall_clock_ended_is_not_waited_out() {
        let ended = store(hagency_store::Error::ActivityLeaseEnded);
        assert_eq!((ended.status, ended.code.as_str()), (409, "shared_execution_expired"));
        assert_eq!(ended.said(), crate::console::native::Said::Decided);
        assert!(!transient_boundary(&ended));
        // What a replaced scope refuses is still waited out.
        assert!(transient_boundary(&store(hagency_store::Error::LocalAuthority)));
    }

    /// A step under a lease that the wall clock has ended is refused before it
    /// asks the server anything, as a decision: it is not asked again, though
    /// the end the other clock counted is still far ahead. A lease the wall
    /// clock holds lets the step go on.
    #[test]
    fn a_step_under_a_lease_the_wall_clock_ended_is_not_taken() {
        let now = hagency_store::owner_resources::wall_clock_ms().unwrap();
        let until = Instant::now() + Duration::from_secs(100);
        let ended = wall_held("proof", until, now - 1).unwrap_err();
        assert_eq!((ended.status, ended.code.as_str()), (409, "shared_execution_expired"));
        assert_eq!(ended.said(), crate::console::native::Said::Decided);
        assert!(!transient_boundary(&ended));
        // An hour ahead: beyond any clock a test sets ahead.
        assert!(wall_held("proof", until, now + 3_600_000).is_ok());
    }

    /// An `Io` whose management has closed: a step that reaches it is
    /// refused with `shared_execution_closed` and asks no server.
    fn closed_io() -> Io {
        Io {
            permission: Permission::ExecuteManagedAgents,
            manager: std::sync::Weak::new(),
            host_gate: None,
            provider_gate: None,
            claude_discovery: Arc::default(),
            project_folders: Default::default(),
            crypto_fixture: None,
            project_root: None,
        }
    }

    /// A turn's own scope under a lease the wall clock has ended is refused
    /// before anything is asked: the refusal is the lease's end, not the
    /// closed management behind it.
    #[tokio::test]
    async fn a_turn_s_own_scope_under_a_lease_the_wall_clock_ended_is_not_asked_for() {
        let io = closed_io();
        let now = hagency_store::owner_resources::wall_clock_ms().unwrap();
        let until = Instant::now() + Duration::from_secs(100);
        let ended = io.bound_held(until, now - 1).await.err().unwrap();
        assert_eq!((ended.status, ended.code.as_str()), (409, "shared_execution_expired"));
        let asked = io.bound_held(until, now + 3_600_000).await.err().unwrap();
        assert_eq!((asked.status, asked.code.as_str()), (409, "shared_execution_closed"));
    }

    /// A step beside a Codex turn reads the lease in force when it is taken.
    /// The copy that the run controls keep was taken before the renewal, and
    /// reads the end that renewal granted, not the one it began under.
    #[test]
    fn a_step_beside_a_turn_reads_the_lease_a_renewal_granted() {
        let now = hagency_store::owner_resources::wall_clock_ms().unwrap();
        let until = Instant::now() + Duration::from_secs(100);
        let held = Held::new(until, now - 1);
        let beside = held.clone();
        let ended = beside.check("control").unwrap_err();
        assert_eq!((ended.status, ended.code.as_str()), (409, "shared_execution_expired"));
        held.renewed(until, now + 3_600_000);
        assert!(beside.check("control").is_ok());
    }

    /// A wait's look at the wall clock sets its next look a second ahead,
    /// and ends the turn once that clock has ended the lease.
    #[test]
    fn a_wait_looks_at_the_wall_clock_once_a_second() {
        let now = hagency_store::owner_resources::wall_clock_ms().unwrap();
        let until = Instant::now() + Duration::from_secs(100);
        let mut next = Instant::now();
        assert!(wall_look(&mut next, until, now + 3_600_000).is_ok());
        let ahead = next.saturating_duration_since(Instant::now());
        assert!(ahead > Duration::from_millis(500) && ahead <= WALL_LOOK, "{ahead:?}");
        let ended = wall_look(&mut next, until, now - 1).unwrap_err();
        assert_eq!((ended.status, ended.code.as_str()), (409, "shared_execution_expired"));
    }

    /// A renewal under way across a sleep of the computer gets no answer
    /// until its own timeout. Read beside it each second, the wall clock
    /// gives it up within a second of the lease's end there. A request under
    /// a lease that clock still holds is awaited to its answer.
    #[tokio::test]
    async fn a_request_under_way_is_given_up_once_the_wall_clock_ends_its_lease() {
        let now = hagency_store::owner_resources::wall_clock_ms().unwrap();
        let until = Instant::now() + Duration::from_secs(100);
        let began = Instant::now();
        let unanswered = std::future::pending::<Result<(), NativeError>>();
        let ended = tokio::time::timeout(Duration::from_secs(10), wall_looked("renewal", until, now + 1_200, unanswered))
            .await
            .expect("a look gives the request up")
            .unwrap_err();
        let took = began.elapsed();
        assert_eq!((ended.status, ended.code.as_str()), (409, "shared_execution_expired"));
        assert!(took >= Duration::from_millis(1_100) && took < Duration::from_secs(5), "{took:?}");
        let answered = wall_looked("renewal", until, now + 3_600_000, async {
            tokio::time::sleep(Duration::from_millis(1_500)).await;
            Ok::<_, NativeError>(7)
        })
        .await
        .unwrap();
        assert_eq!(answered, 7);
    }

    /// A request that left and got no answer was not refused. The step is
    /// asked again, as it is after a check that could not be made: taken as a
    /// refusal, one broken exchange ended the run it belonged to.
    #[tokio::test(start_paused = true)]
    async fn an_exchange_without_an_answer_is_asked_again() {
        for code in ["server_unavailable", "storage_unavailable"] {
            let calls = AtomicU32::new(0);
            let until = Instant::now() + Duration::from_secs(20);
            let answered = settle(until, transient_boundary, || async { flaky(&calls, 2, code) })
                .await
                .unwrap();
            assert_eq!(answered, 3, "{code}");
        }
        // A refusal is returned at once.
        let calls = AtomicU32::new(0);
        let until = Instant::now() + Duration::from_secs(20);
        let error = settle(until, transient_boundary, || async {
            flaky(&calls, 2, "shared_activity_expired_or_changed")
        })
        .await
        .unwrap_err();
        assert_eq!(error.code, "shared_activity_expired_or_changed");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// An exchange before the turn, refused under the epoch that this
    /// process's own renewal replaced (`ask_again`): the fresh proof taken
    /// after the gap carries the later epoch, so the refusal was no word on
    /// the exchange, and it is asked again under that proof. Read with no
    /// epoch, as by a driver that renews only between its steps, the same
    /// refusal is handed on at once.
    #[tokio::test(start_paused = true)]
    async fn an_exchange_refused_under_an_epoch_its_own_renewal_replaced_is_asked_again() {
        let calls = AtomicU32::new(0);
        let under = std::sync::Mutex::new(Vec::new());
        let until = Instant::now() + Duration::from_secs(20);
        let answered = ask_again(
            transient_boundary,
            |epoch: &u64| Some(*epoch),
            || false,
            until,
            1_u64,
            || async { Ok::<_, NativeError>(2_u64) },
            |epoch| {
                under.lock().unwrap().push(epoch);
                async { flaky(&calls, 1, "shared_activity_expired_or_changed") }
            },
        )
        .await
        .unwrap();
        assert_eq!(answered, 2);
        assert_eq!(*under.lock().unwrap(), [1, 2]);

        let calls = AtomicU32::new(0);
        let error = ask_again(
            transient_boundary,
            |_: &u64| None,
            || false,
            until,
            1_u64,
            || async { Ok::<_, NativeError>(2_u64) },
            |_| async { flaky(&calls, 1, "shared_activity_expired_or_changed") },
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, "shared_activity_expired_or_changed");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// The same refusal when no renewal of this process moved the epoch: the
    /// fresh proof carries the epoch the exchange was refused under. An
    /// owner's stop or the sweep of ended leases refused it, and the refusal
    /// is handed on after one look at the fresh proof. Any other refusal is
    /// handed on at once, and so is this one once no gap fits before the
    /// end of the lease.
    #[tokio::test(start_paused = true)]
    async fn a_refusal_of_an_epoch_no_renewal_moved_is_handed_on() {
        let until = Instant::now() + Duration::from_secs(20);
        for (code, fresh, asked) in [
            ("shared_activity_expired_or_changed", 1, 1),
            ("agent_period_changed", 0, 1),
        ] {
            let (calls, proofs) = (AtomicU32::new(0), AtomicU32::new(0));
            let error = ask_again(
                transient_boundary,
                |epoch: &u64| Some(*epoch),
                || false,
                until,
                1_u64,
                || async {
                    proofs.fetch_add(1, Ordering::SeqCst);
                    Ok::<_, NativeError>(1_u64)
                },
                |_| async { flaky(&calls, 1, code) },
            )
            .await
            .unwrap_err();
            assert_eq!(error.code, code);
            assert_eq!(calls.load(Ordering::SeqCst), asked, "{code}");
            assert_eq!(proofs.load(Ordering::SeqCst), fresh, "{code}");
        }
        let calls = AtomicU32::new(0);
        let error = ask_again(
            transient_boundary,
            |epoch: &u64| Some(*epoch),
            || false,
            Instant::now() + Duration::from_secs(1),
            1_u64,
            || async { Ok::<_, NativeError>(2_u64) },
            |_| async { flaky(&calls, 1, "shared_activity_expired_or_changed") },
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, "shared_activity_expired_or_changed");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// The same refusal while a renewal of this process has no answer yet
    /// (`renewing`): the server may have applied it, and moved the epoch,
    /// before this host holds the later one. Here that answer comes three
    /// gaps after the refusal. The fresh proof is taken once it is in, and
    /// the exchange is asked again under the epoch it moved to. Looked at
    /// once, after one gap, the proof still carried the epoch the exchange
    /// was refused under, and the refusal was handed on as the server's.
    #[tokio::test(start_paused = true)]
    async fn a_refusal_while_a_renewal_has_no_answer_waits_for_that_answer() {
        let until = Instant::now() + Duration::from_secs(20);
        for (read, asked_under) in [(true, vec![1, 2]), (false, vec![1])] {
            let calls = AtomicU32::new(0);
            let under = std::sync::Mutex::new(Vec::new());
            let answered_at = tokio::time::Instant::now() + 3 * RETRY_GAP;
            let renewing = || tokio::time::Instant::now() < answered_at;
            let held = || if renewing() { 1_u64 } else { 2_u64 };
            let result = ask_again(
                transient_boundary,
                |epoch: &u64| Some(*epoch),
                || read && renewing(),
                until,
                1_u64,
                || async { Ok::<_, NativeError>(held()) },
                |epoch| {
                    under.lock().unwrap().push(epoch);
                    async { flaky(&calls, 1, EPOCH_REPLACED) }
                },
            )
            .await;
            assert_eq!(*under.lock().unwrap(), asked_under, "renewing read: {read}");
            if read {
                assert_eq!(result.unwrap(), 2, "answered under the epoch the renewal moved to");
            } else {
                assert_eq!(result.unwrap_err().code, EPOCH_REPLACED);
            }
        }
    }

    /// A renewal that still has no answer when the lease ends holds the
    /// refusal no longer: once no more gap fits before that end, the fresh
    /// proof is taken, and the refusal is handed on.
    #[tokio::test]
    async fn a_renewal_without_an_answer_holds_no_refusal_past_the_lease() {
        let calls = AtomicU32::new(0);
        let until = Instant::now() + RETRY_GAP + Duration::from_millis(500);
        let error = tokio::time::timeout(
            Duration::from_secs(10),
            ask_again(
                transient_boundary,
                |epoch: &u64| Some(*epoch),
                || true,
                until,
                1_u64,
                || async { Ok::<_, NativeError>(1_u64) },
                |_| async { flaky(&calls, 1, EPOCH_REPLACED) },
            ),
        )
        .await
        .expect("handed on by the end of the lease")
        .unwrap_err();
        assert_eq!(error.code, EPOCH_REPLACED);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn transient_boundary_failure_is_retried_until_the_step_answers() {
        let calls = AtomicU32::new(0);
        let until = Instant::now() + Duration::from_secs(60);
        let value = settle(until, transient_boundary, || async {
            flaky(&calls, 2, "management_scope_changed")
        })
        .await
        .unwrap();
        assert_eq!(value, 3, "two refusals during a credential refresh, then the answer");
    }

    #[tokio::test(start_paused = true)]
    async fn other_failures_and_a_revoked_boundary_end_the_step_at_once() {
        let calls = AtomicU32::new(0);
        let until = Instant::now() + Duration::from_secs(60);
        let error = settle(until, transient_boundary, || async {
            flaky(&calls, 9, "shared_execution_closed")
        })
        .await
        .unwrap_err();
        assert_eq!(error.code, "shared_execution_closed");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // `Io::transient` answers false once hosting stopped or the package
        // was retired, whatever the code.
        let calls = AtomicU32::new(0);
        let error = settle(until, |_| false, || async {
            flaky(&calls, 9, "management_scope_changed")
        })
        .await
        .unwrap_err();
        assert_eq!(error.code, "management_scope_changed");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// What a test of the start's asking saw: each ask, by the proof it was
    /// asked under and by when it began, and each fresh proof taken, by
    /// whether the ask before it got no answer.
    #[derive(Default)]
    struct Asks {
        under: std::sync::Mutex<Vec<u32>>,
        at: std::sync::Mutex<Vec<Instant>>,
        fresh: std::sync::Mutex<Vec<bool>>,
    }
    /// The proof an ask of the start is made under, as the drivers carry it
    /// (`context_io::StartAsk`): which proof it is, and the moment after
    /// which it is not asked again (`StartLease::again_by`).
    struct AskProof {
        proof: u32,
        until: Instant,
    }
    /// Asks for a start whose asks are answered by `answers`, in turn, and
    /// whose fresh proofs come from `fresh`. A test that asks more than ten
    /// times fails, so that an unbounded mutant ends.
    async fn asked_start(
        asks: &Asks,
        until: Instant,
        answers: Vec<Result<bool, NativeError>>,
        fresh: impl Fn(u32) -> Result<(), NativeError>,
    ) -> Result<bool, NativeError> {
        let answers = std::sync::Mutex::new(answers.into_iter());
        let next = AtomicU32::new(1);
        ask_start(
            transient_boundary,
            AskProof { proof: 0, until },
            |h| h.until,
            |h| {
                asks.under.lock().unwrap().push(h.proof);
                asks.at.lock().unwrap().push(Instant::now());
                assert!(asks.under.lock().unwrap().len() <= 10, "asked without end");
                let answer = answers
                    .lock()
                    .unwrap()
                    .next()
                    .expect("an answer for each ask");
                async move { (h, answer) }
            },
            |h, unanswered| {
                asks.fresh.lock().unwrap().push(unanswered);
                let proof = next.fetch_add(1, Ordering::SeqCst);
                let result = fresh(proof).map(|()| AskProof {
                    proof,
                    until: h.until,
                });
                async move { result }
            },
        )
        .await
        .map(|(_, newly_started)| newly_started)
    }
    /// What this host makes of an ask that was sent and got no answer.
    fn lost() -> Result<bool, NativeError> {
        Err(failure(409, "management_outcome_unknown"))
    }
    /// A refusal the server answers with: its code is the server's, not one
    /// this host makes (`every_failure_made_on_the_pooled_path_is_read`).
    fn refused(code: &str, status: u16) -> NativeError {
        failure(status, code)
    }

    /// The answer to the first ask of a start was lost. The start is asked
    /// again with the same attempt, under a fresh proof, and the ask before
    /// is marked as one without an answer: the store may then take the
    /// server's `newlyStarted: false` as that ask's record, and the turn runs
    /// once. Before, the start was asked once, and its message, which
    /// never ran, stayed unknown.
    #[tokio::test(start_paused = true)]
    async fn a_start_whose_answer_was_lost_is_asked_again_under_a_fresh_proof() {
        let asks = Asks::default();
        let until = Instant::now() + Duration::from_secs(30);
        let answered = asked_start(&asks, until, vec![lost(), Ok(false)], |_| Ok(())).await;
        assert!(
            !answered.unwrap(),
            "the answer to the second ask is the one handed on"
        );
        assert_eq!(
            *asks.under.lock().unwrap(),
            [0, 1],
            "the second ask under a proof of its own"
        );
        assert_eq!(
            *asks.fresh.lock().unwrap(),
            [true],
            "the ask before it got no answer"
        );
        // An ask that was not sent is asked again too, but it marks nothing:
        // the server's record of the start cannot be its.
        let asks = Asks::default();
        let answered = asked_start(
            &asks,
            until,
            vec![Err(failure(503, "management_capacity")), Ok(true)],
            |_| Ok(()),
        )
        .await;
        assert!(answered.unwrap());
        assert_eq!(*asks.fresh.lock().unwrap(), [false]);
    }

    /// No ask of a start gets an answer. It is asked four times, its first
    /// ask and three more, and what the last one got is handed on: the
    /// outcome stays unknown and nothing is issued.
    #[tokio::test(start_paused = true)]
    async fn a_start_is_asked_four_times_at_most() {
        assert_eq!(START_ASKED_AGAIN, 3);
        let asks = Asks::default();
        let until = Instant::now() + Duration::from_secs(30);
        let error = asked_start(&asks, until, (0..10).map(|_| lost()).collect(), |_| Ok(()))
            .await
            .unwrap_err();
        assert_eq!(error.code, "management_outcome_unknown");
        assert_eq!(*asks.under.lock().unwrap(), [0, 1, 2, 3]);
        assert_eq!(*asks.fresh.lock().unwrap(), [true, true, true]);
    }

    /// The lease ends on the wall clock between two asks. The fresh
    /// proof for the next ask reads the wall clock first (`lease_proof`), and
    /// its refusal ends the asking: nothing more is asked, and nothing runs.
    /// Nor is a start asked again once one more gap no longer fits before the
    /// counted end of its lease.
    #[tokio::test(start_paused = true)]
    async fn a_start_is_not_asked_again_once_its_lease_has_ended() {
        let now = hagency_store::owner_resources::wall_clock_ms().unwrap();
        let asks = Asks::default();
        let until = Instant::now() + Duration::from_secs(30);
        let error = asked_start(&asks, until, vec![lost(), Ok(true)], |_| {
            wall_held("proof", until, now - 1)
        })
        .await
        .unwrap_err();
        assert_eq!(
            (error.status, error.code.as_str()),
            (409, "shared_execution_expired")
        );
        assert_eq!(
            *asks.under.lock().unwrap(),
            [0],
            "no ask after the lease's end"
        );
        // Less than one gap before the counted end: no ask again.
        let asks = Asks::default();
        let until = Instant::now() + Duration::from_secs(1);
        let error = asked_start(&asks, until, vec![lost(), Ok(true)], |_| Ok(()))
            .await
            .unwrap_err();
        assert_eq!(error.code, "management_outcome_unknown");
        assert_eq!(*asks.under.lock().unwrap(), [0]);
    }

    /// No driver renews its lease while the start is asked, so the start is
    /// not asked again past the latest moment of that renewal
    /// (`StartLease::between_renewals`). A thirty-second lease was granted six
    /// and a half seconds ago, so its renewal is due in three and a half, and
    /// every answer is lost. The start is asked once more, two seconds on,
    /// and the asking ends before the renewal is due, which keeps the rest of
    /// the lease. Asked to the lease's counted end, it was asked four times,
    /// the last two past that moment. Real time: the bound reads the clock
    /// the drivers read.
    #[tokio::test]
    async fn a_start_is_not_asked_again_past_the_renewal_of_a_lease_renewed_between_steps() {
        let granted = Instant::now() - Duration::from_millis(6_500);
        let until = granted + Duration::from_secs(30);
        let renew_at = renewal_moment(granted, until);
        assert_eq!(renew_at, granted + Duration::from_secs(10));
        let authority = SharedActivityRef {
            runtime_command_id: "runtime".into(),
            epoch: 1,
            token: "t".repeat(64),
        };
        let lease =
            super::super::context_io::StartLease::between_renewals(authority, until, renew_at);
        assert_eq!(
            lease.until, until,
            "each ask's deadline stays the counted end"
        );
        let asks = Asks::default();
        let error = asked_start(
            &asks,
            lease.again_by,
            (0..10).map(|_| lost()).collect(),
            |_| Ok(()),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, "management_outcome_unknown");
        assert_eq!(
            *asks.under.lock().unwrap(),
            [0, 1],
            "asked once more, then no more"
        );
        assert!(asks.at.lock().unwrap().iter().all(|at| *at < renew_at));
        assert!(
            Instant::now() < renew_at,
            "the asking ended before the renewal is due"
        );
        // A longer lease is renewed as often, and its renewal is due at the
        // latest twenty seconds before its end; a shorter one, half-way.
        let now = Instant::now();
        for (length, due) in [(30, 10), (120, 100), (16, 8)] {
            let until = now + Duration::from_secs(length);
            let renew_at = renewal_moment(now, until);
            assert_eq!(
                renewal_due_by(renew_at, until),
                now + Duration::from_secs(due),
                "{length}"
            );
        }
    }

    /// The second ask of a start is refused. After an ask without an
    /// answer, that refusal does not say that the work never began (a stop or
    /// a new period between the asks is refused before the server says
    /// whether the start is new): it is handed on as it is, nothing is asked
    /// again, nothing is issued, and the outcome stays unknown. A first ask
    /// refused is handed on at once.
    #[tokio::test(start_paused = true)]
    async fn a_refused_ask_of_a_start_ends_the_asking() {
        let asks = Asks::default();
        let until = Instant::now() + Duration::from_secs(30);
        let error = asked_start(
            &asks,
            until,
            vec![lost(), Err(refused("agent_period_changed", 409)), Ok(true)],
            |_| Ok(()),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, "agent_period_changed");
        assert_ne!(error.code, "shared_work_definitively_not_started");
        assert_eq!(*asks.under.lock().unwrap(), [0, 1]);
        let asks = Asks::default();
        let error = asked_start(
            &asks,
            until,
            vec![
                Err(refused("shared_activity_expired_or_changed", 409)),
                Ok(true),
            ],
            |_| Ok(()),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, "shared_activity_expired_or_changed");
        assert_eq!(*asks.under.lock().unwrap(), [0]);
    }

    /// The second ask is answered with the server's word that the
    /// work never began, `shared_work_definitively_not_started`, which it
    /// gives only while no start is recorded. It is handed on unchanged and
    /// ends the run as any refusal does: no code here reads it, and that the
    /// work did not start is the server's own record.
    #[tokio::test(start_paused = true)]
    async fn the_server_s_word_that_the_work_never_began_is_handed_on() {
        let asks = Asks::default();
        let until = Instant::now() + Duration::from_secs(30);
        let error = asked_start(
            &asks,
            until,
            vec![
                lost(),
                Err(refused("shared_work_definitively_not_started", 409)),
                Ok(true),
            ],
            |_| Ok(()),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, "shared_work_definitively_not_started");
        assert_eq!(error.status, 409);
        assert_eq!(error.said(), crate::console::native::Said::Decided);
        assert_eq!(*asks.under.lock().unwrap(), [0, 1]);
    }

    /// When the start of a turn renews its lease first, by the lease's
    /// length: eight seconds (`START_ASKS`) before the latest moment of its
    /// renewal, where the asks stop, or at the renewal moment when that comes
    /// first. Before, only at the renewal moment: under a thirty-second
    /// lease that is where the asks stop, so a start begun a second before
    /// it was asked once.
    #[test]
    fn a_start_renews_its_lease_first_once_the_renewal_falls_due_within_its_asks() {
        assert_eq!(START_ASKS, Duration::from_secs(8));
        let granted = Instant::now() + Duration::from_secs(60);
        let moment = |length: u64| {
            let until = granted + Duration::from_secs(length);
            start_renewal_moment(renewal_moment(granted, until), until)
        };
        assert_eq!(moment(30), granted + Duration::from_secs(2));
        assert_eq!(moment(40), granted + Duration::from_secs(10));
        assert_eq!(moment(120), granted + Duration::from_secs(10));
        assert_eq!(moment(16), granted);
        assert_eq!(moment(25), granted - Duration::from_secs(3));
    }

    /// The renewal of a thirty-second lease falls due a second after the
    /// start of a turn begins. Asked under that lease, the start was asked
    /// once, and a lost answer left its message unknown. The lease is renewed
    /// first, and under the lease that renewal grants the start is asked four
    /// times, two seconds apart, before the next renewal is due. Real time:
    /// the bound reads the clock the drivers read.
    #[tokio::test]
    async fn a_start_whose_renewal_falls_due_within_its_asks_is_asked_four_times_once_renewed() {
        let granted = Instant::now() - Duration::from_secs(9);
        let until = granted + Duration::from_secs(30);
        let renew_at = renewal_moment(granted, until);
        assert!(
            Instant::now() >= start_renewal_moment(renew_at, until),
            "renewed before the start"
        );
        let renewed = Instant::now();
        let until = renewed + Duration::from_secs(30);
        let again_by = renewal_due_by(renewal_moment(renewed, until), until);
        let asks = Asks::default();
        let error = asked_start(&asks, again_by, (0..10).map(|_| lost()).collect(), |_| {
            Ok(())
        })
        .await
        .unwrap_err();
        assert_eq!(error.code, "management_outcome_unknown");
        assert_eq!(*asks.under.lock().unwrap(), [0, 1, 2, 3]);
        assert!(
            Instant::now() < again_by,
            "the asking ended before the renewal is due"
        );
    }

    /// What a lease renewed before the start leaves its asks, by its length:
    /// the time from its grant to the latest moment of its next renewal
    /// (`renewal_due_by`). Under a thirty-second window a lease lasts 25 to
    /// 30 seconds, or 10 to 30 under the host's own token (`lease_end`), and
    /// every such length leaves five to ten seconds, though not in order of
    /// length: 20 seconds leave ten, 21 leave five.
    #[test]
    fn a_lease_of_ten_to_thirty_seconds_leaves_the_start_s_asks_five_to_ten_seconds() {
        let granted = Instant::now() + Duration::from_secs(60);
        let left = |length_ms: u64| {
            let until = granted + Duration::from_millis(length_ms);
            renewal_due_by(renewal_moment(granted, until), until) - granted
        };
        for (length, asks_have) in [(30, 10), (25, 5), (21, 5), (20, 10), (10, 5)] {
            assert_eq!(
                left(length * 1000),
                Duration::from_secs(asks_have),
                "{length} s"
            );
        }
        for length in (10_000..=30_000).step_by(250) {
            let have = left(length);
            assert!(
                (Duration::from_secs(5)..=Duration::from_secs(10)).contains(&have),
                "{length} ms: {have:?}"
            );
        }
    }

    /// The short end: a lease renewed before the start lasts 25 seconds,
    /// under a shared session whose proof was 5 seconds old, and leaves the
    /// asks five seconds. A start whose asks come back at once without an
    /// answer is asked three times, not four, and the asks stop before the
    /// renewal is due. Real time, as above.
    #[tokio::test]
    async fn a_start_under_a_renewed_lease_of_twenty_five_seconds_is_asked_three_times() {
        let renewed = Instant::now();
        let until = renewed + Duration::from_secs(25);
        let again_by = renewal_due_by(renewal_moment(renewed, until), until);
        let asks = Asks::default();
        let error = asked_start(&asks, again_by, (0..10).map(|_| lost()).collect(), |_| {
            Ok(())
        })
        .await
        .unwrap_err();
        assert_eq!(error.code, "management_outcome_unknown");
        assert_eq!(*asks.under.lock().unwrap(), [0, 1, 2]);
        assert!(
            Instant::now() < again_by,
            "the asking ended before the renewal is due"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_that_outlasts_the_lease_is_returned() {
        let calls = AtomicU32::new(0);
        // Less than one retry gap of lease left: no further attempt fits.
        let until = Instant::now() + Duration::from_secs(1);
        let error = settle(until, transient_boundary, || async {
            flaky(&calls, 9, "management_scope_changed")
        })
        .await
        .unwrap_err();
        assert_eq!(error.code, "management_scope_changed");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}

#[cfg(test)]
mod claude_protocol_tests {
    use super::*;

    #[test]
    fn shared_claude_poll_opt_in_keeps_legacy_bodies_and_effect_routes() {
        fn poll(kind: usize) -> Action {
            match kind {
                0 => Action::Poll {
                    after: Some("original_cursor".into()),
                },
                1 => super::super::attempt_io::AttemptAction::Poll {
                    after: Some("original_cursor".into()),
                }
                .into(),
                2 => super::super::demand_io::DemandAction::Poll {
                    after: Some("original_cursor".into()),
                    retries: true,
                    reoffers: true,
                }
                .into(),
                #[cfg(feature = "shared-budget-execution")]
                3 => super::super::budget_io::AttemptAction::Poll {
                    after: Some("original_cursor".into()),
                }
                .into(),
                #[cfg(feature = "shared-budget-execution")]
                4 => super::super::budget_demand_io::BudgetDemandAction::Poll {
                    after: Some("original_cursor".into()),
                }
                .into(),
                _ => unreachable!(),
            }
        }
        let count = if cfg!(feature = "shared-budget-execution") {
            5
        } else {
            3
        };
        for kind in 0..count {
            if kind == 2 && !cfg!(feature = "shared-intake") {
                let error = ServerOperation::new(poll(kind))
                    .err()
                    .expect("demand polling requires shared intake");
                assert_eq!(error.code, "shared_intake_disabled");
                continue;
            }
            let legacy = ServerOperation::new(poll(kind)).unwrap().request().unwrap();
            let mut opted = ServerOperation::new(poll(kind)).unwrap();
            opted.1 = PollVersion::Claude;
            let opted = opted.request().unwrap();
            assert_eq!(legacy.0, opted.0);
            assert_eq!(legacy.2, opted.2);
            assert_eq!(format!("{}-v4", legacy.1), opted.1);
            let mut octos = ServerOperation::new(poll(kind)).unwrap();
            octos.1 = PollVersion::Octos;
            let octos = octos.request().unwrap();
            assert_eq!(legacy.0, octos.0);
            assert_eq!(legacy.2, octos.2);
            assert_eq!(format!("{}-v5", legacy.1), octos.1);
        }
        fn recovery() -> Action {
            Action::Recover {
                id: "immutable_original".into(),
                digest: "a".repeat(64),
                observation: Some("original_receipt".into()),
            }
        }
        let legacy = ServerOperation::new(recovery()).unwrap().request().unwrap();
        let mut opted = ServerOperation::new(recovery()).unwrap();
        opted.1 = PollVersion::Octos;
        assert_eq!(
            legacy,
            opted.request().unwrap(),
            "discovery cannot rewrite original recovery paths or IDs"
        );
    }
}
