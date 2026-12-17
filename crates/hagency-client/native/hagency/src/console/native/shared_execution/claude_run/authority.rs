//! Project the existing signed versions without reserializing one as another.
use super::*;
use hagency_runtime::owned::{
    SharedTextActivityControl, SharedTextProcessObservation, SharedTextProcessSource,
};

pub(in crate::console::native::shared_execution) enum Claimed {
    Root(Box<(SharedRuntimeCustody, SharedRuntimeDelivery)>),
    Attempt(Box<(SharedAttemptCustody, attempt_io::Delivery)>),
    #[cfg(feature = "shared-budget-execution")]
    Budget(Box<(SharedBudgetAttemptCustody, budget_io::Delivery)>),
}
pub(in crate::console::native::shared_execution) enum Authority {
    Root(Arc<SharedProcessSink>, SharedRuntimeDelivery),
    Attempt(Arc<SharedAttemptProcessSink>, attempt_io::Delivery),
    #[cfg(feature = "shared-budget-execution")]
    Budget(Arc<SharedBudgetAttemptProcessSink>, budget_io::Delivery),
}
impl Claimed {
    pub(in crate::console::native::shared_execution) fn root(&self) -> &SharedRuntimeCommand {
        match self {
            Self::Root(c) => &c.1.command,
            Self::Attempt(c) => &c.1.command.original_runtime_command,
            #[cfg(feature = "shared-budget-execution")]
            Self::Budget(c) => &c.1.command.original_runtime_command,
        }
    }
    pub(in crate::console::native::shared_execution) fn bind(self, source: SharedTextProcessSource) -> Result<Authority, NativeError> {
        Ok(match self {
            Self::Root(claimed) => {
                let (c, d) = *claimed;
                Authority::Root(Arc::new(c.bind_process(source).map_err(store)?), d)
            }
            Self::Attempt(claimed) => {
                let (c, d) = *claimed;
                Authority::Attempt(Arc::new(c.bind_process(source).map_err(store)?), d)
            }
            #[cfg(feature = "shared-budget-execution")]
            Self::Budget(claimed) => {
                let (c, d) = *claimed;
                Authority::Budget(Arc::new(c.bind_process(source).map_err(store)?), d)
            }
        })
    }
}
impl Authority {
    pub fn root(&self) -> &SharedRuntimeCommand {
        match self {
            Self::Root(_, d) => &d.command,
            Self::Attempt(_, d) => &d.command.original_runtime_command,
            #[cfg(feature = "shared-budget-execution")]
            Self::Budget(_, d) => &d.command.original_runtime_command,
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Self::Root(_, d) => &d.command.command_id,
            Self::Attempt(_, d) => &d.command.command_id,
            #[cfg(feature = "shared-budget-execution")]
            Self::Budget(_, d) => &d.command.command_id,
        }
    }
    pub fn is_root(&self) -> bool {
        matches!(self, Self::Root(..))
    }
    #[cfg(feature = "shared-budget-execution")]
    pub(in crate::console::native::shared_execution) fn is_budget(&self) -> bool {
        matches!(self, Self::Budget(..))
    }
    fn digest(&self) -> &str {
        match self {
            Self::Root(_, d) => &d.command_digest,
            Self::Attempt(_, d) => &d.command_digest,
            #[cfg(feature = "shared-budget-execution")]
            Self::Budget(_, d) => &d.command_digest,
        }
    }
    fn process_digest(&self) -> Result<String, NativeError> {
        match self {
            Self::Root(s, _) => s.process_digest(),
            Self::Attempt(s, _) => s.process_digest(),
            #[cfg(feature = "shared-budget-execution")]
            Self::Budget(s, _) => s.process_digest(),
        }
        .map_err(store)
    }
    pub async fn qualified(
        &self,
        io: &Io,
        until: Instant,
        observation: SharedTextProcessObservation,
    ) -> Result<(SharedActivityLease, u64, Instant), NativeError> {
        // The process is recorded once; sending its receipt is what is asked
        // again. Nothing has started yet, and the server answers an exact
        // replay of this receipt with the lease it already made. So a scope
        // that could not be taken, or a reply that was lost, sends the same
        // receipt again under a fresh scope, as the other drivers do. Taken as
        // a failure it ended a process that had not begun, and the server then
        // cancelled the message that process was started for.
        let root = self.root();
        match self {
            Self::Root(s, d) => {
                let receipt = s.record(observation).await.map_err(store)?;
                let (ack, at, sent) = io
                    .settled(until, || async {
                        let b = io.bound().await?;
                        io::binding(&b.scope, root, true)?;
                        run::upload_process(&b, d, until, &receipt).await
                    })
                    .await?;
                Ok((ack.activity.ok_or_else(invalid)?, at, sent))
            }
            Self::Attempt(s, d) => {
                let receipt = s.record(observation).await.map_err(store)?;
                let (ack, at, sent) = io
                    .settled(until, || async {
                        let b = io.bound().await?;
                        io::binding(&b.scope, root, true)?;
                        attempt_run::upload_process(&b, d, until, &receipt).await
                    })
                    .await?;
                Ok((ack.activity.ok_or_else(invalid)?, at, sent))
            }
            #[cfg(feature = "shared-budget-execution")]
            Self::Budget(s, d) => {
                let receipt = s.record(observation).await.map_err(store)?;
                let (ack, at, sent) = io
                    .settled(until, || async {
                        let b = io.bound().await?;
                        io::binding(&b.scope, root, true)?;
                        budget_run::upload_process(&b, d, until, &receipt).await
                    })
                    .await?;
                Ok((ack.activity.ok_or_else(invalid)?, at, sent))
            }
        }
    }
    pub async fn stopped(
        &self,
        io: &Io,
        r: &OwnerResourceRegistry,
        observation: SharedTextProcessObservation,
        after_local: impl FnOnce() -> Result<(), NativeError>,
    ) -> Result<(), NativeError> {
        // Local commit precedes network recovery. Failed upload never discards evidence.
        let upload = match self {
            Self::Root(s, d) => {
                let receipt = s.record(observation).await.map_err(store)?;
                after_local()?;
                run::report_process(io, r, &d.command, &receipt).await
            }
            Self::Attempt(s, d) => {
                let receipt = s.record(observation).await.map_err(store)?;
                after_local()?;
                attempt_run::report_process(io, r, &d.command, &receipt).await
            }
            #[cfg(feature = "shared-budget-execution")]
            Self::Budget(s, d) => {
                let receipt = s.record(observation).await.map_err(store)?;
                after_local()?;
                budget_run::report_process(io, r, &d.command, &receipt).await
            }
        };
        if let Err(error) = upload {
            tracing::debug!(code=%error.code,"Claude stop evidence retained for recovery");
        }
        Ok(())
    }
    pub async fn report(
        &self,
        io: &Io,
        r: &OwnerResourceRegistry,
        w: &SharedWorkItem,
        receipt: &SharedWorkReceipt,
    ) -> Result<(), NativeError> {
        match self {
            Self::Root(_, d) => run::report_work(io, r, &d.command, w, receipt).await,
            Self::Attempt(_, d) => attempt_run::report_work(io, r, &d.command, w, receipt).await,
            #[cfg(feature = "shared-budget-execution")]
            Self::Budget(_, d) => budget_run::report_work(io, r, &d.command, w, receipt).await,
        }
        .map(|_| ())
    }
    pub async fn proof(
        &self,
        io: &Io,
        r: &OwnerResourceRegistry,
        state: &Lease,
    ) -> Result<(Bound, VerifiedSharedActivity), NativeError> {
        // A check that could not be made (no free session, a credential being
        // refreshed) is waited out while the lease lasts, as the other drivers
        // do (`Io::lease_proof`): taken as a failure it ended the process, and
        // the message it had just accepted was never answered.
        io.lease_proof(r, self.root(), &state.lease, state.until, |e, expires| match self {
            Self::Root(s, _) => s.authorize_activity(e, &state.lease, expires),
            Self::Attempt(s, _) => s.authorize_activity(e, &state.lease, expires),
            #[cfg(feature = "shared-budget-execution")]
            Self::Budget(s, _) => s.authorize_activity(e, &state.lease, expires),
        })
        .await
    }
    pub fn work_poll(&self, a: SharedActivityRef) -> Action {
        #[cfg(feature = "shared-budget-execution")]
        if self.is_budget() {
            return budget_work_io::WorkAction::Poll(a).into();
        }
        Action::WorkPoll(a)
    }
    pub fn work_ack(&self, input: SharedWorkInput) -> Action {
        #[cfg(feature = "shared-budget-execution")]
        if self.is_budget() {
            return budget_work_io::WorkAction::Ack(input).into();
        }
        Action::WorkAck(input)
    }
    fn renewal(&self, input: SharedActivityRenewInput) -> Action {
        #[cfg(feature = "shared-budget-execution")]
        if self.is_budget() {
            return budget_work_io::WorkAction::Renew(input).into();
        }
        Action::Renew(input)
    }
}
#[derive(Clone)]
pub(in crate::console::native::shared_execution) struct Lease {
    pub lease: SharedActivityLease,
    pub until: Instant,
    renew_at: Instant,
}
impl Lease {
    fn new(
        authority: &Authority,
        mut lease: SharedActivityLease,
        observed: u64,
        started: Instant,
        b: &Bound,
    ) -> Result<Self, NativeError> {
        lease.authority.validate().map_err(store)?;
        if lease.command_digest != authority.digest()
            || lease.authority.runtime_command_id != authority.id()
            || lease.process_digest != authority.process_digest()?
        {
            return Err(invalid());
        }
        // From here on the lease's `expires_at_ms` is its end in this
        // computer's terms (`io::lease_end`).
        let until = io::lease_end(&mut lease, observed, started, b.scope.authority_end)?;
        if until <= Instant::now() {
            return Err(failure(409, "shared_execution_expired"));
        }
        Ok(Self {
            lease,
            until,
            renew_at: io::renewal_moment(started, until),
        })
    }
    /// This lease as the start of a turn is asked under: not asked again past
    /// the latest moment of its renewal, which is held across the start and
    /// its issue (`Active::start_unrenewed`, `StartLease::between_renewals`).
    pub fn start_lease(&self) -> super::super::context_io::StartLease {
        super::super::context_io::StartLease::between_renewals(
            self.lease.authority.clone(),
            self.until,
            self.renew_at,
        )
    }
}
pub(in crate::console::native::shared_execution) struct Active {
    pub live: Live,
    control: SharedTextActivityControl,
    send: watch::Sender<Lease>,
    /// The renewal made ready and not yet answered, sent again as itself
    /// until it is. `Live::renewing` says whether there is one.
    renewal: Option<SharedActivityRenewInput>,
}
#[derive(Clone)]
pub(in crate::console::native::shared_execution) struct Live {
    pub io: Io,
    pub registry: OwnerResourceRegistry,
    pub authority: Arc<Authority>,
    pub lease: watch::Receiver<Lease>,
    renewing: Arc<std::sync::atomic::AtomicBool>,
}
impl Live {
    pub fn state(&self) -> Lease {
        self.lease.borrow().clone()
    }
    /// Whether a renewal of this lease has been made ready and its answer
    /// not taken yet (`Active::renewal`). The server may already have
    /// applied it and moved the lease's epoch, while `state` still carries
    /// the epoch it replaced: a step refused under that epoch waits for the
    /// answer (`Io::asked_again_renewed`).
    pub fn renewing(&self) -> bool {
        self.renewing.load(std::sync::atomic::Ordering::SeqCst)
    }
    /// The check of a step the bridge answers for the turn (a tool's
    /// permission, a room call, a question, a run control) under the lease
    /// the run holds now: `Io::check_held`, which reads that lease on the
    /// wall clock first, as the Codex drivers' room calls do. The renewal
    /// runs beside the turn and ends it by the next renewal moment; with this
    /// check, no tool is allowed meanwhile.
    pub async fn check_held(&self) -> Result<(), NativeError> {
        let state = self.state();
        self.io
            .check_held(self.authority.root(), state.until, state.lease.expires_at_ms)
            .await
    }
    pub async fn proof(&self) -> Result<(Bound, VerifiedSharedActivity, Lease), NativeError> {
        current_lease_proof(self.lease.clone(), |state| async move {
            let (bound, proof) = self.authority.proof(&self.io, &self.registry, &state).await?;
            Ok((bound, proof, state))
        }).await
    }
}

// The read-only proof may retry against its epoch until its deadline. Once our
// renewal replaces that epoch the process source will reject every such retry.
async fn current_lease_proof<L: Clone, T, F>(
    mut lease: watch::Receiver<L>,
    mut check: impl FnMut(L) -> F,
) -> Result<T, NativeError>
where
    F: std::future::Future<Output = Result<T, NativeError>>,
{
    loop {
        let current = lease.borrow_and_update().clone();
        tokio::select! { biased;
            changed = lease.changed() => {
                changed.map_err(|_| failure(409, "shared_execution_closed"))?;
            }
            result = check(current) => return result,
        }
    }
}

#[cfg(test)]
mod current_proof_tests {
    use super::*;

    #[tokio::test]
    async fn room_tool_proof_rechecks_the_replacement_lease_and_preserves_its_refusal() {
        for allowed in [true, false] {
            let (renew, lease) = watch::channel(1u64);
            let mut checked = Vec::new();
            let result = current_lease_proof(lease, |epoch| {
                checked.push(epoch);
                let renew = &renew;
                async move {
                    if epoch == 1 {
                        renew.send_replace(2);
                        return std::future::pending().await;
                    }
                    if allowed {
                        Ok(epoch)
                    } else {
                        Err(failure(401, "management_access_required"))
                    }
                }
            }).await;
            assert_eq!(checked, [1, 2]);
            if allowed {
                assert_eq!(result.unwrap(), 2);
            } else {
                assert_eq!(result.unwrap_err().code, "management_access_required");
            }
        }
    }
}
impl Active {
    pub async fn new_antigravity(
        io: Io,
        r: OwnerResourceRegistry,
        authority: Arc<Authority>,
        process: &mut hagency_runtime::owned::OwnedAntigravitySession,
        lease: SharedActivityLease,
        observed: (u64, Instant),
    ) -> Result<Self, NativeError> {
        let b = io.bound_running().await?;
        let state = Lease::new(&authority, lease, observed.0, observed.1, &b)?;
        process
            .install_renewable_shared_activity(state.lease.authority.epoch, state.until)
            .map_err(|_| invalid())?;
        let control = process.shared_activity_control().map_err(|_| invalid())?;
        let (send, lease) = watch::channel(state);
        Ok(Self {
            live: Live {
                io,
                registry: r,
                authority,
                lease,
                renewing: Arc::default(),
            },
            control,
            send,
            renewal: None,
        })
    }
    pub async fn new_octos(
        io: Io,
        r: OwnerResourceRegistry,
        authority: Arc<Authority>,
        process: &mut hagency_runtime::owned::OwnedOctosSession,
        lease: SharedActivityLease,
        observed: (u64, Instant),
    ) -> Result<Self, NativeError> {
        let b = io.bound_running().await?;
        let state = Lease::new(&authority, lease, observed.0, observed.1, &b)?;
        process.install_renewable_shared_activity(state.lease.authority.epoch, state.until).map_err(|_| invalid())?;
        let control = process.shared_activity_control().map_err(|_| invalid())?;
        let (send, lease) = watch::channel(state);
        Ok(Self {
            live: Live { io, registry: r, authority, lease, renewing: Arc::default() },
            control, send, renewal: None,
        })
    }
    pub async fn new(
        io: Io,
        r: OwnerResourceRegistry,
        authority: Arc<Authority>,
        process: &mut OwnedClaudeSession,
        lease: SharedActivityLease,
        observed: (u64, Instant),
    ) -> Result<Self, NativeError> {
        let b = io.bound_running().await?;
        let state = Lease::new(&authority, lease, observed.0, observed.1, &b)?;
        process
            .install_renewable_shared_activity(state.lease.authority.epoch, state.until)
            .map_err(|_| invalid())?;
        let control = process.shared_activity_control().map_err(|_| invalid())?;
        let (send, lease) = watch::channel(state);
        Ok(Self {
            live: Live {
                io,
                registry: r,
                authority,
                lease,
                renewing: Arc::default(),
            },
            control,
            send,
            renewal: None,
        })
    }
    async fn renew(&mut self) -> Result<(), NativeError> {
        let (b, p, state) = self.live.proof().await?;
        if self.renewal.is_none() {
            let mut random = [0_u8; 16];
            getrandom::fill(&mut random).map_err(|_| failure(503, "native_random_unavailable"))?;
            let id = format!(
                "sar_{}",
                random
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            );
            self.live
                .registry
                .prepare_shared_renewal(p, id.clone())
                .await
                .map_err(store)?;
            self.renewal = Some(SharedActivityRenewInput {
                authority: state.lease.authority.clone(),
                renewal_id: id,
            });
            self.live
                .renewing
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        // A lost response may already have advanced the server. Retry the same
        // original renewal, never create another id for an uncertain request.
        let input = self.renewal.as_ref().ok_or_else(invalid)?.clone();
        let sent = Instant::now();
        let (b, reply): (Bound, Timed<io::ActivityReply>) = self
            .live
            .io
            .upload_renewal(
                b,
                || self.live.authority.renewal(input.clone()),
                state.until,
                state.lease.expires_at_ms,
            )
            .await?;
        let next = Lease::new(
            &self.live.authority,
            reply.value.activity,
            reply.observed,
            sent,
            &b,
        )?;
        if next.lease.authority.epoch <= state.lease.authority.epoch {
            return Err(invalid());
        }
        self.control
            .renew_lease(next.lease.authority.epoch, next.until)
            .map_err(|_| invalid())?;
        // The lease it granted first, so a step that reads no renewal left
        // without its answer reads the epoch that renewal moved to.
        self.send.send_replace(next);
        self.renewal = None;
        self.live
            .renewing
            .store(false, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    pub async fn wait<T>(
        &mut self,
        cancel: &mut watch::Receiver<bool>,
        future: impl std::future::Future<Output = Result<T, NativeError>>,
    ) -> Result<T, NativeError> {
        wait(self, cancel, future).await
    }
    /// An intake commit takes its proof only after any pending renewal has
    /// settled. The lease cannot move while the store holds that proof.
    pub(super) async fn intake_unrenewed<T>(
        &mut self,
        cancel: &mut watch::Receiver<bool>,
        commit: impl std::future::Future<Output = Result<T, NativeError>>,
    ) -> Result<T, NativeError> {
        intake_unrenewed(self, cancel, commit).await
    }
    /// The start of a turn and the issue of its call, as the Claude and
    /// Octos drivers make them.
    ///
    /// First the renewal the start needs (`renew_if_due`): one that is due,
    /// or falls due within the start's asks (`io::start_renewal_moment`), is
    /// made now, so that the asks are not cut at it. A renewal that is not
    /// decided is asked again, as in `wait`, while the lease lasts. Then
    /// `begin`, which takes the proof the start is first asked under and
    /// records its attempt.
    ///
    /// Then `start`, all its asks and the issue of its call, with no renewal
    /// beside them (`unrenewed`). A renewal moves the lease's epoch, on the
    /// server and here. The server refuses an ask made under the epoch it
    /// replaced (`shared_activity_expired_or_changed`), and the store does not
    /// issue a start answered under it (`LocalAuthority`). Renewed beside the
    /// start, a message that never ran ended without its turn, or unknown.
    /// The asks stop before the renewal is due (`Lease::start_lease`). A stop
    /// and the lease's end still end `start`, as in `wait`.
    ///
    /// A failure before the start was asked is the outer error, and is named
    /// with the step it ended at, `renew` or `begin`
    /// (`io::ended_before_its_turn`); what the start came to is inside.
    pub async fn start_unrenewed<B, T, BF, SF>(
        &mut self,
        cancel: &mut watch::Receiver<bool>,
        begin: impl FnOnce() -> BF,
        start: impl FnOnce(B) -> SF,
    ) -> Result<Result<T, NativeError>, NativeError>
    where
        BF: std::future::Future<Output = Result<B, NativeError>>,
        SF: std::future::Future<Output = Result<T, NativeError>>,
    {
        start_unrenewed(self, cancel, begin, start).await
    }
}

trait LeaseDriver: Send {
    fn times(&self) -> (Instant, Instant);
    /// The lease's end on the wall clock, in this computer's terms
    /// (`io::lease_end`).
    fn wall_end_ms(&self) -> Option<u64> {
        None
    }
    fn transient(&self, error: &NativeError) -> bool;
    fn renew(&mut self) -> impl std::future::Future<Output = Result<(), NativeError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The exchanges before a turn, made with the renewal beside them, as
    /// the Claude and Octos drivers make them (`Io::asked_again_renewed`),
    /// against a server that takes them only under the epoch in force.
    mod renewed_beside {
        use super::*;
        use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

        /// A lease whose renewal moves its epoch on the server as soon as it
        /// is sent, and here only once its answer is taken, `answer_after`
        /// later, as `Active::renew` does. A renewal dropped before its
        /// answer is sent again as the same renewal, which the server answers
        /// without moving the epoch again. `sent` says that one has no answer
        /// yet, as `Live::renewing` does.
        struct Renewing {
            until: Instant,
            renew_at: Instant,
            server: Arc<AtomicU64>,
            here: Arc<AtomicU64>,
            sent: Arc<AtomicBool>,
            answer_after: Duration,
            /// The answer to the first send is lost: that send fails after
            /// this long, its request's timeout, with no answer. The renewal
            /// stays made ready and without its answer, as `Active::renew`
            /// leaves it after any failure.
            lost_after: Option<Duration>,
            /// How many times the renewal was sent.
            sends: u32,
        }
        impl Renewing {
            fn due_in(after: Duration) -> Self {
                Self {
                    until: Instant::now() + Duration::from_secs(30),
                    renew_at: Instant::now() + after,
                    server: Arc::new(AtomicU64::new(1)),
                    here: Arc::new(AtomicU64::new(1)),
                    sent: Arc::default(),
                    answer_after: Duration::from_millis(200),
                    lost_after: None,
                    sends: 0,
                }
            }
        }
        impl LeaseDriver for Renewing {
            fn times(&self) -> (Instant, Instant) {
                (self.until, self.renew_at)
            }
            /// As `Io::transient` reads a failure under a lease not revoked.
            fn transient(&self, error: &NativeError) -> bool {
                error.passes()
            }
            async fn renew(&mut self) -> Result<(), NativeError> {
                self.sends += 1;
                if !self.sent.swap(true, Ordering::SeqCst) {
                    self.server.fetch_add(1, Ordering::SeqCst);
                }
                if let Some(lost_after) = self.lost_after.take() {
                    tokio::time::sleep(lost_after).await;
                    return Err(failure(503, "server_unavailable"));
                }
                tokio::time::sleep(self.answer_after).await;
                self.here
                    .store(self.server.load(Ordering::SeqCst), Ordering::SeqCst);
                self.sent.store(false, Ordering::SeqCst);
                self.renew_at = Instant::now() + Duration::from_secs(60);
                Ok(())
            }
        }
        /// An exchange the server takes only under the epoch in force, as it
        /// takes a poll, an acknowledgement and a context
        /// (`require_activity`). It refuses one under another epoch with the
        /// server's code (`io::EPOCH_REPLACED`), which this host never makes.
        async fn exchange(
            server: &AtomicU64,
            under: u64,
            under_way: Duration,
        ) -> Result<u64, NativeError> {
            tokio::time::sleep(under_way).await;
            if under == server.load(Ordering::SeqCst) {
                Ok(under)
            } else {
                Err(failure(409, io::EPOCH_REPLACED))
            }
        }
        /// The exchange asked as a driver's block asks it: with the epoch of
        /// each proof read (`renewed`, as `Io::asked_again_renewed` does), or
        /// without, as `Io::asked_again` does. Whether a renewal has no answer
        /// yet is read from `renewing`, as the Claude and Octos drivers read
        /// it (`Live::renewing`), or not at all. Each ask is counted.
        async fn asked(
            renewed: bool,
            renewing: Option<&AtomicBool>,
            server: &AtomicU64,
            here: &AtomicU64,
            asks: &AtomicU32,
            under_way: Duration,
        ) -> Result<u64, NativeError> {
            io::ask_again(
                |_: &NativeError| false,
                move |epoch: &u64| renewed.then_some(*epoch),
                move || renewing.is_some_and(|sent| sent.load(Ordering::SeqCst)),
                Instant::now() + Duration::from_secs(20),
                here.load(Ordering::SeqCst),
                move || async move { Ok::<_, NativeError>(here.load(Ordering::SeqCst)) },
                move |under| {
                    asks.fetch_add(1, Ordering::SeqCst);
                    exchange(server, under, under_way)
                },
            )
            .await
        }
        /// The renewal is applied while an exchange is under way. The server
        /// refuses the exchange under the epoch the renewal replaced. Read
        /// without the epoch, that refusal ended the run that the exchange
        /// was for. Read with it, it is this process's own: the exchange is
        /// asked again under the epoch the renewal moved to, and answered.
        #[tokio::test]
        async fn an_exchange_refused_while_a_renewal_beside_it_was_applied_is_asked_again() {
            let (_send, mut cancel) = watch::channel(false);
            let under_way = Duration::from_millis(300);

            let mut driver = Renewing::due_in(Duration::from_millis(20));
            let (server, here) = (driver.server.clone(), driver.here.clone());
            let asks = AtomicU32::new(0);
            let error = wait(&mut driver, &mut cancel, asked(false, None, &server, &here, &asks, under_way))
                .await
                .unwrap_err();
            assert_eq!(error.code, "shared_activity_expired_or_changed");
            assert_eq!(asks.load(Ordering::SeqCst), 1);

            let mut driver = Renewing::due_in(Duration::from_millis(20));
            let (server, here, sent) = (driver.server.clone(), driver.here.clone(), driver.sent.clone());
            let asks = AtomicU32::new(0);
            let answered = wait(&mut driver, &mut cancel, asked(true, Some(&sent), &server, &here, &asks, under_way))
                .await
                .unwrap();
            assert_eq!(answered, 2);
            assert_eq!(asks.load(Ordering::SeqCst), 2);
        }
        /// The step before ends while the renewal beside it has been applied
        /// by the server and its answer not yet taken here, so `wait` drops
        /// that renewal. The next exchange goes out under the epoch the
        /// server replaced and is refused. The renewal, sent again beside it,
        /// is answered with the epoch it moved to, and the exchange is asked
        /// again under that epoch.
        #[tokio::test]
        async fn an_exchange_after_a_renewal_dropped_unanswered_is_asked_again() {
            let (_send, mut cancel) = watch::channel(false);
            let mut driver = Renewing::due_in(Duration::ZERO);
            let (server, here, sent) = (driver.server.clone(), driver.here.clone(), driver.sent.clone());
            wait(&mut driver, &mut cancel, async {
                tokio::time::sleep(Duration::from_millis(40)).await;
                Ok(())
            })
            .await
            .unwrap();
            assert_eq!(
                (server.load(Ordering::SeqCst), here.load(Ordering::SeqCst)),
                (2, 1),
                "the server applied the renewal, and its answer was not taken here"
            );
            let asks = AtomicU32::new(0);
            let under_way = Duration::from_millis(10);
            let answered = wait(&mut driver, &mut cancel, asked(true, Some(&sent), &server, &here, &asks, under_way))
                .await
                .unwrap();
            assert_eq!(answered, 2);
            assert_eq!(asks.load(Ordering::SeqCst), 2);
            assert_eq!(server.load(Ordering::SeqCst), 2, "the renewal sent again moved no epoch");
        }
        #[tokio::test(start_paused = true)]
        async fn claude_work_intake_uses_current_epoch_after_renewal() {
            let (_send, mut cancel) = watch::channel(false);
            let mut driver = Renewing::due_in(Duration::ZERO);
            let (server, here) = (driver.server.clone(), driver.here.clone());
            let answered_under = wait(&mut driver, &mut cancel, async {
                let epoch = here.load(Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(40)).await;
                Ok(epoch)
            }).await.unwrap();
            assert_eq!(answered_under, 1);
            assert_eq!(server.load(Ordering::SeqCst), 2);
            let (binding, inbox) = intake_unrenewed(&mut driver, &mut cancel, async {
                let binding = here.load(Ordering::SeqCst);
                tokio::task::yield_now().await;
                Ok((binding, here.load(Ordering::SeqCst)))
            }).await.unwrap();
            assert_eq!((binding, inbox), (2, 2));
            assert_eq!(driver.sends, 2, "the original renewal was resumed exactly once");
        }
        /// The renewal beside the exchange is applied by the server at once,
        /// and its answer, lost or held toward its timeout, comes here a gap
        /// and more after the exchange was refused under the epoch it
        /// replaced. Looked at once, after the gap, the lease here still
        /// carried that epoch, and the refusal ended the run before its turn.
        /// Read with the renewal's missing answer (`Live::renewing`), the
        /// look waits for that answer, and the exchange is asked again under
        /// the epoch the renewal moved to.
        #[tokio::test(start_paused = true)]
        async fn an_exchange_refused_while_the_renewal_s_answer_is_late_is_asked_again() {
            let (_send, mut cancel) = watch::channel(false);
            let under_way = Duration::from_millis(300);
            for read in [false, true] {
                let mut driver = Renewing::due_in(Duration::from_millis(20));
                driver.answer_after = io::RETRY_GAP + Duration::from_secs(1);
                let (server, here, sent) = (driver.server.clone(), driver.here.clone(), driver.sent.clone());
                let asks = AtomicU32::new(0);
                let renewing = read.then_some(&*sent);
                let result = wait(&mut driver, &mut cancel, asked(true, renewing, &server, &here, &asks, under_way)).await;
                if read {
                    assert_eq!(result.unwrap(), 2, "asked again under the epoch the renewal moved to");
                    assert_eq!(asks.load(Ordering::SeqCst), 2);
                } else {
                    assert_eq!(result.unwrap_err().code, io::EPOCH_REPLACED);
                    assert_eq!(asks.load(Ordering::SeqCst), 1);
                }
            }
        }
        /// The renewal beside the exchange is applied by the server at once,
        /// and its answer is lost: the send fails after its request's
        /// timeout, with no answer. `Active::renew` clears `Live::renewing`
        /// only once the lease an answer granted is in place, so the failure
        /// leaves the renewal waiting for its answer, and `wait` sends it
        /// again as itself. The exchange, refused under the epoch the first
        /// send replaced, waits through the lost answer, and is asked again
        /// under the epoch that the answer to the renewal sent again brings.
        #[tokio::test(start_paused = true)]
        async fn an_exchange_refused_while_the_renewal_s_answer_is_lost_is_asked_again() {
            let (_send, mut cancel) = watch::channel(false);
            let under_way = Duration::from_millis(300);
            for read in [false, true] {
                let mut driver = Renewing::due_in(Duration::from_millis(20));
                driver.lost_after = Some(Duration::from_secs(15));
                let (server, here, sent) = (driver.server.clone(), driver.here.clone(), driver.sent.clone());
                let asks = AtomicU32::new(0);
                let renewing = read.then_some(&*sent);
                let result = wait(&mut driver, &mut cancel, asked(true, renewing, &server, &here, &asks, under_way)).await;
                if read {
                    assert_eq!(result.unwrap(), 2, "asked again under the epoch the renewal sent again brought");
                    assert_eq!(asks.load(Ordering::SeqCst), 2);
                    assert_eq!(driver.sends, 2, "the renewal was sent again after its answer was lost");
                    assert_eq!(server.load(Ordering::SeqCst), 2, "the renewal sent again moved no epoch");
                } else {
                    assert_eq!(result.unwrap_err().code, io::EPOCH_REPLACED);
                    assert_eq!(asks.load(Ordering::SeqCst), 1);
                }
            }
        }
    }
    struct Driver {
        until: Instant,
        renew_at: Instant,
        calls: usize,
        fail_once: bool,
        blocked: Option<Arc<tokio::sync::Notify>>,
        /// The lease's epoch, which each renewal moves, as the server does.
        epoch: Arc<std::sync::atomic::AtomicU64>,
        /// The lease's end on the wall clock; none unless a test sets one.
        wall_end_ms: Option<u64>,
    }
    impl Driver {
        fn new() -> Self {
            Self {
                until: Instant::now() + Duration::from_secs(2),
                renew_at: Instant::now(),
                calls: 0,
                fail_once: false,
                blocked: None,
                epoch: Arc::default(),
                wall_end_ms: None,
            }
        }
    }
    impl LeaseDriver for Driver {
        fn times(&self) -> (Instant, Instant) {
            (self.until, self.renew_at)
        }
        fn wall_end_ms(&self) -> Option<u64> {
            self.wall_end_ms
        }
        fn transient(&self, error: &NativeError) -> bool {
            error.code == "management_scope_changed"
        }
        async fn renew(&mut self) -> Result<(), NativeError> {
            self.calls += 1;
            if let Some(notify) = &self.blocked {
                notify.notify_one();
                return std::future::pending().await;
            }
            if std::mem::take(&mut self.fail_once) {
                return Err(failure(409, "management_scope_changed"));
            }
            self.until = Instant::now() + Duration::from_millis(80);
            self.renew_at = io::renewal_moment(Instant::now(), self.until);
            self.epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }
    /// After a sleep through a lease's end, the counted clock still leaves
    /// most of the lease, and the renewal moment lies ahead. The wait looks
    /// at the wall clock when it begins and once a second after, and ends the
    /// turn on it: not at that moment, and without asking for a renewal.
    #[tokio::test]
    async fn a_wait_ends_within_a_second_of_the_lease_s_end_on_the_wall_clock() {
        let wall_now = || hagency_store::owner_resources::wall_clock_ms().unwrap();
        let (_send, mut cancel) = watch::channel(false);
        let mut driver = Driver::new();
        driver.until = Instant::now() + Duration::from_secs(60);
        driver.renew_at = Instant::now() + Duration::from_secs(30);
        let turn = || std::future::pending::<Result<(), NativeError>>();
        // Ended before the wait began, as after a sleep through it.
        driver.wall_end_ms = Some(wall_now() - 1);
        let ended = tokio::time::timeout(Duration::from_secs(5), wait(&mut driver, &mut cancel, turn()))
            .await
            .expect("the wait's first look ends it")
            .unwrap_err();
        assert_eq!((ended.status, ended.code.as_str()), (409, "shared_execution_expired"));
        // Ending during the wait: the next look ends it.
        driver.wall_end_ms = Some(wall_now() + 1_500);
        let began = Instant::now();
        let ended = tokio::time::timeout(Duration::from_secs(10), wait(&mut driver, &mut cancel, turn()))
            .await
            .expect("a look ends the wait before the renewal moment")
            .unwrap_err();
        let took = began.elapsed();
        assert_eq!(ended.code, "shared_execution_expired");
        assert!(took >= Duration::from_millis(1_400) && took < Duration::from_secs(5), "{took:?}");
        assert_eq!(driver.calls, 0, "no renewal was asked for");
    }
    #[tokio::test]
    async fn canceled_admission_does_not_poll_or_start_native_work() {
        let mut driver = Driver::new();
        let (_send, mut cancel) = watch::channel(true);
        let result: Result<(), _> = wait(&mut driver, &mut cancel, async {
            panic!("canceled work must never receive its first native poll")
        })
        .await;
        assert_eq!(result.unwrap_err().code, "shared_execution_closed");
        assert_eq!(driver.calls, 0);
    }
    #[tokio::test]
    async fn native_stream_continues_while_renewal_io_is_pending() {
        let notify = Arc::new(tokio::sync::Notify::new());
        let mut driver = Driver::new();
        driver.blocked = Some(notify.clone());
        let (_send, mut cancel) = watch::channel(false);
        let value = tokio::time::timeout(
            Duration::from_secs(1),
            wait(&mut driver, &mut cancel, async {
                notify.notified().await;
                Ok("original final answer")
            }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(value, "original final answer");
        assert_eq!(driver.calls, 1);
    }
    #[tokio::test]
    async fn transient_renewal_error_keeps_the_original_work_alive() {
        let mut driver = Driver::new();
        driver.fail_once = true;
        let (_send, mut cancel) = watch::channel(false);
        assert_eq!(
            wait(&mut driver, &mut cancel, async {
                tokio::time::sleep(Duration::from_millis(20)).await;
                Ok(17)
            })
            .await
            .unwrap(),
            17
        );
        assert_eq!(
            driver.calls, 1,
            "transient failure backs off instead of spinning"
        );
    }
    #[tokio::test]
    async fn short_leases_neither_starve_native_work_nor_spin_renewals() {
        let mut driver = Driver::new();
        let (_send, mut cancel) = watch::channel(false);
        wait(&mut driver, &mut cancel, async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            Ok(())
        })
        .await
        .unwrap();
        assert!((1..=4).contains(&driver.calls), "renewals={}", driver.calls);
    }
    /// A driver whose renewal comes due while an ask of the start is in
    /// flight: the start, as the Claude and Octos drivers run it
    /// (`Active::start_unrenewed`). No renewal is made until the ask is answered,
    /// so the server cannot move the epoch the ask was made under. The
    /// renewal is held, not lost: the next step renews at once.
    #[tokio::test]
    async fn no_renewal_is_made_while_an_ask_of_the_start_is_in_flight() {
        let mut driver = Driver::new();
        driver.renew_at = Instant::now() + Duration::from_millis(10);
        let (_send, mut cancel) = watch::channel(false);
        let answer = unrenewed(&mut driver, &mut cancel, async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            Ok("answered")
        })
        .await
        .unwrap();
        assert_eq!(answer, "answered");
        assert_eq!(driver.calls, 0, "renewed while the ask was in flight");
        wait(&mut driver, &mut cancel, async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            Ok(())
        })
        .await
        .unwrap();
        assert!(
            driver.calls >= 1,
            "the held renewal is made by the next step"
        );
    }
    /// The start's answer and the issue of its call, past the renewal
    /// moment: both under the epoch the start was asked under, so the store
    /// can issue the call (`start_answered` and the attempt's epoch check).
    /// Renewed beside them, the epoch moved and the issue failed
    /// (`LocalAuthority`).
    #[tokio::test]
    async fn the_call_is_issued_under_the_epoch_of_the_start_s_answer() {
        let mut driver = Driver::new();
        driver.renew_at = Instant::now() + Duration::from_millis(10);
        let epoch = driver.epoch.clone();
        let read = || epoch.load(std::sync::atomic::Ordering::SeqCst);
        let (_send, mut cancel) = watch::channel(false);
        let (asked, answered, issued) = unrenewed(&mut driver, &mut cancel, async {
            let asked = read();
            tokio::time::sleep(Duration::from_millis(60)).await;
            let answered = read();
            tokio::time::sleep(Duration::from_millis(60)).await;
            Ok((asked, answered, read()))
        })
        .await
        .unwrap();
        assert_eq!((asked, answered, issued), (0, 0, 0));
    }
    /// The renewal is due before the first ask of the start: it is made
    /// first, so the start begins with the margin a renewal leaves. One not
    /// yet due is not made; one that is not decided is asked again.
    #[tokio::test]
    async fn a_renewal_due_before_the_start_is_made_first() {
        let mut driver = Driver::new();
        let (_send, mut cancel) = watch::channel(false);
        renew_if_due(&mut driver, &mut cancel, io::start_renewal_moment).await.unwrap();
        assert_eq!(driver.calls, 1);
        assert!(Instant::now() < driver.renew_at, "renewed: no longer due");
        // A thirty-second lease granted a second ago.
        driver.until = Instant::now() + Duration::from_secs(29);
        driver.renew_at = Instant::now() + Duration::from_secs(9);
        renew_if_due(&mut driver, &mut cancel, io::start_renewal_moment).await.unwrap();
        assert_eq!(driver.calls, 1, "not due: not renewed");
        driver.until = Instant::now() + Duration::from_secs(2);
        driver.renew_at = Instant::now();
        driver.fail_once = true;
        renew_if_due(&mut driver, &mut cancel, io::start_renewal_moment).await.unwrap();
        assert_eq!(driver.calls, 3, "asked again after a renewal not decided");
    }
    /// A thirty-second lease granted nine seconds ago: its renewal falls due
    /// a second on, and the start's asks stop there. It is made before the
    /// start (`io::start_renewal_moment`), so that the start is not asked
    /// just once. Granted a second ago, it is not made: the asks have nine
    /// seconds. Nor is that of a two-minute lease granted nine seconds ago,
    /// whose renewal moment is a second on too: the asks have their whole
    /// time before its renewal is due at the latest.
    #[tokio::test]
    async fn a_renewal_that_falls_due_within_the_start_s_asks_is_made_first() {
        let (_send, mut cancel) = watch::channel(false);
        let mut driver = Driver::new();
        for (left, due_in, renewed) in [(21, 1, 1), (29, 9, 0), (111, 1, 0)] {
            driver.calls = 0;
            driver.until = Instant::now() + Duration::from_secs(left);
            driver.renew_at = Instant::now() + Duration::from_secs(due_in);
            renew_if_due(&mut driver, &mut cancel, io::start_renewal_moment).await.unwrap();
            assert_eq!(
                driver.calls, renewed,
                "{left} s left, renewal due in {due_in} s"
            );
        }
    }
    /// The start of a turn as the Claude and Octos drivers make it
    /// (`Active::start_unrenewed`), its renewal falling due within its asks.
    /// The renewal is made first, and the attempt is begun and the start
    /// asked under the epoch it moved to. Begun under the epoch before it,
    /// the start was asked once at most before the renewal was due.
    #[tokio::test]
    async fn the_start_is_begun_after_a_renewal_that_falls_due_within_its_asks() {
        let mut driver = Driver::new();
        driver.until = Instant::now() + Duration::from_secs(21);
        driver.renew_at = Instant::now() + Duration::from_secs(1);
        let epoch = driver.epoch.clone();
        let read = &move || epoch.load(std::sync::atomic::Ordering::SeqCst);
        let (_send, mut cancel) = watch::channel(false);
        let (begun, asked) = start_unrenewed(
            &mut driver,
            &mut cancel,
            move || async move { Ok::<_, NativeError>(read()) },
            move |begun| async move { Ok::<_, NativeError>((begun, read())) },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(driver.calls, 1, "renewed first");
        assert_eq!((begun, asked), (1, 1));
    }
    /// The renewal the start of a turn needs is refused: nothing is begun or
    /// asked, and the line for work that ended before its turn names the
    /// renewal. Before, the run ended with no such line.
    #[tokio::test]
    async fn a_renewal_refused_before_the_start_is_named_and_nothing_starts() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        struct Refused;
        impl LeaseDriver for Refused {
            fn times(&self) -> (Instant, Instant) {
                (Instant::now() + Duration::from_secs(21), Instant::now())
            }
            fn transient(&self, _: &NativeError) -> bool {
                false
            }
            async fn renew(&mut self) -> Result<(), NativeError> {
                Err(failure(409, io::EPOCH_REPLACED))
            }
        }
        let (begun, asked) = (&AtomicBool::new(false), &AtomicBool::new(false));
        let (_send, mut cancel) = watch::channel(false);
        let (started, log) = logged(start_unrenewed(
            &mut Refused,
            &mut cancel,
            move || async move {
                begun.store(true, SeqCst);
                Ok::<_, NativeError>(())
            },
            move |()| async move {
                asked.store(true, SeqCst);
                Ok::<_, NativeError>(())
            },
        ))
        .await;
        assert_eq!(started.unwrap_err().code, io::EPOCH_REPLACED);
        assert!(!begun.load(SeqCst) && !asked.load(SeqCst), "started");
        assert!(ended_at(&log, "renew"), "{log}");
    }
    /// The step that takes the start's proof and records its attempt fails:
    /// the start is not asked, and the line names that step.
    #[tokio::test]
    async fn a_start_that_cannot_be_begun_is_named_and_not_asked() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        let mut driver = Driver::new();
        driver.until = Instant::now() + Duration::from_secs(29);
        driver.renew_at = Instant::now() + Duration::from_secs(9);
        let asked = &AtomicBool::new(false);
        let (_send, mut cancel) = watch::channel(false);
        let (started, log) = logged(start_unrenewed(
            &mut driver,
            &mut cancel,
            || async { Err::<(), _>(failure(503, "management_unavailable")) },
            move |()| async move {
                asked.store(true, SeqCst);
                Ok::<_, NativeError>(())
            },
        ))
        .await;
        assert_eq!(started.unwrap_err().code, "management_unavailable");
        assert_eq!(driver.calls, 0, "not due: not renewed");
        assert!(!asked.load(SeqCst), "asked");
        assert!(ended_at(&log, "begin"), "{log}");
    }
    /// Whether `log` has the line for work that ended before its turn, at
    /// `stage`.
    fn ended_at(log: &str, stage: &str) -> bool {
        log.lines().any(|line| {
            line.contains("Pooled work ended before its turn began")
                && line.contains(&format!("stage=\"{stage}\""))
        })
    }
    /// `run`, and what it logged on this thread.
    async fn logged<T>(run: impl std::future::Future<Output = T>) -> (T, String) {
        #[derive(Clone, Default)]
        struct Lines(Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Lines {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Lines {
            type Writer = Lines;
            fn make_writer(&'a self) -> Lines {
                self.clone()
            }
        }
        let lines = Lines::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(lines.clone())
            .with_ansi(false)
            .without_time()
            .finish();
        let value = {
            let _logging = tracing::subscriber::set_default(subscriber);
            run.await
        };
        let log = String::from_utf8_lossy(&lines.0.lock().unwrap()).into_owned();
        (value, log)
    }
    /// The start of a turn as the Claude and Octos drivers make it, under a
    /// two-minute lease whose renewal falls due while the start is asked.
    /// No renewal is made until the call is issued: the start is asked, and
    /// the call issued, under the epoch the attempt was begun under. Renewed
    /// beside the start, the epoch moved under it, and the server refused
    /// the ask or the store the issue.
    #[tokio::test]
    async fn a_renewal_that_falls_due_during_the_start_waits_for_the_issue() {
        let mut driver = Driver::new();
        driver.until = Instant::now() + Duration::from_secs(111);
        driver.renew_at = Instant::now() + Duration::from_millis(300);
        let epoch = driver.epoch.clone();
        let read = &move || epoch.load(std::sync::atomic::Ordering::SeqCst);
        let (_send, mut cancel) = watch::channel(false);
        let (begun, issued) = start_unrenewed(
            &mut driver,
            &mut cancel,
            move || async move { Ok::<_, NativeError>(read()) },
            move |begun| async move {
                tokio::time::sleep(Duration::from_millis(500)).await;
                Ok::<_, NativeError>((begun, read()))
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(driver.calls, 0, "renewed beside the start");
        assert_eq!((begun, issued), (0, 0));
    }
}
impl LeaseDriver for Active {
    fn times(&self) -> (Instant, Instant) {
        let state = self.live.state();
        (state.until, state.renew_at)
    }
    fn wall_end_ms(&self) -> Option<u64> {
        Some(self.live.state().lease.expires_at_ms)
    }
    fn transient(&self, error: &NativeError) -> bool {
        self.live.io.transient(error)
    }
    async fn renew(&mut self) -> Result<(), NativeError> {
        Active::renew(self).await
    }
}
async fn wait<T>(
    driver: &mut impl LeaseDriver,
    cancel: &mut watch::Receiver<bool>,
    future: impl std::future::Future<Output = Result<T, NativeError>>,
) -> Result<T, NativeError> {
    tokio::pin!(future);
    let mut retry_at = Instant::now();
    let mut look = Instant::now();
    loop {
        if super::super::stop_capture::requested(cancel) {
            return Err(failure(409, "shared_execution_closed"));
        }
        let (until, wake) = driver.times();
        let wall_end_ms = driver.wall_end_ms();
        tokio::select! {biased;
            result = &mut future => return result,
            _ = cancel.changed() => return Err(failure(409, "shared_execution_closed")),
            _ = tokio::time::sleep_until(until.into()) => return Err(lapsed(wall_end_ms)),
            // The wall clock counts a sleep of the computer (`io::wall_look`).
            _ = tokio::time::sleep_until(look.into()), if wall_end_ms.is_some() => {
                if let Some(end) = wall_end_ms {
                    io::wall_look(&mut look, until, end)?;
                }
                continue;
            }
            _ = tokio::time::sleep_until(wake.max(retry_at).into()) => {}
        }
        // Renewal IO can take most of a lease. Continue polling the SAME
        // provider future while credentials refresh or a reply is retried.
        let renewed = tokio::select! {biased;
            result = &mut future => return result,
            _ = cancel.changed() => return Err(failure(409, "shared_execution_closed")),
            _ = tokio::time::sleep_until(until.into()) => return Err(lapsed(wall_end_ms)),
            result = driver.renew() => result,
        };
        if let Err(error) = renewed {
            if !driver.transient(&error) {
                return Err(error);
            }
            // With what each clock leaves of the lease: the end counted from
            // its request (`until`) and its end on the wall clock.
            tracing::info!(
                code = %error.code,
                said = ?error.said(),
                counted_left_ms = until.saturating_duration_since(Instant::now()).as_millis() as u64,
                wall_left_ms = ?wall_end_ms.and_then(io::wall_left_ms),
                "Claude continues reading during transient renewal failure"
            );
            retry_at = Instant::now() + Duration::from_millis(500);
        }
    }
}
async fn unrenewed<T>(
    driver: &mut impl LeaseDriver,
    cancel: &mut watch::Receiver<bool>,
    future: impl std::future::Future<Output = Result<T, NativeError>>,
) -> Result<T, NativeError> {
    if super::super::stop_capture::requested(cancel) {
        return Err(failure(409, "shared_execution_closed"));
    }
    let (until, _) = driver.times();
    let wall_end_ms = driver.wall_end_ms();
    tokio::select! {biased;
        result = future => result,
        _ = cancel.changed() => Err(failure(409, "shared_execution_closed")),
        _ = tokio::time::sleep_until(until.into()) => Err(lapsed(wall_end_ms)),
    }
}
async fn renew_if_due(
    driver: &mut impl LeaseDriver,
    cancel: &mut watch::Receiver<bool>,
    due: impl Fn(Instant, Instant) -> Instant,
) -> Result<(), NativeError> {
    loop {
        if super::super::stop_capture::requested(cancel) {
            return Err(failure(409, "shared_execution_closed"));
        }
        let (until, renew_at) = driver.times();
        if Instant::now() < due(renew_at, until) {
            return Ok(());
        }
        let wall_end_ms = driver.wall_end_ms();
        let renewed = tokio::select! {biased;
            _ = cancel.changed() => return Err(failure(409, "shared_execution_closed")),
            _ = tokio::time::sleep_until(until.into()) => return Err(lapsed(wall_end_ms)),
            result = driver.renew() => result,
        };
        match renewed {
            Ok(()) => return Ok(()),
            Err(error) if driver.transient(&error) => {
                tracing::info!(
                    code = %error.code,
                    said = ?error.said(),
                    "The renewal before a turn's start got no answer; asking again"
                );
                tokio::select! {biased;
                    _ = cancel.changed() => return Err(failure(409, "shared_execution_closed")),
                    _ = tokio::time::sleep_until(until.into()) => return Err(lapsed(wall_end_ms)),
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                }
            }
            Err(error) => return Err(error),
        }
    }
}
async fn intake_unrenewed<T>(
    driver: &mut impl LeaseDriver,
    cancel: &mut watch::Receiver<bool>,
    commit: impl std::future::Future<Output = Result<T, NativeError>>,
) -> Result<T, NativeError> {
    renew_if_due(driver, cancel, |renew_at, _| renew_at).await?;
    unrenewed(driver, cancel, commit).await
}
async fn start_unrenewed<B, T, BF, SF>(
    driver: &mut impl LeaseDriver,
    cancel: &mut watch::Receiver<bool>,
    begin: impl FnOnce() -> BF,
    start: impl FnOnce(B) -> SF,
) -> Result<Result<T, NativeError>, NativeError>
where
    BF: std::future::Future<Output = Result<B, NativeError>>,
    SF: std::future::Future<Output = Result<T, NativeError>>,
{
    renew_if_due(driver, cancel, io::start_renewal_moment)
        .await
        .inspect_err(|error| io::ended_before_its_turn("renew", error))?;
    let begun = begin()
        .await
        .inspect_err(|error| io::ended_before_its_turn("begin", error))?;
    Ok(unrenewed(driver, cancel, start(begun)).await)
}
/// The lease ended before it was renewed, at the end this computer holds
/// (`io::lease_end`). What the wall clock leaves of it says which clock ended
/// it: nothing, when that clock ended it too; more, when the end counted from
/// the request came first. After a sleep the store says the other case
/// itself (`An activity lease has ended on the wall clock`).
fn lapsed(wall_end_ms: Option<u64>) -> NativeError {
    tracing::warn!(
        wall_left_ms = ?wall_end_ms.and_then(io::wall_left_ms),
        "A Claude turn's lease ended before it was renewed"
    );
    failure(409, "shared_execution_expired")
}
