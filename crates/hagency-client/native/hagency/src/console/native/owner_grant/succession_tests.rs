/// Server side of the successor route for the native grant fixture:
/// `GET grants/{id}` and `POST grants/{id}/successors`. Recovery of a
/// successor command shares `allocation-commands/{id}/recover`.
fn succession_fixture_reply(
    path: &str,
    body: &serde_json::Value,
    state: &PublicationFixture,
) -> Option<serde_json::Value> {
    let mut s = state.lock().unwrap();
    let rest = path.trim_start_matches("/hagency/api/v1/management/grants/");
    let succeeded = |s: &PublicationFixtureState, id: &str| {
        s.commands.values().any(|c| {
            c["receipt"]["succession"]["predecessorGrantId"] == json!(id)
                && c["receipt"]["succession"]["kind"] == json!("amendment")
        })
    };
    if let Some(predecessor) = rest.strip_suffix("/successors") {
        s.successor_posts += 1;
        if let Some(code) = s.successor_reject {
            return Some(json!({"code": code}));
        }
        assert_eq!(body["receipt"]["succession"]["predecessorGrantId"], json!(predecessor));
        assert!(!succeeded(&s, predecessor), "one successor per grant");
        let id = body["commandId"].as_str().unwrap();
        s.commands.insert(id.into(), body.clone());
        if std::mem::take(&mut s.lose_reply) {
            return None;
        }
        return Some(
            json!({"grant":publication_fixture_view(&body["receipt"], false),"observedAtMs":now_ms().unwrap()}),
        );
    }
    let receipt = s
        .commands
        .values()
        .find(|c| c["receipt"]["grantId"] == json!(rest))?
        .get("receipt")?
        .clone();
    let mut view = publication_fixture_view(&receipt, false);
    if succeeded(&s, rest) {
        view["state"] = json!("superseded");
        view["revision"] = json!(2);
    }
    Some(json!({"grant": view, "observedAtMs": now_ms().unwrap()}))
}
impl Fixture {
    /// A v2 root grant recorded and published on a server that accepts successors.
    async fn published_root(&mut self) -> String {
        {
            let mut s = self.publications.lock().unwrap();
            s.admission_receipts = true;
            s.succession = true;
        }
        let id = self.recorded().await;
        let review = self.publication_review(&id).await;
        let p = self
            .service
            .publication_apply(&self.registry, id.clone(), Some(review))
            .await
            .unwrap();
        assert_eq!(p.state, OwnerGrantPublicationState::ServerObserved);
        id
    }
    fn amendment_choices(tokens: u64, managers: &[&str]) -> OwnerGrantChoices {
        OwnerGrantChoices { renewal_mode: None, per_request_tokens: None,
            calendar: None,
            allocated_tokens: tokens,
            eligible_managers: managers.iter().map(|m| m.to_string()).collect(),
            ..Self::choices()
        }
    }
    async fn amend(&self, tokens: u64) -> Result<OwnerGrantReview, NativeError> {
        self.service
            .prepare_successor(
                &self.registry,
                self.enrollment().await,
                "fixture_contribution".into(),
                OwnerGrantSuccessionKind::Amendment,
                Self::amendment_choices(tokens, &["@manager:test"]),
            )
            .await
    }
    async fn remaining_now(&self) -> Option<u64> {
        let cookie = self.service.cookie().await.unwrap();
        let io = self.service.io(&cookie, Permission::ReadResources).await.unwrap();
        self.registry
            .resource(&io.profile, self.resource.clone())
            .await
            .unwrap()
            .budget
            .remaining_tokens
            .map(u64::from)
    }
}

#[tokio::test]
async fn native_amendment_is_reviewed_published_and_flipped_on_acceptance() {
    let mut f = Fixture::new().await;
    let root = f.published_root().await;
    assert_eq!(f.remaining_now().await, Some(300));
    let form = f
        .service
        .succession_form(&f.registry, "fixture_contribution".into(), OwnerGrantSuccessionKind::Amendment)
        .await
        .unwrap();
    assert_eq!(form.kind, OwnerGrantSuccessionKind::Amendment);
    assert_eq!(form.predecessor.intent_id, root);
    assert_eq!(form.predecessor.allocated_tokens, 700);
    assert_eq!((form.floor.children, form.floor.retained_tokens), (0, 0));
    // The predecessor's 700 is replaced, not added: up to the whole 1000.
    assert_eq!(form.context.remaining_tokens, Some(1000));
    assert_eq!(form.period_key, form.predecessor.period_key);
    // A removed applicant is refused natively before any intent exists.
    let error = f
        .service
        .prepare_successor(
            &f.registry,
            f.enrollment().await,
            "fixture_contribution".into(),
            OwnerGrantSuccessionKind::Amendment,
            Fixture::amendment_choices(500, &["@other:test"]),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, "owner_grant_manager_removed");
    let review = f.amend(500).await.unwrap();
    assert!(review.capacity_available());
    let summary = review.summary();
    let link = summary.succession.clone().unwrap();
    assert_eq!(link.kind, OwnerGrantSuccessionKind::Amendment);
    assert_eq!(link.predecessor_allocated_tokens, 700);
    let id = summary.intent_id.clone();
    let progress = f.service.confirm(&f.registry, review).await.unwrap();
    assert!(matches!(progress.state, OwnerGrantState::Recorded));
    assert_eq!(progress.succession_state, Some(OwnerGrantSuccessionState::Pending));
    let serialized = serde_json::to_value(&progress).unwrap();
    assert_eq!(serialized["successionState"], "pending");
    assert_eq!(serialized["summary"]["succession"]["kind"], "amendment");
    assert_eq!(serialized["summary"]["grantId"], json!(summary.grant_id));
    // Pending: the root still counts, as the larger of the two holds.
    assert_eq!(f.remaining_now().await, Some(300));
    // A second successor waits for this one.
    assert_eq!(f.amend(600).await.err().unwrap().code, "owner_grant_succession_pending");
    let review = f.publication_review(&id).await;
    assert_eq!(review.publication.expected_predecessor_revision, Some(1));
    let p = f
        .service
        .publication_apply(&f.registry, id.clone(), Some(review))
        .await
        .unwrap();
    assert_eq!(p.state, OwnerGrantPublicationState::ServerObserved);
    assert_eq!(f.publications.lock().unwrap().successor_posts, 1);
    let recovered = f.service.recover(&f.registry, id.clone()).await.unwrap();
    assert_eq!(recovered.succession_state, Some(OwnerGrantSuccessionState::Effective));
    assert_eq!(f.remaining_now().await, Some(500));
    let command = f
        .publications
        .lock()
        .unwrap()
        .commands
        .values()
        .find(|c| c["receipt"]["version"] == json!(3))
        .cloned()
        .unwrap();
    assert_eq!(command["expectedPredecessorRevision"], json!(1));
    assert_eq!(command["receipt"]["allocatedTokens"], json!(500));
    // The amendment is now the head; the next one names it.
    let form = f
        .service
        .succession_form(&f.registry, "fixture_contribution".into(), OwnerGrantSuccessionKind::Amendment)
        .await
        .unwrap();
    assert_eq!(form.predecessor.intent_id, id);
    f.stop().await;
}

#[tokio::test]
async fn native_successor_journal_follows_an_admission_whose_revisions_moved() {
    let mut f = Fixture::new().await;
    f.published_root().await;
    // A reviewed amendment is a well-formed successor of the recorded root.
    let successor = f.amend(500).await.unwrap().original.clone();
    let moved = |request: Option<&str>| {
        let mut round = serde_json::to_value(successor.admission.as_ref().unwrap()).unwrap();
        round["requestRevision"] = json!(3);
        round["contributionRevision"] = json!(3);
        if let Some(request) = request {
            round["requestId"] = json!(request);
        }
        let mut next = successor.clone();
        next.admission = Some(serde_json::from_value(round).unwrap());
        next
    };
    let mut h = f.history().await;
    let at = h
        .data
        .records
        .iter()
        .position(|r| r.original.intent_id == successor.intent_id)
        .unwrap();
    h.data.records.remove(at);
    // Another request is another admission: not this chain.
    assert_eq!(
        h.insert_successor(moved(Some("another_request"))).err().unwrap().code,
        "owner_grant_history_unavailable"
    );
    // A pool published before the administrator's decision has its root
    // journaled at the first revisions; the decision moves both. The request
    // is the same, so the chain continues.
    h.insert_successor(moved(None)).unwrap();
    assert_eq!(h.data.records.len(), at + 1);
    f.stop().await;
}

#[test]
fn admission_identity_is_the_request_not_its_revisions() {
    let round = |request: &str, revision: u64| {
        serde_json::from_value::<admission::AdmissionRound>(json!({
            "requestId": request, "requestRevision": revision, "contributionRevision": revision
        }))
        .ok()
    };
    use admission::AdmissionRound as Round;
    assert!(Round::same_request(&round("r", 1), &round("r", 3)));
    assert!(!Round::same_request(&round("r", 1), &round("other", 1)));
    assert!(Round::same_request(&None, &None));
    assert!(!Round::same_request(&round("r", 1), &None));
    assert!(!Round::same_request(&None, &round("r", 1)));
}

#[tokio::test]
async fn native_successor_rejection_and_lost_reply_settle_from_the_server() {
    let mut f = Fixture::new().await;
    f.published_root().await;
    let review = f.amend(500).await.unwrap();
    let id = review.summary().intent_id;
    f.service.confirm(&f.registry, review).await.unwrap();
    f.publications.lock().unwrap().successor_reject = Some("grant_successor_below_reserved");
    let review = f.publication_review(&id).await;
    let p = f
        .service
        .publication_apply(&f.registry, id.clone(), Some(review))
        .await
        .unwrap();
    assert_eq!(p.state, OwnerGrantPublicationState::Rejected);
    let recovered = f.service.recover(&f.registry, id.clone()).await.unwrap();
    assert_eq!(recovered.succession_state, Some(OwnerGrantSuccessionState::Rejected));
    assert_eq!(f.remaining_now().await, Some(300));
    // The slot is free again; this time the reply is lost.
    f.publications.lock().unwrap().successor_reject = None;
    let review = f.amend(600).await.unwrap();
    let next = review.summary().intent_id;
    f.service.confirm(&f.registry, review).await.unwrap();
    let review = f.publication_review(&next).await;
    f.publications.lock().unwrap().lose_reply = true;
    let p = f
        .service
        .publication_apply(&f.registry, next.clone(), Some(review))
        .await
        .unwrap();
    assert_eq!(p.state, OwnerGrantPublicationState::OutcomeUnknown);
    let pending = f.service.recover(&f.registry, next.clone()).await.unwrap();
    assert_eq!(pending.succession_state, Some(OwnerGrantSuccessionState::Pending));
    let observed = f
        .service
        .publication_observe(&f.registry, next.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(observed.state, OwnerGrantPublicationState::ServerObserved);
    let effective = f.service.recover(&f.registry, next).await.unwrap();
    assert_eq!(effective.succession_state, Some(OwnerGrantSuccessionState::Effective));
    assert_eq!(f.remaining_now().await, Some(400));
    f.stop().await;
}

#[tokio::test]
async fn native_succession_needs_the_server_feature_and_a_published_head() {
    let mut f = Fixture::new().await;
    f.publications.lock().unwrap().admission_receipts = true;
    let id = f.recorded().await;
    let kind = OwnerGrantSuccessionKind::Amendment;
    let code = |r: Result<OwnerGrantSuccessionForm, NativeError>| r.err().unwrap().code;
    assert_eq!(
        code(f.service.succession_form(&f.registry, "fixture_contribution".into(), kind).await),
        "management_grant_succession_required"
    );
    f.publications.lock().unwrap().succession = true;
    // Recorded locally but never published: nothing to succeed yet.
    assert_eq!(
        code(f.service.succession_form(&f.registry, "fixture_contribution".into(), kind).await),
        "owner_grant_predecessor_required"
    );
    let review = f.publication_review(&id).await;
    f.service
        .publication_apply(&f.registry, id, Some(review))
        .await
        .unwrap();
    assert!(f
        .service
        .succession_form(&f.registry, "fixture_contribution".into(), kind)
        .await
        .is_ok());
    f.stop().await;
}

#[tokio::test]
async fn native_history_ignores_a_cancelled_renewal_for_next_months_regrant() {
    let mut f = Fixture::new().await;
    f.publications.lock().unwrap().admission_receipts = true;
    f.recorded().await;
    let mut history = f.history().await;
    // The root covered January. Its February renewal was recorded, then
    // revoked before it started; native closure cancelled it, so
    // `void_successors` lists it. These rules read originals and states only.
    let jan = Period { key: "2000-01".into(), start_ms: 946_684_800_000, end_ms: 949_363_200_000 };
    let feb = Period { key: "2000-02".into(), start_ms: 949_363_200_000, end_ms: 951_868_800_000 };
    let record = &mut history.data.records[0];
    record.original.period = jan;
    record.original_digest = digest(&record.original).unwrap();
    let root = record.original.clone();
    let february = |id: &str| Original {
        intent_id: format!("{id}_intent"),
        selection: Selection {
            command_id: format!("{id}_command"),
            grant_id: format!("{id}_grant"),
            ..root.selection.clone()
        },
        period: feb.clone(),
        ..root.clone()
    };
    history
        .insert_successor(Original {
            receipt_version: 3,
            succession: Some(OriginalSuccession {
                kind: OwnerGrantSuccessionKind::Renewal,
                predecessor_intent_id: root.intent_id.clone(),
                predecessor_grant_id: root.selection.grant_id.clone(),
                predecessor_receipt_digest: "0".repeat(64),
                predecessor_grant_revision: 1,
                predecessor_allocated_tokens: root.selection.allocated_tokens,
                reviewed_children: 0,
                reviewed_floor_tokens: 0,
            }),
            ..february("renewal")
        })
        .unwrap();
    history.data.records[1].state = State::Recorded;
    let contribution = root.binding.contribution_id.clone();
    let admission = root.admission.clone().unwrap().request_id;
    let void = ["renewal_grant".to_string()];
    let code = |r: Result<(), NativeError>| r.err().unwrap().code;
    assert!(!history.admission_month_ended(&contribution, &admission, feb.start_ms, &[]));
    assert!(history.admission_month_ended(&contribution, &admission, feb.start_ms, &void));
    let prior = [root.selection.grant_id.clone(), "renewal_grant".into()];
    assert_eq!(
        code(history.insert_after(february("next"), &prior, true, &[])),
        "owner_grant_original_intent_required"
    );
    history.insert_after(february("next"), &prior, true, &void).unwrap();
    // Once recorded, February's grant is the month's one grant on this admission.
    history.data.records[2].state = State::Recorded;
    assert!(!history.admission_month_ended(&contribution, &admission, feb.start_ms + 1, &void));
    let prior = [root.selection.grant_id.clone(), "renewal_grant".into(), "next_grant".into()];
    assert_eq!(
        code(history.insert_after(february("twice"), &prior, true, &void)),
        "owner_grant_original_intent_required"
    );
    f.stop().await;
}

#[cfg(all(target_os = "macos", feature = "resource-adoption"))]
fn run_octos_access_subprocess<F, Fut>(
    child_env: &str,
    test_name: &str,
    sentinel: &str,
    body: F,
) where
    F: FnOnce(PathBuf) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    if std::env::var_os(child_env).is_none() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap().join("octos");
        std::fs::create_dir_all(home.join("profiles")).unwrap();
        let module = module_path!()
            .strip_prefix("hagency::")
            .unwrap_or(module_path!());
        let test = format!("{module}::{test_name}");
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(test)
            .arg("--nocapture")
            .arg("--test-threads=1")
            .env(child_env, "1")
            .env("OCTOS_HOME", &home)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && stdout.contains(sentinel),
            "{}\n{}",
            stdout,
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let home = PathBuf::from(std::env::var_os("OCTOS_HOME").unwrap())
        .canonicalize()
        .unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(body(home));
    println!("{sentinel}");
}

#[cfg(all(target_os = "macos", feature = "resource-adoption"))]
async fn octos_access_fixture(home: PathBuf) -> (Fixture, OwnerGrantAccess) {
    write_octos_profile(&home, "http://127.0.0.1:9/v1", &["test-model"]);
    let mut f = Fixture::new_octos(home).await;
    let console = &f.owner.0.host.console;
    let device = console.authorized_device().await.unwrap();
    let root = console.0.server_login.state_directory().unwrap();
    // Isolate from any real coding-agent CLI auto-discovered under the host HOME.
    crate::console::owner_provider::record_disconnected(
        &root,
        device.origin(),
        device.issuer(),
        device.subject(),
        device.owner_mxid(),
    );
    for kind in [
        hagency_agent_local::runtime::Kind::Claude,
        hagency_agent_local::runtime::Kind::Antigravity,
    ] {
        crate::console::owner_provider::external::record_disconnection(
            &root,
            device.origin(),
            device.issuer(),
            device.subject(),
            device.owner_mxid(),
            kind,
        )
        .unwrap();
    }
    crate::console::owner_provider::external::record_connection(
        &root,
        device.origin(),
        device.issuer(),
        device.subject(),
        device.owner_mxid(),
        hagency_agent_local::runtime::Kind::Octos,
    )
    .unwrap();
    f.service.manager.retire();
    let mut p = package(9, true);
    p.permissions.extend([
        Permission::ReadProviders,
        Permission::ConnectProviders,
        Permission::PublishGrants,
        Permission::ReadIntents,
    ]);
    f.service = OwnerGrantIntents::new(f.owner.management(p).await.unwrap());
    let access = OwnerGrantIntents::new(f.service.manager.clone())
        .bind_registry(f.registry.clone())
        .await
        .unwrap();
    (f, access)
}

#[cfg(all(target_os = "macos", feature = "resource-adoption"))]
async fn publish_octos_root(access: &OwnerGrantAccess, choices: OwnerGrantChoices) -> String {
    let review = access
        .prepare("fixture_contribution".into(), choices)
        .await
        .unwrap();
    assert!(review.native_window.is_some());
    let id = review.summary().intent_id;
    let progress = access.confirm(review).await.unwrap();
    assert!(matches!(progress.state, OwnerGrantState::Recorded));
    let pub_review = match access.review_publication(id.clone()).await.unwrap() {
        OwnerGrantPublicationResult::Review(review) => *review,
        OwnerGrantPublicationResult::Progress(_) => {
            panic!("expected an explicit root publication review")
        }
    };
    let pub_progress = access.confirm_publication(pub_review).await.unwrap();
    assert_eq!(
        pub_progress.state,
        OwnerGrantPublicationState::ServerObserved
    );
    id
}

#[cfg(all(target_os = "macos", feature = "resource-adoption"))]
#[test]
fn native_access_successor_confirms_through_native_window_after_display_proof_expires() {
    run_octos_access_subprocess(
        "HAGENCY_OWNER_GRANT_SUCCESSION_WINDOW_CHILD",
        "native_access_successor_confirms_through_native_window_after_display_proof_expires",
        "OWNER_GRANT_SUCCESSION_WINDOW_COMPLETE",
        |home| async move {
            let (f, access) = octos_access_fixture(home).await;
            {
                let mut s = f.publications.lock().unwrap();
                s.admission_receipts = true;
                s.succession = true;
            }
            publish_octos_root(&access, Fixture::choices()).await;
            assert_eq!(f.remaining_now().await, Some(300));

            let mut review = access
                .prepare_successor(
                    "fixture_contribution".into(),
                    OwnerGrantSuccessionKind::Amendment,
                    Fixture::amendment_choices(500, &["@manager:test"]),
                )
                .await
                .unwrap();
            assert!(review.native_window.is_some());
            assert!(review.capacity_available());
            let id = review.summary().intent_id;

            // Expire only the initial display proof while the native review
            // window and owner session remain valid.
            let display_proof_live = Arc::new(AtomicBool::new(true));
            let gate = display_proof_live.clone();
            review.consent = review
                .consent
                .with_native_confirmation_gate(move || gate.load(Ordering::Acquire))
                .unwrap();
            display_proof_live.store(false, Ordering::Release);
            assert!(review.consent.binding().is_err());
            assert!(!review.expired());

            let progress = access.confirm(review).await.unwrap();
            assert!(matches!(progress.state, OwnerGrantState::Recorded));
            assert_eq!(
                progress.succession_state,
                Some(OwnerGrantSuccessionState::Pending)
            );

            let pub_review = match access.review_publication(id.clone()).await.unwrap() {
                OwnerGrantPublicationResult::Review(review) => *review,
                OwnerGrantPublicationResult::Progress(_) => {
                    panic!("expected an explicit successor publication review")
                }
            };
            let pub_progress = access.confirm_publication(pub_review).await.unwrap();
            assert_eq!(
                pub_progress.state,
                OwnerGrantPublicationState::ServerObserved
            );
            assert_eq!(f.publications.lock().unwrap().successor_posts, 1);

            let recovered = access.recover(id).await.unwrap();
            assert_eq!(
                recovered.succession_state,
                Some(OwnerGrantSuccessionState::Effective)
            );
            assert_eq!(f.remaining_now().await, Some(500));
            f.stop().await;
        },
    );
}

#[cfg(all(target_os = "macos", feature = "resource-adoption"))]
#[test]
fn native_access_successor_window_rejects_drifted_terms_and_mismatched_original_facts() {
    run_octos_access_subprocess(
        "HAGENCY_OWNER_GRANT_SUCCESSION_DRIFT_CHILD",
        "native_access_successor_window_rejects_drifted_terms_and_mismatched_original_facts",
        "OWNER_GRANT_SUCCESSION_DRIFT_COMPLETE",
        |home| async move {
            let (f, access) = octos_access_fixture(home).await;
            {
                let mut s = f.publications.lock().unwrap();
                s.admission_receipts = true;
                s.succession = true;
            }
            publish_octos_root(&access, Fixture::choices()).await;

            let review = access
                .prepare_successor(
                    "fixture_contribution".into(),
                    OwnerGrantSuccessionKind::Amendment,
                    Fixture::amendment_choices(500, &["@manager:test"]),
                )
                .await
                .unwrap();
            assert!(review.native_window.is_some());
            let id = review.summary().intent_id;
            let displayed_original = review.original.clone();
            let grant_path = f.history().await.path;
            let journal_before = std::fs::read(&grant_path).unwrap();

            // Drift the same admission's revisions before confirmation so the
            // native window re-observation returns different admission terms.
            {
                let mut reply = f.admission.lock().unwrap();
                reply["admission"]["contribution"]["revision"] = json!(3);
                reply["admission"]["request"]["revision"] = json!(3);
            }
            let error = access.confirm(review).await.err().unwrap();
            assert_eq!(error.status, 409);
            assert_eq!(error.code, "owner_grant_review_changed");
            assert_eq!(std::fs::read(&grant_path).unwrap(), journal_before);
            assert_eq!(f.count("owner_capacity_grants"), 1);
            assert_eq!(f.publications.lock().unwrap().successor_posts, 0);
            assert!(matches!(
                access.recover(id.clone()).await.unwrap().state,
                OwnerGrantState::ReviewRequired
            ));

            // Directly exercise the facts.original != original guard inside
            // review_existing_successor.
            let proof = f
                .service
                .verified_enrollment(&f.registry, "fixture_contribution".into())
                .await
                .unwrap();
            let mut facts = {
                let cookie = f.service.cookie().await.unwrap();
                let io = f
                    .service
                    .io(&cookie, Permission::ConsentGrants)
                    .await
                    .unwrap();
                f.service
                    .root_review_facts(&io, displayed_original)
                    .await
                    .unwrap()
            };
            facts.original.selection.allocated_tokens += 1;
            let error = f
                .service
                .review_existing_with(&f.registry, proof, id, Some(facts))
                .await
                .err()
                .unwrap();
            assert_eq!(error.status, 409);
            assert_eq!(error.code, "owner_grant_review_changed");
            assert_eq!(std::fs::read(&grant_path).unwrap(), journal_before);
            assert_eq!(f.count("owner_capacity_grants"), 1);
            assert_eq!(f.publications.lock().unwrap().successor_posts, 0);
            f.stop().await;
        },
    );
}

struct PostDiscoveryScopeSwitchSource {
    source: Source,
    owner: Arc<std::sync::Mutex<Option<NativeOwner>>>,
    publications: PublicationFixture,
    target_contribution_reads: Arc<std::sync::atomic::AtomicUsize>,
    post_discovery_calls: Arc<std::sync::atomic::AtomicUsize>,
    switched: Arc<AtomicBool>,
}
impl MatrixTokenSource for PostDiscoveryScopeSwitchSource {
    fn access_token(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<MatrixAccessToken, NativeError>> + Send + '_>,
    > {
        Box::pin(async {
            let target = self.target_contribution_reads.load(Ordering::Acquire);
            let reads = self.publications.lock().unwrap().contribution_reads;
            if reads >= target {
                // After check_grant_admission reads the contribution:
                //   call 0: AllocationTransport::check_scope
                //   call 1: observe_grant_admission io.check()
                //   call 2: check_grant_admission final io.check()
                //   call 3: prepare_successor_scoped self.io(&cookie, ...) -> NativeIo::open
                //           authorized_device_for_cookie check_matrix_source
                //   call 4: NativeIo::open final io.check() on the fresh io
                // Switching only the session's DeviceIdentity on call 3 while
                // keeping owner.0.cookie identical lets NativeIo::open succeed
                // cleanly, so the rejection must come from succession.rs:265-268
                // (`fresh.context != io.context || DeviceIdentity != io.device`)
                // rather than the earlier cookie check in management.rs:599.
                let call = self.post_discovery_calls.fetch_add(1, Ordering::AcqRel);
                if call == 3 {
                    let owner = self.owner.lock().unwrap().clone().unwrap();
                    owner
                        .0
                        .host
                        .console
                        .0
                        .server_login
                        .switch_session_device_for_test("device-2", 2)
                        .await;
                    self.switched.store(true, Ordering::Release);
                }
            }
            self.source.access_token().await
        })
    }
}

#[tokio::test]
async fn prepare_successor_scoped_rejects_session_or_device_switch_after_discovery() {
    let mut f = Fixture::new().await;
    f.published_root().await;
    let owner_slot = Arc::new(std::sync::Mutex::new(None));
    let target_reads = Arc::new(std::sync::atomic::AtomicUsize::new(usize::MAX));
    let post_discovery_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let switched = Arc::new(AtomicBool::new(false));
    let source = Arc::new(PostDiscoveryScopeSwitchSource {
        source: Source(f.source.clone()),
        owner: owner_slot.clone(),
        publications: f.publications.clone(),
        target_contribution_reads: target_reads.clone(),
        post_discovery_calls: post_discovery_calls.clone(),
        switched: switched.clone(),
    });
    let mut f = f.restart_with_token_source(source).await;
    f.enable_publication().await;

    let enrollment = f.enrollment().await;
    let grant_path = f.history().await.path;
    let journal_before = std::fs::read(&grant_path).unwrap();
    let cookie_before = f.owner.0.cookie.lock().await.clone();
    let (next_reads, device_posts_before) = {
        let s = f.publications.lock().unwrap();
        (s.contribution_reads + 1, s.device_posts)
    };
    *owner_slot.lock().unwrap() = Some(f.owner.clone());
    target_reads.store(next_reads, Ordering::Release);

    let error = f
        .service
        .prepare_successor(
            &f.registry,
            enrollment,
            "fixture_contribution".into(),
            OwnerGrantSuccessionKind::Amendment,
            Fixture::amendment_choices(500, &["@manager:test"]),
        )
        .await
        .err()
        .unwrap();
    target_reads.store(usize::MAX, Ordering::Release);
    *owner_slot.lock().unwrap() = None;

    assert!(
        switched.load(Ordering::Acquire),
        "device switch must trigger inside post-discovery NativeIo::open"
    );
    assert_eq!(post_discovery_calls.load(Ordering::Acquire), 5);
    assert_eq!(f.owner.0.cookie.lock().await.as_str(), cookie_before.as_str());
    assert_eq!(
        f.publications.lock().unwrap().device_posts,
        device_posts_before
    );
    assert_eq!(error.status, 401);
    assert_eq!(error.code, "management_scope_changed");
    let device = f.owner.0.host.console.authorized_device().await.unwrap();
    assert_eq!(device.device_id(), "device-2");
    assert_eq!(device.generation(), 2);
    assert_eq!(std::fs::read(&grant_path).unwrap(), journal_before);
    assert_eq!(f.count("owner_capacity_grants"), 1);
    f.stop().await;
}
