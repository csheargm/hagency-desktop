//! App-wide preferences and related types.

use std::sync::atomic::{AtomicBool, Ordering};

use makepad_widgets::*;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use serde::{Deserialize, Serialize};

/// App-wide user preferences controlled by the App Settings UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppPreferences {
    /// Forces the HomeScreen `AdaptiveView` into a particular layout,
    /// or falls back to the default automatic width-based layout.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub view_mode: ViewModeOverride,
    /// * If `false` (default), the desktop layout shows one chat at a time to the right
    ///   of the rooms list, like WeChat desktop: selecting a room replaces the open chat.
    /// * If `true`, each opened room gets its own dock tab (the classic Robrix layout).
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub tabbed_chats: bool,
    /// Keep the desktop's global navigation as an icon rail.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub desktop_sidebar_collapsed: bool,
    /// * If `true` (default), plain Enter sends the message (Shift+Enter inserts a newline).
    /// * If `false`, Cmd+Enter (Apple platforms) / Ctrl+Enter (other platforms) sends the
    ///   message and plain Enter inserts a newline. This is only relevant for physical keyboards;
    ///   virtual/soft keyboards always insert a newline upon Enter.
    #[serde(default = "default_true", deserialize_with = "deserialize_or_true")]
    pub send_on_enter: bool,
    /// Max height of image thumbnails in the room timeline.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub thumbnail_max_height: ThumbnailMaxHeight,
    /// Whether incoming images in chat rooms are automatically downloaded and previewed.
    /// When `false`, uncached incoming images wait until clicked; cached images and your own
    /// uploads still appear automatically.
    #[serde(default = "default_true", deserialize_with = "deserialize_or_true")]
    pub auto_download_images: bool,
    /// UI-wide zoom level, which scaled the entire UI (not just text).
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub ui_zoom: UiZoom,
    /// Whether we send read receipts that are visible to other users or just ourself.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub read_receipts_privacy: ReadReceiptsPrivacy,
    /// When rooms get automatically marked as read.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub mark_as_read_behavior: MarkAsReadBehavior,
    /// Whether to show other users' read receipts beneath timeline events.
    #[serde(default = "default_true", deserialize_with = "deserialize_or_true")]
    pub show_read_receipts: bool,
    /// Opt-in generic desktop notifications; restoring preferences never prompts for OS permission.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub system_notifications: bool,
    /// Include room invitations in the Unreads and Mentions room filters.
    #[serde(default = "default_true", deserialize_with = "deserialize_or_true")]
    pub show_invites_in_unread_filters: bool,
    /// Whether the agent-chat workflow slash commands are offered in rooms
    /// that contain a coordinator agent. Only present in `agent_chat` builds.
    #[cfg(feature = "agent_chat")]
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub agent_chat_enabled: bool,
    /// Keep this account's resource pool running in the background owner
    /// service after Desktop quits (default). When off, Desktop pauses
    /// hosting as it quits and resumes it at its next start (ADR-192).
    #[serde(default = "default_true", deserialize_with = "deserialize_or_true")]
    pub keep_hosting_after_quit: bool,
    /// Desktop paused hosting at its last quit and resumes it once running.
    #[serde(default, deserialize_with = "crate::utils::deserialize_or_default")]
    pub hosting_paused_on_quit: bool,
    /// Origins paused on quit for this Matrix ID. The older unscoped flag
    /// applies only to an enrollment in the original daemon home.
    #[serde(default)]
    pub hosting_paused_origins: std::collections::BTreeSet<String>,

    // Note: if you add a new preference here, be sure to add a new
    // function `on_<NEW_PREFERENCE>_changed` and update `broadcast_all()`.
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            view_mode: ViewModeOverride::default(),
            tabbed_chats: false,
            desktop_sidebar_collapsed: false,
            send_on_enter: true,
            thumbnail_max_height: ThumbnailMaxHeight::default(),
            auto_download_images: true,
            ui_zoom: UiZoom::default(),
            read_receipts_privacy: ReadReceiptsPrivacy::default(),
            mark_as_read_behavior: MarkAsReadBehavior::default(),
            show_read_receipts: true,
            system_notifications: false,
            show_invites_in_unread_filters: true,
            #[cfg(feature = "agent_chat")]
            agent_chat_enabled: false,
            keep_hosting_after_quit: true,
            hosting_paused_on_quit: false,
            hosting_paused_origins: Default::default(),
        }
    }
}

impl AppPreferences {
    pub fn on_system_notifications_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.system_notifications = self.system_notifications;
        crate::system_notifications::set_enabled(self.system_notifications);
    }
    pub fn on_desktop_sidebar_collapsed_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.desktop_sidebar_collapsed = self.desktop_sidebar_collapsed;
        cx.action(AppPreferencesAction::DesktopSidebarCollapsedChanged(self.desktop_sidebar_collapsed));
    }
    /// Broadcasts the current `view_mode` to listening widgets.
    ///
    /// Call this whenever the `view_mode` preference has just changed.
    pub fn on_view_mode_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.view_mode = self.view_mode;
        cx.action(AppPreferencesAction::ViewModeChanged(self.view_mode));
    }

    /// Broadcasts the current `tabbed_chats` value to the desktop dock.
    pub fn on_tabbed_chats_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.tabbed_chats = self.tabbed_chats;
        cx.action(AppPreferencesAction::TabbedChatsChanged(self.tabbed_chats));
    }

    /// Broadcasts the current `send_on_enter` value to listening widgets.
    ///
    /// Call this whenever `send_on_enter` has just changed.
    pub fn on_send_on_enter_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.send_on_enter = self.send_on_enter;
        cx.action(AppPreferencesAction::SendOnEnterChanged(self.send_on_enter));
    }

    /// Broadcasts the current `thumbnail_max_height` to listening widgets.
    ///
    /// Approach: `mod.widgets.IMG_MSG_FIT` is a single shared
    /// `Size::Fit{max: ...}` heap object referenced by every Image widget
    /// inside an `ImageMessage` / `CondensedImageMessage` via
    /// `height: (mod.widgets.IMG_MSG_FIT)`. Because DSL field assignment
    /// stores the object *reference* (a 64-bit `ScriptValue` holding the
    /// heap index), every widget's `walk.height` points to the same slot.
    /// Mutating `IMG_MSG_FIT.max` in place is therefore observed by every
    /// holder on the next re-apply — no chain-walking, no per-derivative
    /// copies.
    ///
    /// `cx.request_script_reapply()` then fires `Event::ScriptReapply`,
    /// which walks the widget tree with `Apply::ScriptReapply`. Each Image's
    /// `Size::script_apply` re-reads `max` from the shared `IMG_MSG_FIT`
    /// object and updates the widget's `walk.height`.
    pub fn on_thumbnail_max_height_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.thumbnail_max_height = self.thumbnail_max_height;
        let px = self.thumbnail_max_height.to_pixels() as f64;
        let max_w = (px * 1.5).clamp(96.0, 680.0);
        // The `use mod.prelude.widgets.*` is required so `FitBound`
        // resolves in runtime script scope.
        script_eval!(cx, {
            use mod.prelude.widgets.*
            mod.widgets.IMG_MSG_FIT.max = FitBound.Abs(#(px))
            mod.widgets.IMG_MSG_WIDTH_FILL.max = #(max_w)
        });

        // Now that we've updated the `IMG_MSG_FIT.max` and `IMG_MSG_WIDTH_FILL.max`
        // objects in place, we need to instruct every widget that uses them to re-read
        // the new values and update their whole widget tree accordingly.
        cx.request_script_reapply();
    }

    /// Broadcasts the current `auto_download_images` preference to listening widgets.
    pub fn on_auto_download_images_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.auto_download_images = self.auto_download_images;
        AUTO_DOWNLOAD_IMAGES.store(self.auto_download_images, Ordering::Relaxed);
        cx.action(AppPreferencesAction::AutoDownloadImagesChanged(self.auto_download_images));
        cx.redraw_all();
    }

    /// Applies the current `ui_zoom` value by overriding the window's dpi factor.
    pub fn on_ui_zoom_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.ui_zoom = self.ui_zoom;
        // Session restoration can finish before the first Window is allocated.
        // Retain the preference now; WindowGeomChange reapplies it once the
        // native DPI is known. Even clearing the default override indexes a
        // window in Makepad, so it must wait too.
        if cx.windows.len() == 0 {
            cx.action(AppPreferencesAction::UiZoomChanged(self.ui_zoom));
            return;
        }
        let window_id = CxWindowPool::id_zero();
        let dpi_override = if self.ui_zoom.is_default() {
            None
        } else {
            let window = &cx.windows[window_id];
            let baseline = window.os_dpi_factor.unwrap_or(window.window_geom.dpi_factor);
            Some(baseline * self.ui_zoom.multiplier())
        };
        cx.set_window_dpi_override(window_id, dpi_override);
        cx.action(AppPreferencesAction::UiZoomChanged(self.ui_zoom));
    }

    /// Re-applies the `ui_zoom` dpi override if the window's native dpi factor changed.
    pub fn refresh_ui_zoom_override(&self, cx: &mut Cx) {
        if self.ui_zoom.is_default() || cx.windows.len() == 0 {
            return;
        }
        let window = &cx.windows[CxWindowPool::id_zero()];
        let baseline = match (window.os_dpi_factor, window.dpi_override) {
            // The OS-reported dpi factor is treated as ground truth.
            (Some(os_dpi), _) => os_dpi,
            (None, None) => window.window_geom.dpi_factor,
            (None, Some(_)) => return,
        };
        let new = baseline * self.ui_zoom.multiplier();
        let needs_update = window
            .dpi_override
            .is_none_or(|current| (current - new).abs() > 1e-6);
        if needs_update {
            self.on_ui_zoom_changed(cx);
        }
    }

    /// Applies the current `read_receipts_privacy` value for all receipt senders.
    pub fn on_read_receipts_privacy_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.read_receipts_privacy = self.read_receipts_privacy;
        SEND_PUBLIC_READ_RECEIPTS.store(
            self.read_receipts_privacy == ReadReceiptsPrivacy::Everyone,
            Ordering::Relaxed,
        );
    }

    /// Applies the current `mark_as_read_behavior` value.
    pub fn on_mark_as_read_behavior_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.mark_as_read_behavior = self.mark_as_read_behavior;
    }

    /// Applies the current `show_read_receipts` value.
    pub fn on_show_read_receipts_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.show_read_receipts = self.show_read_receipts;
        SHOW_READ_RECEIPTS.store(self.show_read_receipts, Ordering::Relaxed);
        // Read receipt avatar rows check this pref at draw time, so redraw everything.
        cx.redraw_all();
    }

    pub fn on_show_invites_in_unread_filters_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.show_invites_in_unread_filters = self.show_invites_in_unread_filters;
        cx.action(crate::home::room_filter_bubbles::RoomFilterBubblesAction::InvitesInUnread(self.show_invites_in_unread_filters));
        cx.redraw_all();
    }

    /// Applies the current `agent_chat_enabled` value.
    #[cfg(feature = "agent_chat")]
    pub fn on_agent_chat_enabled_changed(&self, cx: &mut Cx) {
        cx.global::<AppPreferencesGlobal>().0.agent_chat_enabled = self.agent_chat_enabled;
    }

    /// Applies the hosting choices; the Hosting page reads them from the global.
    pub fn on_hosting_changed(&self, cx: &mut Cx) {
        let global = &mut cx.global::<AppPreferencesGlobal>().0;
        global.keep_hosting_after_quit = self.keep_hosting_after_quit;
        global.hosting_paused_on_quit = self.hosting_paused_on_quit;
        global.hosting_paused_origins.clone_from(&self.hosting_paused_origins);
    }

    /// Broadcasts every preference to listening widgets.
    ///
    /// Used upon app-state restore so every listener picks up the loaded
    /// values without having to poll `AppState` every draw, and also
    /// after every `Event::LiveEdit` so a hot-reloaded `script_mod!` block
    /// doesn't clobber our runtime heap overrides.
    pub fn broadcast_all(&self, cx: &mut Cx) {
        self.on_view_mode_changed(cx);
        self.on_tabbed_chats_changed(cx);
        self.on_desktop_sidebar_collapsed_changed(cx);
        self.on_send_on_enter_changed(cx);
        self.on_thumbnail_max_height_changed(cx);
        self.on_auto_download_images_changed(cx);
        self.on_ui_zoom_changed(cx);
        self.on_read_receipts_privacy_changed(cx);
        self.on_mark_as_read_behavior_changed(cx);
        self.on_show_read_receipts_changed(cx);
        self.on_system_notifications_changed(cx);
        self.on_show_invites_in_unread_filters_changed(cx);
        #[cfg(feature = "agent_chat")]
        self.on_agent_chat_enabled_changed(cx);
        self.on_hosting_changed(cx);
    }
}

/// Forces the main `HomeScreen` layout into a specific variant.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewModeOverride {
    /// Select desktop/mobile based on the width available to Rinx.
    #[default]
    Automatic,
    /// Always use the wide "desktop" layout.
    ForceWide,
    /// Always use the narrow "mobile" layout.
    ForceNarrow,
}

impl ViewModeOverride {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::ForceWide,
            2 => Self::ForceNarrow,
            _ => Self::Automatic,
        }
    }
    pub fn to_index(self) -> usize {
        match self {
            Self::Automatic => 0,
            Self::ForceWide => 1,
            Self::ForceNarrow => 2,
        }
    }

    /// Returns a closure for use in `AdaptiveView::set_variant_selector`
    /// that selects this view mode override.
    pub fn variant_selector(self) -> impl FnMut(&mut Cx, &Vec2d) -> LiveId + 'static {
        move |cx: &mut Cx, parent_size: &Vec2d| match self {
            Self::Automatic => {
                // A hosted Rinx pane can be narrow inside a wide OctoSense
                // window. Prefer its allocated width over the outer window's.
                let is_desktop = if parent_size.x.is_finite() && parent_size.x > 0.0 {
                    cx.display_context.is_desktop_width(parent_size.x)
                } else {
                    // Before the first layout, no pane size is available yet.
                    cx.display_context.is_desktop()
                };
                if is_desktop {
                    live_id!(Desktop)
                } else {
                    live_id!(Mobile)
                }
            }
            Self::ForceWide => live_id!(Desktop),
            Self::ForceNarrow => live_id!(Mobile),
        }
    }
}

/// The maximum height (in pixels) of image thumbnails in the room timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThumbnailMaxHeight {
    /// 84 pixels.
    Small,
    /// 112 pixels (compact default).
    #[default]
    Medium,
    /// 220 pixels.
    Large,
    /// A user-specified maximum height in pixels.
    Custom(u32),
}

impl ThumbnailMaxHeight {
    /// Returns the max height in pixels.
    pub fn to_pixels(&self) -> u32 {
        match self {
            Self::Small => 84,
            Self::Medium => 112,
            Self::Large => 220,
            Self::Custom(v) => *v,
        }
    }
}

/// Whether the read receipts we send are visible to other users.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadReceiptsPrivacy {
    /// Sends public `m.read` receipts that other users can see.
    #[default]
    Everyone,
    /// Sends private `m.read.private` receipts, which update unread counts
    /// across your own devices, but nobody else can see your read marker.
    OnlyMyDevices,
}
impl ReadReceiptsPrivacy {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::OnlyMyDevices,
            _ => Self::Everyone,
        }
    }
    pub fn to_index(self) -> usize {
        match self {
            Self::Everyone => 0,
            Self::OnlyMyDevices => 1,
        }
    }
}

/// How we mark rooms as read.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkAsReadBehavior {
    /// Read receipts are automatically sent for messages that are visible
    /// once the user has interacted with the timeline (scrolled, clicked, or tapped it).
    #[default]
    WhenViewingMessages,
    /// Read receipts are never sent automatically, the user must manually mark rooms as read.
    Manual,
}
impl MarkAsReadBehavior {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Manual,
            _ => Self::WhenViewingMessages,
        }
    }
    pub fn to_index(self) -> usize {
        match self {
            Self::WhenViewingMessages => 0,
            Self::Manual => 1,
        }
    }
}

/// A way to allow `read_receipts_privacy` to be accessed by all threads.
static SHOW_READ_RECEIPTS: AtomicBool = AtomicBool::new(true);
pub fn show_read_receipts() -> bool { SHOW_READ_RECEIPTS.load(Ordering::Relaxed) }

static AUTO_DOWNLOAD_IMAGES: AtomicBool = AtomicBool::new(true);
pub fn auto_download_images() -> bool { AUTO_DOWNLOAD_IMAGES.load(Ordering::Relaxed) }

static SEND_PUBLIC_READ_RECEIPTS: AtomicBool = AtomicBool::new(true);

/// Returns the user's current preference of read receipt type.
pub fn preferred_receipt_type() -> ReceiptType {
    if SEND_PUBLIC_READ_RECEIPTS.load(Ordering::Relaxed) {
        ReceiptType::Read
    } else {
        ReceiptType::ReadPrivate
    }
}

fn default_true() -> bool {
    true
}

fn deserialize_or_true<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or(true))
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiZoom(pub f32);

impl UiZoom {
    pub const MIN: f32 = 0.25;
    pub const MAX: f32 = 3.00;
    pub const DEFAULT: f32 = 1.00;

    /// Step size for keyboard shortcuts.
    pub const STEP: f32 = 0.02;
    /// Step size for the app settings +/- buttons.
    pub const BUTTON_STEP: f32 = 0.05;

    /// Create a new zoom value that is properly clamped.
    pub fn new(value: f32) -> Self {
        let v = if value.is_finite() { value } else { Self::DEFAULT };
        Self(v.clamp(Self::MIN, Self::MAX))
    }

    pub fn multiplier(self) -> f64 {
        self.0 as f64
    }

    /// Returns whether this zoom value is within 0.01 of the default 100%.
    pub fn is_default(self) -> bool {
        (self.0 - Self::DEFAULT).abs() < 0.01
    }

    pub fn zoom_in_by(self, delta: f32) -> Self {
        Self::new(self.0 + delta)
    }

    pub fn zoom_out_by(self, delta: f32) -> Self {
        Self::new(self.0 - delta)
    }

    pub fn reset() -> Self {
        Self(Self::DEFAULT)
    }

    pub fn format_percent(self) -> String {
        let pct = self.0 * 100.0;
        let rounded = pct.round();
        if (pct - rounded).abs() < 0.05 {
            format!("{}%", rounded as i32)
        } else {
            format!("{:.1}%", pct)
        }
    }
}

impl Default for UiZoom {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

/// Actions emitted when an app-wide preference changes so other parts of the
/// app can react.
///
/// Note: the thumbnail max-height preference is *not* an action — it mutates
/// the shared `mod.widgets.IMG_MSG_FIT` heap object in place and relies on
/// `cx.request_script_reapply()` to propagate the change to every Image
/// widget via `Apply::Reload`.
#[derive(Debug, Clone)]
pub enum AppPreferencesAction {
    ViewModeChanged(ViewModeOverride),
    TabbedChatsChanged(bool),
    DesktopSidebarCollapsedChanged(bool),
    SendOnEnterChanged(bool),
    AutoDownloadImagesChanged(bool),
    UiZoomChanged(UiZoom),
}

/// A `Cx` global mirror of the current [`AppPreferences`].
///
/// Kept in sync by the individual `on_*_changed` methods (and thus by
/// [`AppPreferences::broadcast_all`] at app-state restore). Widgets that
/// need to read a preference value at construction time — where
/// `scope.data` is not yet populated with `AppState` — can read it from
/// here via `cx.global::<AppPreferencesGlobal>()`.
#[derive(Default, Clone)]
pub struct AppPreferencesGlobal(pub AppPreferences);

#[cfg(test)]
mod startup_zoom_tests {
    use super::*;

    #[test]
    fn restored_zoom_waits_for_first_window() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut preferences = AppPreferences::default();
        // Default restoration used to panic even when it only cleared zoom.
        preferences.on_ui_zoom_changed(&mut cx);
        preferences.ui_zoom = UiZoom(1.25);
        preferences.on_ui_zoom_changed(&mut cx);
        preferences.refresh_ui_zoom_override(&mut cx);
        assert_eq!(cx.global::<AppPreferencesGlobal>().0.ui_zoom, UiZoom(1.25));
        assert_eq!(cx.windows.len(), 0);

        let window = WindowHandle::new(&mut cx);
        let id = window.window_id();
        cx.windows[id].os_dpi_factor = Some(2.0);
        cx.windows[id].window_geom.dpi_factor = 2.0;
        // This is the existing WindowGeomChange path after allocation.
        preferences.refresh_ui_zoom_override(&mut cx);
        assert_eq!(cx.windows[id].dpi_override, Some(2.5));
        preferences.ui_zoom = UiZoom::default();
        preferences.on_ui_zoom_changed(&mut cx);
        assert_eq!(cx.windows[id].dpi_override, None);
    }

    #[test]
    fn auto_download_images_defaults_true_persists_false_and_updates_global() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        // Legacy JSON missing `auto_download_images` must deserialize to `true`.
        let legacy: AppPreferences = serde_json::from_str("{}").unwrap();
        assert!(legacy.auto_download_images);
        assert_eq!(legacy.thumbnail_max_height.to_pixels(), 112);
        assert_eq!(ThumbnailMaxHeight::Small.to_pixels(), 84);
        assert_eq!(ThumbnailMaxHeight::Large.to_pixels(), 220);

        let mut prefs = legacy;
        prefs.auto_download_images = false;
        let json = serde_json::to_string(&prefs).unwrap();
        let roundtrip: AppPreferences = serde_json::from_str(&json).unwrap();
        assert!(!roundtrip.auto_download_images);

        roundtrip.on_auto_download_images_changed(&mut cx);
        assert!(!cx.global::<AppPreferencesGlobal>().0.auto_download_images);
        assert!(!auto_download_images());

        // Restore global atomic back to default `true` so other tests aren't affected.
        let restored = AppPreferences::default();
        restored.on_auto_download_images_changed(&mut cx);
        assert!(cx.global::<AppPreferencesGlobal>().0.auto_download_images);
        assert!(auto_download_images());
    }

    #[test]
    fn on_thumbnail_max_height_changed_updates_script_objects_without_errors() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
            vm.bx.captured_errors = Some(Vec::new());
        });
        let mut prefs = AppPreferences::default();
        for variant in [
            ThumbnailMaxHeight::Small,
            ThumbnailMaxHeight::Medium,
            ThumbnailMaxHeight::Large,
            ThumbnailMaxHeight::Custom(160),
        ] {
            prefs.thumbnail_max_height = variant;
            prefs.on_thumbnail_max_height_changed(&mut cx);
        }
        let errors = cx.with_vm(|vm| vm.take_errors());
        assert!(
            errors.is_empty(),
            "on_thumbnail_max_height_changed produced VM errors: {errors:?}"
        );
    }
}
