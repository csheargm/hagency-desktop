#[tokio::test]
async fn calendar_owner_abandoned_manual_amendment_expires_without_authorizing_changed_terms() {
    use hagency_core::recurring_quota::{Cadence, Calendar};
    let mut f = Fixture::new().await;
    f.enable_publication().await;
    {
        let mut s = f.publications.lock().unwrap();
        s.admission_receipts = true;
        s.succession = true;
        s.calendar = true;
    }
    let calendar = Calendar {
        cadence: Cadence::Daily,
        time_zone: "America/Los_Angeles".into(),
    };
    let period = calendar.period_at(now_ms().unwrap()).unwrap();
    let choices = OwnerGrantChoices { renewal_mode: None, per_request_tokens: None,
        calendar: Some(calendar.clone()),
        delegation_expires_at_ms: period.end_ms,
        ..Fixture::choices()
    };
    let review = f
        .service
        .prepare(&f.registry, f.enrollment().await, choices.clone())
        .await
        .unwrap();
    let root = review.summary().intent_id;
    f.service.confirm(&f.registry, review).await.unwrap();
    let review = f.publication_review(&root).await;
    f.service
        .publication_apply(&f.registry, root, Some(review))
        .await
        .unwrap();
    let review = f
        .service
        .prepare_successor(
            &f.registry,
            f.enrollment().await,
            "fixture_contribution".into(),
            OwnerGrantSuccessionKind::Amendment,
            OwnerGrantChoices { renewal_mode: None, per_request_tokens: None,
                allocated_tokens: 600,
                ..choices
            },
        )
        .await
        .unwrap();
    let amendment = review.summary().intent_id;
    drop(review);
    let access = OwnerGrantIntents::new(f.service.manager.clone())
        .bind_registry(f.registry.clone())
        .await
        .unwrap();
    // While its period is open, a timer must leave the owner's manual review alone.
    assert_eq!(access.renew_recurring().await.unwrap(), 0);
    let mut h = f.history().await;
    let index = h.index(&amendment).unwrap();
    assert!(matches!(h.data.records[index].state, State::Review));
    // An explicit historical unattempted journal fixture exercises cleanup
    // without rewriting any native grant, receipt or production clock.
    let previous = calendar.period_at(period.start_ms - 1).unwrap();
    h.data.records[index].original.period = Period {
        key: previous.key,
        start_ms: previous.start_ms,
        end_ms: previous.end_ms,
    };
    h.data.records[index]
        .original
        .selection
        .delegation_expires_at_ms = previous.end_ms;
    h.data.records[index].original_digest = digest(&h.data.records[index].original).unwrap();
    h.save().unwrap();
    assert_eq!(access.renew_recurring().await.unwrap(), 0);
    let h = f.history().await;
    assert!(matches!(
        h.data.records[h.index(&amendment).unwrap()].state,
        State::Declined
    ));
    assert_eq!(f.count("owner_capacity_grants"), 1);
    assert_eq!(f.publications.lock().unwrap().successor_posts, 0);
    let cookie = f.service.cookie().await.unwrap();
    let io = f
        .service
        .io(&cookie, Permission::ConsentGrants)
        .await
        .unwrap();
    assert!(
        f.service
            .published_head(&io, &f.registry, "fixture_contribution")
            .await
            .is_ok()
    );
    drop(io);
    f.stop().await;
}

#[tokio::test]
async fn calendar_owner_publication_uses_selected_zone_and_does_not_refill_same_period() {
    use hagency_core::recurring_quota::{Cadence, Calendar};
    let mut f = Fixture::new().await;
    f.enable_publication().await;
    {
        let mut s = f.publications.lock().unwrap();
        s.admission_receipts = true;
        s.succession = true;
        s.calendar = true;
    }
    let calendar = Calendar {
        cadence: Cadence::Daily,
        time_zone: "America/Los_Angeles".into(),
    };
    let period = calendar.period_at(now_ms().unwrap()).unwrap();
    let review = f
        .service
        .prepare(
            &f.registry,
            f.enrollment().await,
            OwnerGrantChoices { renewal_mode: None, per_request_tokens: None,
                calendar: Some(calendar.clone()),
                delegation_expires_at_ms: period.end_ms,
                ..Fixture::choices()
            },
        )
        .await
        .unwrap();
    assert_eq!(review.summary().calendar, Some(calendar.clone()));
    assert_eq!(review.summary().period_key, period.key);
    assert_eq!(review.summary().period_end_ms, period.end_ms);
    let id = review.summary().intent_id;
    let original = review.original.clone();
    let result = f.service.confirm(&f.registry, review).await.unwrap();
    assert!(matches!(result.state, OwnerGrantState::Recorded));
    let access = OwnerGrantIntents::new(f.service.manager.clone())
        .bind_registry(f.registry.clone())
        .await
        .unwrap();
    // Confirming a local hold does not let a background timer publish it.
    assert_eq!(access.renew_recurring().await.unwrap(), 0);
    assert_eq!(f.publications.lock().unwrap().posts, 0);
    let review = f.publication_review(&id).await;
    f.service
        .publication_apply(&f.registry, id.clone(), Some(review))
        .await
        .unwrap();
    for _ in 0..2 {
        assert_eq!(access.renew_recurring().await.unwrap(), 0);
    }
    assert_eq!(f.count("owner_capacity_grants"), 1);
    assert_eq!(f.publications.lock().unwrap().posts, 1);
    let record = f
        .history()
        .await
        .data
        .records
        .into_iter()
        .find(|r| r.original.intent_id == id)
        .unwrap();
    let receipt: NativeGrantReceipt =
        serde_json::from_str(record.receipt.as_ref().unwrap()).unwrap();
    assert_eq!(receipt.version, 4);
    assert_eq!(receipt.calendar, Some(calendar));
    assert_eq!(receipt.period_start_ms, period.start_ms);
    assert!(original.matches_receipt(&receipt));
    f.stop().await;
}

#[tokio::test]
async fn calendar_owner_publication_requires_advertised_server_support() {
    use hagency_core::recurring_quota::{Cadence, Calendar};
    let f = Fixture::new().await;
    f.publications.lock().unwrap().admission_receipts = true;
    let calendar = Calendar {
        cadence: Cadence::Monthly,
        time_zone: "Asia/Shanghai".into(),
    };
    let end = calendar.period_at(now_ms().unwrap()).unwrap().end_ms;
    let error = f
        .service
        .prepare(
            &f.registry,
            f.enrollment().await,
            OwnerGrantChoices { renewal_mode: None, per_request_tokens: None,
                calendar: Some(calendar),
                delegation_expires_at_ms: end,
                ..Fixture::choices()
            },
        )
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, "management_calendar_grants_required");
    assert_eq!(f.count("owner_capacity_grants"), 0);
    assert!(f.history().await.data.records.is_empty());
    f.stop().await;
}

#[tokio::test]
async fn standing_calendar_consent_cannot_change_amount_members_zone_or_legacy_opt_in() {
    use hagency_core::recurring_quota::{Cadence, Calendar};
    let f = Fixture::new().await;
    {
        let mut s = f.publications.lock().unwrap();
        s.admission_receipts = true;
        s.calendar = true;
    }
    let calendar = Calendar {
        cadence: Cadence::Monthly,
        time_zone: "America/Los_Angeles".into(),
    };
    let end = calendar.period_at(now_ms().unwrap()).unwrap().end_ms;
    let review = f
        .service
        .prepare(
            &f.registry,
            f.enrollment().await,
            OwnerGrantChoices { renewal_mode: None, per_request_tokens: None,
                calendar: Some(calendar.clone()),
                delegation_expires_at_ms: end,
                ..Fixture::choices()
            },
        )
        .await
        .unwrap();
    let previous = review.original.clone();
    let mut next = previous.clone();
    let period = calendar.period_at(end).unwrap();
    next.intent_id = "renewal_intent".into();
    next.selection.grant_id = "renewal_grant".into();
    next.selection.command_id = "renewal_command".into();
    next.selection.delegation_expires_at_ms = period.end_ms;
    next.period = Period {
        key: period.key,
        start_ms: period.start_ms,
        end_ms: period.end_ms,
    };
    next.succession = Some(OriginalSuccession {
        kind: OwnerGrantSuccessionKind::Renewal,
        predecessor_intent_id: previous.intent_id.clone(),
        predecessor_grant_id: previous.selection.grant_id.clone(),
        predecessor_receipt_digest: "a".repeat(64),
        predecessor_grant_revision: 1,
        predecessor_allocated_tokens: previous.selection.allocated_tokens,
        reviewed_children: 0,
        reviewed_floor_tokens: 0,
    });
    assert!(super::recurring::inherits(&previous, &next));
    for mutation in 0..6 {
        let mut changed = next.clone();
        match mutation {
            0 => changed.selection.allocated_tokens += 1,
            1 => changed
                .selection
                .eligible_managers
                .push("@other:test".into()),
            2 => changed.selection.calendar.as_mut().unwrap().time_zone = "UTC".into(),
            3 => changed.selection.allow_self_approval = true,
            4 => changed.selection.delegation_expires_at_ms += 1,
            _ => changed.period.start_ms = previous.period.start_ms,
        }
        assert!(!super::recurring::inherits(&previous, &changed));
    }
    let mut legacy = previous.clone();
    legacy.receipt_version = 2;
    legacy.selection.calendar = None;
    assert!(!super::recurring::inherits(&legacy, &next));
    f.stop().await;
}

#[tokio::test]
async fn pool_owner_renewal_policy_is_in_receipt_and_cannot_be_changed_by_replay() {
    use hagency_core::recurring_quota::{Cadence, Calendar, RenewalMode};
    for mode in [RenewalMode::Owner, RenewalMode::Automatic] {
        let mut f = Fixture::new().await;
        f.enable_publication().await;
        { let mut s=f.publications.lock().unwrap();s.admission_receipts=true;s.calendar=true;s.pool_renewal=true;s.succession=true; }
        let calendar=Calendar {cadence:Cadence::Daily,time_zone:"America/Los_Angeles".into()};
        let end=calendar.period_at(now_ms().unwrap()).unwrap().end_ms;
        let review=f.service.prepare(&f.registry,f.enrollment().await,OwnerGrantChoices {
            renewal_mode:Some(mode), per_request_tokens:Some(100),calendar:Some(calendar),delegation_expires_at_ms:end,..Fixture::choices()
        }).await.unwrap();
        let original=review.original.clone();let id=review.summary().intent_id;
        assert_eq!(review.summary().renewal_mode,Some(mode));
        let reads_before_confirm = f.publications.lock().unwrap().session_reads;
        f.service.confirm(&f.registry,review).await.unwrap();
        assert_eq!(f.publications.lock().unwrap().session_reads - reads_before_confirm, 1);
        let review=f.publication_review(&id).await;
        f.service.publication_apply(&f.registry,id.clone(),Some(review)).await.unwrap();
        let h=f.history().await;let record=&h.data.records[h.index(&id).unwrap()];
        let receipt:NativeGrantReceipt=serde_json::from_str(record.receipt.as_ref().unwrap()).unwrap();
        assert_eq!(receipt.version,6);assert_eq!(receipt.renewal_mode,Some(mode));assert!(original.matches_receipt(&receipt));
        let mut altered=receipt.clone();altered.renewal_mode=Some(if mode==RenewalMode::Owner{RenewalMode::Automatic}else{RenewalMode::Owner});
        assert!(!original.matches_receipt(&altered));
        let access=OwnerGrantIntents::new(f.service.manager.clone()).bind_registry(f.registry.clone()).await.unwrap();
        assert_eq!(access.renew_recurring().await.unwrap(),0);
        assert_eq!(f.count("owner_capacity_grants"),1);
        f.stop().await;
    }
}

#[cfg(all(target_os = "macos", feature = "resource-adoption"))]
#[test]
fn recurring_pool_auto_renews_through_native_access_successor_window() {
    run_octos_access_subprocess(
        "HAGENCY_OWNER_GRANT_RECURRING_RENEWAL_CHILD",
        "recurring_pool_auto_renews_through_native_access_successor_window",
        "OWNER_GRANT_RECURRING_RENEWAL_COMPLETE",
        |home| async move {
            use hagency_core::recurring_quota::{Cadence, Calendar};
            let (f, access) = octos_access_fixture(home).await;
            {
                let mut s = f.publications.lock().unwrap();
                s.admission_receipts = true;
                s.succession = true;
                s.calendar = true;
                s.pool_renewal = true;
            }
            let calendar = Calendar {
                cadence: Cadence::Monthly,
                time_zone: "UTC".into(),
            };
            let current = calendar.period_at(now_ms().unwrap()).unwrap();
            let previous = calendar.period_at(current.start_ms - 1).unwrap();
            let root_id = publish_octos_root(
                &access,
                OwnerGrantChoices {
                    renewal_mode: None,
                    per_request_tokens: None,
                    calendar: Some(calendar),
                    delegation_expires_at_ms: current.end_ms,
                    allocated_tokens: 400,
                    ..Fixture::choices()
                },
            )
            .await;
            assert_eq!(access.renew_recurring().await.unwrap(), 0);

            // Place the published V4 root in the immediately preceding UTC
            // month across the journal, native ledger and mock server so
            // renew_recurring_pool exercises prepare_successor + confirm
            // through the native_window path for the current period.
            let mut h = f.history().await;
            let root_index = h.index(&root_id).unwrap();
            let record = &mut h.data.records[root_index];
            let mut receipt: NativeGrantReceipt =
                serde_json::from_str(record.receipt.as_ref().unwrap()).unwrap();
            receipt.period_key = previous.key.clone();
            receipt.period_start_ms = previous.start_ms;
            receipt.period_end_ms = previous.end_ms;
            receipt.delegation_expires_at_ms = previous.end_ms;
            let receipt_json = serde_json::to_string(&receipt).unwrap();
            record.original.period = Period {
                key: previous.key.clone(),
                start_ms: previous.start_ms,
                end_ms: previous.end_ms,
            };
            record.original.selection.delegation_expires_at_ms = previous.end_ms;
            record.original_digest = digest(&record.original).unwrap();
            record.receipt = Some(receipt_json.clone());
            assert!(record.original.matches_receipt(&receipt));
            let root_grant_id = record.original.selection.grant_id.clone();
            let root_command_id = record.original.selection.command_id.clone();
            let root_pub_command_id = record.publication.as_ref().unwrap().command_id.clone();
            h.save().unwrap();
            {
                let db = rusqlite::Connection::open(f.root.path().join("registry/domain.sqlite3"))
                    .unwrap();
                assert_eq!(
                    db.execute(
                        "UPDATE owner_capacity_grants SET receipt = ?1 WHERE id = ?2",
                        rusqlite::params![&receipt_json, &root_grant_id],
                    )
                    .unwrap(),
                    1
                );
                assert_eq!(
                    db.execute(
                        "UPDATE owner_capacity_receipts SET result = ?1 WHERE command_id = ?2",
                        rusqlite::params![&receipt_json, &root_command_id],
                    )
                    .unwrap(),
                    1
                );
            }
            let receipt_value = serde_json::to_value(&receipt).unwrap();
            let receipt_digest = digest(&receipt).unwrap();
            {
                let state_root = f
                    .owner
                    .0
                    .host
                    .console
                    .0
                    .server_login
                    .state_directory()
                    .unwrap();
                let profile = profile_digest(&h.data.identity).unwrap();
                let intents_db = state_root
                    .join("owned-agent-owners")
                    .join(format!("management_{profile}"))
                    .join("server-management.sqlite3");
                let db = rusqlite::Connection::open(intents_db).unwrap();
                let (input_raw, reply_raw): (String, String) = db
                    .query_row(
                        "SELECT input, reply FROM management_intents WHERE command_id = ?1",
                        [&root_pub_command_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .unwrap();
                let mut input_val: serde_json::Value = serde_json::from_str(&input_raw).unwrap();
                input_val["receipt"] = receipt_value.clone();
                let intent_digest = digest(&json!({
                    "operation": hagency_store::management::IntentOperation::PublishGrant,
                    "input": &input_val,
                }))
                .unwrap();
                let mut reply_val: serde_json::Value = serde_json::from_str(&reply_raw).unwrap();
                reply_val["data"]["receipt"] = receipt_value.clone();
                reply_val["data"]["receiptDigest"] = json!(&receipt_digest);
                assert_eq!(
                    db.execute(
                        "UPDATE management_intents SET digest = ?1, input = ?2, reply = ?3 WHERE command_id = ?4",
                        rusqlite::params![
                            &intent_digest,
                            serde_json::to_string(&input_val).unwrap(),
                            serde_json::to_string(&reply_val).unwrap(),
                            &root_pub_command_id,
                        ],
                    )
                    .unwrap(),
                    1
                );
            }
            {
                let mut s = f.publications.lock().unwrap();
                s.commands.get_mut(&root_pub_command_id).unwrap()["receipt"] = receipt_value;
            }

            let offers_before = NATIVE_SUCCESSOR_WINDOW_OFFERS.load(Ordering::Acquire);
            let confirms_before = NATIVE_SUCCESSOR_WINDOW_CONFIRMS.load(Ordering::Acquire);
            assert_eq!(access.renew_recurring().await.unwrap(), 1);
            assert_eq!(
                NATIVE_SUCCESSOR_WINDOW_OFFERS.load(Ordering::Acquire),
                offers_before + 1
            );
            assert_eq!(
                NATIVE_SUCCESSOR_WINDOW_CONFIRMS.load(Ordering::Acquire),
                confirms_before + 1
            );
            assert_eq!(f.count("owner_capacity_grants"), 2);
            assert_eq!(f.publications.lock().unwrap().successor_posts, 1);

            let history = f.history().await;
            assert_eq!(history.data.records.len(), 2);
            let renewal = history
                .data
                .records
                .iter()
                .find(|r| r.original.intent_id != root_id)
                .unwrap();
            assert_eq!(renewal.state, State::Recorded);
            assert!(renewal.publication.as_ref().is_some_and(|p| p.confirmed));
            assert_eq!(renewal.original.receipt_version, 4);
            assert_eq!(renewal.original.period.key, current.key);
            assert_eq!(renewal.original.selection.allocated_tokens, 400);
            let link = renewal.original.succession.as_ref().unwrap();
            assert_eq!(link.kind, OwnerGrantSuccessionKind::Renewal);
            assert_eq!(link.predecessor_intent_id, root_id);

            let recovered = access
                .recover(renewal.original.intent_id.clone())
                .await
                .unwrap();
            assert_eq!(
                recovered.succession_state,
                Some(OwnerGrantSuccessionState::Effective)
            );

            // A second pass in the same period must be a no-op.
            assert_eq!(access.renew_recurring().await.unwrap(), 0);
            assert_eq!(f.count("owner_capacity_grants"), 2);
            assert_eq!(f.publications.lock().unwrap().successor_posts, 1);
            f.stop().await;
        },
    );
}
