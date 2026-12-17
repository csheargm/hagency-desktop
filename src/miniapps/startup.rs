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
