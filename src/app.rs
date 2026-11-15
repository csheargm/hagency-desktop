//! The top-level application content.
//!
//! See `handle_startup()` for the first code that runs on app startup.

use crate::hagency::work_review::{WorkReviewAction,WorkReviewWidgetRefExt};
use crate::settings::device_sessions::DeviceSessionsWidgetRefExt;
use crate::home::reaction_picker::{ReactionPickerAction, ReactionPickerWidgetRefExt};
use crate::moderation_modal::{ModerationModalAction, ModerationModalWidgetRefExt};
#[cfg(feature = "agent_chat")]
use crate::agent_chat::approval_inbox::{ApprovalInboxAction, ApprovalInboxWidgetRefExt};
use crate::agent_access::{AgentAccessAction, AgentAccessPanelWidgetRefExt};
use std::{
    cell::RefCell,
    collections::{hash_map::DefaultHasher, HashMap},
    hash::{Hash, Hasher},
    time::Duration,
};
use makepad_widgets::*;
use crate::matrix_links::Controller as MatrixLinkController;
use matrix_sdk::{RoomState, ruma::{OwnedEventId, OwnedRoomId, OwnedUserId, RoomId}};
use serde::{Deserialize, Serialize};
use crate::{
    block_user_modal::{BlockUserModalAction, BlockUserModalWidgetRefExt},
    avatar_cache::clear_avatar_cache, room_preview_cache::clear_room_preview_cache, home::{
        account_menu::{AccountMenuAction, AccountMenuWidgetRefExt},
        event_source_modal::{EventSourceModalAction, EventSourceModalWidgetRefExt}, invite_modal::{InviteModalAction, InviteModalWidgetRefExt}, main_desktop_ui::MainDesktopUiAction, navigation_tab_bar::{NavigationBarAction, SelectedTab}, new_message_context_menu::NewMessageContextMenuWidgetRefExt, room_context_menu::RoomContextMenuWidgetRefExt, room_screen::{InviteAction, MessageAction, clear_timeline_states, invalidate_single_timeline_state}, rooms_list::{RoomsListAction, RoomsListRef, RoomsListUpdate, clear_all_invited_rooms, enqueue_rooms_list_update}
    }, join_leave_room_modal::{
        JoinLeaveModalKind, JoinLeaveRoomModalAction, JoinLeaveRoomModalWidgetRefExt
    }, login::login_screen::{LoginAction, LoginScreenWidgetRefExt}, logout::logout_confirm_modal::{LogoutAction, LogoutConfirmModalAction, LogoutConfirmModalWidgetRefExt}, persistence, profile::user_profile_cache::clear_user_profile_cache, room::BasicRoomDetails, settings::app_preferences::{AppPreferences, UiZoom}, shared::{confirmation_modal::{ConfirmationModalContent, ConfirmationModalWidgetRefExt}, context_menu::{ContextMenuClosed, menu_position_margin}, image_viewer::{ImageViewerAction, ImageViewerWidgetRefExt, LoadState}, popup_list::{PopupKind, enqueue_popup_notification}}, sliding_sync::{DirectMessageRoomAction, MatrixRequest, TimelineKind, current_user_id, submit_async_request}, utils::RoomNameId, verification::{VerificationAction, ScopedVerificationAction}, verification_modal::{
        VerificationModalAction,
        VerificationModalWidgetRefExt,
    }
};
use crate::shared::file_upload_modal::{FileUploadModalWidgetRefExt, FileUploadModalAction};
use crate::shared::web_browser::{WebBrowserAction, WebBrowserWidgetRefExt};
use crate::shared::web_browser_window::WebBrowserWindowHostWidgetRefExt;
#[cfg(feature = "agent_chat")]
use crate::agent_chat::ops::ui::{AgentOpsAction, AgentOpsPanelWidgetRefExt};
use crate::moments::ui::{MomentsAction, MomentsPanelWidgetRefExt};
use crate::octoscript_apps::{MiniAppsAction, MiniAppsPanelWidgetRefExt};
use crate::miniapps::window::MiniAppsWindowHostWidgetRefExt;
use crate::miniapps::side::MiniAppsSideRegionWidgetRefExt;
use crate::hagency::ui::{HagencyAction, HagencyPanelWidgetRefExt};
use crate::settings::theme_studio::{ThemeStudioAction, ThemeStudioWidgetRefExt};
use crate::article_app::{ArticleAction, ArticlePanelWidgetRefExt};
use crate::mini_app::{MiniAppAction, MiniAppPanelWidgetRefExt};
use crate::forwarding::{ForwardAction, ForwardPanelWidgetRefExt};
use crate::home::sidebar_action_menu::{SidebarMenuAction, SidebarActionMenuWidgetRefExt};
use crate::home::room_history::{RoomHistoryAction, RoomHistoryPanelWidgetRefExt};
use crate::home::space_management::{SpaceManagementAction, SpaceManagementPanelWidgetRefExt};

/// The app's content without a window, so an OctoSense host can seat it in its
/// own pane (`crate::module`). The standalone window's body holds the same widget.
mod embedded_content {
    use makepad_widgets::*;
    script_mod! {
        use mod.prelude.widgets.*
        use mod.widgets.*

        mod.widgets.RinxContent = View {
            width: Fill, height: Fill
            flow: Overlay
            overlay_container := mod.widgets.RinxOverlay {}
            login_screen_view := View {
                login_screen := LoginScreen {}
            }
            PopupList {}
            app_tooltip := CalloutTooltip {}
            // The avatar hover card: no scrim, so it never blocks the UI under it.
            avatar_hover_card := AvatarHoverCard {}
        }
    }
}

mod account_overlay {
    use makepad_widgets::*;
    const MODAL_CAPTION_PADDING: f64 = if cfg!(target_os = "macos") { 32.0 } else { 0.0 };
    #[derive(Script, ScriptHook, Widget)]
    pub struct AccountOverlay {
        #[deref] view: View,
    }

    impl Widget for AccountOverlay {
        fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
            // Keep the signed-out workspace from reacting to anything but
            // teardown. A hidden View below still drops actions (Makepad holds
            // them for hidden subtrees), so widgets there may never see
            // ClearAppState: session state must be cleared by
            // `clear_session_ui`, which replaces this whole subtree.
            let clearing = matches!(event, Event::Actions(actions) if actions.iter().any(|action|
                matches!(action.downcast_ref(), Some(super::LogoutAction::ClearAppState { .. }))));
            if self.view.visible() || clearing {
                self.view.handle_event(cx, event, scope);
            }
        }

        fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
            self.view.draw_walk(cx, scope, walk)
        }
    }

    script_mod! {
        use mod.prelude.widgets.*
        use mod.widgets.*

        mod.widgets.RinxOverlay = #(AccountOverlay::register_widget(vm)) {
                ..mod.widgets.View
                width: Fill, height: Fill,
                flow: Overlay,

                home_screen_view := View {
                    visible: false
                    home_screen := HomeScreen {}
                }
                join_leave_modal := Modal {
                    content := JoinLeaveRoomModal {}
                }
                work_review_modal := Modal {can_dismiss:false content := WorkReview {}}
                image_viewer_modal := Modal {
                    content := ImageViewer {}
                }
                theme_studio_modal := Modal {can_dismiss: false content := ThemeStudio {}}
                web_browser_modal := Modal {can_dismiss: false content := WebBrowser {}}
                
                // The popup that lets the user select users to mention, rooms to link,
                // or a slash command to run (via kbd triggers like '@', '#', '/').
                mention_popup := MentionablePopup { }

                // Context menus should be shown in front of other UI elements,
                // but behind verification modals.
                new_message_context_menu := NewMessageContextMenu { }
                moderation_modal := Modal {can_dismiss: false content := ModerationModal {}}
                reaction_picker_modal := Modal {can_dismiss: false content := ReactionPicker {}}
                room_context_menu := RoomContextMenu { }
                sidebar_action_menu := SidebarActionMenu {}

                // The account menu popup, anchored at the desktop rail's
                // bottom-left button. Same self-positioning overlay pattern.
                account_menu := AccountMenu { }

                // A modal to confirm sending out an invite to a room.
                invite_confirmation_modal := Modal {
                    content := PositiveConfirmationModal {
                        buttons_view +: { accept_button +: {
                            draw_icon +: { svg: (ICON_INVITE) }
                            icon_walk: Walk{width: 28, height: Fit, margin: Inset{left: -10, right: 2} }
                        } }
                    }
                }

                // Show the logout confirmation modal.
                logout_confirm_modal := Modal {
                    content := LogoutConfirmModal {}
                }

                // Show the event source modal (View Source for messages).
                event_source_modal := Modal {
                    content := EventSourceModal {}
                }

                // Show incoming verification requests in front of the aforementioned UI elements.
                verification_modal := Modal {
                    can_dismiss: false,
                    content := VerificationModal {}
                }
                tsp_verification_modal := Modal {
                    content := TspVerificationModal {}
                }

                approval_inbox_modal := Modal {can_dismiss: false content := ApprovalInbox {}}
                agent_access_modal := Modal {can_dismiss: false content := AgentAccessPanel {}}
                space_management_modal := Modal {can_dismiss: false content := SpaceManagementPanel {}}
                new_room_modal := Modal {can_dismiss: false content := NewRoomDialog {}}
                hagency_management_modal := Modal {can_dismiss: false content := SolidView {
                    width: Fill height: Fill flow: Down
                    padding: Inset{top: mod.widgets.SAFE_INSET_PAD_TOP + #(MODAL_CAPTION_PADDING) left: 0 right: 0 bottom: 0}
                    draw_bg.color: mod.widgets.RINX_PAGE
                    close := RinxBackButton {margin: Inset{left: 16 top: 8}}
                    management := HagencyPanel {}
                }}

                // Creation completion can open an invitation without closing
                // the wizard. Draw it after its parent so it owns pointer hits.
                invite_modal := Modal {
                    content := InviteModal {}
                }

                // A generic modal to confirm any positive action.
                positive_confirmation_modal := Modal {
                    content := PositiveConfirmationModal {}
                }

                // A modal to confirm any deletion/removal action.
                delete_confirmation_modal := Modal {
                    content := NegativeConfirmationModal {}
                }

                // A modal to confirm blocking or unblocking a user.
                block_user_modal := Modal {
                    content := BlockUserModal {}
                }

                // A modal to preview and confirm file uploads.
                file_upload_modal := Modal {
                    content := FileUploadModal {}
                }

                article_app_modal := Modal {can_dismiss: false content := ArticlePanel {}}
                octoscript_apps_modal := Modal {can_dismiss: false content := MiniAppsPanel {
                    padding: Inset{top: mod.widgets.SAFE_INSET_PAD_TOP + #(MODAL_CAPTION_PADDING) + 12 right: 20 bottom: 20 left: 20}
                }}
                // The assistant's read and send requests: answered only here.
                assistant_sheet_modal := Modal {can_dismiss: false content := AssistantSheet {}}
                mini_app_modal := Modal {
                    can_dismiss: false
                    content := MiniAppPanel {}
                }
                forward_modal := Modal {
                    can_dismiss: false
                    content := ForwardPanel {}
                }
                agent_ops_modal := Modal {can_dismiss: false content := AgentOpsPanel {}}
                moments_modal := Modal {can_dismiss: false content := MomentsPanel {}}
                room_history_modal := Modal {
                    can_dismiss: false
                    content := RoomHistoryPanel {}
                }

                // Last, so it opens above the mini-app panel whose buttons open it.
                create_agent_modal := Modal {can_dismiss: false content := CreateAgentDialog {}}
        }
    }
}

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    load_all_resources() do #(App::script_component(vm)) {
        ui: Root {
            // Not a window itself: builds the separate Moments window on demand.
            moments_window_host := MomentsWindowHost {}
            // Likewise the article editor's window.
            article_window_host := ArticleWindowHost {}
            web_browser_window_host := WebBrowserWindowHost {}
            mini_apps_window_host := MiniAppsWindowHost {}

            main_window := Window {
                window.inner_size: vec2(1280, 800)
                window.title: "Hagency"
                pass.clear_color: #FFFFFF00
                caption_bar +: {
                    draw_bg.color: mod.widgets.RINX_PAGE
                    caption_label +: {
                        label +: {
                            draw_text +: { color: mod.widgets.RINX_INK }
                            text: "Hagency"
                        }
                    }
                }

                body +: {
                    // Only the top part of safe area inset padding is applied here,
                    // since we don't have any bar or anything on the top.
                    // The other sides are handled by widgets that might draw in those areas,
                    // like the NavigationTabBar or room screen content.
                    padding: Inset{
                        top: (mod.widgets.SAFE_INSET_PAD_TOP),
                        bottom: 0,
                        left: 0,
                        right: 0,
                    }
                    keyboard_min_shift: 12.0

                    content := RinxContent {}
                } // end of body
            }
        }
    }
}

#[cfg(feature = "standalone")]
app_main!(App);

#[derive(Script)]
pub struct App {
    #[rust] matrix_link_navigation: MatrixLinkController,
    #[live] ui: WidgetRef,
    #[rust] ui_session: Option<crate::matrix_context::SessionPin>,
    /// Hosted inside OctoSense: `ui` is the window-less `RinxContent`, and the host
    /// owns the window, its geometry and menus.
    #[rust] embedded: bool,
    /// Startup has run: a host forwards its own `Startup` after `create_embedded` ran it.
    #[rust] started: bool,
    /// Hosted on a desktop host: Moments and the article editor in the host's
    /// own windows (see `hosted_window`).
    #[rust] hosted_windows: Vec<(HostedWindow, WidgetRef)>,
    /// The top-level app state, shared across various parts of the app.
    #[rust] app_state: AppState,
    /// The window title last set (window_title); recomputed so a renamed account shows.
    #[rust] window_title: std::cell::RefCell<String>,
    /// Polls pending Agent permission requests while signed in, so the owner
    /// is told within the request's two-minute window wherever they are.
    #[rust] approvals_timer: Timer,
    #[rust] lifecycle: AppLifecycle,
    /// A resume of hosting that Desktop paused at its last quit is running.
    #[rust] hosting_resume: bool,
    /// The details of a room we're waiting on to be loaded so that we can navigate to it.
    /// This can be either a room we're waiting to join, or one we're waiting to be invited to.
    /// Also includes an optional room ID to be closed once the awaited room has been loaded.
    #[rust] waiting_to_navigate_to_room: Option<(BasicRoomDetails, Option<OwnedRoomId>)>,
    /// Preserve the exact signup event while its invitation is accepted/synced.
    #[rust] pending_signup_navigation: Option<(crate::miniapps::palpo::SignupApprovalTarget, std::time::Instant)>,
}

impl ScriptHook for App {
    /// After a hot-reload update, refresh the login/home screen visibility.
    fn on_after_reload(&mut self, vm: &mut ScriptVm) {
        vm.with_cx_mut(|cx| {
            self.update_login_visibility(cx);
        });
    }

    /// After initial creation, set the global singletons for app-level shared widgets. (the PopupList and the mention autocomplete popup).
    fn on_after_new(&mut self, vm: &mut ScriptVm) {
        vm.with_cx_mut(|cx| {
            crate::shared::popup_list::set_global_popup_list(cx, &self.ui);
            crate::shared::mention_popup::set_global_mention_popup(cx, &self.ui);
            crate::profile::hover_card::set_global_hover_card(cx, &self.ui);
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_trace_writer(
    output: impl std::io::Write + Send + 'static,
) -> (tracing_appender::non_blocking::NonBlocking, tracing_appender::non_blocking::WorkerGuard) {
    tracing_appender::non_blocking::NonBlockingBuilder::default()
        .buffered_lines_limit(1024)
        .lossy(true)
        .finish(output)
}

pub(crate) fn init_tracing() {
    // only init logging/tracing once.
    //
    // We silence a few overly noisy SDK logs:
    // * `matrix_sdk::latest_events` emits a per-room info log whenever it skips computing a `LatestEventValue`.
    // * the timeline warns about "No avatar changes to update" on every user's display name change.
    // Note that this can still be overridden by setting RUST_LOG, e.g. `RUST_LOG=matrix_sdk::latest_events=info`
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(
            "info,matrix_sdk::latest_events=warn,matrix_sdk_ui::timeline::tasks=error",
        ));
    let subscriber = tracing_subscriber::fmt().with_env_filter(filter);
    #[cfg(not(target_arch = "wasm32"))]
    {
        // The global subscriber outlives individual standalone or embedded App widgets.
        static LOGGER: std::sync::OnceLock<Option<tracing_appender::non_blocking::WorkerGuard>> =
            std::sync::OnceLock::new();
        LOGGER.get_or_init(|| {
            let (writer, guard) = native_trace_writer(std::io::stdout());
            subscriber.with_writer(writer).try_init().ok().map(|()| guard)
        });
    }
    #[cfg(target_arch = "wasm32")]
    let _ = subscriber.try_init();
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        if self.started { return; }
        self.started = true;
        // TODO(R4): app.rs is over budget; this belongs in a miniapps routing module.
        crate::profile::profile_route::set_side_host(self.docks_mini_apps());
        self.approvals_timer = cx.start_interval(crate::hagency::pending_approvals::POLL_SECONDS);
        crate::hagency::owner_dashboard::register_host_accessibility(cx);
        // Run-status lines this desktop's hosted Agents post follow the UI language.
        ::hagency::agent_run_controls::set_status_text(crate::home::agent_run_card::status_label);
        init_tracing();
        // An update may have left the hosting service at this app's former executable.
        let _ = std::thread::Builder::new()
            .name("owner-hosting-service".into())
            .spawn(crate::hagency::hosting::follow_renamed_executable);

        // On iOS (and potentially other devices), there is a very low limit
        // (albeit a soft limit) on max file descriptors, as little as 256.
        // We increase that preemptively to avoid running out later due to sqlite ops.
        #[cfg(unix)]
        unsafe {
            let mut rlim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut rlim) == 0 && rlim.rlim_cur < 4096 {
                let new_soft = (4096 as libc::rlim_t).min(rlim.rlim_max);
                let bumped = libc::rlimit { rlim_cur: new_soft, rlim_max: rlim.rlim_max };
                libc::setrlimit(libc::RLIMIT_NOFILE, &bumped);
            }
        }

        // Initialize the project directory here from the main UI thread
        // such that background threads/tasks will be able to can access it.
        let _app_data_dir = crate::app_data_dir();
        log!("App::handle_startup(): app_data_dir: {:?}", _app_data_dir);
        // Where this build reads its images and fonts. A packaged build must name a folder
        // that travels with it; the installer check reads this line.
        match makepad_widgets::makepad_platform::app_meta::package_dir() {
            Some(dir) => log!("App::handle_startup(): resources: packaged in {:?}", dir),
            None => log!("App::handle_startup(): resources: source checkout"),
        }

        if !self.embedded {
            if let Err(e) = persistence::load_window_state(self.ui.window(cx, ids!(main_window)), cx) {
                error!("Failed to load window state: {}", e);
            }
            #[cfg(target_os = "macos")]
            self.install_macos_menu(cx);
        }

        self.update_login_visibility(cx);

        log!("App::Startup: starting matrix sdk loop");
        // The Matrix runtime is process-wide; a reopened hosted instance keeps it.
        let _tokio_rt_handle = match crate::sliding_sync::start_matrix_tokio() {
            Ok(handle) => handle,
            Err(e) => { error!("Failed to start the Matrix runtime: {e}"); return; }
        };

        #[cfg(feature = "tsp")] {
            log!("App::Startup: initializing TSP (Trust Spanning Protocol) module.");
            crate::tsp::tsp_init(_tokio_rt_handle).unwrap();
        }

        crate::temp_storage::schedule_temp_dir_cleanup();
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        // TODO(R4): app.rs is over budget; session-chrome hooks (title, login visibility) belong in their own module.
        crate::shared::attachment_download::handle_share_actions(actions);
        for action in actions {if let Some(review)=action.downcast_ref::<WorkReviewAction>() {
            let modal=self.ui.modal(cx,ids!(work_review_modal));let view=self.ui.work_review(cx,ids!(work_review_modal.content));
            match review {WorkReviewAction::Open(context) if context.session.is_current()=>{view.open(cx,context.clone());modal.open(cx);},WorkReviewAction::Close=>{view.clear(cx);modal.close(cx);},_=>{}}
        }}
        crate::memory_budget::process_completed_decodes(cx, actions);
        // TODO(R4): app.rs is over budget; Hagency action observers (bring_agent, plus_menu) belong in one hagency::observe hook.
        crate::hagency::bring_agent::observe(actions);
        for action in actions {
            if let Some(crate::sliding_sync::TimelineCacheEvicted(kind, channel)) = action.downcast_ref() {
                crate::home::room_screen::release_cached_timeline_history(kind, *channel);
            }
        }
        if self.ui.button(cx, ids!(hagency_management_modal.content.close)).clicked(actions) {
            cx.action(HagencyAction::Close);
        }
        for action in actions {
            match action.downcast_ref::<crate::hagency::owner_dashboard::HostingAction>() {
                Some(crate::hagency::owner_dashboard::HostingAction::KeepRunning(keep)) => {
                    self.app_state.app_prefs.keep_hosting_after_quit = *keep;
                    self.app_state.app_prefs.on_hosting_changed(cx);
                }
                Some(crate::hagency::owner_dashboard::HostingAction::Resumed { origin, owner, settled }) => {
                    self.hosting_resume = false;
                    if *settled && crate::sliding_sync::get_client().is_some_and(|client|
                        client.user_id().is_some_and(|id| id.as_str() == owner) && client.homeserver().as_str() == origin)
                    {
                        self.app_state.app_prefs.hosting_paused_on_quit = false;
                        self.app_state.app_prefs.hosting_paused_origins.remove(origin);
                        self.app_state.app_prefs.on_hosting_changed(cx);
                    }
                }
                None => {}
            }
        }
        let invite_confirmation_modal_content = self.ui.confirmation_modal(cx, ids!(invite_confirmation_modal.content));
        if let Some(_accepted) = invite_confirmation_modal_content.closed(actions) {
            self.ui.modal(cx, ids!(invite_confirmation_modal)).close(cx);
        }

        let delete_confirmation_modal_content = self.ui.confirmation_modal(cx, ids!(delete_confirmation_modal.content));
        if let Some(_accepted) = delete_confirmation_modal_content.closed(actions) {
            self.ui.modal(cx, ids!(delete_confirmation_modal)).close(cx);
        }

        let positive_confirmation_modal_content = self.ui.confirmation_modal(cx, ids!(positive_confirmation_modal.content));
        if let Some(_accepted) = positive_confirmation_modal_content.closed(actions) {
            self.ui.modal(cx, ids!(positive_confirmation_modal)).close(cx);
        }

        for action in actions {
            let effects = self.matrix_link_navigation.observe_navigation(action);
            self.apply_matrix_link_effects(cx, effects);
            if let Some(link) = action.downcast_ref::<crate::matrix_links::LinkAction>() {
                let effects = self.matrix_link_navigation.action(link);
                self.apply_matrix_link_effects(cx, effects);
            }
            if let Some(update) = action.downcast_ref::<crate::hagency::pending_approvals::PendingApprovalsUpdate>() {
                if crate::hagency::pending_approvals::apply(cx, update) {
                    cx.action(crate::hagency::pending_approvals::PendingApprovalsChanged);
                    self.ui.redraw(cx);
                }
            }
            if let Some(update) = action.downcast_ref::<crate::hagency::pending_approvals::LocalApprovalsUpdate>() {
                if crate::hagency::pending_approvals::apply_local(cx, update) {
                    cx.action(crate::hagency::pending_approvals::PendingApprovalsChanged);
                    self.ui.redraw(cx);
                }
            }
            if let Some(update) = action.downcast_ref::<crate::hagency::pending_admissions::PendingAdmissionsUpdate>() {
                if crate::hagency::pending_admissions::apply(cx, update) {
                    self.ui.redraw(cx);
                }
            }
            if let Some(decided) = action.downcast_ref::<crate::hagency::pending_approvals::PendingApprovalDecided>() {
                crate::hagency::pending_approvals::apply_decided(decided);
                self.ui.redraw(cx);
            }
            // Agent questions: a card's click produced an answer to send, an
            // answer was sent (or not), or cards arrived from the room.
            if let Some(request) = action.downcast_ref::<crate::hagency::run_controls::Requested>()
            {
                crate::hagency::run_controls::send(request.clone());
            }
            if let Some(sent) = action.downcast_ref::<crate::hagency::run_controls::Sent>()
                && crate::hagency::run_controls::sent(sent)
            {
                cx.action(crate::hagency::pending_questions::PendingQuestionsChanged);
                self.ui.redraw(cx);
            }
            if let Some(request) = action.downcast_ref::<crate::hagency::pending_questions::QuestionAnswerRequested>() {
                crate::hagency::pending_questions::send(request.clone());
            }
            if let Some(sent) = action.downcast_ref::<crate::hagency::pending_questions::QuestionAnswerSent>()
                && crate::hagency::pending_questions::sent(sent)
            {
                if sent.result.is_err() {
                    enqueue_popup_notification(
                        crate::i18n::tr("Could not send the answer. Please try again."),
                        PopupKind::Error,
                        Some(8.0),
                    );
                }
                cx.action(crate::hagency::pending_questions::PendingQuestionsChanged);
                self.ui.redraw(cx);
            }
            if action.downcast_ref::<crate::hagency::pending_questions::PendingQuestionsChanged>().is_some() {
                for (_, agent_name) in crate::hagency::pending_questions::take_announcements() {
                    let text = crate::hagency::pending_questions::announcement(&agent_name);
                    enqueue_popup_notification(text.clone(), PopupKind::Info, Some(20.0));
                    // A no-op on backends without system notifications.
                    crate::jit_compat::show_notification(cx, &agent_name, &text);
                }
                self.ui.redraw(cx);
            }
            if let Some(action) = action.downcast_ref::<crate::accounts::AccountAction>() {
                if !crate::sliding_sync::account_changing() {
                    self.persist_runtime_state(cx, "account switch");
                    let target = match action {
                        crate::accounts::AccountAction::Select(user) => Some(user.clone()),
                        crate::accounts::AccountAction::Add | crate::accounts::AccountAction::Reauthenticate => None,
                    };
                    let already_active = target.as_ref().is_some_and(|user| current_user_id().as_ref() == Some(user));
                    if !already_active && (if matches!(action,crate::accounts::AccountAction::Reauthenticate) { crate::sliding_sync::request_reauthenticate() } else { crate::sliding_sync::request_account_change(target) }) {
                        self.preserve_reader_session(cx);
                        self.app_state.logged_in = false;
                        self.update_login_visibility(cx);
                        cx.action(LoginAction::Status { title: crate::i18n::tr("Switching Account").into(), status: crate::i18n::tr("Finishing the previous session…").into() });
                    }
                    self.ui.redraw(cx);
                }
                continue;
            }
            if let Some(action) = action.downcast_ref::<ThemeStudioAction>() {
                let modal = self.ui.modal(cx, ids!(theme_studio_modal));
                self.ui
                    .theme_studio(cx, ids!(theme_studio_modal.content))
                    .action(cx, modal, action);
                continue;
            }
            if let Some(action) = action.downcast_ref::<WebBrowserAction>() {
                if !action.allowed() { continue; }
                let modal = self.ui.modal(cx, ids!(web_browser_modal));
                if matches!(action, WebBrowserAction::Close) {
                    self.close_web_browser(cx);
                    self.close_hosted_window(cx, HostedWindow::WebBrowser, true);
                } else if self.docks_mini_apps() {
                    let window = self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host));
                    if window.is_open() {
                        window.web_action(cx, action);
                    } else {
                        self.ui.mini_apps_side_region(cx, ids!(mini_apps_side)).web_action(cx, action);
                    }
                } else if let Some(panel) = self.hosted_window(cx, HostedWindow::WebBrowser) {
                    panel.as_web_browser().action(cx, ModalRef::default(), action);
                } else {
                    self.ui.web_browser(cx, ids!(web_browser_modal.content)).action(cx, modal, action);
                }
                continue;
            }
            if let Some(AppStateAction::RoomLoadedSuccessfully { room_name_id, is_invite: false }) = action.downcast_ref() {
                self.resume_signup_navigation(cx, room_name_id, current_user_id().as_deref());
            }
            // Opening a hidden conversation is explicit on both mobile and desktop.
            // Mobile selection does not emit the desktop RoomFocused action.
            if let RoomsListAction::Selected(room) = action.as_widget_action().cast() {
                if self.pending_signup_navigation.as_ref().is_some_and(|(target, _)| target.room_id != *room.room_id()) {
                    self.cancel_signup_navigation();
                }
                // Mobile selection does not emit `RoomFocused`: this is the room shown now.
                crate::assistant::set_current_room(Some(room.room_name()));
                if crate::home::chat_actions::restore(room.room_id()) {
                    cx.action(crate::home::chat_actions::ChatVisibilityChanged);
                }
            }
            match action.downcast_ref() {
                Some(LogoutConfirmModalAction::Open) => {
                    self.ui.logout_confirm_modal(cx, ids!(logout_confirm_modal.content)).reset_state(cx);
                    self.ui.modal(cx, ids!(logout_confirm_modal)).open(cx);
                    continue;
                },
                Some(LogoutConfirmModalAction::Close { was_internal, .. }) => {
                    if *was_internal {
                        self.ui.modal(cx, ids!(logout_confirm_modal)).close(cx);
                    }
                    continue;
                },
                _ => {}
            }

            match action.downcast_ref() {
                Some(LogoutAction::LogoutSuccess { epoch, .. }) if *epoch == crate::account_session::epoch() => {
                    robius_speech::cancel_all();
                    self.app_state.logged_in = false;
                    self.ui.modal(cx, ids!(logout_confirm_modal)).close(cx);
                    self.ui.login_screen(cx, ids!(login_screen_view.login_screen)).reset_after_login_success(cx);
                    self.update_login_visibility(cx);
                    self.ui.redraw(cx);
                    continue;
                }
                _ => {}
            }

            if let Some(ready) = action.downcast_ref::<SessionReady>() {
                if !ready.session.is_current() { continue; }
                self.ui_session = Some(ready.session.clone());
                self.app_state = ready.app_state.clone();
                self.app_state.logged_in = true;
                self.app_state.agent_access.normalize();
                self.app_state.app_prefs.broadcast_all(cx);
                cx.action(MainDesktopUiAction::LoadDockFromAppState);
                crate::shared::recent_emojis::restore_recent_emojis(cx, ready.session.owner(), self.app_state.recent_emojis.clone());
                cx.action(LoginAction::LoginSuccess);
                self.ui.login_screen(cx, ids!(login_screen_view.login_screen)).reset_after_login_success(cx);
                SignalToUI::set_ui_signal();
                // Restore only previously enabled local Room runtimes after the
                // SDK has established this account, even when opening Chats.
                if let Err(code) = crate::hagency::backend::Service::for_current() {
                    error!("Could not initialize Hagency runtime recovery: {code}");
                }
                self.update_login_visibility(cx);
                self.ui.redraw(cx);
                if let Some(account) = current_user_id() {
                    match crate::shared::web_browser_session::ReaderSession::load(&account) {
                        Ok(session) if !session.tabs.is_empty() => cx.action(WebBrowserAction::Restore { session, account: Some(account) }),
                        Ok(_) => {},
                        Err(error) => error!("Could not restore reader tabs: {error}"),
                    }
                }
                continue;
            }

            // If a login failure occurs mid-session (e.g., an expired/revoked token detected
            // by `handle_session_changes`), navigate back to the login screen.
            // When not yet logged in, the login_screen widget handles displaying the failure modal.
            if let Some(LoginAction::LoginFailure(_)) = action.downcast_ref() {
                crate::article_app::invalidate_sessions();
                crate::octoscript_apps::invalidate_sessions();
                self.close_mini_apps(cx);
                let modal = self.ui.modal(cx, ids!(article_app_modal));
                self.ui.article_panel(cx, ids!(article_app_modal.content)).action(cx, modal, &ArticleAction::Close);
                self.article_window_host(cx).close(cx);
                if self.app_state.logged_in {
                    log!("Received LoginAction::LoginFailure while logged in; showing login screen.");
                    self.clear_session_ui(cx);
                    self.update_login_visibility(cx);
                    self.ui.redraw(cx);
                }
                // Do NOT continue here — let the action propagate to the LoginScreen widget,
                // which will open the login_status_modal to show the failure message.
            }

            if let Some(action) = action.downcast_ref::<crate::hagency::create_agent::CreateAgentAction>() {
                use crate::hagency::create_agent::CreateAgentDialogWidgetRefExt;
                let modal = self.ui.modal(cx, ids!(create_agent_modal));
                self.ui.create_agent_dialog(cx, ids!(create_agent_modal.content)).action(cx, modal, action);
                continue;
            }
            #[cfg(feature = "agent_chat")]
            if let Some(action) = action.downcast_ref::<ApprovalInboxAction>() {
                let modal = self.ui.modal(cx, ids!(approval_inbox_modal));
                self.ui.approval_inbox(cx, ids!(approval_inbox_modal.content)).action(cx, modal, action, &self.app_state);
                if matches!(action, ApprovalInboxAction::Saved) {self.persist_runtime_state(cx, "approval discovery");}
            }
            if let Some(action) = action.downcast_ref::<AgentAccessAction>() {
                let modal = self.ui.modal(cx, ids!(agent_access_modal));
                self.ui.agent_access_panel(cx, ids!(agent_access_modal.content)).action(cx, modal, action, &self.app_state.agent_access);
                if matches!(action, AgentAccessAction::Changed) {self.persist_runtime_state(cx, "agent access");cx.redraw_all();}
            }
            if let Some(action) = action.downcast_ref::<crate::home::new_room_dialog::NewRoomAction>() {
                use crate::home::new_room_dialog::NewRoomDialogWidgetRefExt;
                let modal = self.ui.modal(cx, ids!(new_room_modal));
                self.ui.new_room_dialog(cx, ids!(new_room_modal.content)).action(cx, modal, action);
            }
            if let Some(action) = action.downcast_ref::<SpaceManagementAction>() {
                let modal = self.ui.modal(cx, ids!(space_management_modal));
                self.ui.space_management_panel(cx, ids!(space_management_modal.content)).action(cx, modal, action);
            }
            #[cfg(feature = "agent_chat")]
            if let Some(action) = action.downcast_ref::<AgentOpsAction>() {
                let modal = self.ui.modal(cx, ids!(agent_ops_modal));
                self.ui.agent_ops_panel(cx, ids!(agent_ops_modal.content)).action(cx, modal, action);
            }
            // Desktop Moments is routed by HomeScreen into the chat dock.
            // Mobile keeps its full-screen navigation surface.
            if let Some(action) = action.downcast_ref::<MomentsAction>() {
                let modal = self.ui.modal(cx, ids!(moments_modal));
                if matches!(action, MomentsAction::Close) {
                    self.ui.moments_panel(cx, ids!(moments_modal.content)).action(cx, Some(&modal), action);
                    self.moments_window_host(cx).close(cx);
                    self.close_hosted_window(cx, HostedWindow::Moments, true);
                } else if !crate::home::home_screen::effective_is_desktop(cx) {
                    self.ui.moments_panel(cx, ids!(moments_modal.content)).action(cx, Some(&modal), action);
                }
            }
            if let Some(action) = action.downcast_ref::<RoomHistoryAction>() {
                let modal = self.ui.modal(cx, ids!(room_history_modal));
                self.ui.room_history_panel(cx, ids!(room_history_modal.content)).action(cx, modal, action);
            }
            if let Some(action) = action.downcast_ref::<ForwardAction>() {
                let modal = self.ui.modal(cx, ids!(forward_modal));
                self.ui.forward_panel(cx, ids!(forward_modal.content)).action(cx, modal, action);
                continue;
            }
            // Desktop articles and editing share the mini-app dock. Mobile uses a modal.
            if let Some(action) = action.downcast_ref::<ArticleAction>() {
                if let ArticleAction::Read { room, event } = action {
                    cx.action(WebBrowserAction::ReadArticle { room: room.clone(), event: event.clone() });
                    continue;
                }
                let modal = self.ui.modal(cx, ids!(article_app_modal));
                let window_host = self.article_window_host(cx);
                if matches!(action, ArticleAction::Close) {
                    self.ui.mini_apps_side_region(cx, ids!(mini_apps_side)).article_action(cx, action);
                    self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host)).article_action(cx, action);
                    self.ui.article_panel(cx, ids!(article_app_modal.content)).action(cx, modal, action);
                    window_host.close(cx);
                    self.close_hosted_window(cx, HostedWindow::Article, true);
                } else if self.docks_mini_apps() {
                    let window = self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host));
                    if window.is_open() {
                        window.article_action(cx, action);
                    } else {
                        self.ui.mini_apps_side_region(cx, ids!(mini_apps_side)).article_action(cx, action);
                    }
                } else if let Some(panel) = self.hosted_window(cx, HostedWindow::Article) {
                    panel.as_article_panel().action(cx, ModalRef::default(), action);
                } else {
                    self.ui.article_panel(cx, ids!(article_app_modal.content)).action(cx, modal, action);
                }
                continue;
            }
            if let Some(action) = action.downcast_ref::<crate::assistant::AssistantAction>() {
                use crate::assistant::{AssistantAction, sheet::AssistantSheetWidgetRefExt};
                let modal = self.ui.modal(cx, ids!(assistant_sheet_modal));
                let sheet = self.ui.assistant_sheet(cx, ids!(assistant_sheet_modal.content));
                match action {
                    AssistantAction::ShowPrompt(prompt) => {
                        sheet.show(cx, prompt);
                        modal.open(cx);
                    }
                    AssistantAction::HidePrompt => {
                        sheet.hide(cx);
                        modal.close(cx);
                    }
                    AssistantAction::AccountChanged => crate::assistant::account_changed_on_ui(cx),
                    AssistantAction::GrantsChanged => {}
                }
                continue;
            }
            // TODO(R4): app.rs is over budget; move workspace routing of
            // profiles, readers and articles into a miniapps routing module.
            if let Some(crate::profile::profile_route::ShowProfileInSide(info)) = action.downcast_ref() {
                if self.docks_mini_apps() {
                    let window = self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host));
                    let host = if window.is_open() {window.workspace(cx)} else {self.ui.mini_apps_side_region(cx, ids!(mini_apps_side))};
                    host.show_profile(cx, info);
                }
                continue;
            }
            if let Some(chat) = action.downcast_ref::<crate::hagency::ui::OpenAgentChat>() {
                crate::hagency::ui::open_agent_chat(cx, chat.room_id.clone());
                continue;
            }
            if let Some(action) = action.downcast_ref::<crate::hagency::ui::HagencyAction>() {
                if matches!(action,HagencyAction::NewProject) {
                    cx.action(SpaceManagementAction::Open{parent:None});continue;
                }
                // Management opens beside chat; it never replaces the chat dock.
                if self.docks_mini_apps() {
                    self.dock_hagency_action(cx, action);
                } else {
                    let modal = self.ui.modal(cx, ids!(hagency_management_modal));
                    self.ui.hagency_panel(cx, ids!(hagency_management_modal.content.management)).action(cx, action);
                    if matches!(action, HagencyAction::Close) {modal.close(cx);} else {modal.open(cx);}
                }
                continue;
            }
            if let Some(crate::miniapps::side::MiniAppsSideAction::PopOut) = action.downcast_ref() {
                self.pop_out_mini_app(cx);
                continue;
            }
            if let Some(crate::miniapps::window::MiniAppsWindowAction::DockBack(window)) = action.downcast_ref() {
                self.dock_back_mini_app(cx, *window);
                continue;
            }
            if let Some(action) = action.downcast_ref::<MiniAppsAction>() {
                #[cfg(feature = "agent_chat")]
                if let MiniAppsAction::OpenToolApprovals(target) = action {
                    if current_user_id().as_ref() == Some(&target.account) {
                        self.cancel_signup_navigation();
                        self.leave_mini_apps(cx);
                        cx.action(ApprovalInboxAction::Open { project:Some(target.project_room_id.clone()) });
                    }
                    continue;
                }
                if let MiniAppsAction::OpenSignupApproval(target) = action {
                    if current_user_id().as_ref() == Some(&target.account) {
                        self.waiting_to_navigate_to_room = None;
                        self.leave_mini_apps(cx);
                        let room = RoomNameId::empty(target.room_id.clone());
                        if cx.get_global::<RoomsListRef>().get_room_state(&target.room_id) == Some(RoomState::Joined) {
                            self.pending_signup_navigation = None;
                            cx.action(NavigationBarAction::GoToHome);
                            cx.action(RoomHistoryAction::Jump { room, event: target.event_id.clone() });
                        } else {
                            self.pending_signup_navigation = Some((target.clone(), std::time::Instant::now()));
                            self.navigate_to_room(cx, None, &BasicRoomDetails::RoomId(room));
                        }
                    }
                    continue;
                }
                if let MiniAppsAction::OpenActionsRoom(target) = action {
                    if current_user_id().as_ref() == Some(&target.account) {
                        self.cancel_signup_navigation();
                        self.leave_mini_apps(cx);
                        cx.action(NavigationBarAction::GoToHome);
                        let room = cx.get_global::<RoomsListRef>().get_room_name(&target.room_id)
                            .unwrap_or_else(|| RoomNameId::new(matrix_sdk::RoomDisplayName::Named("My Actions".into()), target.room_id.clone()));
                        self.navigate_to_room(cx, None, &BasicRoomDetails::RoomId(room));
                    }
                    continue;
                }
                if let MiniAppsAction::OpenAgentChat(target) = action {
                    let account = current_user_id();
                    let state = cx.get_global::<RoomsListRef>().get_room_state(&target.room_id);
                    if let Err(message) = self.open_agent_chat(cx, target, account.as_deref(), state) {
                        enqueue_popup_notification(message, PopupKind::Info, None);
                    }
                    continue;
                }
                let modal = self.ui.modal(cx, ids!(octoscript_apps_modal));
                // Docked tabs and the pop-out window close their own apps; this
                // Close comes from the full-screen panel.
                if matches!(action, MiniAppsAction::Close) {
                    self.leave_mini_apps(cx);
                } else if self.docks_mini_apps() {
                    self.dock_mini_apps_action(cx, action);
                } else if let Some(panel) = self.hosted_window(cx, HostedWindow::MiniApps) {
                    panel.as_mini_apps_panel().action(cx, ModalRef::default(), action);
                } else {
                    self.ui.mini_apps_panel(cx, ids!(octoscript_apps_modal.content)).action(cx, modal, action);
                }
                continue;
            }
            if let Some(action) = action.downcast_ref::<MiniAppAction>() {
                if self.docks_mini_apps() {
                    if let MiniAppAction::Open { app, .. } = action {
                        if let Ok(url) = url::Url::parse(&app.url) {
                            if matches!(url.scheme(), "http" | "https") {
                                cx.action(WebBrowserAction::Open(url));
                                continue;
                            }
                        }
                    }
                }
                let modal = self.ui.modal(cx, ids!(mini_app_modal));
                self.ui.mini_app_panel(cx, ids!(mini_app_modal.content)).action(cx, modal, action);
                continue;
            }

            // Handle actions for the file upload modal.
            if let Some(action) = action.downcast_ref::<FileUploadModalAction>() {
                let outer_modal = self.ui.modal(cx, ids!(file_upload_modal));
                self.ui.file_upload_modal(cx, ids!(file_upload_modal.content))
                    .handle_file_previewer_action(cx, outer_modal, action);
                continue;
            }

            if let Some(action) = action.downcast_ref::<ModerationModalAction>() {
                match action {
                    ModerationModalAction::Open(request) => {
                        self.ui.moderation_modal(cx, ids!(moderation_modal.content)).set_info(cx, request.clone());
                        self.ui.modal(cx, ids!(moderation_modal)).open(cx);
                    }
                    ModerationModalAction::Close => self.ui.modal(cx, ids!(moderation_modal)).close(cx),
                }
                continue;
            }
            if let Some(action) = action.downcast_ref::<ReactionPickerAction>() {
                let modal = self.ui.modal(cx, ids!(reaction_picker_modal));
                match action {
                    ReactionPickerAction::Open { details, own_reactions } => {
                        self.ui.reaction_picker(cx, ids!(reaction_picker_modal.content)).show(cx, details.clone(), own_reactions);
                        modal.open(cx);
                    }
                    ReactionPickerAction::Close => modal.close(cx),
                }
            }

            // Handle an action requesting to open the new message context menu.
            if let MessageAction::OpenMessageContextMenu { details, abs_pos, own_reactions } = action.as_widget_action().cast() {
                self.ui.callout_tooltip(cx, ids!(app_tooltip)).hide(cx);
                let new_message_context_menu = self.ui.new_message_context_menu(cx, ids!(new_message_context_menu));
                let expected_dimensions = new_message_context_menu.show(cx, details, &own_reactions);
                // Use the overlay container's rect (not the window's) to correctly position
                // the context menu relative to the body area, which excludes the caption bar.
                let rect = self.ui.widget(cx, ids!(overlay_container)).area().rect(cx);
                let margin = menu_position_margin(rect, abs_pos, expected_dimensions);
                let mut main_content_view = new_message_context_menu.view(cx, ids!(main_content));
                script_apply_eval!(cx, main_content_view, {
                    margin: #(margin)
                });
                self.ui.redraw(cx);
                continue;
            }

            // Handle an action requesting to open the account menu. Unlike the context
            // menus, `pos` is the desired BOTTOM-left corner of the card (the button sits
            // low in the rail), so we subtract the card height to grow it upward.
            if let Some(AccountMenuAction::Open { pos }) = action.downcast_ref::<AccountMenuAction>() {
                self.ui.callout_tooltip(cx, ids!(app_tooltip)).hide(cx);
                let account_menu = self.ui.account_menu(cx, ids!(account_menu));
                let expected_dimensions = account_menu.show(cx);
                let rect = self.ui.widget(cx, ids!(overlay_container)).area().rect(cx);
                let pos_x = (pos.x - rect.pos.x).min(rect.size.x - expected_dimensions.x).max(0.0);
                let pos_y = (pos.y - expected_dimensions.y - rect.pos.y)
                    .min(rect.size.y - expected_dimensions.y)
                    .max(0.0);
                let margin = Inset { left: pos_x, top: pos_y, right: 0.0, bottom: 0.0 };
                let mut main_content_view = account_menu.view(cx, ids!(main_content));
                script_apply_eval!(cx, main_content_view, {
                    margin: #(margin)
                });
                self.ui.redraw(cx);
                continue;
            }

            if let Some(SidebarMenuAction::Open {kind, pos}) = action.downcast_ref() {
                self.ui.callout_tooltip(cx, ids!(app_tooltip)).hide(cx);
                let rect = self.ui.widget(cx, ids!(overlay_container)).area().rect(cx);
                self.ui.sidebar_action_menu(cx, ids!(sidebar_action_menu)).show(cx, *kind, *pos, rect);
                self.ui.redraw(cx);
                continue;
            }

            if let Some(SidebarMenuAction::OpenProject {target, pos}) = action.downcast_ref() {
                self.ui.callout_tooltip(cx, ids!(app_tooltip)).hide(cx);
                let rect = self.ui.widget(cx, ids!(overlay_container)).area().rect(cx);
                self.ui.sidebar_action_menu(cx, ids!(sidebar_action_menu)).show_project(cx, target.clone(), *pos, rect);
                self.ui.redraw(cx);
                continue;
            }

            if let Some(SidebarMenuAction::InviteProject {target}) = action.downcast_ref() {
                // Recheck at the receiving boundary: a permission response can
                // be queued before an account transition, then delivered late.
                if target.is_current() {
                    let destination = crate::sliding_sync::get_client()
                        .and_then(|client| client.get_room(&target.space_id))
                        .and_then(|room| room.name())
                        .map(|name| RoomNameId::new(matrix_sdk::RoomDisplayName::Named(name), target.space_id.clone()))
                        .unwrap_or_else(|| RoomNameId::empty(target.space_id.clone()));
                    self.ui.invite_modal(cx, ids!(invite_modal.content)).show(cx, destination);
                    self.ui.modal(cx, ids!(invite_modal)).open(cx);
                }
                continue;
            }

            // Handle an action requesting to open the room context menu.
            if let RoomsListAction::OpenRoomContextMenu { details, pos } = action.as_widget_action().cast() {
                self.ui.callout_tooltip(cx, ids!(app_tooltip)).hide(cx);
                let room_context_menu = self.ui.room_context_menu(cx, ids!(room_context_menu));
                let expected_dimensions = room_context_menu.show(cx, details);
                // Use the overlay container's rect (not the window's) to correctly position
                // the context menu relative to the body area, which excludes the caption bar.
                let rect = self.ui.widget(cx, ids!(overlay_container)).area().rect(cx);
                let margin = menu_position_margin(rect, pos, expected_dimensions);
                let mut main_content_view = room_context_menu.view(cx, ids!(main_content));
                script_apply_eval!(cx, main_content_view, {
                    margin: #(margin)
                });
                self.ui.redraw(cx);
                continue;
            }

            if action.downcast_ref::<ContextMenuClosed>().is_some() {
                continue;
            }

            // Handle room name changes by updating all cached instances.
            if let Some(
                AppStateAction::RoomNameUpdated(new_room_name)
                | AppStateAction::RoomLoadedSuccessfully { room_name_id: new_room_name, .. }
            ) = action.downcast_ref() {
                if let Some(selected_room) = self.app_state.selected_room.as_mut() {
                    selected_room.update_room_name(new_room_name);
                }
                self.app_state.selected_tab.update_space_name(new_room_name);
                for saved in std::iter::once(&mut self.app_state.saved_dock_state_home)
                    .chain(self.app_state.saved_dock_state_per_space.values_mut())
                {
                    for room in saved.selected_room.iter_mut().chain(saved.room_order.iter_mut()) {
                        room.update_room_name(new_room_name);
                    }
                    // The tab's name is what actually gets rendered when a saved dock
                    // is loaded, so it has to be updated alongside the `SelectedRoom`.
                    for (tab_id, room) in saved.open_rooms.iter_mut() {
                        if room.update_room_name(new_room_name)
                            && let Some(DockItem::Tab { name, .. }) = saved.dock_items.get_mut(tab_id)
                        {
                            *name = room.display_name();
                        }
                    }
                }
            }

            // Handle actions that instruct us to update the top-level app state.
            match action.downcast_ref() {
                Some(AppStateAction::RoomFocused(selected_room)) => {
                    if crate::home::chat_actions::restore(selected_room.room_id()) {
                        cx.action(crate::home::chat_actions::ChatVisibilityChanged);
                    }
                    self.app_state.selected_room = Some(selected_room.clone());
                    crate::assistant::set_current_room(Some(selected_room.room_name()));
                    continue;
                }
                Some(AppStateAction::FocusNone) => {
                    self.app_state.selected_room = None;
                    crate::assistant::set_current_room(None);
                    continue;
                }
                Some(AppStateAction::UpgradedInviteToJoinedRoom { room_id, is_space }) => {
                    if let Some(selected_room) = self.app_state.selected_room.as_mut()
                        && selected_room.upgrade_invite_to_joined(room_id, *is_space)
                    {
                        self.ui.redraw(cx);
                    }
                    // Make sure that saved docks (for other spaces) get updated too.
                    for saved in std::iter::once(&mut self.app_state.saved_dock_state_home)
                        .chain(self.app_state.saved_dock_state_per_space.values_mut())
                    {
                        for room in saved.selected_room.iter_mut().chain(saved.room_order.iter_mut()) {
                            room.upgrade_invite_to_joined(room_id, *is_space);
                        }
                        // The tab's kind is what decides which screen gets shown when a saved room is loaded,
                        // so we have to change that in addition to the selected room itself.
                        for (tab_id, room) in saved.open_rooms.iter_mut() {
                            if room.upgrade_invite_to_joined(room_id, *is_space)
                                && let Some(DockItem::Tab { kind, name, .. }) = saved.dock_items.get_mut(tab_id)
                            {
                                *kind = room.dock_kind();
                                *name = room.display_name();
                            }
                        }
                    }
                    continue;
                }
                Some(AppStateAction::NavigateToRoom { room_to_close, destination_room }) => {
                    self.navigate_to_room(cx, room_to_close.as_ref(), destination_room);
                    continue;
                }
                // If we successfully loaded a room that we were waiting on,
                // we can now navigate to it and optionally close a previous room.
                Some(AppStateAction::RoomLoadedSuccessfully { room_name_id, .. }) if
                    self.waiting_to_navigate_to_room.as_ref()
                        .is_some_and(|(dr, _)| dr.room_id() == room_name_id.room_id()) =>
                {
                    log!("Loaded awaited room {room_name_id:?}, navigating to it now...");
                    if let Some((dest_room, room_to_close)) = self.waiting_to_navigate_to_room.take() {
                        self.navigate_to_room(cx, room_to_close.as_ref(), &dest_room);
                    }
                    continue;
                }
                _ => {}
            }

            // Handle actions needed to open/close the block user modal.
            match action.downcast_ref() {
                Some(BlockUserModalAction::Open(request)) => {
                    self.ui.block_user_modal(cx, ids!(block_user_modal.content))
                        .set_info(cx, request.clone());
                    self.ui.modal(cx, ids!(block_user_modal)).open(cx);
                    continue;
                }
                Some(BlockUserModalAction::Close) => {
                    self.ui.modal(cx, ids!(block_user_modal)).close(cx);
                    continue;
                }
                _ => {}
            }

            // Handle actions needed to open/close the join/leave room modal.
            match action.downcast_ref() {
                Some(JoinLeaveRoomModalAction::Open { kind, show_tip }) => {
                    self.ui
                        .join_leave_room_modal(cx, ids!(join_leave_modal.content))
                        .set_kind(cx, kind.clone(), *show_tip);
                    self.ui.modal(cx, ids!(join_leave_modal)).open(cx);
                    continue;
                }
                Some(JoinLeaveRoomModalAction::Close { was_internal, .. }) => {
                    if *was_internal {
                        self.ui.modal(cx, ids!(join_leave_modal)).close(cx);
                    }
                    continue;
                }
                _ => {}
            }

            // `VerificationAction`s come from a background thread, so they are NOT widget actions.
            // Therefore, we cannot use `as_widget_action().cast()` to match them.
            //
            // Note: other verification actions are handled by the verification modal itself.
            if let Some(scoped) = action.downcast_ref::<ScopedVerificationAction>()
                && scoped.scope.is_current()
                && let VerificationAction::RequestReceived(state) = &scoped.action {
                self.ui.verification_modal(cx, ids!(verification_modal.content))
                    .initialize_with_data(cx, state.clone());
                self.ui.modal(cx, ids!(verification_modal)).open(cx);
                continue;
            }
            if let Some(VerificationModalAction::Close) = action.downcast_ref() {
                self.ui.modal(cx, ids!(verification_modal)).close(cx);
                continue;
            }
            match action.downcast_ref() {
                Some(ImageViewerAction::Show(LoadState::Loading(_, _))) => {
                    self.ui.modal(cx, ids!(image_viewer_modal)).open(cx);
                    continue;
                }
                Some(ImageViewerAction::Hide) => {
                    self.ui.modal(cx, ids!(image_viewer_modal)).close(cx);
                    continue;
                }
                _ => {}
            }
            // Handle actions to open/close the TSP verification modal.
            #[cfg(feature = "tsp")] {
                use std::ops::Deref;
                use crate::tsp::{tsp_verification_modal::{TspVerificationModalAction, TspVerificationModalWidgetRefExt}, TspIdentityAction};

                if let Some(TspIdentityAction::ReceivedDidAssociationRequest { details, wallet_db }) = action.downcast_ref() {
                    self.ui.tsp_verification_modal(cx, ids!(tsp_verification_modal.content))
                        .initialize_with_details(cx, details.clone(), wallet_db.deref().clone());
                    self.ui.modal(cx, ids!(tsp_verification_modal)).open(cx);
                    continue;
                }
                if let Some(TspVerificationModalAction::Close) = action.downcast_ref() {
                    self.ui.modal(cx, ids!(tsp_verification_modal)).close(cx);
                    continue;
                }
            }

            // Handle a request to show the invite confirmation modal.
            if let Some(InviteAction::ShowInviteConfirmationModal(content_opt)) = action.downcast_ref() {
                if let Some(content) = content_opt.borrow_mut().take() {
                    invite_confirmation_modal_content.show(cx, content);
                    self.ui.modal(cx, ids!(invite_confirmation_modal)).open(cx);
                }
                continue;
            }

            // Handle a request to show the generic positive confirmation modal.
            if let Some(PositiveConfirmationModalAction::Show(content_opt)) = action.downcast_ref() {
                if let Some(content) = content_opt.borrow_mut().take() {
                    positive_confirmation_modal_content.show(cx, content);
                    self.ui.modal(cx, ids!(positive_confirmation_modal)).open(cx);
                }
                continue;
            }

            // Handle a request to show the delete confirmation modal.
            if let Some(ConfirmDeleteAction::Show(content_opt)) = action.downcast_ref() {
                if let Some(content) = content_opt.borrow_mut().take() {
                    self.ui.confirmation_modal(cx, ids!(delete_confirmation_modal.content)).show(cx, content);
                    self.ui.modal(cx, ids!(delete_confirmation_modal)).open(cx);
                }
                continue;
            }

            // Handle InviteModalAction to open/close the invite modal.
            match action.downcast_ref() {
                Some(InviteModalAction::Open(room_name_id)) => {
                    self.ui.invite_modal(cx, ids!(invite_modal.content)).show(cx, room_name_id.clone());
                    self.ui.modal(cx, ids!(invite_modal)).open(cx); 
                    continue;
                }
                Some(InviteModalAction::Close) => {
                    self.ui.modal(cx, ids!(invite_modal)).close(cx);
                    continue;
                }
                _ => {}
            }

            // Handle EventSourceModalAction to open/close the event source modal.
            match action.downcast_ref() {
                Some(EventSourceModalAction::Open { room_id, event_id, latest_json }) => {
                    self.ui.event_source_modal(cx, ids!(event_source_modal.content))
                        .show(cx, room_id.clone(), event_id.clone(), latest_json.clone());
                    self.ui.modal(cx, ids!(event_source_modal)).open(cx);
                    continue;
                }
                Some(EventSourceModalAction::Close) => {
                    self.ui.modal(cx, ids!(event_source_modal)).close(cx);
                    continue;
                }
                _ => {}
            }

            // Handle DirectMessageRoomActions
            match action.downcast_ref() {
                Some(DirectMessageRoomAction::FoundExisting { room_name_id, .. }) => {
                    if crate::home::home_screen::effective_is_desktop(cx) {
                        cx.action(MainDesktopUiAction::ShowChats);
                    }
                    self.navigate_to_room(cx, None, &BasicRoomDetails::RoomId(room_name_id.clone()));
                }
                Some(DirectMessageRoomAction::DidNotExist { user_profile }) => {
                    let user_profile = user_profile.clone();
                    let body_text = match &user_profile.username {
                        Some(un) if !un.is_empty() => crate::i18n::format(
                            "You don't have an existing direct message room with {name} ({user_id}).\n\nWould you like to create one now?",
                            &[("name", un.clone()), ("user_id", user_profile.user_id.to_string())],
                        ),
                        _ => crate::i18n::format(
                            "You don't have an existing direct message room with {user_id}.\n\nWould you like to create one now?",
                            &[("user_id", user_profile.user_id.to_string())],
                        ),
                    };
                    positive_confirmation_modal_content.show(
                        cx,
                        ConfirmationModalContent {
                            title_text: crate::i18n::tr("Create New Direct Message").into(),
                            body_text: body_text.into(),
                            accept_button_text: Some(crate::i18n::tr("Create DM").into()),
                            on_accept_clicked: Some(Box::new(move |_cx| {
                                submit_async_request(MatrixRequest::OpenOrCreateDirectMessage {
                                    user_profile,
                                    allow_create: true,
                                });
                                enqueue_popup_notification(
                                    crate::i18n::tr("Sending request to create DM room...\n\nThe room will be shown once it has been created by the homeserver.").to_string(),
                                    PopupKind::Info,
                                    Some(10.0),
                                );
                            })),
                            ..Default::default()
                        },
                    );
                    self.ui.modal(cx, ids!(positive_confirmation_modal)).open(cx);
                }
                Some(DirectMessageRoomAction::FailedToCreate { user_profile, error }) => {
                    enqueue_popup_notification(
                        format!("Failed to create a new DM room with {}.\n\nError: {error}", user_profile.displayable_name()),
                        PopupKind::Error,
                        None,
                    );
                }
                Some(DirectMessageRoomAction::NewlyCreated { room_name_id, .. }) => {
                    if crate::home::home_screen::effective_is_desktop(cx) {
                        cx.action(MainDesktopUiAction::ShowChats);
                    }
                    self.navigate_to_room(cx, None, &BasicRoomDetails::RoomId(room_name_id.clone()));
                }
                _ => {}
            }
        }
    }
}

impl App {
    fn preserve_reader_session(&self, cx: &mut Cx) {
        self.ui.mini_apps_side_region(cx, ids!(mini_apps_side)).reader(cx).prepare_shutdown();
        self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host)).reader(cx).prepare_shutdown();
        self.ui.web_browser_window_host(cx, ids!(web_browser_window_host)).browser(cx).prepare_shutdown();
        self.ui.web_browser(cx, ids!(web_browser_modal.content)).prepare_shutdown();
        if let Some((_, panel)) = self.hosted_windows.iter().find(|(kind, _)| *kind == HostedWindow::WebBrowser) {
            panel.as_web_browser().prepare_shutdown();
        }
    }

    fn close_web_browser(&self, cx: &mut Cx) {
        self.ui.mini_apps_side_region(cx, ids!(mini_apps_side)).web_action(cx, &WebBrowserAction::Close);
        let mini_window = self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host));
        mini_window.web_action(cx, &WebBrowserAction::Close);
        self.ui.web_browser_window_host(cx, ids!(web_browser_window_host)).close(cx);
        let modal = self.ui.modal(cx, ids!(web_browser_modal));
        self.ui.web_browser(cx, ids!(web_browser_modal.content)).action(cx, modal, &WebBrowserAction::Close);
    }

    /// Leaves full-screen panels for a chat. Both docked and floating workspace
    /// tabs retain their running apps and drafts; a desktop overlay steps aside.
    fn leave_mini_apps(&mut self, cx: &mut Cx) {
        self.ui.hagency_panel(cx, ids!(hagency_management_modal.content.management)).action(cx, &HagencyAction::Close);
        self.ui.modal(cx, ids!(hagency_management_modal)).close(cx);
        let modal = self.ui.modal(cx, ids!(octoscript_apps_modal));
        self.ui.mini_apps_panel(cx, ids!(octoscript_apps_modal.content)).action(cx, modal, &MiniAppsAction::Close);
        self.close_hosted_window(cx, HostedWindow::MiniApps, true);
        self.ui.mini_apps_side_region(cx, ids!(mini_apps_side)).reveal_chat(cx);
    }

    /// Stops every mini app, docked tabs included: on sign-out, a failed
    /// login, or the main window closing.
    fn close_mini_apps(&mut self, cx: &mut Cx) {
        self.leave_mini_apps(cx);
        self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host)).close(cx);
        self.ui.mini_apps_side_region(cx, ids!(mini_apps_side)).close_all(cx);
    }

    /// Desktop windows dock mini apps beside the chat (and can pop them all out);
    /// phones and hosted panes keep their full-screen or host-window panels.
    fn docks_mini_apps(&self) -> bool {
        !self.embedded && cfg!(any(target_os = "macos", target_os = "windows", all(target_os = "linux", not(target_env = "ohos"))))
    }

    /// Every new item follows the workspace's current host, including items
    /// opened from a main-window chat while the workspace is floating.
    fn dock_mini_apps_action(&mut self, cx: &mut Cx, action: &MiniAppsAction) {
        let window = self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host));
        let side = self.ui.mini_apps_side_region(cx, ids!(mini_apps_side));
        if window.is_open() {
            window.action(cx, action);
        } else {
            side.open(cx, action);
        }
    }

    /// Management follows the same workspace host as apps and readers.
    fn dock_hagency_action(&mut self, cx: &mut Cx, action: &HagencyAction) {
        let window = self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host));
        if window.is_open() {
            window.hagency_action(cx, action);
        } else {
            self.ui.mini_apps_side_region(cx, ids!(mini_apps_side)).hagency_action(cx, action);
        }
    }

    /// Moves every tab, still running, into the workspace window.
    fn pop_out_mini_app(&mut self, cx: &mut Cx) {
        let side = self.ui.mini_apps_side_region(cx, ids!(mini_apps_side));
        let Some(workspace) = side.take_workspace(cx) else { return };
        self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host)).adopt_workspace(cx, workspace);
    }

    fn dock_back_mini_app(&mut self, cx: &mut Cx, window: WindowId) {
        let host = self.ui.mini_apps_window_host(cx, ids!(mini_apps_window_host));
        let Some(workspace) = host.take_for_dock(cx, window) else { return };
        self.ui.mini_apps_side_region(cx, ids!(mini_apps_side)).restore_workspace(cx, workspace);
        self.ui.redraw(cx);
        // JIT PORT: upstream queues ShowWindow, which brings the window in front
        // and activates the app without re-entering AppKit from this handler.
        #[cfg(target_os = "macos")]
        self.ui.window(cx, ids!(main_window)).set_visible(cx, true);
    }

    fn sync_native_browser_overlays(&self, cx: &mut Cx) {
        let occluded = [
            ids!(file_upload_modal), ids!(octoscript_apps_modal), ids!(hagency_management_modal),
            ids!(reaction_picker_modal), ids!(moderation_modal),
        ].into_iter().any(|id| self.ui.modal(cx, id).is_open());
        // Only browsers in this content host are covered. A popped-out reader
        // remains visible in its own window, and background dock tabs stay hidden.
        self.ui.mini_apps_side_region(cx, ids!(mini_apps_side)).reader(cx)
            .set_overlay_occluded(cx, occluded);
        self.ui.web_browser(cx, ids!(web_browser_modal.content))
            .set_overlay_occluded(cx, occluded);
    }

    fn apply_matrix_link_effects(&mut self, cx: &mut Cx, effects: Vec<crate::matrix_links::Effect>) {
        use crate::matrix_links::Effect;
        for effect in effects {
            match effect {
                Effect::CloseJoin => self.ui.modal(cx, ids!(join_leave_modal)).close(cx),
                Effect::Join {ticket, details, is_space} if ticket.is_current() => {
                    self.ui.join_leave_room_modal(cx, ids!(join_leave_modal.content)).set_kind(cx,
                        JoinLeaveModalKind::JoinMatrixLink {details: *details, is_space, ticket}, false);
                    self.ui.modal(cx, ids!(join_leave_modal)).open(cx);
                }
                Effect::Navigate(navigation) if navigation.is_current() => {
                    crate::matrix_links::publish_navigation(cx, navigation);
                }
                Effect::Error(epoch, error) => crate::matrix_links::publish_error(epoch, error),
                _ => (),
            }
        }
    }

    fn clear_session_ui(&mut self, cx: &mut Cx) {
        self.ui_session = None;
        self.ui.work_review(cx,ids!(work_review_modal.content)).clear(cx);
        self.ui.modal(cx,ids!(work_review_modal)).close(cx);
        self.ui.device_sessions(cx, ids!(device_sessions)).clear(cx);
        crate::system_notifications::clear();
        self.matrix_link_navigation.cancel();
        {
            use crate::settings::crypto_settings::CryptoSettingsWidgetRefExt;
            self.ui.crypto_settings(cx, ids!(encryption_recovery)).clear(cx);
        }
        self.ui.verification_modal(cx, ids!(verification_modal.content)).clear(cx);
        self.lifecycle.last_app_state_save = None;
        self.pending_signup_navigation = None;
        self.ui.image_viewer(cx, ids!(image_viewer_modal.content)).reset(cx);
        for id in [ids!(moderation_modal), ids!(reaction_picker_modal), ids!(image_viewer_modal), ids!(file_upload_modal), ids!(invite_modal), ids!(invite_confirmation_modal), ids!(event_source_modal), ids!(positive_confirmation_modal), ids!(delete_confirmation_modal), ids!(block_user_modal), ids!(join_leave_modal), ids!(room_history_modal), ids!(tsp_verification_modal)] {
            self.ui.modal(cx, id).close(cx);
        }
        self.close_web_browser(cx);
        #[cfg(feature = "agent_chat")]
        {
            let modal = self.ui.modal(cx, ids!(approval_inbox_modal));
            self.ui.approval_inbox(cx, ids!(approval_inbox_modal.content)).action(cx, modal, &ApprovalInboxAction::Close, &self.app_state);
        }
        {
            use crate::hagency::create_agent::{CreateAgentAction, CreateAgentDialogWidgetRefExt};
            let modal = self.ui.modal(cx, ids!(create_agent_modal));
            self.ui.create_agent_dialog(cx, ids!(create_agent_modal.content)).action(cx, modal, &CreateAgentAction::Discard);
        }
        let modal = self.ui.modal(cx, ids!(agent_access_modal));
        self.ui.agent_access_panel(cx, ids!(agent_access_modal.content)).action(cx, modal, &AgentAccessAction::Close, &self.app_state.agent_access);
        crate::agent_access::publish(None, &Default::default());
        let modal = self.ui.modal(cx, ids!(space_management_modal));
        self.ui.space_management_panel(cx, ids!(space_management_modal.content)).action(cx, modal, &SpaceManagementAction::Close);
        // The New room form holds the old account's draft and request id.
        let modal = self.ui.modal(cx, ids!(new_room_modal));
        crate::home::new_room_dialog::NewRoomDialogWidgetRefExt::new_room_dialog(&self.ui, cx, ids!(new_room_modal.content)).action(cx, modal, &crate::home::new_room_dialog::NewRoomAction::Close);
        crate::assistant::set_current_room(None);
        for window in [HostedWindow::Moments, HostedWindow::Article, HostedWindow::WebBrowser, HostedWindow::MiniApps] {
            self.close_hosted_window(cx, window, true);
        }
        let modal = self.ui.modal(cx, ids!(moments_modal));
        self.ui.moments_panel(cx, ids!(moments_modal.content)).action(cx, Some(&modal), &MomentsAction::Close);
        self.moments_window_host(cx).close(cx);
        #[cfg(feature = "agent_chat")]
        {
            crate::agent_chat::reply::clear_session(cx);
            let modal = self.ui.modal(cx, ids!(agent_ops_modal));
            self.ui.agent_ops_panel(cx, ids!(agent_ops_modal.content)).action(cx, modal, &AgentOpsAction::Close);
        }
        crate::shared::agent_usage::clear_session(cx);
        self.close_mini_apps(cx);
        let modal = self.ui.modal(cx, ids!(article_app_modal));
        self.ui.article_panel(cx, ids!(article_app_modal.content)).action(cx, modal, &ArticleAction::Close);
        self.article_window_host(cx).close(cx);
        let modal = self.ui.modal(cx, ids!(mini_app_modal));
        self.ui.mini_app_panel(cx, ids!(mini_app_modal.content)).action(cx, modal, &MiniAppAction::Close);
        let modal = self.ui.modal(cx, ids!(forward_modal));
        self.ui.forward_panel(cx, ids!(forward_modal.content)).action(cx, modal, &ForwardAction::Close);
        self.ui.modal(cx, ids!(verification_modal)).close(cx);
        clear_all_app_state(cx);
        self.waiting_to_navigate_to_room = None;
        self.app_state.clear_for_session_end();
        self.app_state.app_prefs.broadcast_all(cx);
        self.replace_session_views(cx);
    }

    fn replace_session_views(&mut self, cx: &mut Cx) {
        // Keep the native window (or the host's content root). Retire the entire
        // session subtree, including lazy pages, inactive dock tabs and popups.
        let content = if self.embedded {
            self.ui.as_view()
        } else {
            self.ui.view(cx, ids!(main_window.body.content))
        };
        let Some(mut root) = content.borrow_mut() else { return };
        let Some((_, overlay)) = root.children.iter_mut().find(|(id, _)| *id == id!(overlay_container)) else { return };
        *cx.global::<RoomsListRef>() = Default::default();
        crate::home::rooms_sidebar::clear_session(cx);
        *overlay = cx.with_vm(|vm| {
            crate::shared::cached_widget::clear_session(vm);
            let value = script_eval!(vm, {mod.widgets.RinxOverlay {}});
            WidgetRef::script_from_value(vm, value)
        });
        let overlay = overlay.clone();
        let root_uid = root.widget_uid();
        drop(root);
        cx.widget_tree_mark_dirty(root_uid);
        cx.widget_tree_insert_child_deep(root_uid, id!(overlay_container), overlay.clone());
        crate::shared::mention_popup::set_global_mention_popup(cx, &overlay);
        cx.set_key_focus(Area::Empty);
        cx.redraw_all();
    }
}

/// Clears all thread-local UI caches (user profiles, invited rooms, and timeline states).
/// The `cx` parameter ensures that these thread-local caches are cleared on the main UI thread, 
fn clear_all_app_state(cx: &mut Cx) {
    crate::shared::inline_image::clear_inline_image_cache(cx);
    crate::shared::recent_emojis::clear_recent_emojis(cx);
    crate::profile::user_verification_cache::clear_user_verification_cache(cx);
    clear_user_profile_cache(cx);
    clear_all_invited_rooms(cx);
    crate::home::spaces_bar::clear_pending_updates();
    crate::home::space_lobby::clear_session();
    clear_timeline_states(cx);
    clear_avatar_cache(cx);
    clear_room_preview_cache(cx);
}

#[derive(Debug)]
struct AppLifecycle {
    is_foreground: bool,
    is_active: bool,
    last_app_state_save: Option<AppStateSaveFingerprint>,
    shutdown_started: bool,
}

impl Default for AppLifecycle {
    fn default() -> Self {
        Self {
            is_foreground: true,
            is_active: true,
            last_app_state_save: None,
            shutdown_started: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AppStateSaveFingerprint {
    user_id: OwnedUserId,
    hash: u64,
    len: usize,
}

impl AppStateSaveFingerprint {
    fn new(user_id: OwnedUserId, bytes: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self {
            user_id,
            hash: hasher.finish(),
            len: bytes.len(),
        }
    }
}

/// Registers Rinx's widgets inside an existing widget universe: the standalone
/// app after its theme and base widgets, or an OctoSense host's isolate.
/// Creates no window and does not replace the host's theme.
pub fn register_widgets(vm: &mut ScriptVm) {
    crate::i18n::install(vm);
    makepad_code_editor::script_mod(vm);
    crate::shared::script_mod(vm);
    crate::mini_app::script_mod(vm);
    crate::article_app::script_mod(vm);
    crate::octoscript_apps::script_mod(vm);
    crate::forwarding::script_mod(vm);

    #[cfg(feature = "tsp")]
    crate::tsp::script_mod(vm);
    #[cfg(not(feature = "tsp"))]
    crate::tsp_dummy::script_mod(vm);

    #[cfg(feature = "agent_chat")]
    crate::agent_chat::script_mod(vm);
    #[cfg(not(feature = "agent_chat"))]
    crate::agent_chat_dummy::script_mod(vm);

    crate::assistant::sheet::script_mod(vm);
    crate::home::account_list::script_mod(vm);
    crate::settings::script_mod(vm);
    // External integration forms share the settings input/dropdown styles.
    crate::agent_access::script_mod(vm);
    // RoomInputBar depends on these Home widgets; preload them before room::script_mod.
    crate::home::location_preview::script_mod(vm);
    crate::home::tombstone_footer::script_mod(vm);
    crate::home::editing_pane::script_mod(vm);
    crate::home::upload_progress::script_mod(vm);
    crate::room::script_mod(vm);
    crate::join_leave_room_modal::script_mod(vm);
    crate::block_user_modal::script_mod(vm);
    crate::hagency::create_agent::script_mod(vm);
    crate::moderation_modal::script_mod(vm);
    crate::verification_modal::script_mod(vm);
    crate::profile::script_mod(vm);
    crate::hagency::work_review::script_mod(vm);
    crate::hagency::issue_watch::section::script_mod(vm);
    crate::hagency::github_access::script_mod(vm);
    crate::hagency::ui::script_mod(vm);
    crate::hagency::owner_dashboard::register(vm);
    // A mini-apps host body, the docked region holding them, and the pop-out window.
    crate::miniapps::surface::script_mod(vm);
    crate::miniapps::side::script_mod(vm);
    crate::miniapps::window::script_mod(vm);
    crate::home::script_mod(vm);
    crate::login::script_mod(vm);
    crate::logout::script_mod(vm);
    account_overlay::script_mod(vm);
    embedded_content::script_mod(vm);
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> makepad_widgets::ScriptValue {
        // Order matters: base widgets first, then app widgets, then app UI.
        makepad_widgets::theme_mod(vm);
        script_eval!(vm, {
            mod.theme = mod.themes.light
        });
        crate::theme::init_standalone(vm);
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        crate::apple_fonts::install_over_theme_builds(vm); // JIT PORT: see the fn
        makepad_widgets::widgets_mod(vm);
        makepad_widgets::desktop_style::apply_widgets(vm);
        register_widgets(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        if let Event::Actions(actions) = event {
            let barriers: Vec<_> = actions.iter().filter_map(|action| match action.downcast_ref() {
                Some(LogoutAction::ClearAppState { on_clear_appstate }) => Some(on_clear_appstate),
                _ => None,
            }).collect();
            if let Some(first) = barriers.first() {
                // Deliver cleanup to the retiring widgets only. A queued navigation
                // or dock save in the same batch cannot populate the next session.
                let clear = Event::Actions(vec![Box::new(LogoutAction::ClearAppState {
                    on_clear_appstate: (*first).clone(),
                })]);
                cx.capture_actions(|cx| self.ui.handle_event(cx, &clear, &mut Scope::with_data(&mut self.app_state)));
                robius_speech::cancel_all();
                self.clear_session_ui(cx);
                self.update_login_visibility(cx);
                for barrier in barriers { barrier.notify_one(); }
                return;
            }
        }
        crate::memory_budget::collect_images(cx);
        // Before anything is asked whether it may scroll.
        if matches!(event, Event::Scroll(_)) { crate::shared::scroll_blocks::release_undrawn(cx); }
        if matches!(event, Event::Timer(_)) { crate::sliding_sync::collect_unclaimed_timelines(); }
        if matches!(event, Event::Signal) {
            crate::avatar_cache::process_avatar_updates(cx);
            crate::profile::user_profile_cache::process_user_profile_updates(cx);
            crate::room_preview_cache::process_room_preview_updates(cx);
            crate::profile::user_verification_cache::process_user_verification_updates(cx);
        }
        crate::shared::system_browser::handle_event(cx, event);
        if let Event::AppOpen(open) = event {
            crate::matrix_links::handle_app_open(cx, open);
        }
        let effects = self.matrix_link_navigation.poll();
        self.apply_matrix_link_effects(cx, effects);
        if matches!(event, Event::BackPressed {..} | Event::KeyDown(KeyEvent {key_code: KeyCode::Escape, ..}))
            && self.matrix_link_navigation.cancel_loading() {
            event.back_pressed();
            return;
        }
        crate::theme::system::handle_event(cx, event);
        if self.approvals_timer.is_event(event).is_some() {
            crate::hagency::pending_approvals::poll();
            // On the same timer; the module spaces its own reads.
            crate::hagency::pending_admissions::poll();
            // Starts once per account session; the poller spaces its own checks.
            crate::hagency::issue_watch::ensure_running();
            self.resume_hosting_paused_at_quit();
        }
        // Peek at Back instead of `back_pressed()`, which marks it handled: Back
        // is taken only when it closes one of these modals. Otherwise it goes on
        // to Rinx's views and, at the root of Rinx's navigation, to the host
        // (OctoSense leaves the app; Android backgrounds it).
        let back_unhandled = matches!(event, Event::BackPressed { handled } if !handled.get());
        let escape = matches!(event, Event::KeyDown(k) | Event::KeyUp(k) if k.key_code == KeyCode::Escape);
        if back_unhandled || escape {
            for id in [ids!(moderation_modal), ids!(reaction_picker_modal)] {
                let modal = self.ui.modal(cx, id);
                if !modal.is_open() {continue;}
                // Consume both halves of Escape so its key-up cannot close the reader underneath.
                if back_unhandled || matches!(event, Event::KeyUp(_)) {
                    event.back_pressed();
                    self.ui.widget(cx, id).handle_event(cx, &Event::Actions(vec![Box::new(ModalAction::Dismissed)]), &mut Scope::empty());
                    modal.close(cx);
                }
                self.sync_native_browser_overlays(cx);
                return;
            }
        }
        if (back_unhandled || escape) && self.ui.modal(cx, ids!(file_upload_modal)).is_open() {
            self.ui.widget(cx, ids!(file_upload_modal)).handle_event(
                cx, event, &mut Scope::with_data(&mut self.app_state),
            );
            self.sync_native_browser_overlays(cx);
            return;
        }
        if (back_unhandled || escape) && self.ui.modal(cx, ids!(invite_modal)).is_open() {
            // Give nested confirmations, then the invitation, the same priority
            // as their draw order. Modal owns the cancel scope (including any
            // dropdown inside it); never dismiss the creation wizard underneath.
            let foreground = if self.ui.modal(cx, ids!(delete_confirmation_modal)).is_open() {
                ids!(delete_confirmation_modal)
            } else if self.ui.modal(cx, ids!(positive_confirmation_modal)).is_open() {
                ids!(positive_confirmation_modal)
            } else {
                ids!(invite_modal)
            };
            self.ui.widget(cx, foreground).handle_event(cx, event, &mut Scope::with_data(&mut self.app_state));
            return;
        }
        if (back_unhandled || matches!(event, Event::KeyDown(k) if k.key_code == KeyCode::Escape))
            && self.ui.modal(cx, ids!(theme_studio_modal)).is_open()
        {
            event.back_pressed();
            let modal = self.ui.modal(cx, ids!(theme_studio_modal));
            self.ui
                .theme_studio(cx, ids!(theme_studio_modal.content))
                .action(cx, modal, &ThemeStudioAction::Close);
            return;
        }
        // Mini-app panels draw above the reader. Back must close that panel
        // before the covered reader, preserving its live page and history.
        let mini_modal = self.ui.modal(cx, ids!(octoscript_apps_modal));
        if mini_modal.is_open() && event.back_pressed() {
            self.ui.mini_apps_panel(cx, ids!(octoscript_apps_modal.content))
                .back(cx, mini_modal);
            self.sync_native_browser_overlays(cx);
            return;
        }
        if mini_modal.is_open() && escape {
            // Native reviews inside the mini app own Escape. Do not let the
            // reader beneath it handle either half of that key press.
            self.ui.widget(cx, ids!(octoscript_apps_modal)).handle_event(
                cx, event, &mut Scope::with_data(&mut self.app_state),
            );
            self.sync_native_browser_overlays(cx);
            return;
        }
        if back_unhandled || matches!(event, Event::KeyDown(k) if k.key_code == KeyCode::Escape) {
            if self.ui.modal(cx, ids!(create_agent_modal)).is_open() {
                // Back and Escape close the Create agent dialog like Cancel (not while it is creating).
                event.back_pressed();
                cx.action(crate::hagency::create_agent::CreateAgentAction::Close);
                return;
            }
            let work=self.ui.modal(cx,ids!(work_review_modal));
            if work.is_open() && !self.ui.modal(cx,ids!(delete_confirmation_modal)).is_open() && !self.ui.modal(cx,ids!(positive_confirmation_modal)).is_open() {
                event.back_pressed();self.ui.work_review(cx,ids!(work_review_modal.content)).clear(cx);work.close(cx);return;
            }
            let management = self.ui.modal(cx, ids!(hagency_management_modal));
            if management.is_open() {
                event.back_pressed();
                self.ui.hagency_panel(cx, ids!(hagency_management_modal.content.management)).action(cx, &HagencyAction::Close);
                management.close(cx);
                self.sync_native_browser_overlays(cx);
                return;
            }
            // Let a nested destructive-action confirmation consume Back first.
            if !self.ui.modal(cx, ids!(delete_confirmation_modal)).is_open() && !self.ui.modal(cx, ids!(positive_confirmation_modal)).is_open() {
                #[cfg(feature = "agent_chat")]
                {
                    let modal = self.ui.modal(cx, ids!(approval_inbox_modal));
                    if modal.is_open() {event.back_pressed(); self.ui.approval_inbox(cx, ids!(approval_inbox_modal.content)).action(cx, modal, &ApprovalInboxAction::Close, &self.app_state); return;}
                }
                let modal = self.ui.modal(cx, ids!(agent_access_modal));
                if modal.is_open() {event.back_pressed(); self.ui.agent_access_panel(cx, ids!(agent_access_modal.content)).action(cx, modal, &AgentAccessAction::Close, &self.app_state.agent_access);return;}
                let modal = self.ui.modal(cx, ids!(space_management_modal));
                if modal.is_open() {event.back_pressed(); self.ui.space_management_panel(cx, ids!(space_management_modal.content)).action(cx, modal, &SpaceManagementAction::Close);return;}
                if self.ui.modal(cx, ids!(web_browser_modal)).is_open() {
                    event.back_pressed();
                    self.close_web_browser(cx);
                    return;
                }
            }
        }
        if let Event::LiveEdit = event {
            self.app_state.app_prefs.broadcast_all(cx);
        }

        // Sync up our UI zoom override with the OS's DPI factor when it changes.
        if let Event::WindowGeomChange(_) = event {
            self.app_state.app_prefs.refresh_ui_zoom_override(cx);
        }

        self.handle_ui_zoom_shortcuts(cx, event);
        if let Event::MacosMenuCommand(command) = event {
            self.handle_ui_zoom_menu_command(cx, *command);
        }

        if self.embedded && !self.hosted_windows.is_empty() {
            self.handle_closed_hosted_windows(cx);
        }

        // Forward events to the MatchEvent trait implementation.
        if owner_dashboard::keyboard::embedded(&self.ui, cx, event) { return; }
        self.match_event(cx, event);
        self.sync_native_browser_overlays(cx);
        crate::agent_access::publish(current_user_id(), &self.app_state.agent_access);
        let scope = &mut Scope::with_data(&mut self.app_state);
        self.ui.handle_event(cx, event, scope);
        // Outside-click dismissal happens inside Modal, without a Hide action.
        self.sync_native_browser_overlays(cx);
        owner_dashboard::accessibility::after_event(&self.ui, cx, event);
        // After the children: a profile change updates the cache there, and the
        // cache's later Signal carries the new name.
        if matches!(event, Event::Actions(_) | Event::Signal) {
            crate::window_title::refresh(cx, &self.ui.window(cx, ids!(main_window)), self.app_state.logged_in, &mut self.window_title.borrow_mut());
        }
        crate::theme::packages::after_event(cx, event);
        if matches!(event, Event::LiveEdit) {
            crate::i18n::refresh_ui(cx, &self.ui);
        }
        self.handle_lifecycle_event(cx, event);
        // Back that nothing in Rinx took is at the root of its navigation. A
        // host decides what that means; standalone on Android, Makepad's view
        // has swallowed the key, so Rinx's Android extension backgrounds the
        // app as Android does for a root activity.
        #[cfg(target_os = "android")]
        if !self.embedded && matches!(event, Event::BackPressed { handled } if !handled.get()) {
            cx.android_integration("rinx.back", "");
        }

    }
}

/// The views that are separate windows on a desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostedWindow {
    Moments,
    Article,
    WebBrowser,
    MiniApps,
}

#[cfg(feature = "octosense-module")]
impl HostedWindow {
    fn key(self) -> LiveId {
        match self {
            Self::Moments => live_id!(moments),
            Self::Article => live_id!(article),
            Self::WebBrowser => live_id!(web_browser),
            Self::MiniApps => live_id!(mini_apps),
        }
    }
}

impl App {
    /// Hosted by a desktop shell, this view's panel in a host window of its own,
    /// opening (or focusing) that window. `None` where the host shows apps
    /// full-screen (a phone shell) or Rinx is not hosted: then the view is a
    /// full-screen modal, which the host keeps within Rinx's pane.
    #[allow(unused_variables)]
    fn hosted_window(&mut self, cx: &mut Cx, window: HostedWindow) -> Option<WidgetRef> {
        #[cfg(feature = "octosense-module")]
        {
            // The host knows whether it has windows (a desktop shell) or shows
            // apps full-screen (its phone shell), and may switch while we run.
            if !self.embedded || !crate::module::windows_supported() {
                return None;
            }
            if let Some((_, panel)) = self.hosted_windows.iter().find(|(w, _)| *w == window) {
                let panel = panel.clone();
                crate::module::open_window(window.key(), "", panel.clone());
                return Some(panel);
            }
            // The host window has its own title bar, so the panels drop their top inset.
            let panel = cx.with_vm(|vm| {
                let template = match window {
                    HostedWindow::Moments => script_eval!(vm, {
                        use mod.prelude.widgets.*
                        use mod.widgets.*
                        MomentsPanel { padding: Inset{top: 0 bottom: 0} }
                    }),
                    HostedWindow::Article => script_eval!(vm, {
                        use mod.prelude.widgets.*
                        use mod.widgets.*
                        ArticlePanel { padding: Inset{top: 0 bottom: 0} }
                    }),
                    HostedWindow::MiniApps => script_eval!(vm, {
                        use mod.prelude.widgets.*
                        use mod.widgets.*
                        MiniAppsPanel {}
                    }),
                    HostedWindow::WebBrowser => script_eval!(vm, {
                        use mod.prelude.widgets.*
                        use mod.widgets.*
                        WebBrowser { padding: Inset{top: 0 bottom: 0} }
                    }),
                };
                WidgetRef::script_from_value(vm, template)
            });
            let title = crate::i18n::tr(match window {
                HostedWindow::Moments => "Moments",
                HostedWindow::Article => "Article editor",
                HostedWindow::WebBrowser => "Website",
                HostedWindow::MiniApps => "Mini apps",
            });
            crate::module::open_window(window.key(), title, panel.clone());
            self.hosted_windows.push((window, panel.clone()));
            Some(panel)
        }
        #[cfg(not(feature = "octosense-module"))]
        None
    }

    /// Ends a hosted view's window: its panel closes (saving any draft), and
    /// the host window closes too unless the person already closed it.
    #[allow(unused_variables)]
    fn close_hosted_window(&mut self, cx: &mut Cx, window: HostedWindow, close_host_window: bool) {
        let Some(index) = self.hosted_windows.iter().position(|(w, _)| *w == window) else { return };
        let (_, panel) = self.hosted_windows.remove(index);
        match window {
            HostedWindow::Moments => {
                use crate::moments::ui::MomentsPanelWidgetRefExt;
                panel.as_moments_panel().action(cx, None, &MomentsAction::Close);
            }
            HostedWindow::Article => panel.as_article_panel().action(cx, ModalRef::default(), &ArticleAction::Close),
            HostedWindow::WebBrowser => panel.as_web_browser().action(cx, ModalRef::default(), &WebBrowserAction::Close),
            HostedWindow::MiniApps => panel.as_mini_apps_panel().action(cx, ModalRef::default(), &MiniAppsAction::Close),
        }
        #[cfg(feature = "octosense-module")]
        if close_host_window {
            crate::module::close_window(window.key());
        }
    }

    /// Hosted views whose windows the person closed in the host.
    fn handle_closed_hosted_windows(&mut self, cx: &mut Cx) {
        #[cfg(feature = "octosense-module")]
        for key in crate::module::take_closed_windows() {
            for window in [HostedWindow::Moments, HostedWindow::Article, HostedWindow::WebBrowser, HostedWindow::MiniApps] {
                if window.key() == key {
                    self.close_hosted_window(cx, window, false);
                }
            }
        }
        #[cfg(not(feature = "octosense-module"))]
        let _ = cx;
    }

    /// Creates Rinx inside an OctoSense host, around the window-less
    /// `RinxContent`, and starts it as the standalone app's startup does.
    pub fn create_embedded(vm: &mut ScriptVm) -> Self {
        let component = App::script_component(vm);
        let value = script_eval!(vm, {
            #(component) { ui: mod.widgets.RinxContent {} }
        });
        let mut app = Self::script_from_value(vm, value);
        app.embedded = true;
        vm.with_cx_mut(|cx| app.handle_startup(cx));
        app
    }

    /// The hosted content widget, which the host seats in its pane.
    pub fn content(&self) -> WidgetRef {
        self.ui.clone()
    }

    /// Native offline fixtures keep the production UI and event routing, but
    /// must never start account restoration or a Matrix backend.
    #[cfg(feature = "onboarding-test-support")]
    pub fn prepare_offline_review(&mut self) {
        assert!(crate::sliding_sync::get_client().is_none());
        self.embedded = true;
        self.started = true;
    }

    /// The module owns this content dynamically, so reapplying its empty
    /// wrapper alone cannot reach the app's new widget prototypes.
    pub fn reapply_embedded(&mut self, vm: &mut ScriptVm) {
        let value = script_eval!(vm, {mod.widgets.RinxContent {}});
        self.ui
            .script_apply(vm, &Apply::ScriptReapply, &mut Scope::empty(), value);
        for (kind, panel) in &mut self.hosted_windows {
            let value = match kind {
                HostedWindow::Moments => script_eval!(vm, {mod.widgets.MomentsPanel {}}),
                HostedWindow::Article => script_eval!(vm, {mod.widgets.ArticlePanel {}}),
                HostedWindow::WebBrowser => script_eval!(vm, {mod.widgets.WebBrowser {}}),
                HostedWindow::MiniApps => script_eval!(vm, {mod.widgets.MiniAppsPanel {}}),
            };
            panel.script_apply(vm, &Apply::ScriptReapply, &mut Scope::empty(), value);
        }
        self.on_after_reload(vm);
    }

    pub fn draw_embedded(&mut self, cx: &mut Cx2d, view: &mut View, walk: Walk) -> DrawStep {
        view.draw_walk(cx, &mut Scope::with_data(&mut self.app_state), walk)
    }

    pub fn set_foreground(&mut self, cx: &mut Cx, foreground: bool) {
        if self.lifecycle.is_foreground != foreground {
            self.handle_lifecycle_event(cx, &if foreground { Event::Foreground } else { Event::Background });
        }
    }

    /// Saves state when the host closes the module. The Matrix runtime is
    /// process-wide and stays running for the next instance.
    pub fn close_embedded(&mut self, cx: &mut Cx) {
        if self.lifecycle.shutdown_started { return; }
        self.lifecycle.shutdown_started = true;
        self.preserve_reader_session(cx);
        self.close_web_browser(cx);
        for window in [HostedWindow::Moments, HostedWindow::Article, HostedWindow::WebBrowser, HostedWindow::MiniApps] {
            self.close_hosted_window(cx, window, true);
        }
        self.persist_runtime_state(cx, "module close");
    }

    fn apply_ui_zoom(&mut self, cx: &mut Cx, new_zoom: UiZoom) {
        if new_zoom != self.app_state.app_prefs.ui_zoom {
            self.app_state.app_prefs.ui_zoom = new_zoom;
            self.app_state.app_prefs.on_ui_zoom_changed(cx);
        }
    }

    fn handle_ui_zoom_shortcuts(&mut self, cx: &mut Cx, event: &Event) {
        let Event::KeyDown(e) = event else { return };
        if !e.modifiers.is_primary() {
            return;
        }
        let current = self.app_state.app_prefs.ui_zoom;
        let new_zoom = match e.key_code {
            KeyCode::Equals | KeyCode::NumpadEquals | KeyCode::NumpadAdd => {
                current.zoom_in_by(UiZoom::STEP)
            }
            KeyCode::Minus | KeyCode::NumpadSubtract => current.zoom_out_by(UiZoom::STEP),
            KeyCode::Key0 | KeyCode::Numpad0 => UiZoom::reset(),
            _ => return,
        };
        self.apply_ui_zoom(cx, new_zoom);
    }

    /// Set up the menu bar entries, currently macOS-only.
    #[cfg(target_os = "macos")]
    fn install_macos_menu(&self, cx: &mut Cx) {
        cx.update_macos_menu(MacosMenu::Main {
            items: vec![
                MacosMenu::Sub {
                    name: "Hagency".into(),
                    items: vec![MacosMenu::Item {
                        name: "Quit Hagency".into(),
                        command: live_id!(quit),
                        key: KeyCode::KeyQ,
                        shift: false,
                        enabled: true,
                    dock: false,}],
                },
                MacosMenu::Sub {
                    name: "View".into(),
                    items: vec![
                        MacosMenu::Item {
                            name: "Zoom In".into(),
                            command: live_id!(zoom_in),
                            key: KeyCode::Equals,
                            shift: true,
                            enabled: true,
                        dock: false,},
                        MacosMenu::Item {
                            name: "Zoom Out".into(),
                            command: live_id!(zoom_out),
                            key: KeyCode::Minus,
                            shift: false,
                            enabled: true,
                        dock: false,},
                        MacosMenu::Line,
                        MacosMenu::Item {
                            name: "Reset Zoom".into(),
                            command: live_id!(reset_zoom),
                            key: KeyCode::Key0,
                            shift: false,
                            enabled: true,
                        dock: false,},
                    ],
                },
            ],
        });
    }

    /// Connects `MacosMenuCommand`s to the existing zoom shortcut handlers.
    fn handle_ui_zoom_menu_command(&mut self, cx: &mut Cx, command: LiveId) {
        let current = self.app_state.app_prefs.ui_zoom;
        let new_zoom = if command == live_id!(zoom_in) {
            current.zoom_in_by(UiZoom::STEP)
        } else if command == live_id!(zoom_out) {
            current.zoom_out_by(UiZoom::STEP)
        } else if command == live_id!(reset_zoom) {
            UiZoom::reset()
        } else {
            return;
        };
        self.apply_ui_zoom(cx, new_zoom);
    }

    fn handle_lifecycle_event(&mut self, cx: &mut Cx, event: &Event) {
        match event {
            Event::WindowLostFocus(_) | Event::Background => crate::system_notifications::foreground(false),
            Event::WindowGotFocus(_) | Event::Foreground => crate::system_notifications::foreground(true),
            _ => {}
        }
        match event {
            Event::QuitRequested(e) => {
                log!("Received quit request: {:?}. Persisting state before allowing quit.", e.reason);
                self.persist_runtime_state(cx, "quit request");
            }
            Event::Pause => {
                if self.lifecycle.is_active {
                    log!("App paused; persisting runtime state.");
                    self.lifecycle.is_active = false;
                }
                self.persist_runtime_state(cx, "pause");
            }
            Event::Resume => {
                if !self.lifecycle.is_active {
                    log!("App resumed.");
                    self.lifecycle.is_active = true;
                }
                crate::sliding_sync::set_sync_service_desired_running(true, "app resume");
            }
            Event::Background => {
                robius_speech::cancel_all();
                if self.lifecycle.is_foreground {
                    log!("App entered background; persisting state and stopping Matrix sync.");
                    self.lifecycle.is_foreground = false;
                }
                self.persist_runtime_state(cx, "background");
                crate::sliding_sync::set_sync_service_desired_running(false, "app background");
            }
            Event::WindowCloseRequested(e)
                if self.ui.window(cx, ids!(main_window)).window_id() == Some(e.window_id) => {
                    self.preserve_reader_session(cx);
                    log!("Main window close requested; persisting runtime state.");
                    self.persist_runtime_state(cx, "main window close request");
                    // The app only quits once its last window closes,
                    // so close its secondary windows with the main one.
                    self.moments_window_host(cx).close(cx);
                    self.article_window_host(cx).close(cx);
                    self.close_web_browser(cx);
                    self.close_mini_apps(cx);
                }
            // Not every close goes through a close request first, so also catch the close itself.
            Event::WindowClosed(e)
                if self.ui.window(cx, ids!(main_window)).window_id() == Some(e.window_id) => {
                    self.preserve_reader_session(cx);
                    self.moments_window_host(cx).close(cx);
                    self.article_window_host(cx).close(cx);
                    self.close_web_browser(cx);
                    self.close_mini_apps(cx);
                }
            Event::Foreground => {
                if !self.lifecycle.is_foreground {
                    log!("App entered foreground; starting Matrix sync.");
                    self.lifecycle.is_foreground = true;
                }
                crate::sliding_sync::set_sync_service_desired_running(true, "app foreground");
            }
            Event::Shutdown => {
                crate::temp_storage::shutdown_temp_storage();
                #[cfg(not(any(target_os = "ios", target_os = "android")))]
                if !crate::persistence::credential_state::shutdown() { makepad_widgets::warning!("Credential worker shutdown remains unconfirmed"); }
                robius_speech::cancel_all();
                self.handle_shutdown(cx);
            }
            _ => {}
        }
    }

    fn moments_window_host(&self, cx: &mut Cx) -> crate::moments::window::MomentsWindowHostRef {
        use crate::moments::window::MomentsWindowHostWidgetRefExt;
        self.ui.widget(cx, ids!(moments_window_host)).as_moments_window_host()
    }

    fn article_window_host(&self, cx: &mut Cx) -> crate::article_app::window::ArticleWindowHostRef {
        use crate::article_app::window::ArticleWindowHostWidgetRefExt;
        self.ui.widget(cx, ids!(article_window_host)).as_article_window_host()
    }

    fn persistence_owner(&self) -> Option<OwnedUserId> {
        let session = self.ui_session.as_ref()?;
        (self.app_state.logged_in && session.is_current()).then(|| session.owner().clone())
    }

    fn persist_runtime_state(&mut self, cx: &mut Cx, reason: &'static str) {
        if !self.embedded {
            let window_ref = self.ui.window(cx, ids!(main_window));
            if let Err(e) = persistence::save_window_state(window_ref, cx) {
                error!("Failed to save window state during {reason}. Error: {e}");
            }
        }

        let Some(user_id) = self.persistence_owner() else {
            log!("Skipping app state persistence during {reason}: no active UI session.");
            return;
        };

        if cx.has_global::<RoomsListRef>() {
            cx.get_global::<RoomsListRef>().clone().save_space_graph(&user_id);
        }

        self.app_state.recent_emojis = crate::shared::recent_emojis::save_recent_emojis(cx, &user_id);
        let app_state_json = match persistence::serialize_app_state(&self.app_state) {
            Ok(bytes) => bytes,
            Err(e) => {
                error!("Failed to serialize app state during {reason}. Error: {e}");
                return;
            }
        };
        let fingerprint = AppStateSaveFingerprint::new(user_id.clone(), &app_state_json);
        if self.lifecycle.last_app_state_save.as_ref() == Some(&fingerprint) {
            log!("Skipping app state persistence during {reason}: state is unchanged.");
            return;
        }

        if let Err(e) = persistence::save_app_state_bytes(&app_state_json, &user_id) {
            error!("Failed to save app state during {reason}. Error: {e}");
        } else {
            self.lifecycle.last_app_state_save = Some(fingerprint);
        }
    }

    /// Resume hosting that Desktop paused at its last quit, off the UI thread.
    /// A service that is not reachable yet is retried on the next tick.
    fn resume_hosting_paused_at_quit(&mut self) {
        let prefs = &self.app_state.app_prefs;
        if (prefs.hosting_paused_origins.is_empty() && !prefs.hosting_paused_on_quit)
            || self.hosting_resume || self.lifecycle.shutdown_started
        {
            return;
        }
        let Some(client) = crate::sliding_sync::get_client() else { return };
        let Some(owner) = client.user_id() else { return };
        let origin = client.homeserver().to_string();
        let legacy = !prefs.hosting_paused_origins.contains(&origin);
        if legacy && !prefs.hosting_paused_on_quit { return; }
        let owner = owner.to_string();
        self.hosting_resume = std::thread::Builder::new().name("owner-hosting-resume".into()).spawn(move || {
            let settled = crate::hagency::hosting::resume_after_start(&origin, &owner, legacy);
            Cx::post_action(crate::hagency::owner_dashboard::HostingAction::Resumed { origin, owner, settled });
        }).is_ok();
    }

    fn handle_shutdown(&mut self, cx: &mut Cx) {
        if self.lifecycle.shutdown_started {
            // log!("Ignoring duplicate shutdown lifecycle event.");
            return;
        }
        self.lifecycle.shutdown_started = true;
        crate::hagency::backend::Service::begin_process_shutdown();

        // The owner chose not to keep the resource pool running after Desktop
        // quits: pause hosting now, and resume it at the next start.
        if !self.app_state.app_prefs.keep_hosting_after_quit
            && let Some(client) = crate::sliding_sync::get_client()
            && let Some(owner) = client.user_id()
            && crate::hagency::hosting::pause_for_quit(client.homeserver().as_str(), owner.as_str(), Duration::from_secs(10))
        {
            self.app_state.app_prefs.hosting_paused_origins.insert(client.homeserver().to_string());
        }

        self.persist_runtime_state(cx, "shutdown");

        // Drain the owned Agent subprocesses, preserving the signed-in owner's
        // exact native enrollment for a freshly verified restart.
        match crate::sliding_sync::block_on_async_with_timeout(
            Some(Duration::from_secs(15)),
            crate::hagency::backend::Service::suspend_current(),
        ) {
            Ok(Ok(())) => {},
            Ok(Err(_)) => error!("Hagency owner drain requires recovery; pending execution remains recorded."),
            Err(_) => error!("Hagency owner shutdown timed out; pending execution remains recorded in its ledger."),
        }

        // Standalone exit: release the assistant and stop only a runtime
        // Rinx owns (a remote server or OctoSense's kernel keeps running).
        crate::octos_service::shutdown();

        if let Err(_e) = crate::sliding_sync::stop_sync_service_for_shutdown(Duration::from_secs(3)) {
            error!("Failed to stop Matrix sync service before shutdown. Error: Timed out.");
        }

        #[cfg(feature = "tsp")] {
            let tsp_state = std::mem::take(&mut *crate::tsp::tsp_state_ref().lock().unwrap());
            let res = crate::sliding_sync::block_on_async_with_timeout(
                Some(Duration::from_secs(3)),
                async move {
                    match tsp_state.close_and_serialize().await {
                        Ok(saved_state) => match persistence::save_tsp_state_async(saved_state).await {
                            Ok(_) => { }
                            Err(e) => error!("Failed to save TSP wallet state. Error: {e}"),
                        }
                        Err(e) => error!("Failed to close and serialize TSP wallet state. Error: {e}"),
                    }
                },
            );
            if let Err(_e) = res {
                error!("Failed to save TSP wallet state before app shutdown. Error: Timed Out.");
            }
        }
    }

    fn update_login_visibility(&self, cx: &mut Cx) {
        let show_login = !self.app_state.logged_in;
        // Sign-in, sign-out and account switch all pass here: recompute the window title.
        self.window_title.borrow_mut().clear();
        if show_login {
            self.ui.callout_tooltip(cx, ids!(app_tooltip)).hide(cx);
            self.close_web_browser(cx);
        }
        if !show_login {
            self.ui
                .modal(cx, ids!(login_screen_view.login_screen.login_status_modal))
                .close(cx);
        }
        self.ui.view(cx, ids!(login_screen_view)).set_visible(cx, show_login);
        self.ui.widget(cx, ids!(overlay_container)).set_visible(cx, !show_login);
        self.ui.view(cx, ids!(home_screen_view)).set_visible(cx, !show_login);
    }

    fn cancel_signup_navigation(&mut self) {
        if let Some((target, _)) = self.pending_signup_navigation.take() {
            if self.waiting_to_navigate_to_room.as_ref()
                .is_some_and(|(room, _)| room.room_id() == &target.room_id)
            {
                self.waiting_to_navigate_to_room = None;
            }
        }
    }

    fn resume_signup_navigation(&mut self, cx: &mut Cx, room: &RoomNameId, account: Option<&ruma::UserId>) {
        let Some((target, started)) = self.pending_signup_navigation.as_ref() else { return };
        if &target.room_id != room.room_id() { return; }
        let destination = (account == Some(target.account.as_ref()) && started.elapsed() < Duration::from_secs(300))
            .then(|| target.event_id.clone());
        // Consume the generic join waiter too: an expired/cancelled signup must
        // not navigate later through the ordinary room-loaded handler.
        self.cancel_signup_navigation();
        if let Some(event) = destination {
            cx.action(NavigationBarAction::GoToHome);
            cx.action(RoomHistoryAction::Jump { room: room.clone(), event });
        }
    }

    fn open_agent_chat(&mut self, cx: &mut Cx, target: &crate::miniapps::palpo::AgentChatTarget,
        account: Option<&ruma::UserId>, room_state: Option<RoomState>) -> Result<(), &'static str> {
        if account != Some(target.account.as_ref()) {
            return Err("Your account changed. Reopen Palpo from your current account.");
        }
        if room_state != Some(RoomState::Joined) {
            return Err("The project room is still syncing. Refresh My Agents and try again shortly.");
        }
        self.cancel_signup_navigation();
        self.waiting_to_navigate_to_room = None;
        self.leave_mini_apps(cx);
        cx.action(NavigationBarAction::GoToHome);
        let room_name_id = cx.get_global_ref::<RoomsListRef>()
            .and_then(|rooms| rooms.get_room_name(&target.room_id))
            .unwrap_or_else(|| RoomNameId::empty(target.room_id.clone()));
        cx.widget_action(self.ui.widget_uid(), RoomsListAction::Selected(SelectedRoom::JoinedRoom {
            room_name_id,
        }));
        enqueue_rooms_list_update(RoomsListUpdate::ScrollToRoom(target.room_id.clone()));
        Ok(())
    }

    /// Navigates to the given `destination_room`, optionally closing the `room_to_close`.
    fn navigate_to_room(
        &mut self,
        cx: &mut Cx,
        room_to_close: Option<&OwnedRoomId>,
        destination_room: &BasicRoomDetails,
    ) {
        // A closure that closes the given `room_to_close`, if it exists in an open tab.
        let close_room_closure_opt = room_to_close.map(|to_close| {
            let tab_id = LiveId::from_str(to_close.as_str());
            let widget_uid = self.ui.widget_uid();
            move |cx: &mut Cx| {
                cx.widget_action(
                    widget_uid, 
                    DockAction::TabCloseWasPressed(tab_id),
                );
                enqueue_rooms_list_update(RoomsListUpdate::HideRoom { room_id: to_close.clone() });
            }
        });

        let destination_room_id = destination_room.room_id();
        // A successful create/join can precede the room-list UI update. Consult
        // the SDK too, so an already joined Room does not prompt to join again.
        let sdk_room = crate::sliding_sync::get_client().and_then(|client| client.get_room(destination_room_id));
        let room_state = cx.get_global::<RoomsListRef>().get_room_state(destination_room_id)
            .or_else(|| sdk_room.as_ref().map(|room| room.state()));
        let new_selected_room = match room_state {
            Some(RoomState::Joined) if sdk_room.as_ref().is_some_and(|room| room.is_space()) => SelectedRoom::Space {
                space_name_id: destination_room.room_name_id().clone(),
            },
            Some(RoomState::Joined) => SelectedRoom::JoinedRoom {
                room_name_id: destination_room.room_name_id().clone(),
            },
            Some(RoomState::Invited) => SelectedRoom::InvitedRoom {
                room_name_id: destination_room.room_name_id().clone(),
            },
            // If the destination room is not yet loaded, show a join modal.
            _ => {
                log!("Destination room {:?} not loaded, showing join modal...", destination_room.room_name_id());
                self.waiting_to_navigate_to_room = Some((
                    destination_room.clone(),
                    room_to_close.cloned(),
                ));
                cx.action(JoinLeaveRoomModalAction::Open {
                    kind: JoinLeaveModalKind::JoinRoom {
                        details: destination_room.clone(),
                        is_space: false,
                    },
                    show_tip: false,
                });
                return;
            }
        };


        log!("Navigating to destination room {:?}, closing room {:?}",
            destination_room.room_name_id(),
            room_to_close,
        );

        // Management/settings panels can open a room from any top-level tab.
        if !matches!(self.app_state.selected_tab, SelectedTab::Home | SelectedTab::Space {..}) {
            cx.action(NavigationBarAction::GoToHome);
        }
        cx.widget_action(
            self.ui.widget_uid(), 
            RoomsListAction::Selected(new_selected_room),
        );
        // Select and scroll to the destination room in the rooms list.
        enqueue_rooms_list_update(RoomsListUpdate::ScrollToRoom(destination_room_id.clone()));

        // Close a previously/currently-open room if specified.
        if let Some(closure) = close_room_closure_opt {
            closure(cx);
        }
    }


}

/// App-wide state that is stored persistently across multiple app runs
/// and shared/updated across various parts of the app.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct AppState {
    /// The currently-selected room, which is highlighted (selected) in the RoomsList
    /// and considered "active" in the main rooms screen.
    ///
    /// This isn't persisted because in mobile view mode, the rooms list shows no selection,
    /// and in desktop view mode, the selected room is obtained from the saved dock state
    #[serde(skip)]
    pub selected_room: Option<SelectedRoom>,
    /// The currently-selected navigation tab: defines which top-level view is shown.
    ///
    /// This field is only updated by the `HomeScreen` widget, which has the
    /// necessary context to be able to determine how it should be modified.
    ///
    /// This is not saved to or restored from persistent storage,
    /// so the `Home` screen and tab are always selected upon app startup.
    #[serde(skip)]
    pub selected_tab: SelectedTab,
    /// The saved "snapshot" of the dock's UI layout/state for the main "all rooms" home view.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub saved_dock_state_home: SavedDockState,
    /// The saved "snapshot" of the dock's UI layout/state for each space,
    /// keyed by the space ID.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub saved_dock_state_per_space: HashMap<OwnedRoomId, SavedDockState>,
    /// The docked mini-apps region's width beside the chat, as the person last
    /// dragged it. Kept with the dock layouts above; one width for every space.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub mini_apps_width: Option<f64>,
    /// Whether a user is currently logged in to Rinx or not.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub logged_in: bool,
    /// App-wide user preferences/settings.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub app_prefs: AppPreferences,
    #[serde(default)]
    pub recent_emojis: crate::shared::recent_emojis::RecentEmojis,
    #[serde(default, flatten)]
    pub agent_access: crate::agent_access::model::AgentAccessSettings,
    /// Discovery hints are persisted; their validation is never restored.
    #[cfg(feature = "agent_chat")]
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub(crate) approval_markers: crate::agent_chat::approval_state::ApprovalMarkerIndex,
}

impl AppState {
    pub(crate) fn retain_accessible_rooms(&mut self, membership: impl Fn(&RoomId) -> Option<RoomState>) {
        self.saved_dock_state_per_space.retain(|id, _| membership(id) == Some(RoomState::Joined));
        for dock in std::iter::once(&mut self.saved_dock_state_home).chain(self.saved_dock_state_per_space.values_mut()) {
            let accessible = |room: &SelectedRoom| match membership(room.room_id()) {
                Some(RoomState::Joined) => true,
                Some(RoomState::Invited) => matches!(room, SelectedRoom::InvitedRoom { .. }),
                _ => false,
            };
            dock.open_rooms.retain(|_, room| accessible(room));
            dock.room_order.retain(&accessible);
            dock.selected_room.take_if(|room| !accessible(room));
            // Repair can reconstruct tabs from any of the three semantic fields.
            // Also discard raw tab titles from legacy snapshots without bookkeeping.
            let known: std::collections::HashSet<_> = dock.open_rooms.values()
                .chain(&dock.room_order).chain(&dock.selected_room).map(SelectedRoom::tab_id).collect();
            dock.dock_items.retain(|id, item| !matches!(item, DockItem::Tab { kind, .. }
                if [id!(room_screen), id!(invite_screen), id!(space_lobby_screen)].contains(kind) && !known.contains(id)));
        }
    }

    fn clear_for_session_end(&mut self) {
        crate::hagency::pending_approvals::forget_identity();
        crate::hagency::pending_admissions::forget_identity();
        crate::hagency::pending_questions::forget_identity();
        crate::hagency::agent_presence::reset();
        *self = Self::default();
    }
}

/// Navigation intents that replace an in-flight permalink.
pub(crate) fn workspace_navigation(action: &Action) -> bool {
    matches!(action.downcast_ref::<NavigationBarAction>(), Some(
        NavigationBarAction::GoToTab(_) | NavigationBarAction::GoToHome
        | NavigationBarAction::GoToAddRoom | NavigationBarAction::GoToSpace {..}
        | NavigationBarAction::OpenSettings | NavigationBarAction::OpenOwnProfile
        | NavigationBarAction::NewChat))
        || matches!(action.downcast_ref::<AppStateAction>(), Some(AppStateAction::NavigateToRoom {..}))
        || action.downcast_ref::<crate::home::room_history::RoomHistoryAction>().is_some()
        || action.downcast_ref::<HagencyAction>().is_some()
        || matches!(action.downcast_ref::<crate::home::main_desktop_ui::MainDesktopUiAction>(),
            Some(crate::home::main_desktop_ui::MainDesktopUiAction::ShowChats))
        || matches!(action.downcast_ref::<WebBrowserAction>(),
            Some(WebBrowserAction::Open(_) | WebBrowserAction::OpenMarkdown {..}
                | WebBrowserAction::OpenAttachment {..} | WebBrowserAction::ReadArticle {..}))
        || matches!(action.downcast_ref::<MiniAppsAction>(), Some(MiniAppsAction::Open | MiniAppsAction::OpenAgent | MiniAppsAction::OpenReviewed))
        || matches!(action.downcast_ref::<ThemeStudioAction>(), Some(ThemeStudioAction::Open))
        || matches!(action.downcast_ref::<AgentAccessAction>(), Some(AgentAccessAction::Open))
        || matches!(action.downcast_ref::<SpaceManagementAction>(), Some(SpaceManagementAction::Open {..}))
}


#[cfg(test)]
mod session_state_tests {
    use super::*;

    #[test]
    fn session_cleanup_closes_hosted_account_windows() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        // Preference broadcasts need a host window slot, but no native window.
        let window = WindowHandle::new(&mut cx);
        window.cancel_initial_create(&mut cx);
        let mut app = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            register_widgets(vm);
            App::script_new(vm)
        });
        app.embedded = true;
        app.hosted_windows = vec![
            (HostedWindow::Moments, WidgetRef::default()),
            (HostedWindow::Article, WidgetRef::default()),
            (HostedWindow::WebBrowser, WidgetRef::default()),
            (HostedWindow::MiniApps, WidgetRef::default()),
        ];
        app.app_state.logged_in = true;
        app.app_state.app_prefs.send_on_enter = false;

        app.clear_session_ui(&mut cx);

        assert!(app.hosted_windows.is_empty());
        assert!(!app.app_state.logged_in);
        assert!(app.app_state.app_prefs.send_on_enter);
    }

    #[test]
    fn account_cleanup_replaces_the_desktop_dock_and_cached_sidebar_before_acknowledgement() {
        use crate::home::rooms_list::RoomsListWidgetRefExt;
        use crate::shared::mention_popup::{MentionablePopupRef, MentionablePopupWidgetRefExt};
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            register_widgets(vm);
            let component = App::script_component(vm);
            let value = script_eval!(vm, {
                #(component) {ui: mod.widgets.Root {
                    main_window := mod.widgets.Window {body +: {content := mod.widgets.RinxContent {}}}
                }}
            });
            App::script_from_value(vm, value)
        });
        app.app_state.logged_in = true;
        app.update_login_visibility(&mut cx);
        let home = app.ui.widget(&cx, ids!(home_screen));
        let dock = home.page_flip(&cx, ids!(home_screen_page_flip))
            .set_active_page(&mut cx, id!(home_page)).unwrap().dock(&cx, ids!(dock));
        let private = SelectedRoom::JoinedRoom {
            room_name_id: RoomNameId::new(matrix_sdk::RoomDisplayName::Named("Private to A".into()),
                ruma::owned_room_id!("!private:example.org")),
        };
        let old_list = home.rooms_list(&cx, ids!(rooms_list));
        assert!(!old_list.is_empty());
        let actions = cx.capture_actions(|cx| {
            cx.widget_action(old_list.widget_uid(), RoomsListAction::Selected(private.clone()));
        });
        home.handle_event(&mut cx, &Event::Actions(actions), &mut Scope::with_data(&mut app.app_state));
        assert!(!dock.item(private.tab_id()).is_empty());
        let search = home.text_input(&cx, ids!(room_filter_input_bar.input));
        search.set_text(&mut cx, "Account A search");
        let picker = app.ui.widget(&cx, ids!(login_screen));
        let barrier = std::sync::Arc::new(tokio::sync::Notify::new());
        let actions = cx.capture_actions(|cx| {
            cx.action(LogoutAction::ClearAppState { on_clear_appstate: barrier.clone() });
            cx.action(AppStateAction::RoomFocused(private.clone()));
        });
        AppMain::handle_event(&mut app, &mut cx, &Event::Actions(actions));
        use futures_util::FutureExt;
        assert!(barrier.notified().now_or_never().is_some());
        assert!(!app.ui.widget(&cx, ids!(overlay_container)).visible());
        assert!(app.app_state.selected_room.is_none());
        assert_eq!(picker, app.ui.widget(&cx, ids!(login_screen)));
        app.app_state.logged_in = true;
        app.update_login_visibility(&mut cx);
        let next = app.ui.widget(&cx, ids!(home_screen));
        assert_ne!(home.widget_uid(), next.widget_uid());
        let new_dock = next.page_flip(&cx, ids!(home_screen_page_flip))
            .set_active_page(&mut cx, id!(home_page)).unwrap().dock(&cx, ids!(dock));
        let new_list = next.rooms_list(&cx, ids!(rooms_list));
        assert!(!new_list.is_empty());
        assert_ne!(old_list.widget_uid(), new_list.widget_uid());
        assert_eq!(cx.global::<RoomsListRef>().widget_uid(), new_list.widget_uid());
        assert_eq!(cx.global::<MentionablePopupRef>().widget_uid(),
            app.ui.mentionable_popup(&cx, ids!(mention_popup)).widget_uid());
        assert_eq!(next.text_input(&cx, ids!(room_filter_input_bar.input)).text(), "");
        assert!(new_dock.item(private.tab_id()).is_empty());
    }

    #[test]
    fn switching_to_an_account_without_spaces_leaves_none_of_the_previous_accounts_spaces() {
        use crate::home::spaces_bar::{SpacesBarWidgetRefExt, SpacesListUpdate, clear_pending_updates, enqueue_spaces_list_update, test_space};
        use makepad_widgets::makepad_draw::cx_draw::CxDraw;
        use futures_util::FutureExt;
        let size = dvec2(1280.0, 800.0);
        // HomeScreen draws from the AppState in its scope.
        let draw = |cx: &mut Cx, app: &mut App| {
            cx.redraw_all();
            let pass = DrawPass::new(cx);
            pass.set_size(cx, size);
            let mut list = DrawList2d::new(cx);
            let overlay = cx.with_vm(|vm| Overlay::script_new(vm));
            let event = DrawEvent::default();
            let mut draw = CxDraw::new(cx, &event);
            let mut cx2d = Cx2d::new(&mut draw);
            cx2d.begin_pass(&pass, None);
            list.begin_always(&mut cx2d);
            overlay.begin(&mut cx2d);
            cx2d.begin_root_turtle(size, Layout::flow_overlay());
            app.ui.draw_walk_all(&mut cx2d, &mut Scope::with_data(&mut app.app_state), Walk::fixed(size.x, size.y));
            cx2d.end_pass_sized_turtle();
            overlay.end(&mut cx2d);
            list.end(&mut cx2d);
            cx2d.end_pass(&pass);
        };
        let mut cx = Cx::new(Box::new(|_, _| {}));
        // A desktop-sized window, so the spaces sit in the left rail.
        cx.display_context.screen_size = size;
        let mut app = super::back_navigation_tests::embedded_app(&mut cx);
        clear_pending_updates();

        // Account A has many spaces and has scrolled down the rail.
        app.app_state.logged_in = true;
        app.update_login_visibility(&mut cx);
        draw(&mut cx, &mut app);
        // The spaces sit behind the rail's "More" item: open it, as the user would.
        let more = app.ui.widget(&cx, ids!(more_button)).widget_uid();
        let pressed = cx.capture_actions(|cx| {
            cx.widget_action(more, crate::shared::navigation_bar_button::NavigationBarButtonAction::Clicked)
        });
        AppMain::handle_event(&mut app, &mut cx, &Event::Actions(pressed));
        draw(&mut cx, &mut app);
        for i in 0..30 {
            enqueue_spaces_list_update(SpacesListUpdate::AddJoinedSpace(test_space(i)));
        }
        app.ui.handle_event(&mut cx, &Event::Signal, &mut Scope::with_data(&mut app.app_state));
        draw(&mut cx, &mut app);
        let old_bar = app.ui.widget(&cx, ids!(root_spaces_bar));
        let old_list = old_bar.portal_list(&cx, ids!(spaces_list));
        let old_profile = app.ui.widget(&cx, ids!(profile_icon));
        assert!(!old_list.is_empty() && !old_profile.is_empty());
        assert_eq!(old_bar.as_spaces_bar().borrow().unwrap().joined_space_counts(), (30, 30));
        old_list.set_first_id_and_scroll(20, 0.0);

        // Switching hides the workspace before the old session is cleared.
        app.app_state.logged_in = false;
        app.update_login_visibility(&mut cx);
        let barrier = std::sync::Arc::new(tokio::sync::Notify::new());
        let actions = cx.capture_actions(|cx| {
            cx.action(LogoutAction::ClearAppState { on_clear_appstate: barrier.clone() });
        });
        AppMain::handle_event(&mut app, &mut cx, &Event::Actions(actions));
        assert!(barrier.notified().now_or_never().is_some());

        // Account B has no spaces: its sync sends nothing for the rail to show.
        app.app_state.logged_in = true;
        app.update_login_visibility(&mut cx);
        app.ui.handle_event(&mut cx, &Event::Signal, &mut Scope::with_data(&mut app.app_state));
        draw(&mut cx, &mut app);
        let bar = app.ui.widget(&cx, ids!(root_spaces_bar));
        let list = bar.portal_list(&cx, ids!(spaces_list));
        let profile = app.ui.widget(&cx, ids!(profile_icon));
        assert!(!bar.is_empty() && !list.is_empty() && !profile.is_empty());
        assert_ne!(old_bar.widget_uid(), bar.widget_uid());
        assert_ne!(old_list.widget_uid(), list.widget_uid());
        assert_ne!(old_profile.widget_uid(), profile.widget_uid());
        assert_eq!(bar.as_spaces_bar().borrow().unwrap().joined_space_counts(), (0, 0));
        assert_eq!(list.first_id(), 0);
    }

    #[test]
    fn switching_between_two_sdk_sessions_only_activates_and_saves_the_matching_ui() {
        use crate::matrix_context::SessionPin;
        use crate::settings::crypto_settings::test_support::{Server, install_link_client};
        const TEST: &str = "app::session_state_tests::switching_between_two_sdk_sessions_only_activates_and_saves_the_matching_ui";
        // The SDK client and action sender are process globals.
        if std::env::var_os("HAGENCY_UI_SWITCH_TEST").is_none() {
            let profile = tempfile::tempdir().unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, "--test-threads=1"])
                .env("HAGENCY_UI_SWITCH_TEST", "1")
                .env("HAGENCY_DESKTOP_DATA_DIR", profile.path())
                .env("HAGENCY_NATIVE_CREDENTIAL_IO", "deny")
                .output().unwrap();
            assert!(result.status.success(), "{}\n{}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
            assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
            return;
        }
        crate::sliding_sync::backend_runtime().block_on(async {
            let server = Server::with_handler(false, std::sync::Arc::new(|_| None));
            let alice = server.room().await.client();
            let bob = matrix_sdk::Client::builder().homeserver_url(alice.homeserver())
                .server_versions([matrix_sdk::ruma::api::MatrixVersion::V1_0]).build().await.unwrap();
            bob.matrix_auth().restore_session(serde_json::from_value(serde_json::json!({
                "access_token": "fixture", "user_id": "@bob:example.org", "device_id": "BOB"
            })).unwrap(), Default::default()).await.unwrap();
            let workspace = std::rc::Rc::new(RefCell::new(None::<App>));
            let picker_ready = std::rc::Rc::new(std::cell::Cell::new(false));
            let (listener, picker) = (workspace.clone(), picker_ready.clone());
            let mut cx = Cx::new(Box::new(move |cx, event| {
                if let Event::Actions(actions) = event {
                    if actions.iter().any(|a| matches!(a.downcast_ref(), Some(LoginAction::AccountPickerReady))) {
                        picker.set(true);
                    }
                    if let Some(app) = listener.borrow_mut().as_mut() {
                        AppMain::handle_event(app, cx, event);
                    }
                }
            }));
            let mut app = super::back_navigation_tests::embedded_app(&mut cx);
            let mut alice_state = AppState::default();
            alice_state.app_prefs.send_on_enter = false;
            let ready = |client: &matrix_sdk::Client, state: &AppState| Box::new(SessionReady {
                session: SessionPin::capture(client).unwrap(), app_state: state.clone(),
            }) as Action;
            install_link_client(Some(alice.clone()));
            app.handle_actions(&mut cx, &vec![ready(&alice, &alice_state)]);
            assert_eq!(app.persistence_owner().as_deref(), alice.user_id());
            assert!(!app.app_state.app_prefs.send_on_enter);
            *workspace.borrow_mut() = Some(app);
            crate::sliding_sync::start_matrix_tokio().unwrap();
            tokio::time::timeout(Duration::from_secs(15), async {
                while !picker_ready.get() {
                    {
                        let mut guard = workspace.borrow_mut();
                        let app = guard.as_mut().unwrap();
                        if app.app_state.logged_in {
                            app.handle_actions(&mut cx, &[Box::new(crate::accounts::AccountAction::Add)]);
                        }
                    }
                    cx.handle_action_receiver();
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }).await.expect("Add Account must clear the workspace and return to the picker");
            let mut app = workspace.borrow_mut().take().unwrap();
            assert!(!app.app_state.logged_in && app.ui_session.is_none());
            assert!(!app.ui.widget(&cx, ids!(overlay_container)).visible());
            let saved_alice = persistence::load_app_state(alice.user_id().unwrap()).await.unwrap().unwrap();
            assert!(!saved_alice.app_prefs.send_on_enter);
            install_link_client(Some(bob.clone()));
            assert!(app.persistence_owner().is_none());
            app.handle_actions(&mut cx, &vec![ready(&bob, &Default::default()), ready(&alice, &alice_state)]);
            assert_eq!(app.persistence_owner().as_deref(), bob.user_id());
            assert!(app.app_state.app_prefs.send_on_enter);
            install_link_client(Some(alice.clone()));
            assert!(app.persistence_owner().is_none(), "Bob's UI cannot save into Alice's directory");
            app.handle_actions(&mut cx, &[ready(&alice, &saved_alice)]);
            assert!(!app.app_state.app_prefs.send_on_enter);
            install_link_client(None);
            let _ = crate::hagency::backend::Service::stop_current().await;
        });
    }

    #[test]
    fn restore_omits_inaccessible_rooms_and_spaces_from_legacy_snapshots() {
        let private = SelectedRoom::JoinedRoom { room_name_id: RoomNameId::empty(ruma::owned_room_id!("!old:example.org")) };
        let shared = SelectedRoom::JoinedRoom { room_name_id: RoomNameId::empty(ruma::owned_room_id!("!shared:example.org")) };
        let mut state = AppState::default();
        let dock = &mut state.saved_dock_state_home;
        for room in [&private, &shared] {
            dock.open_rooms.insert(room.tab_id(), room.clone());
            dock.room_order.push(room.clone());
            dock.dock_items.insert(room.tab_id(), DockItem::Tab {
                name: room.display_name(), template: id!(CloseableTab), kind: room.dock_kind(),
            });
        }
        dock.selected_room = Some(private.clone());
        state.saved_dock_state_per_space.insert(private.room_id().clone(), dock.clone());
        state.retain_accessible_rooms(|room| (room == shared.room_id()).then_some(RoomState::Joined));
        let dock = &state.saved_dock_state_home;
        assert!(dock.selected_room.is_none() && state.saved_dock_state_per_space.is_empty());
        assert_eq!(dock.room_order, [shared.clone()]);
        assert!(dock.open_rooms.contains_key(&shared.tab_id()));
        assert!(!dock.dock_items.contains_key(&private.tab_id()) && !dock.open_rooms.contains_key(&private.tab_id()));
    }

    #[test]
    fn expired_session_clears_state_before_another_account_logs_in() {
        let mut state = AppState::default();
        state.logged_in = true;
        state.app_prefs.send_on_enter = false;
        state.saved_dock_state_home.room_order.push(SelectedRoom::JoinedRoom {
            room_name_id: RoomNameId::from((
                Some(matrix_sdk::RoomDisplayName::Named("Private room".into())),
                ruma::room_id!("!private:example.org").to_owned(),
            )),
        });

        state.clear_for_session_end();

        assert!(!state.logged_in);
        assert!(state.app_prefs.send_on_enter);
        assert!(state.saved_dock_state_home.room_order.is_empty());
    }

    #[test]
    fn login_continue_button_recovers_after_session_ready_hides_login_and_logout() {
        use crate::matrix_context::SessionPin;
        use crate::settings::crypto_settings::test_support::install_link_client;
        use futures_util::FutureExt;
        const TEST: &str = "app::session_state_tests::login_continue_button_recovers_after_session_ready_hides_login_and_logout";
        if std::env::var_os("HAGENCY_LOGIN_LOGOUT_CONTINUE_TEST").is_none() {
            let profile = tempfile::tempdir().unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, "--test-threads=1"])
                .env("HAGENCY_LOGIN_LOGOUT_CONTINUE_TEST", "1")
                .env("HAGENCY_DESKTOP_DATA_DIR", profile.path())
                .env("HAGENCY_OWNER_DAEMON_HOME", profile.path().join("owner"))
                .env("HAGENCY_NATIVE_CREDENTIAL_IO", "deny")
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
            return;
        }
        crate::sliding_sync::backend_runtime().block_on(async {
            let client = matrix_sdk::Client::builder()
                .homeserver_url("https://hagency.local")
                .server_versions([matrix_sdk::ruma::api::MatrixVersion::V1_0])
                .build()
                .await
                .unwrap();
            client
                .matrix_auth()
                .restore_session(
                    serde_json::from_value(serde_json::json!({
                        "access_token": "fixture",
                        "user_id": "@alice:hagency.local",
                        "device_id": "ALICE",
                    }))
                    .unwrap(),
                    Default::default(),
                )
                .await
                .unwrap();
            install_link_client(Some(client.clone()));

            let mut cx = Cx::new(Box::new(|_, _| {}));
            let mut app = super::back_navigation_tests::embedded_app(&mut cx);
            app.update_login_visibility(&mut cx);
            assert!(app.ui.view(&cx, ids!(login_screen_view)).visible());

            let login = app.ui.widget(&cx, ids!(login_screen_view.login_screen));
            login.text_input(&cx, ids!(user_id_input)).set_text(&mut cx, "@alice:hagency.local");
            login.text_input(&cx, ids!(password_input)).set_text(&mut cx, "secret");
            login.text_input(&cx, ids!(homeserver_input)).set_text(&mut cx, "https://hagency.local");

            // 1. Session restore / sign-in marks LoginScreen pending and disables Continue.
            let status_actions = cx.capture_actions(|cx| {
                cx.action(LoginAction::Status {
                    title: "Connecting".into(),
                    status: "Setting up sync service...".into(),
                });
            });
            AppMain::handle_event(&mut app, &mut cx, &Event::Actions(status_actions));
            assert!(!login.button(&cx, ids!(continue_server_button)).borrow().unwrap().enabled());
            assert!(login.modal(&cx, ids!(login_status_modal)).is_open());

            // 2. SessionReady hides login_screen_view immediately while queuing LoginSuccess
            //    for the next action pass (which the hidden View will drop).
            let ready = Box::new(SessionReady {
                session: SessionPin::capture(&client).unwrap(),
                app_state: AppState::default(),
            }) as Action;
            let follow_up = cx.capture_actions(|cx| {
                AppMain::handle_event(&mut app, cx, &Event::Actions(vec![ready]));
            });
            assert!(follow_up.iter().any(|a| matches!(a.downcast_ref(), Some(LoginAction::LoginSuccess))));
            assert!(!app.ui.view(&cx, ids!(login_screen_view)).visible());
            AppMain::handle_event(&mut app, &mut cx, &Event::Actions(follow_up));

            // 3. Logout clears session state and returns to the login screen without AccountPickerReady.
            let barrier = std::sync::Arc::new(tokio::sync::Notify::new());
            let clear = cx.capture_actions(|cx| {
                cx.action(LogoutAction::ClearAppState { on_clear_appstate: barrier.clone() });
            });
            AppMain::handle_event(&mut app, &mut cx, &Event::Actions(clear));
            assert!(barrier.notified().now_or_never().is_some());
            let logout_success = cx.capture_actions(|cx| {
                cx.action(LogoutAction::LogoutSuccess {
                    revocation_pending: false,
                    epoch: crate::account_session::epoch(),
                });
            });
            AppMain::handle_event(&mut app, &mut cx, &Event::Actions(logout_success));
            assert!(app.ui.view(&cx, ids!(login_screen_view)).visible());
            assert!(!login.modal(&cx, ids!(login_status_modal)).is_open());
            assert!(login.text_input(&cx, ids!(user_id_input)).text().is_empty());
            assert!(login.text_input(&cx, ids!(password_input)).text().is_empty());
            assert!(login.text_input(&cx, ids!(homeserver_input)).text().is_empty());
            assert!(login.button(&cx, ids!(continue_server_button)).borrow().unwrap().enabled());

            // 4. Switching servers in the dropdown must keep Continue enabled.
            let dropdown = login.drop_down(&cx, ids!(recent_servers));
            let select = cx.capture_actions(|cx| {
                cx.widget_action(dropdown.widget_uid(), DropDownAction::Select(0));
            });
            AppMain::handle_event(&mut app, &mut cx, &Event::Actions(select));
            assert!(login.view(&cx, ids!(manual_server_row)).visible());
            assert!(login.button(&cx, ids!(continue_server_button)).borrow().unwrap().enabled());

            // 5. LogoutSuccess alone must also recover a pending login screen.
            let pending = cx.capture_actions(|cx| {
                cx.action(LoginAction::Status {
                    title: "Connecting".into(),
                    status: "Restoring session...".into(),
                });
            });
            AppMain::handle_event(&mut app, &mut cx, &Event::Actions(pending));
            assert!(!login.button(&cx, ids!(continue_server_button)).borrow().unwrap().enabled());
            let logout_again = cx.capture_actions(|cx| {
                cx.action(LogoutAction::LogoutSuccess {
                    revocation_pending: false,
                    epoch: crate::account_session::epoch(),
                });
            });
            AppMain::handle_event(&mut app, &mut cx, &Event::Actions(logout_again));
            assert!(login.button(&cx, ids!(continue_server_button)).borrow().unwrap().enabled());
            assert!(!login.modal(&cx, ids!(login_status_modal)).is_open());

            install_link_client(None);
            let _ = crate::hagency::backend::Service::stop_current().await;
        });
    }
}

/// Delivered once the SDK and the matching user's saved state are both ready.
#[derive(Debug)]
pub(crate) struct SessionReady {
    pub session: crate::matrix_context::SessionPin,
    pub app_state: AppState,
}

/// A snapshot of the main dock: all state needed to restore the dock tabs/layout.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct SavedDockState {
    /// All items contained in the dock, keyed by their room or space ID.
    #[serde(with = "crate::dock_serde::dock_items")]
    pub dock_items: HashMap<LiveId, DockItem>,
    /// The rooms that are currently open, keyed by their room or space ID.
    #[serde(with = "crate::dock_serde::live_id_map")]
    pub open_rooms: HashMap<LiveId, SelectedRoom>,
    /// The order in which room/thread tabs were last viewed,
    /// from oldest at the front to most recent at the end.
    pub room_order: Vec<SelectedRoom>,
    /// The selected room tab in this dock when the dock state was saved.
    pub selected_room: Option<SelectedRoom>,
}


/// Represents a room currently or previously selected by the user.
///
/// ## PartialEq/Eq equality comparison behavior
/// Room/Space names are ignored for the purpose of equality comparison.
/// Two `SelectedRoom`s are considered equal if their `room_id`s are equal,
/// unless they are `Thread`s,` in which case their `thread_root_event_id`s
/// are also compared for equality.
/// A `Thread` is never considered equal to a non-`Thread`, even if their `room_id`s are equal.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum SelectedRoom {
    JoinedRoom {
        room_name_id: RoomNameId,
    },
    Thread {
        room_name_id: RoomNameId,
        /// The event ID of the root message of this thread,
        /// which is used to distinguish this thread from the main room timeline.
        thread_root_event_id: OwnedEventId,
    },
    InvitedRoom {
        room_name_id: RoomNameId,
    },
    Space {
        space_name_id: RoomNameId,
    },
}

impl SelectedRoom {
    pub fn room_id(&self) -> &OwnedRoomId {
        match self {
            SelectedRoom::JoinedRoom { room_name_id } => room_name_id.room_id(),
            SelectedRoom::InvitedRoom { room_name_id } => room_name_id.room_id(),
            SelectedRoom::Space { space_name_id } => space_name_id.room_id(),
            SelectedRoom::Thread { room_name_id, .. } => room_name_id.room_id(),
        }
    }

    pub fn room_name(&self) -> &RoomNameId {
        match self {
            SelectedRoom::JoinedRoom { room_name_id } => room_name_id,
            SelectedRoom::InvitedRoom { room_name_id } => room_name_id,
            SelectedRoom::Space { space_name_id } => space_name_id,
            SelectedRoom::Thread { room_name_id, .. } => room_name_id,
        }
    }

    /// Returns the joined variant for the given space/room: `Space` if `is_space`, else `JoinedRoom`.
    pub fn to_joined(room_name_id: RoomNameId, is_space: bool) -> Self {
        match is_space {
            true  => SelectedRoom::Space { space_name_id: room_name_id },
            false => SelectedRoom::JoinedRoom { room_name_id },
        }
    }

    /// Upgrades this room from an invite to a joined room or space
    /// if its `room_id` matches the given `room_id`.
    ///
    /// Returns `true` if the room was an `InvitedRoom` with the same `room_id`
    /// that was successfully upgraded; otherwise, returns `false`.
    pub fn upgrade_invite_to_joined(&mut self, room_id: &RoomId, is_space: bool) -> bool {
        let SelectedRoom::InvitedRoom { room_name_id } = self else { return false };
        if room_name_id.room_id() != room_id { return false }
        *self = Self::to_joined(room_name_id.clone(), is_space);
        true
    }

    /// Updates this room's name if it refers to the same room (same room ID).
    ///
    /// Returns `true` if the name was replaced.
    pub fn update_room_name(&mut self, new_room_name: &RoomNameId) -> bool {
        let (SelectedRoom::JoinedRoom { room_name_id }
            | SelectedRoom::Thread { room_name_id, .. }
            | SelectedRoom::InvitedRoom { room_name_id }
            | SelectedRoom::Space { space_name_id: room_name_id }) = self;
        if room_name_id.room_id() != new_room_name.room_id()
            || room_name_id.display_name() == new_room_name.display_name()
        {
            return false;
        }
        *room_name_id = new_room_name.clone();
        true
    }

    /// Returns the `LiveId` of the room tab corresponding to this `SelectedRoom`.
    pub fn tab_id(&self) -> LiveId {
        match self {
            SelectedRoom::Thread { room_name_id, thread_root_event_id } => {
                LiveId::from_str(
                    &format!("{}##{}", room_name_id.room_id(), thread_root_event_id)
                )
            }
            other => LiveId::from_str(other.room_id().as_str()),
        }
    }

    /// Closes & cleans up the UI-side cached state and stops the backend async task
    /// for this thread timeline (if it is one).
    ///
    /// Does nothing for non-thread room kinds (e.g., main room timelines).
    ///
    /// This should be called only when the RoomScreen showing this room thread
    /// has been hidden (e.g., its tab was closed, or the user navigated back on mobile view mode),
    /// but not when it's still reachable via the mobile nav stack or a saved desktop dock.
    pub fn close_thread_timeline(&self, cx: &mut Cx) {
        let SelectedRoom::Thread { room_name_id, thread_root_event_id } = self else { return };
        let room_id = room_name_id.room_id().clone();
        // Drop the stale UI cache so reopening rebuilds a fresh timeline instead of reusing
        // a cache whose backend is about to be freed.
        invalidate_single_timeline_state(cx, &TimelineKind::Thread {
            room_id: room_id.clone(),
            thread_root_event_id: thread_root_event_id.clone(),
        });
        submit_async_request(MatrixRequest::CloseThreadTimeline {
            room_id,
            thread_root_event_id: thread_root_event_id.clone(),
        });
    }

    /// Returns the display name to be shown for this room in the UI.
    pub fn display_name(&self) -> String {
        match self {
            SelectedRoom::JoinedRoom { room_name_id } => room_name_id.to_string(),
            SelectedRoom::InvitedRoom { room_name_id } => room_name_id.to_string(),
            SelectedRoom::Space { space_name_id } => format!("[Space] {space_name_id}"),
            SelectedRoom::Thread { room_name_id, .. } => format!("[Thread] {room_name_id}"),
        }
    }

    /// Returns the dock-tab `kind` template id used to render this room.
    pub fn dock_kind(&self) -> LiveId {
        match self {
            SelectedRoom::JoinedRoom { .. } | SelectedRoom::Thread { .. } => id!(room_screen),
            SelectedRoom::InvitedRoom { .. } => id!(invite_screen),
            SelectedRoom::Space { .. } => id!(space_lobby_screen),
        }
    }
}

impl PartialEq for SelectedRoom {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                SelectedRoom::Thread {
                    room_name_id: lhs_room_name_id,
                    thread_root_event_id: lhs_thread_root_event_id,
                },
                SelectedRoom::Thread {
                    room_name_id: rhs_room_name_id,
                    thread_root_event_id: rhs_thread_root_event_id,
                },
            ) => {
                lhs_room_name_id.room_id() == rhs_room_name_id.room_id()
                    && lhs_thread_root_event_id == rhs_thread_root_event_id
            }
            (SelectedRoom::Thread { .. }, _) | (_, SelectedRoom::Thread { .. }) => false,
            _ => self.room_id() == other.room_id(),
        }
    }
}
impl Eq for SelectedRoom {}

/// Actions sent to the top-level App in order to update / restore its [`AppState`].
///
/// These are *NOT* widget actions.
#[derive(Debug)]
pub enum AppStateAction {
    /// The given room was focused (selected).
    RoomFocused(SelectedRoom),
    /// Resets the focus to none, meaning that no room is selected.
    FocusNone,
    /// The given room or space has successfully been upgraded from being displayed
    /// as an InviteScreen to a RoomScreen or SpaceLobbyScreen.
    UpgradedInviteToJoinedRoom {
        room_id: OwnedRoomId,
        is_space: bool,
    },
    /// The given room or space has a new name.
    ///
    /// This triggers an update to every cached copy of that room/space name.
    RoomNameUpdated(RoomNameId),
    /// The given room was successfully loaded from the homeserver
    /// and is now known to our client.
    ///
    /// The RoomScreen for this room can now fully display the room's timeline.
    RoomLoadedSuccessfully {
        room_name_id: RoomNameId,
        /// `true` if this room is an invitation, `false` otherwise.
        is_invite: bool,
    },
    /// A request to navigate to a different room, optionally closing a prior/current room.
    NavigateToRoom {
        room_to_close: Option<OwnedRoomId>,
        destination_room: BasicRoomDetails,
    },
    None,
}

/// An action to show the generic top-level positive confirmation modal.
///
/// This is NOT a widget action.
#[derive(Debug)]
pub enum PositiveConfirmationModalAction {
    /// Show the confirmation modal with the given content.
    ///
    /// The content is wrapped in a `RefCell` to ensure that only one entity handles it
    /// and that that one entity can take ownership of the content object,
    /// which avoids having to clone it.
    Show(RefCell<Option<ConfirmationModalContent>>),
}

/// An action to show a deletion/removal confirmation modal.
///
/// This is NOT a widget action.
#[derive(Debug)]
pub enum ConfirmDeleteAction {
    /// Show the deletion confirmation modal with the given content.
    ///
    /// The content is wrapped in a `RefCell` to ensure that only one entity handles it
    /// and that that one entity can take ownership of the content object,
    /// which avoids having to clone it.
    Show(RefCell<Option<ConfirmationModalContent>>),
}

#[cfg(test)]
mod back_navigation_tests {
    use super::*;

    /// Rinx as OctoSense seats it: the window-less `RinxContent`, signed out.
    pub(super) fn embedded_app(cx: &mut Cx) -> App {
        let window = WindowHandle::new(cx);
        window.cancel_initial_create(cx);
        cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            register_widgets(vm);
            let component = App::script_component(vm);
            let value = script_eval!(vm, {
                #(component) { ui: mod.widgets.RinxContent {} }
            });
            let mut app = App::script_from_value(vm, value);
            app.embedded = true;
            app
        })
    }

    /// These Cx instances have a no-op platform handler. Dispatch a real cancel
    /// key through the platform first, to assign the cancel-scope owner before
    /// directly testing App's routing (ownership is normally set by dispatch).
    fn settle_cancel_owner(cx: &mut Cx) {
        let key = KeyEvent { key_code: KeyCode::Escape, ..Default::default() };
        for message in [studio::StudioToApp::KeyDown(key.clone()), studio::StudioToApp::KeyUp(key)] {
            cx.dispatch_studio_msg(message, WindowId(0, 0), dvec2(0.0, 0.0));
        }
    }

    /// Delivers Back as the host shell does and reports whether Rinx took it.
    fn back(cx: &mut Cx, app: &mut App) -> bool {
        settle_cancel_owner(cx);
        let event = Event::BackPressed { handled: std::cell::Cell::new(false) };
        AppMain::handle_event(app, cx, &event);
        matches!(event, Event::BackPressed { handled } if handled.get())
    }

    #[test]
    fn back_closes_original_work_review_without_launching_or_replaying_a_task() {
        let mut cx=Cx::new(Box::new(|_,_|{}));let mut app=embedded_app(&mut cx);
        let modal=app.ui.modal(&mut cx,ids!(work_review_modal));modal.open(&mut cx);
        assert!(back(&mut cx,&mut app));assert!(!modal.is_open());
        modal.open(&mut cx);app.ui.label(&mut cx,ids!(work_review_modal.content.source)).set_text(&mut cx,"old-original-record");
        app.clear_session_ui(&mut cx);assert!(!modal.is_open());assert!(app.ui.label(&mut cx,ids!(work_review_modal.content.source)).text().is_empty());
    }

    #[test]
    fn back_at_the_root_is_left_to_the_host() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        assert!(!app.app_state.logged_in);
        assert!(!back(&mut cx, &mut app), "Back on the sign-in screen must leave Rinx");
        app.app_state.logged_in = true;
        assert!(!back(&mut cx, &mut app), "Back on the room list must leave Rinx");
    }

    #[test]
    fn back_closes_an_open_rinx_modal() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let modal = app.ui.modal(&mut cx, ids!(space_management_modal));
        modal.open(&mut cx);
        assert!(back(&mut cx, &mut app), "Back must close the open modal");
        assert!(!modal.is_open());
        assert!(!back(&mut cx, &mut app), "With the modal closed, Back goes to the host");
    }

    #[test]
    fn back_closes_invitation_before_its_creation_wizard() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let wizard = app.ui.modal(&mut cx, ids!(space_management_modal));
        let invite = app.ui.modal(&mut cx, ids!(invite_modal));
        wizard.open(&mut cx);
        invite.open(&mut cx);
        assert!(back(&mut cx, &mut app));
        assert!(!invite.is_open(), "Back must dismiss the foreground invitation");
        assert!(wizard.is_open(), "The completed creation must remain available");
        assert!(back(&mut cx, &mut app));
        assert!(!wizard.is_open());
        assert!(!back(&mut cx, &mut app));
    }

    #[test]
    fn escape_closes_invitation_without_dismissing_its_creation_wizard() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let wizard = app.ui.modal(&mut cx, ids!(space_management_modal));
        let invite = app.ui.modal(&mut cx, ids!(invite_modal));
        wizard.open(&mut cx);
        invite.open(&mut cx);
        let key = KeyEvent { key_code: KeyCode::Escape, ..Default::default() };
        settle_cancel_owner(&mut cx);
        AppMain::handle_event(&mut app, &mut cx, &Event::KeyDown(key.clone()));
        assert!(wizard.is_open(), "Escape key-down must not close the parent");
        AppMain::handle_event(&mut app, &mut cx, &Event::KeyUp(key));
        assert!(!invite.is_open());
        assert!(wizard.is_open());
    }

    #[test]
    fn confirmation_above_invitation_keeps_navigation_priority() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let wizard = app.ui.modal(&mut cx, ids!(space_management_modal));
        let invite = app.ui.modal(&mut cx, ids!(invite_modal));
        let confirmation = app.ui.modal(&mut cx, ids!(positive_confirmation_modal));
        wizard.open(&mut cx);
        invite.open(&mut cx);
        confirmation.open(&mut cx);
        assert!(back(&mut cx, &mut app));
        assert!(!confirmation.is_open());
        assert!(invite.is_open());
        assert!(wizard.is_open());
        assert!(back(&mut cx, &mut app));
        assert!(!invite.is_open());
        assert!(wizard.is_open());
    }

    #[test]
    fn shared_article_is_routed_to_the_tabbed_reader() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let room = ruma::room_id!("!article:example.org").to_owned();
        let event = ruma::event_id!("$article").to_owned();
        let actions: ActionsBuf = vec![Box::new(ArticleAction::Read { room: room.clone(), event: event.clone() })];
        let generated = cx.capture_actions(|cx| app.handle_actions(cx, &actions));
        assert!(generated.iter().any(|action| matches!(action.downcast_ref::<WebBrowserAction>(),
            Some(WebBrowserAction::ReadArticle { room: actual_room, event: actual_event }) if actual_room == &room && actual_event == &event)));
        assert!(!app.ui.modal(&mut cx, ids!(article_app_modal)).is_open());
    }

    #[test]
    fn agent_chat_only_opens_a_joined_room_for_the_current_account() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let account = ruma::user_id!("@owner:example.test");
        let target = crate::miniapps::palpo::AgentChatTarget::from_reply(&serde_json::json!({
            "v": 1, "requestId": "fleet_a:request_b", "account": account,
            "roomId": "!project:example.test", "agentMxid": "@fleet_a_agent:example.test",
        }), account.as_str()).unwrap();
        for (actor, state) in [
            (None, Some(RoomState::Joined)),
            (Some(ruma::user_id!("@other:example.test")), Some(RoomState::Joined)),
            (Some(account), None), (Some(account), Some(RoomState::Invited)),
            (Some(account), Some(RoomState::Left)),
        ] {
            let actions = cx.capture_actions(|cx| assert!(app.open_agent_chat(cx, &target, actor, state).is_err()));
            assert!(actions.is_empty(), "refused navigation must not auto-join or select a room");
        }
        let actions = cx.capture_actions(|cx| app.open_agent_chat(cx, &target, Some(account), Some(RoomState::Joined)).unwrap());
        assert!(actions.iter().any(|a| matches!(a.as_widget_action().cast::<RoomsListAction>(),
            RoomsListAction::Selected(SelectedRoom::JoinedRoom { room_name_id }) if room_name_id.room_id() == &target.room_id)));
        assert!(app.waiting_to_navigate_to_room.is_none());
    }

    #[test]
    fn signup_invitation_preserves_the_event_but_not_a_stale_navigation() {
        use crate::miniapps::palpo::SignupApprovalTarget;
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let account = ruma::user_id!("@admin:example.test");
        let target = SignupApprovalTarget::from_reply(&serde_json::json!({
            "v": 1, "requestId": "a".repeat(32), "account": account,
            "roomId": "!signups:example.test", "eventId": "$original",
        }), account.as_str()).unwrap();
        let room = RoomNameId::empty(target.room_id.clone());
        let unrelated = RoomNameId::empty(ruma::room_id!("!other:example.test").to_owned());

        for (actor, age, should_jump) in [
            (Some(account), 0, true),
            (Some(account), 301, false),
            (Some(ruma::user_id!("@other:example.test")), 0, false),
            (None, 0, false),
        ] {
            app.pending_signup_navigation = Some((target.clone(), std::time::Instant::now() - Duration::from_secs(age)));
            app.waiting_to_navigate_to_room = Some((BasicRoomDetails::RoomId(room.clone()), None));
            let generated = cx.capture_actions(|cx| app.resume_signup_navigation(cx, &unrelated, actor));
            assert!(generated.is_empty());
            assert!(app.pending_signup_navigation.is_some());
            let generated = cx.capture_actions(|cx| app.resume_signup_navigation(cx, &room, actor));
            let jumps: Vec<_> = generated.iter().filter_map(|a| a.downcast_ref::<RoomHistoryAction>()).collect();
            if should_jump {
                assert!(matches!(jumps.as_slice(), [RoomHistoryAction::Jump { room: actual, event }]
                    if actual.room_id() == room.room_id() && event == &target.event_id));
            } else {
                assert!(generated.is_empty(), "expired or different-account navigation must be discarded");
            }
            assert!(app.pending_signup_navigation.is_none());
            assert!(app.waiting_to_navigate_to_room.is_none());
        }

        app.pending_signup_navigation = Some((target, std::time::Instant::now()));
        app.waiting_to_navigate_to_room = Some((BasicRoomDetails::RoomId(unrelated.clone()), None));
        app.cancel_signup_navigation();
        assert_eq!(app.waiting_to_navigate_to_room.as_ref().unwrap().0.room_id(), unrelated.room_id());
    }

    #[test]
    fn back_closes_web_reader_before_navigating_the_chat() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let modal = app.ui.modal(&mut cx, ids!(web_browser_modal));
        let browser = app.ui.web_browser(&mut cx, ids!(web_browser_modal.content));
        browser.action(&mut cx, modal.clone(), &WebBrowserAction::Open("https://example.org".parse().unwrap()));
        assert!(modal.is_open());
        assert!(back(&mut cx, &mut app));
        assert!(!modal.is_open());
        assert!(browser.browser_id().is_none());
        assert!(!back(&mut cx, &mut app));
    }

    #[test]
    fn upload_reaction_and_moderation_cancel_keep_the_covered_web_reader_open() {
        for overlay in [ids!(file_upload_modal), ids!(reaction_picker_modal), ids!(moderation_modal)] {
        for escape in [false, true] {
            let mut cx = Cx::new(Box::new(|_, _| {}));
            let mut app = embedded_app(&mut cx);
            let reader_modal = app.ui.modal(&mut cx, ids!(web_browser_modal));
            let browser = app.ui.web_browser(&mut cx, ids!(web_browser_modal.content));
            browser.action(&mut cx, reader_modal.clone(), &WebBrowserAction::Open("https://example.org".parse().unwrap()));
            let browser_id = browser.browser_id();
            let upload = app.ui.modal(&mut cx, overlay);
            upload.open(&mut cx);
            AppMain::handle_event(&mut app, &mut cx, &Event::Actions(Vec::new()));
            if escape {
                settle_cancel_owner(&mut cx);
                let key = KeyEvent { key_code: KeyCode::Escape, ..Default::default() };
                AppMain::handle_event(&mut app, &mut cx, &Event::KeyDown(key.clone()));
                AppMain::handle_event(&mut app, &mut cx, &Event::KeyUp(key));
            } else {
                assert!(back(&mut cx, &mut app));
            }
            assert!(!upload.is_open());
            assert!(reader_modal.is_open(), "Cancelling an upload must preserve the underlying reader");
            assert_eq!(browser.browser_id(), browser_id);
            assert_eq!(browser.session().tabs.len(), 1);
        }
    }

    }

    #[test]
    fn upload_hide_keeps_the_docked_reader_tab() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let side = app.ui.mini_apps_side_region(&mut cx, ids!(mini_apps_side));
        side.web_action(&mut cx, &WebBrowserAction::Open("https://example.org".parse().unwrap()));
        let reader = side.reader(&mut cx);
        assert_eq!(reader.session().tabs.len(), 1);
        let id = reader.browser_id();
        let upload = app.ui.modal(&mut cx, ids!(file_upload_modal));
        upload.open(&mut cx);
        AppMain::handle_event(&mut app, &mut cx, &Event::Actions(Vec::new()));
        AppMain::handle_event(&mut app, &mut cx, &Event::Actions(vec![Box::new(FileUploadModalAction::Hide)]));
        assert!(!upload.is_open());
        assert_eq!(reader.browser_id(), id);
        assert_eq!(reader.session().tabs.len(), 1);
    }

    #[test]
    fn mini_app_modal_hides_reader_and_back_restores_the_same_session() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        AppMain::handle_event(&mut app, &mut cx, &Event::Actions(vec![Box::new(
            WebBrowserAction::Open("https://example.org".parse().unwrap()),
        )]));
        let browser = app.ui.web_browser(&mut cx, ids!(web_browser_modal.content));
        let browser_id = browser.browser_id();
        assert!(!browser.overlay_occluded());
        AppMain::handle_event(&mut app, &mut cx, &Event::Actions(vec![Box::new(MiniAppsAction::Open)]));
        assert!(app.ui.modal(&mut cx, ids!(octoscript_apps_modal)).is_open());
        assert!(browser.overlay_occluded());
        settle_cancel_owner(&mut cx);
        let escape = KeyEvent {key_code: KeyCode::Escape, ..Default::default()};
        AppMain::handle_event(&mut app, &mut cx, &Event::KeyDown(escape.clone()));
        AppMain::handle_event(&mut app, &mut cx, &Event::KeyUp(escape));
        assert!(app.ui.modal(&mut cx, ids!(web_browser_modal)).is_open(), "Escape belongs to the panel above the reader");
        assert_eq!(browser.browser_id(), browser_id);
        assert!(back(&mut cx, &mut app));
        assert!(!app.ui.modal(&mut cx, ids!(octoscript_apps_modal)).is_open());
        assert!(app.ui.modal(&mut cx, ids!(web_browser_modal)).is_open());
        assert!(!browser.overlay_occluded(), "Back restores visibility before its early return");
        assert_eq!(browser.browser_id(), browser_id);
        assert_eq!(browser.session().tabs.len(), 1);
    }

    #[test]
    fn closing_one_mini_app_cover_keeps_the_reader_occluded_by_the_other() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let modal = app.ui.modal(&mut cx, ids!(web_browser_modal));
        let browser = app.ui.web_browser(&mut cx, ids!(web_browser_modal.content));
        browser.action(&mut cx, modal, &WebBrowserAction::Open("https://example.org".parse().unwrap()));
        let browser_id = browser.browser_id();
        let management = app.ui.modal(&mut cx, ids!(hagency_management_modal));
        management.open(&mut cx);
        AppMain::handle_event(&mut app, &mut cx, &Event::Actions(vec![Box::new(MiniAppsAction::Open)]));
        assert!(browser.overlay_occluded());
        assert!(back(&mut cx, &mut app));
        assert!(management.is_open());
        assert!(browser.overlay_occluded(), "Closing one panel must not show through a remaining panel");
        assert!(back(&mut cx, &mut app));
        assert!(!management.is_open());
        assert!(!browser.overlay_occluded());
        assert_eq!(browser.browser_id(), browser_id);
        assert_eq!(browser.session().tabs.len(), 1);
    }

    #[test]
    fn fullscreen_and_compact_modals_clear_macos_window_controls() {
        use makepad_widgets::makepad_draw::cx_draw::CxDraw;
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut app = embedded_app(&mut cx);
        let draw_at = |cx: &mut Cx, ui: &WidgetRef, size: Vec2d| {
            let pass = DrawPass::new(cx);
            pass.set_size(cx, size);
            let mut list = DrawList2d::new(cx);
            let overlay = Overlay {
                draw_list: DrawList::new(cx),
            };
            let event = DrawEvent::default();
            let mut draw = CxDraw::new(cx, &event);
            let mut cx2d = Cx2d::new(&mut draw);
            cx2d.begin_pass(&pass, None);
            list.begin_always(&mut cx2d);
            overlay.begin(&mut cx2d);
            cx2d.begin_root_turtle(size, Layout::flow_overlay());
            ui.draw_walk_all(&mut cx2d, &mut Scope::empty(), Walk::fixed(size.x, size.y));
            overlay.end(&mut cx2d);
            cx2d.end_pass_sized_turtle();
            list.end(&mut cx2d);
            cx2d.end_pass(&pass);
        };
        let cases: &[(&[LiveId], &[LiveId], Vec2d, &str)] = &[
            (ids!(octoscript_apps_modal), ids!(octoscript_apps_modal.content.header.close), dvec2(900.0, 720.0), "MiniAppsPanel back"),
            (ids!(hagency_management_modal), ids!(hagency_management_modal.content.close), dvec2(900.0, 720.0), "HagencyPanel modal back"),
            (ids!(theme_studio_modal), ids!(theme_studio_modal.content.header.studio_close), dvec2(880.0, 720.0), "ThemeStudio close"),
            (ids!(work_review_modal), ids!(work_review_modal.content.close), dvec2(680.0, 680.0), "WorkReview close"),
            (ids!(space_management_modal), ids!(space_management_modal.content.navigation.close), dvec2(1000.0, 720.0), "SpaceManagement cancel"),
            (ids!(approval_inbox_modal), ids!(approval_inbox_modal.content.close), dvec2(900.0, 720.0), "ApprovalInbox back"),
            (ids!(agent_access_modal), ids!(agent_access_modal.content.close), dvec2(900.0, 720.0), "AgentAccess back"),
            (ids!(agent_ops_modal), ids!(agent_ops_modal.content.close), dvec2(900.0, 720.0), "AgentOps back"),
            (ids!(forward_modal), ids!(forward_modal.content.header.controls.back), dvec2(900.0, 720.0), "ForwardPanel back"),
            (ids!(moments_modal), ids!(moments_modal.content.header.controls.back), dvec2(900.0, 720.0), "MomentsPanel back"),
            (ids!(mini_app_modal), ids!(mini_app_modal.content.header.mini_close), dvec2(900.0, 720.0), "MiniAppPanel close"),
        ];
        for (modal_id, control_id, size, label) in cases {
            let modal = app.ui.modal(&mut cx, modal_id);
            modal.open(&mut cx);
            draw_at(&mut cx, &app.ui, *size);
            let rect = app.ui.widget(&mut cx, control_id).area().rect(&cx);
            assert!(
                rect.size.x > 0.0 && rect.size.y > 0.0,
                "{label} must have non-zero drawn rect: {rect:?}"
            );
            if cfg!(target_os = "macos") {
                assert!(
                    rect.pos.y >= 28.0,
                    "{label} must clear macOS traffic lights: {rect:?}"
                );
            }
            assert!(
                rect.pos.x + rect.size.x <= size.x + 0.5,
                "{label} must stay inside viewport width {}: {rect:?}",
                size.x
            );
            modal.close(&mut cx);
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod trace_backpressure_tests {
    use std::{io::{self, Write}, sync::mpsc, thread, time::Duration};

    #[test]
    fn a_stalled_diagnostic_sink_cannot_park_producers() {
        struct StalledSink(Option<mpsc::Receiver<()>>);
        impl Write for StalledSink {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if let Some(release) = self.0.take() { let _ = release.recv(); }
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> { Ok(()) }
        }

        let (release, gate) = mpsc::channel();
        let (mut writer, _guard) = super::native_trace_writer(StalledSink(Some(gate)));
        let dropped = writer.error_counter();
        let (done, finished) = mpsc::channel();
        let producer = thread::spawn(move || {
            for _ in 0..4096 { writer.write_all(b"synthetic record\n").unwrap(); }
            done.send(()).unwrap();
        });

        let finished_before_release = finished.recv_timeout(Duration::from_secs(5)).is_ok();
        release.send(()).unwrap();
        producer.join().unwrap();
        assert!(finished_before_release);
        assert!(dropped.dropped_lines() > 0);
    }
}
