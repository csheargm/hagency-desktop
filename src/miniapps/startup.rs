//! A failed built-in script must return to the native recovery page, not a
//! blank app. The script budget remains the framework's. Retrying is a new
//! explicit start; neither this guard nor teardown replays any saved
//! management command.
use super::*;

const STARTUP_FAILED: &str =
    "Hagency could not finish opening. Select Retry to try again. Saved requests are preserved.";

/// Whether the shipped Hagency root installed into `card`. The offline visual
/// review applies the same check, so it cannot pass a bundle the desktop refuses.
pub fn hagency_root_installed(card: &SplashRef) -> bool {
    let Some(card) = card.borrow() else {
        return false;
    };
    // These four sections are unconditional in the shipped root. They need not
    // be direct children: the root groups them in a shell under its alert
    // layer. This checks installation, not geometry: the body can be hidden
    // while Run is applying its source, and readiness/data arrive
    // asynchronously afterward.
    fn mark(id: LiveId, child: WidgetRef, required: &[LiveId; 4], present: &mut [bool; 4]) {
        if child.is_empty() {
            return;
        }
        for (index, expected) in required.iter().enumerate() {
            if id == *expected {
                present[index] = true;
            }
        }
        child.children(&mut |id, child| mark(id, child, required, present));
    }
    let required = [id!(heading), id!(navigation), id!(notice), id!(content)];
    let mut present = [false; 4];
    card.view.children(&mut |id, child| mark(id, child, &required, &mut present));
    present.into_iter().all(|value| value)
}

impl MiniAppsPanel {
    pub(super) fn install_script_source(
        &mut self,
        cx: &mut Cx,
        source: &str,
    ) -> Result<(), String> {
        let card = self.view.splash(cx, ids!(card));
        card.set_text(cx, source);
        if self.package.as_ref().and_then(Package::builtin_id)
            == Some(octosense_app_contract::hagency::APP_ID)
            && !hagency_root_installed(&card)
        {
            // Splash::set_text has no result. A parser/VM budget failure can
            // leave the source retained but install no tree. Revoke its lease,
            // stop timers and discard pending replies before showing controls.
            log!("[HAGENCY] miniapp_startup_failed: required root was not installed");
            self.stop(cx);
            self.view.view(cx, ids!(app_content)).set_visible(cx, false);
            let message = crate::i18n::tr(STARTUP_FAILED).to_owned();
            self.notice(cx, &message);
            self.present_review_controls(cx);
            self.request_confirmation_redraw(cx);
            return Err(message);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "heading := View{}\nnavigation := View{}\nnotice := Label{text: \"Loading\"}\ncontent := View{}";

    struct Directory(PathBuf);
    impl Directory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("rinx-startup-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fixture() -> (Cx, MiniAppsPanel, Directory) {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut panel = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::i18n::install(vm);
            makepad_code_editor::script_mod(vm);
            crate::shared::script_mod(vm);
            vm.bx.captured_errors = Some(Vec::new());
            crate::miniapps::script_mod(vm);
            let value =
                vm.eval(script! {use mod.prelude.widgets.* use mod.widgets.* MiniAppsPanel{}});
            let panel = MiniAppsPanel::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:#?}");
            panel
        });
        let directory = Directory::new();
        panel.package = Some(
            Package::load_builtin(octosense_app_contract::hagency::APP_ID, directory.path())
                .unwrap(),
        );
        panel.open = true;
        panel.showing_hub = false;
        panel.showing_catalog = false;
        (cx, panel, directory)
    }

    fn lease() -> Lease {
        rinx_miniapp_core::SessionAuthority::default().issue(
            InstanceId {
                app: octosense_app_contract::hagency::APP_ID.into(),
                account: "@owner:example.org".into(),
                room: None,
                generation: 1,
            },
            Default::default(),
            Default::default(),
            Instant::now() + Duration::from_secs(60),
        )
    }


    #[test]
    fn system_apps_pack_includes_verified_space_pulse_v2_and_blocks_external_import() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let packed = rinx_system_apps::pack(root).expect("pack system-apps.json");
        assert_eq!(
            packed.apps.len(),
            3,
            "expected article-editor, hagency, and space-pulse"
        );
        let sp = packed
            .apps
            .iter()
            .find(|app| app.manifest.id == crate::system_apps::SPACE_PULSE_ID)
            .expect("space-pulse packed");
        assert_eq!(sp.directory, "space-pulse");
        assert_eq!(sp.manifest.version, "2.0.0");
        assert!(sp.manifest.capabilities.iter().any(|c| c == "clipboard"));
        assert!(crate::system_apps::is_reserved(
            crate::system_apps::SPACE_PULSE_ID
        ));

        // Built-in loader succeeds and produces a verified script package.
        let dir = Directory::new();
        let pkg = Package::load_builtin(crate::system_apps::SPACE_PULSE_ID, dir.path())
            .expect("load built-in space-pulse");
        assert_eq!(pkg.builtin_id(), Some(crate::system_apps::SPACE_PULSE_ID));
        assert!(pkg.script);
        assert!(
            !pkg.source.contains("AgentCraft"),
            "shipped Space Pulse v2 must not contain legacy AgentCraft strings"
        );

        // External import attempting to claim the built-in ID is refused.
        let spoof_dir = dir.path().join("spoof-space-pulse");
        std::fs::create_dir_all(&spoof_dir).unwrap();
        let bundle_src = root.join("apps/space-pulse/bundle");
        std::fs::copy(bundle_src.join("main.splash"), spoof_dir.join("main.splash")).unwrap();
        std::fs::copy(
            bundle_src.join("manifest.json"),
            spoof_dir.join("manifest.json"),
        )
        .unwrap();
        let err = Package::load_in(&spoof_dir, dir.path())
            .err()
            .expect("external import of reserved Space Pulse ID must be refused");
        assert!(
            err.contains("built-in"),
            "external import of reserved Space Pulse ID must be refused, got: {err}"
        );
    }

    #[test]
    fn non_space_pulse_package_is_refused_space_pulse_host_services() {
        let (mut cx, mut panel, _directory) = fixture();
        // fixture() loads Hagency (not Space Pulse)
        assert_eq!(
            panel
                .dispatch_space_pulse_hagency(None)
                .unwrap_err(),
            "space_pulse_builtin_required"
        );
        assert_eq!(
            panel.handle_space_pulse_refresh_rooms(&mut cx).unwrap_err(),
            "space_pulse_builtin_required"
        );
        // Hagency manifest does not declare `clipboard`, so clipboard copy is also refused.
        assert!(
            panel
                .handle_clipboard_copy(&mut cx, serde_json::json!({"text": "hello"}))
                .is_err()
        );
    }

    #[test]
    fn space_pulse_lease_scope_excludes_dms_and_external_packages_stay_isolated() {
        use std::collections::BTreeSet;
        let (mut cx, mut panel, dir) = fixture();

        // 1. DM & Moments exclusion predicate (H2).
        assert!(MiniAppsPanel::space_pulse_room_allowed(true, false, 0, None));
        assert!(MiniAppsPanel::space_pulse_room_allowed(true, false, 0, Some(false)));
        assert!(!MiniAppsPanel::space_pulse_room_allowed(false, false, 0, Some(false)));
        assert!(!MiniAppsPanel::space_pulse_room_allowed(true, true, 0, Some(false)));
        assert!(!MiniAppsPanel::space_pulse_room_allowed(true, false, 1, Some(false)));
        assert!(!MiniAppsPanel::space_pulse_room_allowed(true, false, 0, Some(true)));

        // 2. Lease room allowlist resolution (Opus55 §1.2).
        let joined_non_dm = || -> BTreeSet<String> {
            ["!space:example.org", "!ops:example.org"]
                .into_iter()
                .map(str::to_owned)
                .collect()
        };
        // External non-builtin package with room == None gets an empty allowlist.
        assert!(
            MiniAppsPanel::resolve_allowed_rooms(None, None, joined_non_dm).is_empty(),
            "external package with no bound room must receive empty room allowlist"
        );
        // External non-builtin package with explicit room stays scoped to that room.
        assert_eq!(
            MiniAppsPanel::resolve_allowed_rooms(None, Some("!one:example.org"), joined_non_dm),
            BTreeSet::from(["!one:example.org".to_owned()])
        );
        // Built-in Space Pulse with room == None receives joined non-DM rooms.
        assert_eq!(
            MiniAppsPanel::resolve_allowed_rooms(
                Some(crate::system_apps::SPACE_PULSE_ID),
                None,
                joined_non_dm,
            ),
            BTreeSet::from(["!space:example.org".to_owned(), "!ops:example.org".to_owned()])
        );
        // Built-in Space Pulse bound to a single room stays strictly scoped to that room.
        assert_eq!(
            MiniAppsPanel::resolve_allowed_rooms(
                Some(crate::system_apps::SPACE_PULSE_ID),
                Some("!one:example.org"),
                joined_non_dm,
            ),
            BTreeSet::from(["!one:example.org".to_owned()])
        );

        // 3. refresh_space_pulse_lease never widens a single-room Lease.
        let single_lease = Lease::new(
            rinx_miniapp_core::InstanceId {
                app: crate::system_apps::SPACE_PULSE_ID.to_owned(),
                account: "@alice:example.org".to_owned(),
                room: Some("!one:example.org".to_owned()),
                generation: 1,
            },
            BTreeSet::from(["matrix.rooms_messages".to_owned()]),
            BTreeSet::from(["!one:example.org".to_owned()]),
            std::time::Instant::now() + std::time::Duration::from_secs(60),
        );
        let (kept, count) = MiniAppsPanel::refresh_space_pulse_lease(&single_lease, || {
            panic!("single-room lease refresh must not query all rooms")
        });
        assert_eq!(count, 1);
        assert!(kept.permits_room("!one:example.org"));
        assert!(!kept.permits_room("!ops:example.org"));

        let multi_lease = Lease::new(
            rinx_miniapp_core::InstanceId {
                app: crate::system_apps::SPACE_PULSE_ID.to_owned(),
                account: "@alice:example.org".to_owned(),
                room: None,
                generation: 1,
            },
            BTreeSet::from(["matrix.rooms_messages".to_owned()]),
            BTreeSet::new(),
            std::time::Instant::now() + std::time::Duration::from_secs(60),
        );
        let (refreshed, refreshed_count) =
            MiniAppsPanel::refresh_space_pulse_lease(&multi_lease, joined_non_dm);
        assert_eq!(refreshed_count, 2);
        assert!(refreshed.permits_room("!space:example.org"));
        assert!(refreshed.permits_room("!ops:example.org"));
        assert!(!refreshed.permits_room("!dm:example.org"));

        // 4. H3: External (non-builtin) package declaring `clipboard` is refused
        // both host dispatch (`Built-in app required`) and isolate capability grant.
        let ext_dir = dir.path().join("ext-clipboard-app");
        std::fs::create_dir_all(&ext_dir).unwrap();
        std::fs::write(ext_dir.join("main.splash"), "View{}").unwrap();
        let placeholder_manifest = serde_json::json!({
            "schema": 1,
            "id": "third-party-clipboard-test",
            "name": "Third Party Clipboard",
            "version": "1.0.0",
            "capabilities": ["clipboard"],
            "integrity": {
                "bundle_blake3": "0".repeat(64)
            }
        });
        std::fs::write(
            ext_dir.join("manifest.json"),
            serde_json::to_string_pretty(&placeholder_manifest).unwrap(),
        )
        .unwrap();
        let digest = octosense_app_contract::bundle::digest_dir(&ext_dir)
            .expect("digest third-party bundle");
        let real_manifest = serde_json::json!({
            "schema": 1,
            "id": "third-party-clipboard-test",
            "name": "Third Party Clipboard",
            "version": "1.0.0",
            "capabilities": ["clipboard"],
            "integrity": {
                "bundle_blake3": digest
            }
        });
        std::fs::write(
            ext_dir.join("manifest.json"),
            serde_json::to_string_pretty(&real_manifest).unwrap(),
        )
        .unwrap();
        let ext_pkg = Package::load_in(&ext_dir, dir.path()).expect("load third-party bundle");
        assert!(ext_pkg.builtin_id().is_none());
        assert!(ext_pkg.policy.allows("clipboard"));
        let ext_settings = crate::miniapps::sandbox::IsolateSettings::for_app(&ext_pkg.policy, dir.path());
        assert!(
            !ext_settings
                .capabilities
                .iter()
                .any(|c| c == crate::miniapps::space_pulse::CLIPBOARD_COPY_SERVICE),
            "IsolateSettings::for_app must not grant rinx.clipboard.copy to external packages"
        );
        panel.package = Some(ext_pkg);
        assert_eq!(
            panel
                .handle_clipboard_copy(&mut cx, serde_json::json!({"text": "secret"}))
                .unwrap_err(),
            "Built-in app required"
        );
    }

    #[test]
    fn space_pulse_v2_validates_bilingually_and_passes_runtime_logic_checks() {
        let dir = Directory::new();
        let pkg = Package::load_builtin(crate::system_apps::SPACE_PULSE_ID, dir.path())
            .expect("load built-in space-pulse");

        for lang in [crate::i18n::Language::English, crate::i18n::Language::Chinese] {
            let (mut cx, _panel, _tmp) = fixture();
            crate::i18n::set_language(&mut cx, lang);
            let diagnostics =
                makepad_widgets::splash::validate_splash_body_with_host_io(&mut cx, &pkg.source);
            assert!(
                diagnostics.is_empty(),
                "Space Pulse v2 validation failed in {lang:?}: {diagnostics:?}"
            );
        }

        // Mount Space Pulse v2 inside a rooted Splash isolate and test pure logic helpers directly.
        let (mut cx, mut panel, _tmp) = fixture();
        crate::i18n::set_language(&mut cx, crate::i18n::Language::Chinese);
        panel.package = Some(pkg);
        let card = cx.with_vm(|vm| {
            vm.bx.captured_errors = Some(Vec::new());
            let value = vm.eval(
                script! {use mod.prelude.widgets.* use mod.widgets.* Splash{width:Fill height:Fill}},
            );
            let widget = WidgetRef::script_from_value(vm, value);
            widget.register_as_ui_root(vm);
            assert!(vm.take_errors().is_empty());
            widget.as_splash()
        });
        let mut settings = crate::miniapps::sandbox::IsolateSettings::for_app(
            &panel.package.as_ref().unwrap().policy,
            dir.path(),
        );
        settings.system_app();
        settings.grant_clipboard_copy();
        settings.grant_space_pulse_host();
        std::fs::create_dir_all(&settings.jail_root).unwrap();
        crate::miniapps::sandbox::apply(&card, &mut cx, &settings);

        let probe_suffix = r##"
let test_space_pulse_v2_inner = fn() {
    let A = mod.pulse_api
    let S = mod.pulse
    // 1. Smart token unit formatting
    let f0 = A.fmt_tokens(0)
    let f500 = A.fmt_tokens(500)
    let f1k = A.fmt_tokens(1000)
    let f30k = A.fmt_tokens(30000)
    let f125 = A.fmt_tokens(12500)
    let f18m = A.fmt_tokens(1800000)
    let f234b = A.fmt_tokens(2340000000)
    if f0 != "0 tok" || f500 != "500 tok" || f1k != "1K" || f30k != "30K" || f125 != "12.5K" || f18m != "1.8M" || f234b != "2.34B" {
        return "BAD_FMT:" + f0 + "|" + f500 + "|" + f1k + "|" + f30k + "|" + f125 + "|" + f18m + "|" + f234b
    }

    // 2. v1 legacy compact packet parsing (millions)
    let v1_msgs = [
        {body: {v: 1 t: "hp" sid: "s-v1" scene: "engineering" title: "V1 Board" at: "10:00" k: [["Pools", "1", "ok", "ok"]] p: [["PoolA", 12.5, 20, 50, "ok"]]}.to_json()},
        {body: {v: 1 t: "ua" sid: "s-v1" u: [["ModA", "Build", 3, 5, 10, "ok", "ok"]] a: [["warn", "Old alert"]]}.to_json()}
    ]
    let p_v1 = A.parse_room_snapshots(v1_msgs)
    if p_v1.latest == nil || p_v1.latest.pools[0].drawn_tokens != 12500000 {
        return "BAD_V1"
    }

    // 3. v2 multi-snapshot exact-token parsing + Trend Delta
    let v2_msgs = [
        {body: {v: 2 t: "hp" sid: "s-1" scene: "hagency" title: "Live V2" at: "10:00" k: [["Pools", "1", "1 owned", "info"]] p: [["SmallPool", 10000, 20000, 30000, "ok"]]}.to_json()},
        {body: {v: 2 t: "ua" sid: "s-1" u: [["Ag1", "Active", 1, 10000, 30000, "ok", "ok"]] a: [["warn", "Old warn"]]}.to_json()},
        {body: {v: 2 t: "hp" sid: "s-2" scene: "hagency" title: "Live V2" at: "10:05" k: [["Pools", "1", "1 owned", "info"]] p: [["SmallPool", 22500, 25000, 30000, "warn"]]}.to_json()},
        {body: {v: 2 t: "ua" sid: "s-2" u: [["Ag1", "Blocked", 1, 22500, 30000, "danger", "err"], ["Ag2", "Done", 1, 5000, 30000, "done", "ok"]] a: [["danger", "New blocker"]]}.to_json()}
    ]
    let p_v2 = A.parse_room_snapshots(v2_msgs)
    if p_v2.latest == nil || p_v2.previous == nil { return "BAD_V2_PAIR" }
    if p_v2.latest.pools[0].drawn_tokens != 22500 { return "BAD_V2_EXACT" }
    let tr = A.compute_trend(p_v2.latest, p_v2.previous)
    if tr == nil || tr.burn_delta != 12500 || tr.blocked_delta != 1 || tr.new_alerts != 1 || tr.resolved_alerts != 1 {
        return "BAD_TREND"
    }
    if p_v2.latest.pools[0].delta_text != "+12.5K" {
        return "BAD_POOL_DELTA:" + p_v2.latest.pools[0].delta_text
    }

    // 4. Filter + risk-first sort (danger -> warn -> ok -> done)
    let sample_units = [
        {id: "1" name: "DoneItem" owner: "@a" room: "#r1" stage: "Done" risk: "done" summary: ""},
        {id: "2" name: "OkItem" owner: "@b" room: "#r2" stage: "Active" risk: "ok" summary: ""},
        {id: "3" name: "DangerItem" owner: "@c" room: "#r3" stage: "Blocked" risk: "danger" summary: ""},
        {id: "4" name: "WarnItem" owner: "@d" room: "#r4" stage: "Review" risk: "warn" summary: ""}
    ]
    let sorted = A.filter_and_sort_units(sample_units, "all", "", true)
    if sorted.len() != 4 || sorted[0].id != "3" || sorted[1].id != "4" || sorted[2].id != "2" || sorted[3].id != "1" {
        return "BAD_SORT"
    }
    let filtered = A.filter_and_sort_units(sample_units, "all", "WARN", true)
    if filtered.len() != 1 || filtered[0].id != "4" {
        return "BAD_SEARCH"
    }

    // 5. Local Markdown report generation + M2 sanitization (@room + newlines + fences)
    let md = A.build_markdown_report(p_v2.latest, tr)
    if !A.str_has(md, "# Live V2") || !A.str_has(md, "SmallPool") || !A.str_has(md, "+12.5K") {
        return "BAD_MD:" + md
    }
    let dirty = {
        scene: "live"
        title: "Ops @room\nInjected ```fence```"
        subtitle: "Sub @ROOM line"
        updated_at: "10:10"
        kpis: []
        pools: [{name: "Pool @room", drawn_tokens: 1000, committed_tokens: 2000, ceiling_tokens: 5000, status: "ok", note: "n", delta_text: ""}]
        units: [{id: "u1", name: "Unit @room\nLine2", owner: "@a", room: "#r", stage: "Blocked", members: 1, used_tokens: 1000, quota_tokens: 5000, risk: "danger", summary: "Alert @ROOM\n```code```", next_action: ""}]
        alerts: [{level: "danger", text: "Ping @room now"}]
    }
    let clean_md = A.build_markdown_report(dirty, nil)
    if A.str_has(clean_md, "@room") || A.str_has(clean_md, "@ROOM") || A.str_has(clean_md, "```") {
        return "BAD_M2_MD:" + clean_md
    }
    if !A.str_has(clean_md, "[at-room]") {
        return "BAD_M2_MARKER:" + clean_md
    }
    S.mode = "live"
    S.live_snapshot = dirty
    let ai_ctx = A.build_ai_context("check")
    if A.str_has(ai_ctx, "@room") || A.str_has(ai_ctx, "@ROOM") || !A.str_has(ai_ctx, "<telemetry>") {
        return "BAD_M2_AI:" + ai_ctx
    }

    // 6. H2 UI DM filter
    if A.room_is_joined_chat({room_id: "!dm:example.org", is_space: false, is_direct: true, joined: true}) {
        return "BAD_H2_DM"
    }
    if !A.room_is_joined_chat({room_id: "!grp:example.org", is_space: false, is_direct: false, joined: true}) {
        return "BAD_H2_GRP"
    }

    // 7. M1 stale Hagency error must not be masked by old cached data's empty reason
    S.hagency_data = {
        available: true
        reason: ""
        account: "@alice:example.org"
        pools: []
        agents: []
        alerts: []
        summary: {poolCount: 0, ownedPoolCount: 0, agentCount: 0, alertCount: 0, spentTokens: 0, committedTokens: 0, ceilingTokens: 0, utilizationPct: 0, pendingApprovals: 0, workspaceCount: 0}
    }
    S.hagency_error = "owner_daemon_unavailable"
    S.hagency_stale = true
    let hv = A.hagency_view_data()
    if A.str_has(hv.updated_at, "本服实时只读") || A.str_has(hv.updated_at, "Live read-only") {
        return "BAD_M1_STALE:" + hv.updated_at
    }
    S.hagency_stale = false
    S.hagency_error = ""

    // 8. M4 mode switch clears report_md and AI answers (intercept redraw inside call_script_fn to avoid SplashRef borrow re-entrancy)
    let orig_redraw = A.redraw
    let redraws = {n: 0}
    A.redraw = fn() { redraws.n = redraws.n + 1 }
    A.set_mode("demo")
    A.generate_local_report()
    S.ai_answer = "old answer"
    if S.report_md == "" { A.redraw = orig_redraw return "BAD_M4_GEN" }
    A.set_mode("live")
    A.redraw = orig_redraw
    if S.report_md != "" || S.ai_answer != "" || redraws.n < 3 {
        return "BAD_M4_CLEAR"
    }

    // 9. H1 Markdown room message clip <= 3800 chars
    let huge = ""
    for _k in 0..220 {
        huge = huge + "Line of telemetry briefing 0123456789 数据指标摘要\n"
    }
    let clipped_md = A.clip_room_message(huge)
    if A.char_len(clipped_md) > 3800 || !A.str_has(clipped_md, "已截断") {
        return "BAD_CLIP_MD:" + A.char_len(clipped_md)
    }

    // 10. Visibility pause / resume polling hook
    S.poll_sec = 30
    let seq_before = S.poll_seq
    on_app_visibility_changed("hidden")
    if S.visible != false || S.poll_seq <= seq_before {
        return "BAD_HIDE"
    }
    let seq_hidden = S.poll_seq
    on_app_visibility_changed("visible")
    if S.visible != true || S.poll_seq <= seq_hidden {
        return "BAD_SHOW"
    }
    S.poll_sec = 0
    return "SPACE_PULSE_V2_OK"
}
let test_space_pulse_v2 = fn() {
    let res = test_space_pulse_v2_inner()
    fs.write("probe-result.txt", res)
    mod.pulse.notice = res
    mod.pulse_api.redraw()
}
"##;
        let full_source = format!("{}\n{}", panel.package.as_ref().unwrap().source, probe_suffix);
        card.set_text(&mut cx, &full_source);
        let _ = cx.widget_tree().find_within(card.widget_uid(), ids!(header));
        assert!(
            card.call_script_fn(&mut cx, id!(test_space_pulse_v2), &[]),
            "test_space_pulse_v2 script probe failed"
        );
        let probe_result =
            std::fs::read_to_string(settings.jail_root.join("probe-result.txt")).unwrap_or_default();
        card.set_text(&mut cx, "");
        crate::i18n::set_language(&mut cx, crate::i18n::Language::English);
        assert_eq!(
            probe_result, "SPACE_PULSE_V2_OK",
            "Space Pulse v2 runtime probe returned unexpected result: {probe_result:?}"
        );
    }

    #[test]
    fn space_pulse_v2_packets_survive_host_500_char_clip_and_compute_trend_delta() {
        let dir = Directory::new();
        let pkg = Package::load_builtin(crate::system_apps::SPACE_PULSE_ID, dir.path())
            .expect("load built-in space-pulse");

        for lang in [crate::i18n::Language::English, crate::i18n::Language::Chinese] {
            let (mut cx, _panel, tmp) = fixture();
            crate::i18n::set_language(&mut cx, lang);
            let card = cx.with_vm(|vm| {
                vm.bx.captured_errors = Some(Vec::new());
                let value = vm.eval(
                    script! {use mod.prelude.widgets.* use mod.widgets.* Splash{width:Fill height:Fill}},
                );
                let widget = WidgetRef::script_from_value(vm, value);
                widget.register_as_ui_root(vm);
                assert!(vm.take_errors().is_empty());
                widget.as_splash()
            });
            let mut settings = crate::miniapps::sandbox::IsolateSettings::for_app(
                &pkg.policy,
                tmp.path(),
            );
            settings.system_app();
            settings.grant_clipboard_copy();
            settings.grant_space_pulse_host();
            std::fs::create_dir_all(&settings.jail_root).unwrap();
            crate::miniapps::sandbox::apply(&card, &mut cx, &settings);

            let probe_suffix = r##"
let probe_emit_v2 = fn() {
    let A = mod.pulse_api
    // Scenario A: default engineering template (round 1 -> round 2 with changed burn & alerts)
    let e1 = A.demo_data("engineering")
    let e2 = A.demo_data("engineering")
    e2.updated_at = "10:15"
    e2.pools[0].drawn_tokens = e1.pools[0].drawn_tokens + 150000000
    e2.units[1].risk = "danger"
    e2.alerts.push({level: "danger", text: A.t("New gateway spike alert", "网关峰值新告警")})
    let eng_r1 = A.build_v2_packets_from_data(e1, "sp-eng-1797000000-1")
    let eng_r2 = A.build_v2_packets_from_data(e2, "sp-eng-1797000060-2")

    // Scenario B: realistic Hagency snapshot (including 30K small pool + changed burn & alerts)
    let h1 = {
        scene: "hagency"
        title: A.t("Hagency Control Plane", "Hagency 本服态势")
        subtitle: "@owner:example.org"
        updated_at: "10:00"
        kpis: [
            {label: A.t("Compute Pools", "算力池"), value: "2", delta: A.t("2 owned", "2 个自有"), tone: "info"}
            {label: A.t("Pool Burn", "算力消耗"), value: "10K / 30K", delta: "33%", tone: "ok"}
            {label: A.t("Active Agents", "运行代理"), value: "2", delta: "0 blocked", tone: "ok"}
            {label: A.t("Open Alerts", "待处理告警"), value: "1", delta: "1 pending", tone: "warn"}
        ]
        pools: [
            {name: "SmallPool 30K", drawn_tokens: 10000, committed_tokens: 20000, ceiling_tokens: 30000, status: "ok", note: "codex · gpt-5.3", delta_text: ""}
            {name: "MainPool 2M", drawn_tokens: 400000, committed_tokens: 1200000, ceiling_tokens: 2000000, status: "ok", note: "claude · sonnet", delta_text: ""}
        ]
        units: [
            {id: "a1", name: "CoreRunner", owner: "@owner", room: "pool-1", stage: "active", members: 1, used_tokens: 10000, quota_tokens: 30000, risk: "ok", summary: "Healthy execution"}
            {id: "a2", name: "ReviewBot", owner: "@owner", room: "pool-2", stage: "active", members: 1, used_tokens: 400000, quota_tokens: 2000000, risk: "warn", summary: "Queue depth 3"}
        ]
        alerts: [
            {level: "warn", text: "Old queue depth warning"}
        ]
    }
    let h2 = {
        scene: "hagency"
        title: h1.title
        subtitle: h1.subtitle
        updated_at: "10:05"
        kpis: h1.kpis
        pools: [
            {name: "SmallPool 30K", drawn_tokens: 22500, committed_tokens: 25000, ceiling_tokens: 30000, status: "warn", note: "codex · gpt-5.3", delta_text: ""}
            {name: "MainPool 2M", drawn_tokens: 550000, committed_tokens: 1300000, ceiling_tokens: 2000000, status: "ok", note: "claude · sonnet", delta_text: ""}
        ]
        units: [
            {id: "a1", name: "CoreRunner", owner: "@owner", room: "pool-1", stage: "blocked", members: 1, used_tokens: 22500, quota_tokens: 30000, risk: "danger", summary: "Pending approval"}
            {id: "a2", name: "ReviewBot", owner: "@owner", room: "pool-2", stage: "active", members: 1, used_tokens: 550000, quota_tokens: 2000000, risk: "ok", summary: "Queue cleared"}
        ]
        alerts: [
            {level: "danger", text: "Tool approval required on SmallPool"}
        ]
    }
    let hag_r1 = A.build_v2_packets_from_data(h1, "sp-hag-1797000000-1")
    let hag_r2 = A.build_v2_packets_from_data(h2, "sp-hag-1797000060-2")

    let out = {
        eng_r1: eng_r1
        eng_r2: eng_r2
        hag_r1: hag_r1
        hag_r2: hag_r2
    }.to_json()
    fs.write("v2-packets.json", out)
}

let probe_parse_clipped_v2 = fn() {
    let A = mod.pulse_api
    let input = fs.read("clipped-input.json").parse_json()

    // Verify engineering round-trip + Trend Delta + M3 spoof isolation
    let ep = A.parse_room_snapshots(input.eng_msgs)
    if ep.latest == nil || ep.previous == nil { fs.write("roundtrip-result.txt", "ENG_PAIR_MISSING") return }
    if ep.latest.pools.len() != 4 || ep.latest.units.len() != 5 || ep.latest.alerts.len() != 3 {
        fs.write("roundtrip-result.txt", "ENG_COUNTS:" + ep.latest.pools.len() + "," + ep.latest.units.len() + "," + ep.latest.alerts.len())
        return
    }
    // Spoofed pool from @attacker:example.org using same sid must NOT appear in latest pools!
    for p in ep.latest.pools {
        if A.str_has(p.name, "SPOOFED") {
            fs.write("roundtrip-result.txt", "M3_SPOOF_LEAKED")
            return
        }
    }
    let et = A.compute_trend(ep.latest, ep.previous)
    if et == nil || et.burn_delta != 150000000 || et.blocked_delta != 1 || et.new_alerts != 1 || et.resolved_alerts != 0 {
        fs.write("roundtrip-result.txt", "ENG_TREND_BAD:" + et.burn_delta + "," + et.blocked_delta + "," + et.new_alerts + "," + et.resolved_alerts)
        return
    }
    if ep.latest.pools[0].delta_text != "+150M" {
        fs.write("roundtrip-result.txt", "ENG_POOL_DELTA:" + ep.latest.pools[0].delta_text)
        return
    }

    // Verify Hagency round-trip + exact 30K token precision + Trend Delta
    let hp = A.parse_room_snapshots(input.hag_msgs)
    if hp.latest == nil || hp.previous == nil { fs.write("roundtrip-result.txt", "HAG_PAIR_MISSING") return }
    if hp.latest.pools.len() != 2 || hp.latest.units.len() != 2 || hp.latest.alerts.len() != 1 {
        fs.write("roundtrip-result.txt", "HAG_COUNTS:" + hp.latest.pools.len() + "," + hp.latest.units.len() + "," + hp.latest.alerts.len())
        return
    }
    if hp.latest.pools[0].drawn_tokens != 22500 || hp.latest.pools[0].ceiling_tokens != 30000 {
        fs.write("roundtrip-result.txt", "HAG_EXACT_BAD:" + hp.latest.pools[0].drawn_tokens)
        return
    }
    let ht = A.compute_trend(hp.latest, hp.previous)
    if ht == nil || ht.burn_delta != 162500 || ht.blocked_delta != 1 || ht.new_alerts != 1 || ht.resolved_alerts != 1 {
        fs.write("roundtrip-result.txt", "HAG_TREND_BAD:" + ht.burn_delta + "," + ht.blocked_delta + "," + ht.new_alerts + "," + ht.resolved_alerts)
        return
    }
    if hp.latest.pools[0].delta_text != "+12.5K" || hp.latest.pools[1].delta_text != "+150K" {
        fs.write("roundtrip-result.txt", "HAG_POOL_DELTA:" + hp.latest.pools[0].delta_text + "|" + hp.latest.pools[1].delta_text)
        return
    }
    fs.write("roundtrip-result.txt", "ROUNDTRIP_OK")
}
"##;
            let full_source = format!("{}\n{}", pkg.source, probe_suffix);
            card.set_text(&mut cx, &full_source);
            let _ = cx.widget_tree().find_within(card.widget_uid(), ids!(header));
            assert!(
                card.call_script_fn(&mut cx, id!(probe_emit_v2), &[]),
                "probe_emit_v2 failed in {lang:?}"
            );

            let emitted: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(settings.jail_root.join("v2-packets.json"))
                    .expect("v2-packets.json written"),
            )
            .expect("parse v2-packets.json");

            let check_and_clip = |key: &str| -> Vec<String> {
                let arr = emitted[key].as_array().expect("packet array");
                assert!(
                    !arr.is_empty() && arr.len() <= 10,
                    "{lang:?} {key} packet count must be in 1..=10, got {}",
                    arr.len()
                );
                arr.iter()
                    .enumerate()
                    .map(|(idx, v)| {
                        let raw = v.as_str().expect("packet string").to_owned();
                        let chars = raw.chars().count();
                        assert!(
                            chars <= 420,
                            "{lang:?} {key}[{idx}] exceeded 420-char budget ({chars} chars): {raw}"
                        );
                        // Pass through exact host SERVICE_BODY_CLIP = 500 clipper.
                        let mut clipped = raw.clone();
                        crate::host::matrix::clip_chars(&mut clipped, 500);
                        assert_eq!(
                            clipped, raw,
                            "{lang:?} {key}[{idx}] was mutated by host 500-char clip"
                        );
                        clipped
                    })
                    .collect()
            };

            let eng_r1 = check_and_clip("eng_r1");
            let eng_r2 = check_and_clip("eng_r2");
            let hag_r1 = check_and_clip("hag_r1");
            let hag_r2 = check_and_clip("hag_r2");

            // Total messages for 2 snapshots + 1 spoofed packet must fit well inside host limit = 30.
            let mut eng_msgs = Vec::new();
            for body in eng_r1 {
                eng_msgs.push(serde_json::json!({"sender_id": "@bot:example.org", "body": body}));
            }
            for body in eng_r2 {
                eng_msgs.push(serde_json::json!({"sender_id": "@bot:example.org", "body": body}));
            }
            // M3: Attacker injects a fake packet reusing the exact same sid as round 2!
            let mut spoof_body = serde_json::json!({
                "v": 2,
                "t": "p",
                "sid": "sp-eng-1797000060-2",
                "p": [["SPOOFED_POOL", 999999999, 999999999, 999999999, "danger", "evil"]]
            })
            .to_string();
            crate::host::matrix::clip_chars(&mut spoof_body, 500);
            eng_msgs.push(serde_json::json!({"sender_id": "@attacker:example.org", "body": spoof_body}));
            assert!(
                eng_msgs.len() <= 30,
                "{lang:?} eng 2-snapshot window exceeded host limit=30: {}",
                eng_msgs.len()
            );

            let mut hag_msgs = Vec::new();
            for body in hag_r1 {
                hag_msgs.push(serde_json::json!({"sender_id": "@owner:example.org", "body": body}));
            }
            for body in hag_r2 {
                hag_msgs.push(serde_json::json!({"sender_id": "@owner:example.org", "body": body}));
            }
            assert!(
                hag_msgs.len() <= 30,
                "{lang:?} hag 2-snapshot window exceeded host limit=30: {}",
                hag_msgs.len()
            );

            std::fs::write(
                settings.jail_root.join("clipped-input.json"),
                serde_json::json!({"eng_msgs": eng_msgs, "hag_msgs": hag_msgs}).to_string(),
            )
            .unwrap();
            assert!(
                card.call_script_fn(&mut cx, id!(probe_parse_clipped_v2), &[]),
                "probe_parse_clipped_v2 failed in {lang:?}"
            );
            let roundtrip =
                std::fs::read_to_string(settings.jail_root.join("roundtrip-result.txt"))
                    .unwrap_or_default();
            card.set_text(&mut cx, "");
            crate::i18n::set_language(&mut cx, crate::i18n::Language::English);
            assert_eq!(
                roundtrip, "ROUNDTRIP_OK",
                "Space Pulse v2 host-500-char-clip round-trip failed in {lang:?}: {roundtrip}"
            );
        }
    }

    #[test]
    fn miniapps_panel_catalog_displays_space_pulse_with_pulse_icon_and_back_navigation() {
        use makepad_widgets::makepad_draw::cx_draw::CxDraw;
        let (mut cx, mut panel, _tmp) = fixture();
        crate::i18n::set_language(&mut cx, crate::i18n::Language::Chinese);
        panel.show_catalog(&mut cx);
        {
            let pass = DrawPass::new(&mut cx);
            pass.set_size(&mut cx, dvec2(380.0, 760.0));
            let mut list = DrawList2d::new(&mut cx);
            let event = DrawEvent::default();
            let mut draw = CxDraw::new(&mut cx, &event);
            let mut cx2d = Cx2d::new(&mut draw);
            cx2d.begin_pass(&pass, None);
            list.begin_always(&mut cx2d);
            cx2d.begin_root_turtle(dvec2(380.0, 760.0), Layout::flow_overlay());
            panel.draw_all(&mut cx2d, &mut Scope::empty());
            cx2d.end_pass_sized_turtle();
            list.end(&mut cx2d);
            cx2d.end_pass(&pass);
        }

        let pulse_row_index = panel
            .catalog_rows
            .iter()
            .position(|row| match row {
                CatalogRow::Builtin(idx) => crate::system_apps::apps()
                    .get(*idx)
                    .is_some_and(|app| app.manifest.id == crate::system_apps::SPACE_PULSE_ID),
                _ => false,
            })
            .expect("Space Pulse must be present in MiniAppsPanel catalog_rows");
        let portal = panel.view.portal_list(&mut cx, ids!(catalog_list));
        let row = portal.item(&mut cx, pulse_row_index, id!(App));
        assert!(row.widget(&mut cx, ids!(pulse_icon)).visible());
        assert!(!row.widget(&mut cx, ids!(article_icon)).visible());
        assert!(!row.widget(&mut cx, ids!(operations_icon)).visible());
        assert_eq!(row.label(&mut cx, ids!(copy.name)).text(), "Space 态势总览");
        assert_eq!(
            row.label(&mut cx, ids!(copy.subtitle)).text(),
            "跨联邦 Space、项目与算力池实时态势看板。"
        );

        // Verify return_to_hub navigation returns to App Hub rather than closing.
        panel.showing_catalog = false;
        panel.showing_hub = false;
        panel.return_to_hub = true;
        assert!(!panel.navigate_back(&mut cx));
        assert!(panel.showing_hub);
        crate::i18n::set_language(&mut cx, crate::i18n::Language::English);
    }

    #[test]
    fn native_hagency_locale_hook_preserves_heap_draft_reply_and_rebake_layout() {
        let (mut cx, mut panel, _directory) = fixture();
        panel.lease = Some(lease());
        let card = panel.view.splash(&cx, ids!(card));
        card.set_host_caps(&mut cx, vec!["fixture.pending".into()]);
        panel.install_script_source(&mut cx, r#"
width: Fill height: Fill flow: Down spacing: 16
let changes = 0
heading := View{}
navigation := View{}
notice := Label{text: ""}
content := View{
    status := Label{text: "en:0"}
    draft := TextInput{text: "User draft 中文 {count}"}
    reply := Label{text: "waiting"}
}
let on_app_locale_changed = fn(locale){
    changes += 1
    ui.content.status.set_text(locale + ":" + changes.to_string())
}
host.request("fixture.pending", {}, fn(result){ ui.content.reply.set_text("original reply") })
"#).unwrap();
        let heap = card.isolate_heap_key(&mut cx).unwrap();
        let original = take_splash_host_requests_for(&[heap]);
        assert_eq!(original.len(), 1);
        cx.handle_script_tasks(); // JIT PORT: upstream drains script tasks through Cx
        let content = card.borrow().unwrap().view.children.iter()
            .find(|(id, _)| *id == id!(content)).unwrap().1.clone();
        let mut draft = WidgetRef::empty();
        content.children(&mut |id, child| {
            if id == id!(draft) { draft = child.clone(); }
        });
        assert!(!draft.is_empty(), "the actual input widget must exist");
        assert!(draft.borrow::<TextInput>().is_some(), "the draft is the native TextInput");
        draft.set_text(&mut cx, "User draft 中文 {count}");
        assert_eq!(draft.text(), "User draft 中文 {count}");
        let draft_uid = draft.widget_uid();
        assert!(matches!(card.borrow().unwrap().view.layout.flow, Flow::Down));
        for apply in [Apply::Rebake, Apply::ScriptReapply, Apply::Rebake] {
            cx.with_vm(|vm| {
                let value = vm.eval(script! {use mod.prelude.widgets.* use mod.widgets.* MiniAppsPanel{}});
                panel.script_apply(vm, &apply, &mut Scope::empty(), value);
                assert!(vm.take_errors().is_empty());
            });
            assert!(matches!(card.borrow().unwrap().view.layout.flow, Flow::Down),
                "host reapply must retain the running script's vertical root layout");
            assert_eq!(card.borrow().unwrap().view.layout.spacing, 16.0);
            assert_eq!(card.isolate_heap_key(&mut cx), Some(heap));
            assert_eq!(draft.widget_uid(), draft_uid);
            assert_eq!(draft.text(), "User draft 中文 {count}");
            assert!(take_splash_host_requests_for(&[heap]).is_empty());
        }
        panel.refresh_script_language(&mut cx, crate::i18n::Language::Chinese);
        panel.refresh_script_language(&mut cx, crate::i18n::Language::Chinese);
        cx.handle_script_tasks(); // JIT PORT: upstream drains script tasks through Cx
        assert_eq!(card.borrow().unwrap().view.label(&cx, ids!(content.status)).text(), "zh-CN:1");
        assert_eq!(card.isolate_heap_key(&mut cx), Some(heap));
        assert_eq!(draft.widget_uid(), draft_uid);
        assert_eq!(draft.text(), "User draft 中文 {count}");
        assert!(take_splash_host_requests_for(&[heap]).is_empty());
        splash_host_respond(&mut cx, heap, original[0].req_id, Ok("{}"));
        cx.handle_script_tasks(); // JIT PORT: upstream drains script tasks through Cx
        assert_eq!(card.borrow().unwrap().view.label(&cx, ids!(content.reply)).text(), "original reply");
        panel.refresh_script_language(&mut cx, crate::i18n::Language::English);
        cx.handle_script_tasks(); // JIT PORT: upstream drains script tasks through Cx
        assert_eq!(card.borrow().unwrap().view.label(&cx, ids!(content.status)).text(), "en:2");
        assert_eq!(draft.text(), "User draft 中文 {count}");
        assert!(take_splash_host_requests_for(&[heap]).is_empty());
        card.set_text(&mut cx, "");
    }

    /// A page that renders again must leave its buttons as they were first
    /// drawn. The engine resets, on every later render, each property the
    /// button's own style chain does not name; the mini-app button type once
    /// named only its theme face, so width, alignment and the label box fell
    /// back to full-width, top-left defaults and a wrapping row lost every
    /// second button.
    #[test]
    fn native_hagency_buttons_keep_their_shape_when_a_row_renders_again() {
        // The page's own script space takes its widget types from a list kept
        // per thread, which the app fills once per process. Each test runs on
        // its own thread, so fill it here (as agent_capabilities_tests does).
        makepad_widgets::widget_async::register_splash_isolate_mod(crate::theme::script_mod);
        makepad_widgets::widget_async::register_splash_isolate_mod(crate::i18n::script_mod);
        makepad_widgets::widget_async::register_splash_isolate_mod(|vm| {
            crate::shared::paced_spinner::script_mod(vm);
        });
        makepad_widgets::widget_async::register_splash_isolate_mod(|vm| {
            crate::miniapps::design::script_mod(vm);
        });
        let (mut cx, mut panel, _directory) = fixture();
        panel.lease = Some(lease());
        // The starting language follows a process-wide setting other tests
        // change; fix it so both language changes below reach the page.
        panel.language = crate::i18n::Language::English;
        let card = panel.view.splash(&cx, ids!(card));
        panel.install_script_source(&mut cx, r#"
width: Fill height: Fill flow: Down spacing: 16
let renders = 0
let review = false
heading := View{}
navigation := View{}
notice := Label{text: ""}
content := View{
    actions := View{width:Fill height:Fit flow:Flow.Right{wrap:true} spacing:8 on_render:||{
        edit := mod.widgets.RinxKeyButton{visible:review text:"Edit"}
        submit := mod.widgets.RinxKeyPrimaryButton{visible:review text:"Submit"}
        discard := mod.widgets.RinxKeyButton{text:"Discard"}
        toggle := mod.widgets.RinxToggle{text:"Toggle"}
    }}
}
let on_app_locale_changed = fn(locale){
    renders += 1
    review = renders > 1
    ui.content.actions.render()
}
"#).unwrap();
        cx.handle_script_tasks();
        // The first render, as a page makes when it opens.
        panel.refresh_script_language(&mut cx, crate::i18n::Language::Chinese);
        cx.handle_script_tasks();
        let buttons = |card: &makepad_widgets::SplashRef| {
            let content = card.borrow().unwrap().view.children.iter()
                .find(|(id, _)| *id == id!(content)).unwrap().1.clone();
            let mut actions = WidgetRef::empty();
            content.children(&mut |id, child| if id == id!(actions) { actions = child.clone(); });
            let mut found = Vec::new();
            actions.children(&mut |id, child| found.push((id, child.clone())));
            found
        };
        // The width is the part a test can read; alignment and the label box
        // are private to the engine's Button and are lost by the same rule.
        let fits = |cx: &mut Cx, widget: &WidgetRef| matches!(widget.walk(cx).width, Size::Fit { .. });
        let first: Vec<_> = buttons(&card).iter().map(|(id, w)| (*id, fits(&mut cx, w))).collect();
        assert_eq!(first.len(), 4);
        for (id, fit) in &first {
            assert!(*fit, "{id:?} starts as wide as its label");
        }
        // The same row renders again, as after any change of the page's state.
        panel.refresh_script_language(&mut cx, crate::i18n::Language::English);
        cx.handle_script_tasks();
        let second: Vec<_> = buttons(&card).iter().map(|(id, w)| (*id, fits(&mut cx, w))).collect();
        assert_eq!(second.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            first.iter().map(|(id, _)| *id).collect::<Vec<_>>());
        for (id, fit) in &second {
            assert!(*fit, "{id:?} is still as wide as its label when the row renders again");
        }
        let visible: Vec<_> = buttons(&card).iter().map(|(_, w)| w.visible()).collect();
        assert_eq!(visible, [true, true, true, true]);
        card.set_text(&mut cx, "");
    }

    #[test]
    fn native_hagency_refresh_visibility_retains_heap_input_and_pending_reply() {
        let (mut cx, mut panel, _directory) = fixture();
        panel.lease = Some(lease());
        let card = panel.view.splash(&cx, ids!(card));
        card.set_host_caps(&mut cx, vec!["fixture.pending".into()]);
        panel.install_script_source(&mut cx, r#"
width: Fill height: Fill flow: Down
let changes=0
heading := View{}
navigation := View{}
notice := Label{text:""}
content := View{
    status := Label{text:"initial"}
    draft := TextInput{text:"draft 中文"}
    reply := Label{text:"waiting"}
}
let on_app_visibility_changed=fn(state){
    changes+=1
    ui.content.status.set_text(state+":"+changes.to_string())
}
host.request("fixture.pending",{},fn(result){ui.content.reply.set_text("original reply")})
"#).unwrap();
        let heap=card.isolate_heap_key(&mut cx).unwrap();
        let pending=take_splash_host_requests_for(&[heap]);
        assert_eq!(pending.len(),1);
        cx.handle_script_tasks(); // JIT PORT: upstream drains script tasks through Cx
        let content=card.borrow().unwrap().view.children.iter()
            .find(|(id,_)| *id==id!(content)).unwrap().1.clone();
        let mut draft=WidgetRef::empty();
        content.children(&mut |id,child| {
            if id==id!(draft) { draft=child.clone(); }
        });
        assert!(draft.borrow::<TextInput>().is_some(),"the actual native input must exist");
        let uid=draft.widget_uid();
        draft.set_text(&mut cx,"retained typed 中文");
        assert_eq!(draft.text(),"retained typed 中文");
        panel.notify_script_visibility(&mut cx,false);
        panel.notify_script_visibility(&mut cx,true);
        cx.handle_script_tasks(); // JIT PORT: upstream drains script tasks through Cx
        assert_eq!(card.borrow().unwrap().view.label(&cx,ids!(content.status)).text(),"visible:2");
        assert_eq!(card.isolate_heap_key(&mut cx),Some(heap));
        assert_eq!(draft.widget_uid(),uid);
        assert_eq!(draft.text(),"retained typed 中文");
        assert!(take_splash_host_requests_for(&[heap]).is_empty(),"visibility cannot replay startup");
        splash_host_respond(&mut cx,heap,pending[0].req_id,Ok("{}"));
        cx.handle_script_tasks(); // JIT PORT: upstream drains script tasks through Cx
        assert_eq!(card.borrow().unwrap().view.label(&cx,ids!(content.reply)).text(),"original reply");
        card.set_text(&mut cx,"");
    }

    #[test]
    fn native_hagency_refresh_missing_visibility_hook_is_optional() {
        let (mut cx,mut panel,_directory)=fixture();
        panel.lease=Some(lease());
        let card=panel.view.splash(&cx,ids!(card));
        panel.install_script_source(&mut cx,ROOT).unwrap();
        assert!(!card.call_script_fn_with_strings(&mut cx,id!(on_app_visibility_changed),&["visible"]));
        panel.notify_script_visibility(&mut cx,false);
        panel.notify_script_visibility(&mut cx,true);
        assert!(hagency_root_installed(&card),"an absent optional hook is harmless");
        card.set_text(&mut cx,"");
    }

    #[test]
    fn native_hagency_startup_same_splash_stop_and_explicit_reopen_installs_root() {
        let (mut cx, mut panel, _directory) = fixture();
        let card = panel.view.splash(&cx, ids!(card));
        let widget = card.widget_uid();
        for _ in 0..3 {
            panel.lease = Some(lease());
            panel.install_script_source(&mut cx, ROOT).unwrap();
            assert!(hagency_root_installed(&card));
            assert_eq!(panel.view.splash(&cx, ids!(card)).widget_uid(), widget);
            panel.stop(&mut cx);
            assert!(!hagency_root_installed(&card));
            assert!(card.isolate_heap_key(&mut cx).is_none());
        }
    }

    #[test]
    fn shipped_hagency_bundle_defines_each_helper_once() {
        // A later `A.name = fn` silently replaces an earlier one. A second
        // `A.local_name` once broke every resource title in the bundle.
        let source = include_str!("../../apps/hagency/bundle/main.splash");
        let mut seen = std::collections::HashSet::new();
        let duplicates: Vec<&str> = source
            .lines()
            .filter_map(|line| {
                let name = line
                    .strip_prefix("A.")?
                    .split(|c: char| c == '=' || c.is_whitespace())
                    .next()?;
                let rest = line[2 + name.len()..].trim_start().strip_prefix('=')?;
                rest.trim_start().starts_with("fn").then_some(name)
            })
            .filter(|name| !seen.insert(*name))
            .collect();
        assert!(seen.len() > 100, "the helper scan found too few definitions");
        assert!(duplicates.is_empty(), "redefined bundle helpers: {duplicates:?}");
    }

    #[test]
    fn native_hagency_startup_finds_sections_grouped_under_an_alert_layer() {
        // The shipped root nests its sections in a shell so alerts can cover
        // the whole app. A direct-children check refused it at every Run.
        let (mut cx, mut panel, _directory) = fixture();
        let card = panel.view.splash(&cx, ids!(card));
        panel.lease = Some(lease());
        let shell = format!(
            "width: Fill height: Fill flow: Overlay\nshell := View{{\n{ROOT}\n}}\nalert_layer := View{{}}"
        );
        panel.install_script_source(&mut cx, &shell).unwrap();
        assert!(hagency_root_installed(&card));
        panel.stop(&mut cx);
        // Nesting does not relax the check: every section must still install.
        panel.lease = Some(lease());
        let partial = "shell := View{\nheading := View{}\nnavigation := View{}\nnotice := Label{text: \"\"}\n}";
        assert!(panel.install_script_source(&mut cx, partial).is_err());
        assert!(!hagency_root_installed(&card));
    }

    #[test]
    fn native_hagency_startup_failure_revokes_partial_instance_and_preserves_saved_requests() {
        for (source, bounded_loop) in [
            ("let broken = }".to_owned(), false),
            ("heading := View{}".to_owned(), false),
            // The jailed write immediately before the loop is observable in
            // the actual widget's sandbox. Parser/API failure before the loop
            // must not count as budget coverage. There are no timer or host
            // API calls whose rejection could substitute for loop execution.
            (
                format!(
                    "fs.write(\"/budget-entered\", \"entered\")\nloop {{}}\nfs.write(\"/budget-returned\", \"returned\")\n{ROOT}"
                ),
                true,
            ),
        ] {
            let (mut cx, mut panel, directory) = fixture();
            let saved = directory.path().join("original-command.json");
            let original = br#"{"commandId":"original","state":"unknown"}"#;
            std::fs::write(&saved, original).unwrap();
            let card = panel.view.splash(&cx, ids!(card));
            card.set_sandbox_dir(&mut cx, Some(directory.path().to_path_buf()));
            let original_lease = lease();
            assert!(original_lease.check("@owner:example.org").is_ok());
            panel.lease = Some(original_lease.clone());
            let timers = cx.script_data.timers.timers.len();
            if bounded_loop {
                // Splash::set_text exposes no error result. The supported
                // validator runs the identical body and returns the precise
                // VM diagnostics; require only the two actual budget bails,
                // not a syntax error, missing API, or generic isolate panic.
                let diagnostics =
                    makepad_widgets::splash::validate_splash_body(&mut cx, &source, false);
                assert!(!diagnostics.is_empty());
                assert!(
                    diagnostics.iter().all(|error| {
                        error.contains("script instruction limit exceeded")
                            || error.contains("script time budget exceeded")
                    }),
                    "unexpected loop diagnostics: {diagnostics:?}"
                );
            }
            assert!(panel.install_script_source(&mut cx, &source).is_err());
            if bounded_loop {
                assert_eq!(
                    std::fs::read(directory.path().join("budget-entered")).unwrap(),
                    b"entered",
                    "the actual installed script must reach the loop"
                );
                assert!(
                    !directory.path().join("budget-returned").exists(),
                    "the bounded loop must not continue into root construction"
                );
            }
            assert!(panel.lease.is_none());
            assert!(original_lease.check("@owner:example.org").is_err());
            assert!(panel.pending.is_empty());
            assert!(!hagency_root_installed(&card));
            assert!(card.text().is_empty());
            assert!(card.isolate_heap_key(&mut cx).is_none());
            assert_eq!(cx.script_data.timers.timers.len(), timers);
            assert!(
                makepad_widgets::splash_host::take_splash_host_requests().is_empty(),
                "failed startup cannot leave a queued host request for later dispatch"
            );
            assert_eq!(std::fs::read(&saved).unwrap(), original);
            assert!(!panel.view.view(&cx, ids!(app_content)).visible());
            assert!(panel.view.view(&cx, ids!(hagency_review)).visible());
            assert!(panel.view.button(&cx, ids!(hagency_run)).visible());
            assert!(panel.view.button(&cx, ids!(hagency_cancel)).visible());
            assert_eq!(panel.notice_text, crate::i18n::tr(STARTUP_FAILED));
            assert_ne!(panel.confirmation_redraw, NextFrame::default());
            // Recovery is explicit and reinstalls the same card. It does not
            // synthesize or execute an original saved management command.
            panel.lease = Some(lease());
            panel.install_script_source(&mut cx, ROOT).unwrap();
            assert!(hagency_root_installed(&card));
            assert_eq!(std::fs::read(&saved).unwrap(), original);
            panel.stop(&mut cx);
        }
    }

    #[test]
    fn native_hagency_recovery_page_shows_the_reason_and_nothing_to_review() {
        let (mut cx, mut panel, _directory) = fixture();
        panel.notice(&mut cx, "management_package_required");
        panel.present_review_controls(&mut cx);
        assert!(panel.view.view(&cx, ids!(hagency_review)).visible());
        assert!(panel.view.button(&cx, ids!(hagency_run)).visible());
        assert!(panel.view.button(&cx, ids!(hagency_cancel)).visible());
        assert_eq!(
            panel.view.label(&cx, ids!(hagency_review.reason)).text(),
            "management_package_required"
        );
        // The page states the reason itself; the line under it stays hidden,
        // also for a message that arrives while the page shows.
        assert!(!panel.view.widget(&cx, ids!(notice)).visible());
        panel.notice(&mut cx, "management_session_required");
        assert_eq!(
            panel.view.label(&cx, ids!(hagency_review.reason)).text(),
            "management_session_required"
        );
        assert!(!panel.view.widget(&cx, ids!(notice)).visible());
        // No list of permissions is left to expand: the person could not
        // change any of it.
        assert!(panel.view.widget(&cx, ids!(hagency_review.permission_accounts)).is_empty());
        assert!(panel.review_notice.is_empty() || !panel.review_notice.contains("hagency."));
    }

    #[test]
    fn native_hagency_ended_session_starts_again_by_itself_but_not_in_a_loop() {
        let (mut cx, mut panel, _directory) = fixture();
        let ended = || {
            rinx_miniapp_core::SessionAuthority::default().issue(
                InstanceId {
                    app: octosense_app_contract::hagency::APP_ID.into(),
                    account: "@owner:example.org".into(),
                    room: None,
                    generation: 1,
                },
                Default::default(),
                Default::default(),
                Instant::now(),
            )
        };
        panel.lease = Some(ended());
        panel.pump(&mut cx);
        // The panel tried to start again instead of asking for Run. No account
        // is signed in here, so that start is refused and the page says why.
        assert!(panel.renewed.is_some());
        assert_ne!(panel.notice_text, crate::i18n::tr("Session ended. Review and run again."));
        if panel.lease.is_none() {
            assert!(!panel.notice_text.is_empty());
            assert!(panel.view.view(&cx, ids!(hagency_review)).visible());
            assert_eq!(
                panel.view.label(&cx, ids!(hagency_review.reason)).text(),
                panel.notice_text
            );
        }
        // A session that ends again within the minute stays ended.
        panel.lease = Some(ended());
        panel.pump(&mut cx);
        assert!(panel.lease.is_none());
        assert_eq!(panel.notice_text, crate::i18n::tr("Session ended."));
        assert!(panel.view.view(&cx, ids!(hagency_review)).visible());
        assert!(panel.view.button(&cx, ids!(hagency_run)).visible());
    }

    #[test]
    fn native_hagency_startup_diagnostic_is_localized_and_imported_roots_are_unchanged() {
        assert_eq!(
            crate::i18n::text_for(crate::i18n::Language::English, STARTUP_FAILED),
            STARTUP_FAILED
        );
        let chinese = crate::i18n::text_for(crate::i18n::Language::Chinese, STARTUP_FAILED);
        assert_ne!(chinese, STARTUP_FAILED);
        assert!(chinese.contains("重试") && chinese.contains("请求"));
        let (mut cx, mut panel, _directory) = fixture();
        panel.package = None;
        panel
            .install_script_source(&mut cx, "only := Label{text: \"Other app\"}")
            .unwrap();
        assert!(!hagency_root_installed(&panel.view.splash(&cx, ids!(card))));
        panel.stop(&mut cx);
    }

    #[test]
    fn shipped_hagency_bundle_uses_paced_spinners_and_deduplicates_pool_meta() {
        makepad_widgets::widget_async::set_splash_bail_on_uncaught_error(true);
        makepad_widgets::widget_async::register_splash_isolate_mod(crate::theme::script_mod);
        makepad_widgets::widget_async::register_splash_isolate_mod(crate::i18n::script_mod);
        makepad_widgets::widget_async::register_splash_isolate_mod(|vm| {
            crate::shared::paced_spinner::script_mod(vm);
        });
        makepad_widgets::widget_async::register_splash_isolate_mod(|vm| {
            crate::miniapps::design::script_mod(vm);
        });
        let source = include_str!("../../apps/hagency/bundle/main.splash");
        assert!(
            !source.contains("mod.widgets.LoadingSpinner"),
            "shipped bundle must use PacedLoadingSpinner rather than raw 120Hz LoadingSpinner"
        );
        assert!(source.contains("mod.widgets.PacedLoadingSpinner"));
        let manifest = octosense_app_contract::parse(include_str!(
            "../../apps/hagency/bundle/manifest.json"
        ))
        .unwrap();
        let (mut cx, mut panel, directory) = fixture();
        panel.lease = Some(lease());
        let card = panel.view.splash(&cx, ids!(card));
        card.set_sandbox_dir(&mut cx, Some(directory.path().join("sandbox")));
        card.set_storage_quota(&mut cx, Some(1024 * 1024));
        card.set_host_caps(&mut cx, manifest.capabilities.clone());
        card.set_policy(&mut cx, Some(vec![]), Some(50_000_000));
        card.set_time_budget(&mut cx, Some(SYSTEM_APP_TIME_BUDGET));
        let started = std::time::Instant::now();
        panel
            .install_script_source(&mut cx, source)
            .expect("shipped Hagency bundle must install cleanly with PacedLoadingSpinner");
        let eval_ms = started.elapsed().as_millis();
        eprintln!("shipped hagency bundle Splash install: {eval_ms} ms");
        assert!(hagency_root_installed(&card));
        panel.stop(&mut cx);

        // Now drive a real 6-pool owner boot + Resources navigation inside a rooted Splash VM
        // (matching agent_capabilities_tests so ui.heading / ui.content resolve in cx.widget_tree()).
        let card = cx.with_vm(|vm| {
            vm.bx.captured_errors = Some(Vec::new());
            let value = vm.eval(script! {use mod.prelude.widgets.* use mod.widgets.* Splash{width:Fill height:Fill}});
            let widget = WidgetRef::script_from_value(vm, value);
            widget.register_as_ui_root(vm);
            assert!(vm.take_errors().is_empty());
            widget.as_splash()
        });
        card.set_sandbox_dir(&mut cx, Some(directory.path().join("sandbox")));
        card.set_storage_quota(&mut cx, Some(1024 * 1024));
        card.set_host_caps(&mut cx, manifest.capabilities);
        card.set_policy(&mut cx, Some(vec![]), Some(50_000_000));
        card.set_time_budget(&mut cx, Some(SYSTEM_APP_TIME_BUDGET));
        let harness = format!(
            "{source}\nlet perf_probe_connect = fn(){{ A.connect() }}\nlet perf_probe_resources = fn(){{ A.navigate(\"resources\") }}\n"
        );
        card.set_text(&mut cx, &harness);
        assert!(hagency_root_installed(&card));
        assert!(
            !cx.widget_tree()
                .find_within(card.widget_uid(), ids!(heading))
                .is_empty(),
            "widget tree must materialize heading before calling script helpers"
        );
        let heap = card.isolate_heap_key(&mut cx).unwrap();

        let mut resources = Vec::new();
        let mut connections = Vec::new();
        let mut pools = Vec::new();
        for i in 1..=6 {
            let rid = format!("resource_{i}");
            let cid = format!("pool_{i}");
            resources.push(serde_json::json!({
                "id": rid,
                "revision": format!("rev-{i}"),
                "model": "gpt-5.3-codex",
                "framework": "codex",
                "reasoning": "medium",
                "published": true,
                "capabilities": ["coding"],
                "localName": {"name": format!("Pool {i}"), "revision": 1},
                "budget": {
                    "remainingTokens": 8_000_000,
                    "reserved": 2_000_000,
                    "pool": {"ceiling": 10_000_000, "committed": 2_000_000, "period": "monthly"},
                    "seat": {"quota": 50_000_000}
                },
                "usage": {"spent": 100_000, "spend_period_key": "2026-12"}
            }));
            connections.push(serde_json::json!({
                "id": cid,
                "label": format!("Pool {i}"),
                "resourceId": format!("resource_{i}"),
                "ownerMxid": "@owner:example.org",
                "coordinatorMxid": "@owner:example.org",
                "executorDeviceId": "device-1",
                "executorGeneration": 1,
                "state": "admitted",
                "runtime": "codex",
                "capabilities": ["coding"],
                "verification": null
            }));
            pools.push(serde_json::json!({
                "id": format!("pool_{i}"),
                "label": format!("Pool {i}"),
                "ownerMxid": "@owner:example.org",
                "revision": 1,
                "grantRevision": 1,
                "publishedTokens": 10_000_000,
                "perRequestTokens": 2_500_000,
                "currentPeriodEndMs": 1_800_000_000_000i64,
                "canRequest": true,
                "blockingReason": null,
                "capabilities": ["coding"]
            }));
        }

        let mut service_counts = std::collections::HashMap::<String, usize>::new();
        let mut peak_batch = 0usize;
        let drain = |cx: &mut Cx,
                     service_counts: &mut std::collections::HashMap<String, usize>,
                     peak_batch: &mut usize| {
            for _ in 0..40 {
                let batch = take_splash_host_requests_for(&[heap]);
                if batch.is_empty() {
                    break;
                }
                *peak_batch = (*peak_batch).max(batch.len());
                for req in batch {
                    *service_counts.entry(req.service.clone()).or_default() += 1;
                    let reply = match req.service.as_str() {
                        "hagency.session" => serde_json::json!({
                            "protocol": "hagency-management-v1",
                            "account": "@owner:example.org",
                            "administrator": "@owner:example.org",
                            "device": "device-1",
                            "deviceGeneration": 1,
                            "canAdmitResources": true,
                            "features": ["resource-pool-agents-v1", "pool-grant-succession-v1"]
                        }),
                        "hagency.intent.pending" => serde_json::json!({"commands": []}),
                        "hagency.accounts.list" => serde_json::json!({
                            "protocol": "hagency-management-v1",
                            "accounts": [{
                                "id": "acct_1",
                                "resourceCount": 6,
                                "readiness": "subscription",
                                "kind": "local_configuration",
                                "runtime": "codex",
                                "state": "active",
                                "revision": "rev-1"
                            }],
                            "account": null,
                            "resources": [],
                            "nextAfter": null
                        }),
                        "hagency.resources.list" => serde_json::json!({"resources": resources, "nextAfter": null}),
                        "hagency.connections.list" => serde_json::json!({"items": connections, "nextAfter": null, "observedAtMs": 1_796_230_000_000i64}),
                        "hagency.pools.list" => serde_json::json!({"items": pools, "nextAfter": null}),
                        "hagency.pools.agents.list" => serde_json::json!({"items": [], "nextAfter": null}),
                        "hagency.shared_approvals.list" => serde_json::json!({"approvals": []}),
                        "hagency.tool_approvals.list" => serde_json::json!({"approvals": [], "observedAtMs": 1_796_230_000_000i64, "nextAfter": null}),
                        "hagency.alerts.list" => serde_json::json!({"alerts": [], "nextAfter": null}),
                        "hagency.stopped.list" => serde_json::json!({"dispatches": [], "nextAfter": null}),
                        "hagency.workspaces.list" => serde_json::json!({"workspaces": [], "nextAfter": null}),
                        _ => serde_json::json!({}),
                    };
                    splash_host_respond(cx, heap, req.req_id, Ok(&reply.to_string()));
                }
                cx.handle_script_tasks();
            }
        };

        assert!(card.call_script_fn(&mut cx, id!(perf_probe_connect), &[]));
        cx.handle_script_tasks();
        drain(&mut cx, &mut service_counts, &mut peak_batch);

        if service_counts.get("hagency.resources.list").copied().unwrap_or(0) == 0 {
            assert!(card.call_script_fn(&mut cx, id!(perf_probe_resources), &[]));
            cx.handle_script_tasks();
            drain(&mut cx, &mut service_counts, &mut peak_batch);
        }
        eprintln!("shipped hagency Splash 6-pool RPC counts={service_counts:?} peak_batch={peak_batch}");
        assert_eq!(
            service_counts.get("hagency.resources.list").copied().unwrap_or(0),
            1,
            "resources list should load once"
        );
        assert_eq!(
            service_counts.get("hagency.shared_approvals.list").copied().unwrap_or(0),
            1,
            "shared_approvals.list must be deduplicated to 1 call across 6 pools"
        );
        assert_eq!(
            service_counts.get("hagency.tool_approvals.list").copied().unwrap_or(0),
            6,
            "each pool checks its own tool approvals once"
        );
        assert_eq!(
            service_counts.get("hagency.alerts.list").copied().unwrap_or(0),
            6
        );
        assert_eq!(
            service_counts.get("hagency.stopped.list").copied().unwrap_or(0),
            6
        );
        assert_eq!(
            service_counts.get("hagency.workspaces.list").copied().unwrap_or(0),
            6
        );
        assert!(
            peak_batch >= 4,
            "pool_meta_load must issue concurrent RPCs (peak_batch={peak_batch})"
        );
        card.set_text(&mut cx, "");
    }

    #[test]
    fn shipped_hagency_welcome_connect_feedback_and_error_copy() {
        makepad_widgets::widget_async::register_splash_isolate_mod(crate::theme::script_mod);
        makepad_widgets::widget_async::register_splash_isolate_mod(crate::i18n::script_mod);
        makepad_widgets::widget_async::register_splash_isolate_mod(|vm| {
            crate::shared::paced_spinner::script_mod(vm);
        });
        makepad_widgets::widget_async::register_splash_isolate_mod(|vm| {
            crate::miniapps::design::script_mod(vm);
        });

        let directory = Directory::new();
        // Verify the shipped bundle manifest digest matches apps/hagency/bundle/.
        let _pkg = Package::load_builtin(octosense_app_contract::hagency::APP_ID, directory.path())
            .expect("shipped Hagency bundle manifest digest must match");
        let manifest = octosense_app_contract::parse(include_str!(
            "../../apps/hagency/bundle/manifest.json"
        ))
        .unwrap();
        let raw_source = include_str!("../../apps/hagency/bundle/main.splash");

        for cn in [false, true] {
            let localized = if cn {
                raw_source.replace("if mod.rinx_i18n.language() == \"zh-CN\"", "if true")
            } else {
                raw_source.replace("if mod.rinx_i18n.language() == \"zh-CN\"", "if false")
            };
            let instrumented = localized.replacen(
                "if !mod.rinx_theme.reloading() {",
                "let _connect_timers = []\nlet start_timeout = fn(delay, cb){ _connect_timers.push({delay: delay cb: cb}) }\nif !mod.rinx_theme.reloading() {",
                1,
            );
            assert!(instrumented.contains("let _connect_timers = []"));
            let harness = format!(
                r#"{instrumented}
let cf_redraw = fn(){{ A.redraw() }}
let cf_connect = fn(){{ A.connect() }}
let cf_fire_last_timer = fn(){{
    let n = _connect_timers.len()
    assert(n > 0)
    let t = _connect_timers[n - 1]
    assert(t.delay == 0.3)
    t.cb()
}}
let cf_reset_welcome = fn(){{
    H.ready = false H.busy = false H.needs_signin = false H.notice = "" H.page = "overview"
    H.connecting = false H.connect_hold = false
    A.redraw()
}}
let cf_check_errors = fn(){{
    let fallback = A.error_text("unknown_connect_code_xyz")
    let cases = [
        ["owner_daemon_unavailable", A.t("The Hagency hosting service on this computer isn’t running. Click Hosting at the top right to start it, then try again.", "这台电脑上的 Hagency 托管服务未运行。请点击右上角「资源托管」启动服务后重试。")],
        ["owner_daemon_management_required", A.t("The Hagency hosting service on this computer isn’t running. Click Hosting at the top right to start it, then try again.", "这台电脑上的 Hagency 托管服务未运行。请点击右上角「资源托管」启动服务后重试。")],
        ["matrix_authorization_unavailable", A.t("Couldn’t verify your current Matrix session with the server. Check your network connection and try again.", "暂时无法向 Matrix 服务器验证当前登录会话。请检查网络连接后重试。")],
        ["matrix_authorization_required", A.t("Your Matrix sign-in needs to be refreshed. Sign in again, then reconnect Hagency.", "当前 Matrix 登录状态已失效，请重新登录账号后再连接 Hagency。")],
        ["matrix_oauth_sign_in_required", A.t("Your Matrix sign-in needs to be refreshed. Sign in again, then reconnect Hagency.", "当前 Matrix 登录状态已失效，请重新登录账号后再连接 Hagency。")],
        ["matrix_sign_in_required", A.t("Your Matrix sign-in needs to be refreshed. Sign in again, then reconnect Hagency.", "当前 Matrix 登录状态已失效，请重新登录账号后再连接 Hagency。")],
        ["unsupported_hagency_issuer", A.t("This Matrix server’s authentication service is not configured for Hagency.", "当前 Matrix 服务器的认证服务尚未适配 Hagency。")],
    ]
    for pair in cases {{
        let got = A.error_text(pair[0])
        assert(got == pair[1] && got != fallback)
    }}
}}
let cf_assert_ready_and_noop_timer = fn(){{
    assert(H.ready && !H.connecting && !H.connect_hold && !A.connect_pending())
    let seq_before = H.redraw_seq
    let t = _connect_timers[_connect_timers.len() - 1]
    assert(t.delay == 0.3)
    t.cb()
    assert(H.redraw_seq == seq_before && H.ready && !H.connect_hold)
}}
"#
            );

            let (mut cx, mut panel, _dir) = fixture();
            panel.lease = Some(lease());
            let card = cx.with_vm(|vm| {
                vm.bx.captured_errors = Some(Vec::new());
                let value = vm.eval(script! {use mod.prelude.widgets.* use mod.widgets.* Splash{width:Fill height:Fill}});
                let widget = WidgetRef::script_from_value(vm, value);
                widget.register_as_ui_root(vm);
                assert!(vm.take_errors().is_empty());
                widget.as_splash()
            });
            card.set_sandbox_dir(&mut cx, Some(directory.path().join(format!("sb-{cn}"))));
            card.set_storage_quota(&mut cx, Some(1024 * 1024));
            card.set_host_caps(&mut cx, manifest.capabilities.clone());
            card.set_policy(&mut cx, Some(vec![]), Some(50_000_000));
            card.set_time_budget(&mut cx, Some(SYSTEM_APP_TIME_BUDGET));
            card.set_text(&mut cx, &harness);
            assert!(hagency_root_installed(&card));
            assert!(
                !cx.widget_tree()
                    .find_within(card.widget_uid(), ids!(heading))
                    .is_empty(),
                "cn={cn}: widget tree must materialize heading before calling script helpers"
            );
            assert!(card.last_errors().is_empty(), "cn={cn}: {:?}", card.last_errors());
            let heap = card.isolate_heap_key(&mut cx).unwrap();

            let connect_label = if cn { "使用当前账号连接" } else { "Connect with my account" };
            let connecting_label = if cn { "正在连接…" } else { "Connecting…" };
            let daemon_msg = if cn {
                "这台电脑上的 Hagency 托管服务未运行。请点击右上角「资源托管」启动服务后重试。"
            } else {
                "The Hagency hosting service on this computer isn’t running. Click Hosting at the top right to start it, then try again."
            };
            let reauth_notice = if cn {
                "Hagency 需要重新登录。"
            } else {
                "A fresh sign-in is needed for Hagency."
            };

            // 1. Initial !H.ready state: retry button enabled with connect label; notice hidden.
            assert!(card.call_script_fn(&mut cx, id!(cf_redraw), &[]));
            cx.handle_script_tasks();
            let retry = cx.widget_tree().find_within(card.widget_uid(), ids!(retry));
            assert!(!retry.is_empty(), "cn={cn}: retry button missing");
            assert!(retry.borrow::<crate::miniapps::design::MiniAppButton>().unwrap().enabled());
            assert_eq!(retry.text(), connect_label);
            let notice = cx.widget_tree().find_within(card.widget_uid(), ids!(notice));
            assert!(!notice.visible(), "cn={cn}: notice should start hidden");

            // 2. Start connecting: retry disabled + "Connecting…", notice visible + "Connecting…", duplicate call ignored.
            assert!(card.call_script_fn(&mut cx, id!(cf_connect), &[]));
            cx.handle_script_tasks();
            let reqs = take_splash_host_requests_for(&[heap]);
            assert_eq!(reqs.len(), 1);
            assert_eq!(reqs[0].service, "hagency.session");
            let retry = cx.widget_tree().find_within(card.widget_uid(), ids!(retry));
            assert!(!retry.borrow::<crate::miniapps::design::MiniAppButton>().unwrap().enabled());
            assert_eq!(retry.text(), connecting_label);
            let notice = cx.widget_tree().find_within(card.widget_uid(), ids!(notice));
            assert!(notice.visible());
            assert_eq!(notice.text(), connecting_label);
            assert!(card.call_script_fn(&mut cx, id!(cf_connect), &[]));
            cx.handle_script_tasks();
            assert!(take_splash_host_requests_for(&[heap]).is_empty(), "duplicate A.connect must not send another RPC");

            // 3. Fast <1ms failure with owner_daemon_unavailable holds connecting UI until 0.3s timer fires.
            splash_host_respond(&mut cx, heap, reqs[0].req_id, Err("owner_daemon_unavailable"));
            cx.handle_script_tasks();
            let retry = cx.widget_tree().find_within(card.widget_uid(), ids!(retry));
            assert!(!retry.borrow::<crate::miniapps::design::MiniAppButton>().unwrap().enabled());
            assert_eq!(retry.text(), connecting_label);
            let notice = cx.widget_tree().find_within(card.widget_uid(), ids!(notice));
            assert!(notice.visible());
            assert_eq!(notice.text(), connecting_label);

            // Firing 0.3s timer releases hold and reveals dedicated hosting-service error.
            assert!(card.call_script_fn(&mut cx, id!(cf_fire_last_timer), &[]));
            cx.handle_script_tasks();
            let retry = cx.widget_tree().find_within(card.widget_uid(), ids!(retry));
            assert!(retry.borrow::<crate::miniapps::design::MiniAppButton>().unwrap().enabled());
            assert_eq!(retry.text(), connect_label);
            let notice = cx.widget_tree().find_within(card.widget_uid(), ids!(notice));
            assert!(notice.visible());
            assert_eq!(notice.text(), daemon_msg);

            // 4. Dedicated mappings for hosting, Matrix auth, and unsupported issuer.
            assert!(card.call_script_fn(&mut cx, id!(cf_check_errors), &[]));
            cx.handle_script_tasks();
            assert!(card.last_errors().is_empty(), "cn={cn}: {:?}", card.last_errors());

            // 5. native_resume_missing immediately clears connect_hold and shows enabled signin_again.
            assert!(card.call_script_fn(&mut cx, id!(cf_connect), &[]));
            cx.handle_script_tasks();
            let reqs = take_splash_host_requests_for(&[heap]);
            assert_eq!(reqs.len(), 1);
            splash_host_respond(&mut cx, heap, reqs[0].req_id, Err("native_resume_missing"));
            cx.handle_script_tasks();
            let signin = cx.widget_tree().find_within(card.widget_uid(), ids!(signin_again));
            assert!(!signin.is_empty(), "cn={cn}: signin_again button must appear immediately");
            assert!(signin.borrow::<crate::miniapps::design::MiniAppButton>().unwrap().enabled());
            let notice = cx.widget_tree().find_within(card.widget_uid(), ids!(notice));
            assert!(notice.visible());
            assert_eq!(notice.text(), reauth_notice);

            // 6. Connect success clears hold at 0ms and later 0.3s timer is a no-op.
            assert!(card.call_script_fn(&mut cx, id!(cf_reset_welcome), &[]));
            cx.handle_script_tasks();
            assert!(card.call_script_fn(&mut cx, id!(cf_connect), &[]));
            cx.handle_script_tasks();
            let reqs = take_splash_host_requests_for(&[heap]);
            assert_eq!(reqs.len(), 1);
            let ok_session = serde_json::json!({
                "protocol": "hagency-management-v1",
                "account": "@owner:example.org",
                "administrator": "@owner:example.org",
                "device": "device-1",
                "deviceGeneration": 1,
                "canAdmitResources": true,
                "features": []
            });
            splash_host_respond(&mut cx, heap, reqs[0].req_id, Ok(&ok_session.to_string()));
            cx.handle_script_tasks();
            // Drain any follow-up initial reads if issued, then check ready + no-op timer.
            let _ = take_splash_host_requests_for(&[heap]);
            assert!(card.call_script_fn(&mut cx, id!(cf_assert_ready_and_noop_timer), &[]));
            cx.handle_script_tasks();
            assert!(card.last_errors().is_empty(), "cn={cn}: {:?}", card.last_errors());
            card.set_text(&mut cx, "");
        }
    }
}
