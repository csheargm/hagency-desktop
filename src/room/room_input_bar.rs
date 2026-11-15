//! The RoomInputBar widget contains all components related to sending messages/content to a room.
//!
//! The RoomInputBar is capped to a maximum height of 75% of the containing RoomScreen's height.
//!
//! The widgets included in the RoomInputBar are:
//! * a preview of the message the user is replying to.
//! * the location preview (which allows you to send your current location to the room),
//!   plus a menu item to show the location preview.
//! * a button that opens the RoomScreen-level popup menu for uploads/location.
//! * If TSP is enabled, a checkbox to enable TSP signing for the outgoing message.
//! * A MentionableTextInput, which allows the user to type a message
//!   and mention other users via the `@` key.
//! * Native streaming speech-to-text dictation, via a microphone button inside the text input.
//! * A button to send the message.
//! * The editing pane, which is shown when the user is editing a previous message.
//! * A tombstone footer, which is shown if the room has been tombstoned (replaced).
//! * A "cannot-send-message" notice, which is shown if the user cannot send messages to the room.
//!

use crate::theme::Snapshot as ThemeSnapshot;
use crate::sliding_sync::{ComposerSendCompletion, ComposerSendOutcome, TrailingTextMessage};
use std::{collections::VecDeque, sync::Arc};
use makepad_widgets::*;
use robius_speech::{NativeSpeechEvent, NativeSpeechSession, Replacement, SpeechErrorKind};
use super::draft_attachment::{
    DraftAttachmentAction, MAX_STAGED_ATTACHMENTS, StagedAttachment, classify_paste_keystroke,
    extract_clipboard_image_sources, spawn_stage_clipboard_source,
};
#[cfg(target_os = "linux")]
use super::draft_attachment::spawn_stage_linux_clipboard_fallback;
use super::speech_input::{SpeechInput, SpeechPhase};
use matrix_sdk::room::RoomMember;
use matrix_sdk::room::reply::{EnforceThread, Reply};
use ruma::events::room::message::AddMentions;
use matrix_sdk_ui::timeline::{EmbeddedEvent, EventTimelineItem, TimelineEventItemId};
use ruma::{events::room::message::{LocationMessageEventContent, MessageType, ReplyWithinThread, RoomMessageEventContent}, OwnedEventId, OwnedRoomId, OwnedTransactionId};
use crate::{block_user_modal::{BlockUserModalAction, BlockUserRequest}, home::{editing_pane::{EditingPaneState, EditingPaneWidgetExt, EditingPaneWidgetRefExt}, location_preview::{LocationPreviewWidgetExt, LocationPreviewWidgetRefExt}, room_screen::{MessageAction, populate_preview_of_timeline_item}, rooms_list::RoomsListRef, tombstone_footer::{SuccessorRoomDetails, TombstoneFooterWidgetExt}, upload_progress::{UploadProgressViewWidgetRefExt, UploadState}}, join_leave_room_modal::{JoinLeaveModalKind, JoinLeaveRoomModalAction}, location::init_location_subscriber, profile::user_profile::{ShowUserProfileAction, UserProfile, UserProfileAndRoomId}, room::BasicRoomDetails, settings::app_preferences::{AppPreferencesAction, AppPreferencesGlobal}, shared::{avatar::{AvatarState, AvatarWidgetRefExt}, file_upload_modal::{AttachmentUpload, FilePreview, FileUploadAttemptId, FileUploadMetadata, PendingUpload, handle_picked_file, handle_picker_launch_errors, next_file_upload_attempt_id}, html_or_plaintext::HtmlOrPlaintextWidgetRefExt, image_viewer::{ImageViewerAction, ImageViewerMetaData, LoadState}, mentionable_text_input::{MentionableTextInputWidgetExt, MentionableTextInputWidgetRefExt, MentionableTextInputState}, popup_list::{PopupKind, enqueue_popup_notification}, room_input_popup_menu::RoomInputPopupMenuAction, slash_commands::{SlashCommandAction, SlashCommandOutcome}}, sliding_sync::{MatrixRequest, TimelineKind, UserPowerLevels, submit_async_request}, utils};
use crate::room::reply_preview::CollapsiblePreviewWidgetRefExt;
use crate::home::editing_pane::EditingPaneRef;
use crate::shared::mentionable_text_input::MentionableTextInputRef;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*


    // ---- Composer toolbar building blocks (robrix2's visual language, RBX_* tokens) ----
    // Ghost icon button for the composer toolbar: transparent fill, subtle
    // hover/press wash, secondary-grey icon.
    mod.widgets.ComposerToolButton = mod.widgets.RobrixIconButton {
        width: 40 height: 40
        align: Align{x: 0.5 y: 0.5}
        margin: Inset{left: 2, right: 2, top: 2, bottom: 2}
        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
        spacing: 0,
        draw_icon +: { color: (RBX_FG_SECONDARY) }
        draw_bg +: {
            color: #0000
            color_hover: (RBX_BG_HOVER)
            color_down: (RBX_BG_PRESSED)
            border_size: 0.0
            border_radius: (RBX_RADIUS_SM)
        }
        icon_walk: Walk{width: 20, height: 20}
        text: "",
    }

    // Icon-only buttons name themselves for assistive technology (`a11y_name`).
    mod.widgets.ComposerEmojiPickerButton = mod.widgets.ComposerToolButton {
        draw_icon.svg: ICON_ADD_REACTION
        a11y_name: #(crate::i18n::tr("Insert emoji")) i18n_a11y_name: "Insert emoji"
    }
    mod.widgets.ComposerMoreButton = mod.widgets.ComposerToolButton {
        draw_icon.svg: ICON_ADD
        a11y_name: #(crate::i18n::tr("More options")) i18n_a11y_name: "More options"
    }

    // Same ghost shell, but renders a text glyph (e.g. "@" / "/") instead of an
    // SVG icon — used for the mention and slash-command shortcuts.
    mod.widgets.ComposerGlyphButton = mod.widgets.RobrixIconButton {
        margin: Inset{left: 2, right: 2, top: 2, bottom: 2}
        padding: Inset{left: 9, right: 9, top: 4, bottom: 4}
        spacing: 0,
        align: Align{x: 0.5, y: 0.5}
        icon_walk: Walk{width: 0, height: 0}
        draw_bg +: {
            color: #0000
            color_hover: (RBX_BG_HOVER)
            color_down: (RBX_BG_PRESSED)
            border_size: 0.0
            border_radius: (RBX_RADIUS_SM)
        }
        draw_text +: {
            color: (RBX_FG_SECONDARY)
            color_hover: (RBX_FG_SECONDARY)
            color_down: (RBX_FG_SECONDARY)
            text_style: MESSAGE_TEXT_STYLE { font_size: (16.0 * mod.widgets.RINX_TEXT_SCALE) }
        }
        text: "",
    }

    // One entry of the quick emoji row that the toolbar's emoji button toggles.
    mod.widgets.ComposerEmojiButton = mod.widgets.RobrixIconButton {
        spacing: 0
        text: ""
        margin: 0
        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
        icon_walk: Walk{width: 0, height: 0}
        draw_text +: {
            color: (RBX_FG_PRIMARY)
            color_hover: (RBX_FG_PRIMARY)
            color_down: (RBX_FG_PRIMARY)
            text_style: MESSAGE_TEXT_STYLE { font_size: (15.0 * mod.widgets.RINX_TEXT_SCALE) }
        }
        draw_bg +: {
            color: (RBX_BG_SURFACE)
            color_hover: (RBX_BG_HOVER)
            color_down: (RBX_BG_PRESSED)
            border_size: 1.0
            border_color: (RBX_STROKE_SOFT)
            border_radius: (RBX_RADIUS_SM)
        }
    }

    // A single thumbnail chip in the inline draft attachment strip above the composer input.
    mod.widgets.DraftAttachmentChip = RoundedView {
        visible: false,
        width: 60, height: 60,
        flow: Overlay,
        show_bg: true,
        draw_bg +: {
            color: (RBX_BG_HOVER)
            border_radius: 6.0
            border_size: 1.0
            border_color: (RBX_STROKE_SOFT)
        }

        thumb_button := View {
            width: Fill, height: Fill
            padding: 2
            cursor: MouseCursor.Hand
            align: Align{x: 0.5, y: 0.5}

            thumb := Image {
                width: Fill, height: Fill
                fit: ImageFit.Smallest
                draw_bg +: { border_radius: 4.0 }
            }
        }

        remove_overlay := View {
            width: Fill, height: Fill
            align: Align{x: 1.0, y: 0.0}
            padding: 2

            remove_button := RobrixIconButton {
                width: 18, height: 18
                padding: 0, spacing: 0
                grab_key_focus: false
                align: Align{x: 0.5, y: 0.5}
                icon_walk: Walk{width: 10, height: 10}
                text: ""
                draw_icon +: { svg: (ICON_CLOSE), color: #fff } // theme-content: fixed white glyph over dark scrim on arbitrary photo thumbnails.
                draw_bg +: {
                    color: #000000a8 // theme-content: fixed dark scrim over arbitrary photo thumbnails.
                    color_hover: mod.widgets.RINX_DANGER_FG
                    color_down: mod.widgets.RINX_DANGER_FG
                    border_radius: 9.0
                    border_size: 0.0
                }
            }
        }
    }

    mod.widgets.RoomInputBar = set_type_default() do #(RoomInputBar::register_widget(vm)) {
        ..mod.widgets.RoundedView

        width: Fill,
        height: Fit{max: FitBound.Rel{base: Base.Full, factor: 0.75}}
        flow: Down,
        clip_x: false,
        clip_y: false,
        new_batch: true

        // The composer is a floating card: this wrapper is painted in the page
        // colour and insets the white `input_bar` card so a gap shows around it.
        padding: Inset{left: 8, right: 8, top: 4, bottom: 8}
        show_bg: true,
        draw_bg +: {
            color: (COLOR_PRIMARY_DARKER)
            border_size: 0.0
        }

        // The top-most element is a preview of the message that the user is replying to, if any.
        replying_preview := ReplyingPreview { }

        // Below that, display a preview of the current location that a user is about to send.
        location_preview := LocationPreview { }

        pending_send_notice := Label {
            visible: false
            width: Fit height: Fit
            draw_text.color: (RBX_FG_SECONDARY)
            text: #(crate::i18n::tr("Sending…")) i18n_text: "Sending…"
        }

        restore_draft := ButtonFlat {
            visible: false
            width: Fit height: Fit
            text: #(crate::i18n::tr("Restore unsent draft")) i18n_text: "Restore unsent draft"
        }

        // Upload progress view (shown when a file upload is in progress)
        upload_progress_view := UploadProgressView { }

        // Below that, display one of multiple possible views:
        // * the message input bar (buttons and message TextInput).
        // * a notice that the user can't send messages to this room.
        // * if this room was tombstoned, a "footer" view showing the successor room info.
        // * the EditingPane, which slides up as an overlay in front of the other views below.
        overlay_wrapper := View {
            width: Fill,
            height: Fit{max: FitBound.Rel{base: Base.Full, factor: 0.75}}
            flow: Overlay,

            // The white composer card: a toolbar row on top, then the quick
            // emoji row (hidden until toggled), then the text input + send button.
            input_bar := RoundedView {
                width: Fill,
                height: Fit{max: FitBound.Rel{base: Base.Full, factor: 0.75}}
                flow: Down
                padding: 6,
                spacing: 4
                show_bg: true,
                draw_bg +: {
                    color: (RBX_BG_SURFACE)
                    border_radius: (RBX_RADIUS_XS)
                    border_color: (RBX_STROKE_SOFT)
                    border_size: 1.0
                }

                button_row := View {
                    width: Fill, height: Fit
                    flow: Right
                    align: Align{y: 0.5}

                    // A checkbox that enables TSP signing for the outgoing message.
                    // If TSP is not enabled, this will be an empty invisible view.
                    tsp_sign_checkbox := TspSignAnycastCheckbox {
                        margin: Inset{left: 4, right: 2}
                    }

                    // Opens the native file picker directly.
                    send_attachment_button := mod.widgets.ComposerToolButton {
                        draw_icon +: { svg: (ICON_ADD_ATTACHMENT) }
                        a11y_name: #(crate::i18n::tr("Attach a file")) i18n_a11y_name: "Attach a file"
                    }

                    // Inserts an "@" to start a member mention.
                    at_mention_button := mod.widgets.ComposerGlyphButton {
                        text: "@",
                        a11y_name: #(crate::i18n::tr("Mention someone")) i18n_a11y_name: "Mention someone"
                    }

                    // Toggles the quick emoji row above the input.
                    emoji_picker_button := mod.widgets.ComposerEmojiPickerButton {}

                    // Inserts a "/" to open the slash-command popup.
                    slash_command_button := mod.widgets.ComposerGlyphButton {
                        text: "/",
                        a11y_name: #(crate::i18n::tr("Insert a command")) i18n_a11y_name: "Insert a command"
                    }

                    // Opens the popup menu with the other things to send (photos, files, location).
                    open_popup_menu_button := mod.widgets.ComposerMoreButton {}
                }

                emoji_picker_popup := View {
                    visible: false
                    width: Fit
                    height: Fit
                    flow: Right{wrap: true}
                    align: Align{x: 0.0, y: 0.5}
                    margin: Inset{left: 5, top: 1, bottom: 1}
                    spacing: 6

                    emoji_smile_button := mod.widgets.ComposerEmojiButton { text: "😀" }
                    emoji_joy_button := mod.widgets.ComposerEmojiButton { text: "😂" }
                    emoji_thumbsup_button := mod.widgets.ComposerEmojiButton { text: "👍" }
                    emoji_heart_button := mod.widgets.ComposerEmojiButton { text: "❤️" }
                    emoji_fire_button := mod.widgets.ComposerEmojiButton { text: "🔥" }
                    emoji_party_button := mod.widgets.ComposerEmojiButton { text: "🎉" }
                    emoji_think_button := mod.widgets.ComposerEmojiButton { text: "🤔" }
                    emoji_clap_button := mod.widgets.ComposerEmojiButton { text: "👏" }
                }

                draft_attachment_strip := View {
                    visible: false
                    width: Fill, height: Fit
                    flow: Flow.Right{wrap: true}
                    align: Align{x: 0.0, y: 0.5}
                    margin: Inset{left: 6, right: 6, top: 4, bottom: 2}
                    spacing: 8

                    draft_chip_0 := mod.widgets.DraftAttachmentChip {}
                    draft_chip_1 := mod.widgets.DraftAttachmentChip {}
                    draft_chip_2 := mod.widgets.DraftAttachmentChip {}
                    draft_chip_3 := mod.widgets.DraftAttachmentChip {}
                    draft_chip_4 := mod.widgets.DraftAttachmentChip {}
                    draft_chip_5 := mod.widgets.DraftAttachmentChip {}
                    draft_chip_6 := mod.widgets.DraftAttachmentChip {}
                    draft_chip_7 := mod.widgets.DraftAttachmentChip {}

                    draft_staging_spinner := View {
                        visible: false
                        width: Fit, height: 60
                        flow: Right, align: Align{y: 0.5}, spacing: 6, padding: Inset{left: 4, right: 4}
                        LoadingSpinner { width: 16, height: 16, draw_bg.color: (RBX_FG_SECONDARY) }
                        Label {
                            width: Fit, height: Fit
                            draw_text +: {
                                color: (RBX_FG_SECONDARY),
                                text_style: REGULAR_TEXT { font_size: (11 * mod.widgets.RINX_TEXT_SCALE) }
                            }
                            text: #(crate::i18n::tr("Reading image…")) i18n_text: "Reading image…"
                        }
                    }
                }

                // Bottom row: message input (fill) + send button (right). This is the
                // focused row, so it rides just above the on-screen keyboard.
                message_row := View {
                    width: Fill, height: Fit
                    flow: Right
                    // Bottom-align everything so the send button sticks to the bottom
                    // even when the mentionable_text_input box is very tall.
                    align: Align{y: 1.0},

                    mentionable_text_input := MentionableTextInput {
                        width: Fill,
                        flow: Overlay,
                        margin: Inset{ top: 2, bottom: 2, left: 2, right: 4 },

                        text_input := RobrixTextInput {
                            empty_text: #(crate::i18n::tr("Write a message (in Markdown)…")) i18n_empty_text: "Write a message (in Markdown)…"
                            is_multiline: true,
                            // Reserve the microphone's gutter so it never overlaps the draft.
                            padding: Inset{top: 10, bottom: 10, left: 8, right: 48}
                            // Borderless + transparent: the text sits directly on the
                            // white composer card.
                            draw_bg +: {
                                border_size: 0.0
                                color: #0000
                                color_hover: #0000
                                color_focus: #0000
                                color_down: #0000
                                color_empty: #0000
                            }
                        }

                        speech_overlay := View {
                            width: Fill, height: Fill
                            align: Align{x: 1.0, y: 1.0}
                            // No vertical padding: the button is nearly as tall as a
                            // single-line input, so any would push it past the bottom edge.
                            padding: Inset{top: 0, bottom: 0, left: 4, right: 4}

                            // One widget for both states: the icon at rest, a meter while recording.
                            speech_button := RobrixIconButton {
                                a11y_name: #(crate::i18n::tr("Dictate a message")) i18n_a11y_name: "Dictate a message"
                                width: 32, height: 32
                                padding: 7
                                spacing: 0
                                grab_key_focus: false
                                enable_long_press: false
                                icon_walk: Walk{width: 18, height: 18}
                                draw_icon +: {
                                    svg: crate_resource("self://resources/icons/microphone.svg")
                                    color: mod.widgets.RINX_INK
                                }
                                draw_bg +: {
                                    color: #0000
                                    color_hover: mod.widgets.RINX_HOVER
                                    color_down: mod.widgets.RINX_PRESSED
                                    // Set from Rust: 1.0 while recording, plus the three
                                    // most recent microphone levels, each normalized 0..=1.
                                    recording: instance(0.0)
                                    level_0: instance(0.0)
                                    level_1: instance(0.0)
                                    level_2: instance(0.0)
                                    bar_color: instance(mod.widgets.RINX_ON_ACCENT)
                                    pixel: fn() {
                                        let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                                        // Same state blend the stock button face uses.
                                        let face = mix(
                                            mix(self.color, self.color_hover, self.hover),
                                            self.color_down,
                                            self.down
                                        )
                                        sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, self.border_radius)
                                        sdf.fill(face)
                                        if self.recording > 0.5 {
                                            // Three bars, centred in the button by construction.
                                            let bar = 3.0
                                            let gap = 3.0
                                            let x = (self.rect_size.x - (bar * 3.0 + gap * 2.0)) * 0.5
                                            let middle = self.rect_size.y * 0.5
                                            let h0 = 4.0 + self.level_0 * 13.0
                                            let h1 = 4.0 + self.level_1 * 13.0
                                            let h2 = 4.0 + self.level_2 * 13.0
                                            sdf.box(x, middle - h0 * 0.5, bar, h0, 1.5)
                                            sdf.fill(self.bar_color)
                                            sdf.box(x + bar + gap, middle - h1 * 0.5, bar, h1, 1.5)
                                            sdf.fill(self.bar_color)
                                            sdf.box(x + (bar + gap) * 2.0, middle - h2 * 0.5, bar, h2, 1.5)
                                            sdf.fill(self.bar_color)
                                        }
                                        return sdf.result
                                    }
                                }
                            }
                        }
                    }

                    // Filled teal send button: a rounded square, white icon, greyed out
                    // (via `enable_send_message_button`) while the draft is empty.
                    send_message_button := RobrixIconButton {
                        enabled: false,
                        width: 40, height: 40,
                        align: Align{x: 0.5, y: 0.5}
                        spacing: 0,
                        text: "",
                        a11y_name: #(crate::i18n::tr("Send message")) i18n_a11y_name: "Send message"
                        margin: Inset{left: 2, right: 2, top: 2, bottom: 2}
                        padding: 0
                        draw_bg +: {
                            color: (RBX_BG_DISABLED)
                            color_hover: (RBX_ACCENT_HOVER)
                            color_down: (RBX_ACCENT_PRESSED)
                            color_disabled: (RBX_BG_DISABLED)
                            border_size: 0.0
                            border_radius: (RBX_RADIUS_XS)
                        }
                        draw_icon +: { svg: (ICON_SEND), color: (RBX_FG_DISABLED) }
                        icon_walk: Walk{width: 22, height: 22},
                    }
                }
            }

            can_not_send_message_notice := SolidView {
                visible: false
                padding: 20
                align: Align{x: 0.5, y: 0.5}
                width: Fill, height: Fit

                show_bg: true
                draw_bg.color: (COLOR_SECONDARY)

                text := Label {
                    width: Fill,
                    flow: Flow.Right{wrap: true},
                    align: Align{x: 0.5, y: 0.5}
                    draw_text +: {
                        color: (COLOR_TEXT)
                        text_style: theme.font_italic {font_size: (12.2 * mod.widgets.RINX_TEXT_SCALE)}
                    }
                    text: #(crate::i18n::tr("You don't have permission to post to this room.")) i18n_text: "You don't have permission to post to this room.",
                }
            }

            tombstone_footer := TombstoneFooter { }

            editing_pane := EditingPane { }
        }
    }
    mod.widgets.MobileRoomInputBar = mod.widgets.RoomInputBar {
        mobile: true
        replying_preview := mod.widgets.MobileReplyingPreview {}
        padding: Inset{left: 8 right: 8 top: 6 bottom: 8}
        draw_bg.color: mod.widgets.RINX_PAGE
        overlay_wrapper +: {
            input_bar +: {
                padding: 0 spacing: 0
                draw_bg +: {color: mod.widgets.RINX_PAGE border_size: 0 border_radius: 0}
                button_row.visible: false
                message_row +: {
                    align: Align{y: 0.5} spacing: 5
                    mentionable_text_input +: {
                        margin: 0
                        text_input +: {
                            empty_text: #(crate::i18n::tr("Message")) i18n_empty_text: "Message"
                            padding: Inset{left: 10 right: 35 top: 10 bottom: 10}
                            draw_text +: {color: mod.widgets.RINX_INK text_style: theme.font_regular {font_size: (12.5 * mod.widgets.RINX_TEXT_SCALE)}}
                            draw_bg +: {
                                color: mod.widgets.RINX_SURFACE color_hover: mod.widgets.RINX_SURFACE color_focus: mod.widgets.RINX_SURFACE
                                color_empty: mod.widgets.RINX_SURFACE border_radius: 5
                            }
                        }
                    }
                    send_message_button +: {
                        visible: false margin: 0
                    }
                    mobile_emoji_button := mod.widgets.ComposerEmojiPickerButton {margin: 0}
                    mobile_more_button := mod.widgets.ComposerMoreButton {margin: 0}
                }
            }
        }
    }

}

/// Which view the `RoomInputBar` should show, based on room state.
enum RoomInputBarMode<'a> {
    /// The user can send messages, so show the regular message input bar.
    Input,
    /// The user cannot send messages, so show a notice saying so.
    CannotSend,
    /// This room was replaced, so show the tombstone footer.
    Tombstoned {
        room_id: &'a OwnedRoomId,
        successor: &'a SuccessorRoomDetails,
    },
}

/// The input bar at the bottom of a RoomScreen that allows the user to send messages, upload files, etc.
///
/// It also shows the tombstone footer for rooms that have been tombstoned,
/// or a notice that the user cannot send messages to this room.
#[derive(Script, Widget)]
pub struct RoomInputBar {
    #[rust]
    appearance: ThemeSnapshot,
    #[live]
    mobile: bool,
    #[source]
    source: ScriptObjectRef,
    #[deref]
    view: View,

    /// Whether the `ReplyingPreview` was visible when the `EditingPane` was shown.
    /// If true, when the `EditingPane` gets hidden, we need to re-show the `ReplyingPreview`.
    #[rust] was_replying_preview_visible: bool,
    /// Info about the message event that the user is currently replying to, if any.
    #[rust] replying_to: Option<(EventTimelineItem, EmbeddedEvent)>,
    /// Cached natural Fit height of the input_bar, used as the animation
    /// target when the editing pane is being hidden.
    #[rust] input_bar_natural_height: f64,
    /// Whether the currently-displayed room is encrypted, used to style the send button.
    #[rust] is_encrypted: bool,
    /// Whether the send button is currently enabled (the message input is non-empty).
    #[rust] is_send_enabled: bool,
    #[rust] typing_broadcast: TypingBroadcast,
    #[rust] pending_sends: VecDeque<PendingComposerSend>,
    #[rust] unsent_drafts: VecDeque<ComposerDraft>,
    /// The room or thread that this RoomInputBar is currently within.
    #[rust] timeline_kind: Option<TimelineKind>,
    /// The widget UID of the RoomScreen containing this RoomInputBar.
    #[rust] room_screen_widget_uid: Option<WidgetUid>,
    /// The currently-running speech-to-text dictation session.
    #[rust] speech: Option<SpeechInput>,
    /// What the microphone button is currently displaying.
    #[rust] speech_controls: SpeechControls,
    /// Whether the quick emoji row above the text input is currently shown.
    #[rust] is_emoji_picker_expanded: bool,
    /// Children used on each input event or draw.
    #[rust] child_refs: Option<InputBarChildRefs>,
    /// Images pasted into this composer waiting to be sent alongside (or without) text.
    #[rust] staged_attachments: Vec<StagedAttachment>,
    /// Count of background clipboard-image staging jobs currently running.
    #[rust] staging_in_flight: usize,
    /// Monotonic paste sequence ID for correlating async clipboard staging results.
    #[rust] next_paste_id: u64,
    /// Pending clipboard read initiated by a paste keystroke in the composer.
    #[rust] pending_paste: Option<PendingPaste>,
    /// Snapshot captured when `Event::TextInput { was_paste: true }` arrives BEFORE `Event::KeyDown(KeyV)`
    /// (as on macOS AppKit), so a subsequent image clipboard reply can cleanly roll back the pasted text.
    #[rust] pre_keydown_paste_state: Option<MentionableTextInputState>,
    /// When an image paste arrived before the HAL's accompanying `Event::TextInput { was_paste: true }`,
    /// swallow that single trailing text paste so file-path garbage does not pollute the draft.
    #[rust] suppress_next_hal_text_paste: bool,
}

struct PendingPaste {
    request: u64,
    paste_id: u64,
    hal_pastes_text: bool,
    saw_hal_text_paste: bool,
    saved_input_state: MentionableTextInputState,
}

struct PendingComposerSend {
    completion: tokio::sync::oneshot::Receiver<ComposerSendOutcome>,
    draft: ComposerDraft,
}

struct ComposerDraft {
    #[cfg(feature = "tsp")]
    sign_with_tsp: bool,
    input: MentionableTextInputState,
    replying_to: Option<(EventTimelineItem, EmbeddedEvent)>,
    staged_attachments: Vec<StagedAttachment>,
}

#[derive(Clone)]
struct InputBarChildRefs {
    reply_preview_content: WidgetRef,
    input_bar: ViewRef,
    mentionable_text_input: MentionableTextInputRef,
    open_popup_menu_button: ButtonRef,
    send_message_button: ButtonRef,
    cancel_reply_button: ButtonRef,
    send_location_button: ButtonRef,
    editing_pane: EditingPaneRef,
}

/// The microphone buttons current display state.
#[derive(Default, PartialEq)]
pub(super) struct SpeechControls {
    /// Whether this platform has STT recognition at all.
    /// * `Some(true)` if speech input is supported and available.
    /// * `Some(false)` if speech input is not supported or available.
    /// * `None` if it's unknown.
    pub supported: Option<bool>,
    /// The phase being shown, or `None` when no session is running
    pub phase: Option<SpeechPhase>,
    /// The three most recent microphone level samples, oldest first.
    /// These determine the height/amplitude of the three bars that are drawn
    /// in place of the microphone icon as a little sound waveform.
    pub levels: Option<[f32; 3]>,
}

impl ScriptHook for RoomInputBar {
    fn on_after_apply(
        &mut self,
        vm: &mut ScriptVm,
        apply: &Apply,
        _scope: &mut Scope,
        _value: ScriptValue,
    ) {
        self.appearance = crate::theme::snapshot_for_vm(vm);
        if apply.is_reload() {
            self.child_refs = None;
        }
        if apply.is_script_reapply() {
            vm.with_cx_mut(|cx| {
                self.sync_draft_attachment_strip(cx);
                self.enable_send_message_button(cx, self.is_send_enabled);
                self.update_send_status(cx);
            });
        }
    }
    fn on_after_reload(&mut self, _vm: &mut ScriptVm) {
        self.child_refs = None;
    }
    fn on_after_new(&mut self, vm: &mut ScriptVm) {
        vm.with_cx_mut(|cx| {
            let send_on_enter = cx.global::<AppPreferencesGlobal>().0.send_on_enter;
            self.mentionable_text_input(cx, ids!(mentionable_text_input))
                .text_input_ref()
                .set_submit_on_enter(send_on_enter);
            self.initialize_speech_controls(cx);
        });
    }
}

impl Widget for RoomInputBar {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if matches!(event, Event::LiveEdit | Event::ScriptReapply) {
            // Theme/language reapplication restores the template SVG. Restore
            // the room's lock badge after the VM has finished that apply walk.
            self.update_encryption_state(cx, self.is_encrypted);
        }
        // Pressing `Escape` will stop speech recording/recognition regardless of key focus.
        let should_end_speech = matches!(event, Event::KeyDown(KeyEvent { key_code: KeyCode::Escape, .. }))
            && matches!(self.speech_phase(), Some(SpeechPhase::Listening) | Some(SpeechPhase::Starting));
        if should_end_speech {
            match self.speech.as_mut() {
                Some(speech) if speech.phase == SpeechPhase::Listening => speech.stop(),
                _ => self.cancel_dictation(cx),
            }
            self.update_speech_controls(cx);
            return;
        }

        if matches!(event, Event::Signal) { self.poll_pending_sends(cx); }
        self.handle_speech_event(cx, event);
        self.take_assistant_draft(cx);

        let reply_preview_area = self.child_refs(cx).reply_preview_content.area();
        match event.hits(cx, reply_preview_area) {
            // If the hit occurred on the replying message preview, jump to it.
            Hit::FingerUp(fe) if fe.is_over && fe.is_primary_hit() && fe.was_tap() => {
                if let Some(event_id) = self.replying_to.as_ref()
                    .and_then(|(event_tl_item, _)| event_tl_item.event_id().map(ToOwned::to_owned))
                {
                    if let Some(room_screen_widget_uid) = self.room_screen_widget_uid {
                        cx.widget_action(
                            room_screen_widget_uid,
                            MessageAction::JumpToEvent(event_id),
                        );
                    }
                } else {
                    enqueue_popup_notification(
                        "BUG: couldn't find the message you're replying to.",
                        PopupKind::Error,
                        None,
                    );
                }
            }
            _ => {}
        }

        // Handle clicks on staged draft attachment chip thumbnails to open ImageViewer preview.
        for idx in 0..self.staged_attachments.len().min(MAX_STAGED_ATTACHMENTS) {
            let thumb_area = self.view.view(cx, draft_chip_thumb_button_ids(idx)).area();
            let remove_rect = self.view.button(cx, draft_chip_remove_button_ids(idx)).area().rect(cx);
            match event.hits(cx, thumb_area) {
                Hit::FingerUp(fe)
                    if fe.is_over
                        && fe.is_primary_hit()
                        && fe.was_tap()
                        && !remove_rect.contains(fe.abs) =>
                {
                    if let Some(att) = self.staged_attachments.get(idx) {
                        cx.action(ImageViewerAction::Show(LoadState::Loading(
                            None,
                            Some(ImageViewerMetaData {
                                avatar_parameter: None,
                                timestamp: None,
                                image_name: att.filename.clone(),
                                image_file_size: att.size,
                                downloadable: None,
                            }),
                        )));
                        cx.action(ImageViewerAction::Show(LoadState::Loaded(Arc::clone(
                            &att.preview_bytes,
                        ))));
                    }
                    break;
                }
                _ => {}
            }
        }

        if let Event::Actions(actions) = event {
            self.handle_actions(cx, actions);
        }

        // Composer paste handling: capture paste shortcuts (Ctrl+V, Cmd+V, Linux Super+V,
        // Shift+Insert) across all 3 platform event arrival orders:
        //   1. `TextInput(was_paste) -> KeyDown -> Clipboard` (macOS AppKit)
        //   2. `KeyDown -> TextInput(was_paste) -> Clipboard` (Linux / Windows)
        //   3. `KeyDown -> Clipboard -> TextInput(was_paste)` (async clipboard reply first)
        match event {
            Event::KeyDown(ke) => {
                if let Some(hal_pastes_text) = classify_paste_keystroke(ke) {
                    let refs = self.child_refs(cx).clone();
                    let input = refs.mentionable_text_input.text_input_ref();
                    if cx.has_key_focus(input.area())
                        && refs.input_bar.visible()
                        && !refs.editing_pane.is_currently_shown(cx)
                    {
                        self.suppress_next_hal_text_paste = false;
                        self.next_paste_id = self.next_paste_id.saturating_add(1);
                        let (saved_input_state, saw_hal_text_paste) =
                            if let Some(pre) = self.pre_keydown_paste_state.take() {
                                (pre, true)
                            } else {
                                (refs.mentionable_text_input.save_state(), false)
                            };
                        self.pending_paste = Some(PendingPaste {
                            request: cx.read_clipboard(),
                            paste_id: self.next_paste_id,
                            hal_pastes_text,
                            saw_hal_text_paste,
                            saved_input_state,
                        });
                    } else {
                        self.pre_keydown_paste_state = None;
                    }
                } else {
                    self.suppress_next_hal_text_paste = false;
                    self.pre_keydown_paste_state = None;
                }
            }
            Event::MouseDown(_) => {
                self.suppress_next_hal_text_paste = false;
                self.pre_keydown_paste_state = None;
            }
            Event::TextInput(te) if te.was_paste => {
                if self.suppress_next_hal_text_paste {
                    self.suppress_next_hal_text_paste = false;
                    return;
                }
                if let Some(pending) = self.pending_paste.as_mut() {
                    pending.saw_hal_text_paste = true;
                } else {
                    let refs = self.child_refs(cx).clone();
                    let input = refs.mentionable_text_input.text_input_ref();
                    if cx.has_key_focus(input.area())
                        && refs.input_bar.visible()
                        && !refs.editing_pane.is_currently_shown(cx)
                    {
                        self.pre_keydown_paste_state = Some(refs.mentionable_text_input.save_state());
                    }
                }
            }
            Event::Clipboard(reply)
                if self.pending_paste.as_ref().map(|p| p.request) == Some(reply.request) =>
            {
                let pending = self.pending_paste.take().unwrap();
                self.handle_clipboard_reply(cx, pending, &reply.content);
            }
            _ => {}
        }

        self.view.handle_event(cx, event, scope);

        // Now that the text in the input bar is up to date (after handling this event),
        // we can add any dictated words to it.
        // But we still wait if an IME is composing, or the user is dragging a selection
        // since we don't want those two things to conflict.
        if self.speech.is_some() {
            let input = self.mentionable_text_input(cx, ids!(mentionable_text_input)).text_input_ref();
            if input.is_composing() || cx.fingers.is_area_captured(input.area()) {
                if let Some(speech) = self.speech.as_mut() {
                    speech.dictation.interrupt();
                }
            } else {
                let selection = input.selection();
                let replacement = self.speech.as_mut().and_then(|speech| {
                    speech.dictation.settle(&input.text(), selection.start().index..selection.end().index)
                });
                if let Some(replacement) = replacement {
                    self.apply_replacement(cx, replacement);
                }
                if self.speech.as_ref().is_some_and(|speech| speech.ended) {
                    self.cancel_dictation(cx);
                }
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        // Shrink the input_bar's height as the editing pane slides in,
        // and grow it back as the editing pane slides out.
        // slide=1.0 → editing pane hidden → input_bar at full Fit height.
        // slide=0.0 → editing pane shown → input_bar at zero height.
        let refs = self.child_refs(cx).clone();
        let slide = refs.editing_pane.slide();
        let input_bar = refs.input_bar;

        // Remap slide through a steeper curve so the input_bar reaches
        // its full target height before the ExpDecay tail.
        let remapped = (slide as f64 * 1.25).min(1.0);
        if remapped >= 1.0 {
            // Input_bar has reached its full natural height: switch to Fit
            // so it can respond to content changes normally.
            // Update the cached height for future animations.
            let h = input_bar.area().rect(cx).size.y;
            if h > 0.0 {
                self.input_bar_natural_height = h;
            }
            if let Some(mut inner) = input_bar.borrow_mut() {
                inner.walk.height = Size::fit();
            }
        } else {
            let target = self.input_bar_natural_height;
            if let Some(mut inner) = input_bar.borrow_mut() {
                inner.walk.height = Size::Fixed((target * remapped).max(0.0));
            }
        }

        refs.reply_preview_content.set_visible(cx, true);

        self.view.draw_walk(cx, scope, walk)
    }

    /// Gives key focus to the inner message text input.
    fn set_key_focus(&self, cx: &mut Cx) {
        self.child_by_path(ids!(input_bar.mentionable_text_input))
            .as_mentionable_text_input()
            .set_key_focus(cx);
    }
}

#[derive(Default)]
struct TypingBroadcast { active: bool }
impl TypingBroadcast {
    fn observe(&mut self, changed: bool, empty: bool) -> Option<bool> {
        if empty && self.active { self.active=false; Some(false) }
        else if !empty && changed { self.active=true; Some(true) }
        else { None }
    }
}

impl RoomInputBar {
    fn stop_typing(&mut self) {
        if let Some(typing) = self.typing_broadcast.observe(false,true) {
            if let Some(kind) = &self.timeline_kind {
                submit_async_request(MatrixRequest::SendTypingNotice {room_id:kind.room_id().clone(),typing});
            }
        }
    }

    fn child_refs(&mut self, cx: &mut Cx) -> &InputBarChildRefs {
        self.child_refs.get_or_insert_with(|| InputBarChildRefs {
            reply_preview_content: self.view.widget(cx, ids!(replying_preview.reply_preview_content)),
            input_bar: self.view.view(cx, ids!(input_bar)),
            mentionable_text_input: self.view.mentionable_text_input(cx, ids!(mentionable_text_input)),
            open_popup_menu_button: self.view.button(cx, ids!(open_popup_menu_button)),
            send_message_button: self.view.button(cx, ids!(send_message_button)),
            cancel_reply_button: self.view.button(cx, ids!(cancel_reply_button)),
            send_location_button: self.view.button(cx, ids!(location_preview.send_location_button)),
            editing_pane: self.view.editing_pane(cx, ids!(editing_pane)),
        })
    }

    fn initialize_speech_controls(&mut self, cx: &mut Cx) {
        static IS_SPEECH_SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let is_speech_supported = *IS_SPEECH_SUPPORTED.get_or_init(|| {
            let supported = NativeSpeechSession::is_supported();
            log!("Native speech-to-text input is {} (engine: {}).",
                if supported { "available" } else { "unavailable" },
                robius_speech::engine_name(),
            );
            supported
        });
        self.apply_speech_support(cx, is_speech_supported);
    }

    /// Puts a dictated replacement text snippet into the text input.
    ///
    /// This goes into the message box as an ordinary series of undo-able text edits.
    fn apply_replacement(&mut self, cx: &mut Cx, replacement: Replacement) {
        let mentionable = self.mentionable_text_input(cx, ids!(mentionable_text_input));
        let undo = if replacement.continues { text_input::UndoGroup::Extend } else { text_input::UndoGroup::New };
        match mentionable.replace_range(cx, replacement.range, &replacement.text, undo) {
            Ok(()) => {
                if let Some(speech) = self.speech.as_mut() {
                    speech.dictation.applied();
                }
            }
            // If the text replacement was refused due to a live IME composition or the input filter,
            // nothing gets lost, so no worries.
            // The next transcript will still include the same words that weren't applied.
            Err(error) => log!("Speech input could not update the draft: {error:?}"),
        }
        self.redraw(cx);
    }

    /// Show or hide the microphone button for speech-to-text recognition.
    fn apply_speech_support(&mut self, cx: &mut Cx, is_speech_supported: bool) {
        self.speech_controls.supported = Some(is_speech_supported);
        self.view(cx, ids!(speech_overlay)).set_visible(cx, is_speech_supported);
        if !is_speech_supported {
            let mut input = self.mentionable_text_input(cx, ids!(mentionable_text_input)).text_input_ref();
            script_apply_eval!(cx, input, {padding: 10});
        }
    }

    /// Stop and discard any pending speech-to-text callbacks (with recognition text results).
    ///
    /// Any already-displayed text will stay in the text input.
    fn cancel_dictation(&mut self, cx: &mut Cx) {
        self.speech = None;
        self.update_speech_controls(cx);
    }

    /// Returns the phase of the current speech recognition session, if one is running.
    fn speech_phase(&self) -> Option<SpeechPhase> {
        self.speech.as_ref().filter(|speech| !speech.ended).map(|speech| speech.phase)
    }

    fn update_speech_controls(&mut self, cx: &mut Cx) {
        let new_phase = self.speech_phase();
        let levels = self.speech.as_ref().map(|speech| speech.levels);
        // Starting or ending a session completely re-styles the whole button;
        // a phase change only affects the tooltip, so only that needs redrawing.
        let is_active = new_phase.is_some();
        if is_active != self.speech_controls.phase.is_some() {
            let bg = if is_active {
                self.appearance.accent
            } else {
                vec4(0.0, 0.0, 0.0, 0.0)
            };
            let hover = if is_active {
                self.appearance.accent
            } else {
                self.appearance.hover
            };
            // The soundwave animation replaces the icon rather than sitting beside it,
            // so we just hide the microphone icon while recording.
            let icon = if is_active {
                vec4(0.0, 0.0, 0.0, 0.0)
            } else {
                self.appearance.ink
            };
            let recording = if is_active { 1.0 } else { 0.0 };
            let mut button = self.button(cx, ids!(speech_button));
            script_apply_eval!(cx, button, {
                draw_icon +: {color: #(icon)}
                draw_bg +: {
                    color: #(bg), color_hover: #(hover), color_down: #(hover),
                    recording: #(recording)
                }
            });
            self.redraw(cx);
        }
        if new_phase != self.speech_controls.phase {
            self.speech_controls.phase = new_phase;
            self.redraw(cx);
        }
        if levels != self.speech_controls.levels {
            self.speech_controls.levels = levels;
            if let Some(levels) = levels {
                let mut button = self.button(cx, ids!(speech_button));
                script_apply_eval!(cx, button, {
                    draw_bg +: {level_0: #(levels[0]), level_1: #(levels[1]), level_2: #(levels[2])}
                });
            }
        }
    }

    fn handle_speech_event(&mut self, cx: &mut Cx, event: &Event) {
        // Leaving the room or the app ends dictation. Typing in the message box does not.
        let switched_tab = if let Event::Actions(actions) = event {
            actions.iter().any(|action| matches!(action.as_widget_action().cast(), DockAction::TabWasPressed(_)))
        } else { false };
        if switched_tab || matches!(event, Event::Background | Event::Shutdown) { self.stop_typing(); }
        if self.speech.is_some() {
            if switched_tab || matches!(event, Event::Background | Event::Shutdown) {
                self.cancel_dictation(cx);
            } else if let Some(speech) = self.speech.as_mut() {
                // This event may be about to change the message text, and we read new
                // speech results below, before it gets there. So hold the words back.
                speech.dictation.interrupt();
            }
        }
        let events = self.speech.as_mut().map(|speech| speech.poll()).unwrap_or_default();
        for event in events {
            match event {
                NativeSpeechEvent::Transcript { text, is_final } => {
                    // Returns nothing while held: the keystroke hasn't reached the text
                    // input yet, so writing now would drag the caret out from under it.
                    let Some(speech) = self.speech.as_mut() else { break };
                    if let Some(replacement) = speech.dictation.transcript(&text, is_final) {
                        self.apply_replacement(cx, replacement);
                    }
                }
                // The session is dropped once this event has been dispatched, so
                // a final utterance that arrived alongside its end still lands.
                NativeSpeechEvent::Stopped => {
                    if let Some(speech) = self.speech.as_mut() { speech.ended = true; }
                    break;
                }
                NativeSpeechEvent::Error(error) => {
                    if let Some(speech) = self.speech.as_mut() { speech.ended = true; }
                    // Only hide the microphone once the recognizer is really gone:
                    // Unavailable can also mean something retryable, like lost network.
                    if error.kind() == SpeechErrorKind::Unavailable
                        && !NativeSpeechSession::is_supported()
                    {
                        self.apply_speech_support(cx, false);
                    }
                    enqueue_popup_notification(format!("Speech input: {error}"), PopupKind::Error, Some(8.0));
                    break;
                }
                _ => {}
            }
        }
        self.update_speech_controls(cx);

        let area = self.button(cx, ids!(speech_button)).area();
        match event.hits(cx, area) {
            Hit::FingerHoverIn(_) => {
                cx.widget_action(self.widget_uid(), TooltipAction::HoverIn {
                    // Name the shortcut only while it does something, and name what
                    // it does: while finishing there is nothing left for it to stop.
                    text: match self.speech_phase() {
                        Some(SpeechPhase::Listening) => "Stop speech input (Esc)",
                        Some(SpeechPhase::Starting) => "Cancel speech input (Esc)",
                        Some(SpeechPhase::Finishing) => "Finishing transcription…",
                        None => "Dictate a message",
                    }.into(),
                    widget_rect: area.rect(cx),
                    options: CalloutTooltipOptions { position: TooltipPosition::Top, ..Default::default() },
                });
            }
            Hit::FingerHoverOut(_) => cx.widget_action(self.widget_uid(), TooltipAction::HoverOut),
            _ => {}
        }
    }

    fn handle_actions(
        &mut self,
        cx: &mut Cx,
        actions: &Actions,
    ) {
        let refs = self.child_refs(cx).clone();
        let mentionable_text_input = refs.mentionable_text_input;
        let text_input = mentionable_text_input.text_input_ref();

        // Handle a click on the microphone button, which starts or stops speech-to-text dictation.
        if self.button(cx, ids!(speech_button)).clicked(actions)
            && refs.input_bar.visible()
            && !refs.editing_pane.is_currently_shown(cx)
            && self.timeline_kind.is_some()
        {
            match self.speech_phase() {
                Some(SpeechPhase::Listening) => self.speech.as_mut().unwrap().stop(),
                Some(_) => self.cancel_dictation(cx),
                None => {
                    text_input.set_key_focus(cx);
                    match SpeechInput::start(&text_input) {
                        Ok(speech) => self.speech = Some(speech),
                        Err(error) => enqueue_popup_notification(format!("Speech input: {error}"), PopupKind::Error, Some(8.0)),
                    }
                }
            }
            self.update_speech_controls(cx);
        }

        for action in actions {
            // Handle changes to the `send_on_enter` preference.
            if let Some(AppPreferencesAction::SendOnEnterChanged(v)) = action.downcast_ref() {
                text_input.set_submit_on_enter(*v);
                continue;
            }
            // Handle off-thread clipboard image staging results for this composer & room.
            if let Some(DraftAttachmentAction::Staged {
                epoch,
                bar_uid,
                timeline_kind,
                paste_id: _,
                is_speculative,
                result,
            }) = action.downcast_ref()
                && *epoch == crate::account_session::epoch()
                && *bar_uid == self.widget_uid()
                && self.timeline_kind.as_ref() == Some(timeline_kind)
            {
                if !*is_speculative {
                    self.staging_in_flight = self.staging_in_flight.saturating_sub(1);
                }
                let mut added_any = false;
                match result {
                    Ok(items) => {
                        let mut overflowed = false;
                        for item in items {
                            if self.staged_attachments.len() < MAX_STAGED_ATTACHMENTS {
                                self.staged_attachments.push(item.clone());
                                added_any = true;
                            } else {
                                overflowed = true;
                            }
                        }
                        if overflowed {
                            enqueue_popup_notification(
                                crate::i18n::format(
                                    "You can attach up to {max} images per message.",
                                    &[("max", MAX_STAGED_ATTACHMENTS.to_string())],
                                ),
                                PopupKind::Warning,
                                Some(4.0),
                            );
                        }
                    }
                    Err(err) => {
                        enqueue_popup_notification(err.clone(), PopupKind::Error, Some(5.0));
                    }
                }
                if !*is_speculative || added_any {
                    self.sync_draft_attachment_strip(cx);
                    self.refresh_send_button_enabled(cx);
                    text_input.set_key_focus(cx);
                }
            }
        }

        // Handle remove ("×") clicks on staged draft attachment chips.
        for idx in 0..self.staged_attachments.len().min(MAX_STAGED_ATTACHMENTS) {
            if self.view.button(cx, draft_chip_remove_button_ids(idx)).clicked(actions) {
                self.staged_attachments.remove(idx);
                self.sync_draft_attachment_strip(cx);
                self.refresh_send_button_enabled(cx);
                text_input.set_key_focus(cx);
                break;
            }
        }

        // Clear the replying-to preview pane if the "cancel reply" button was clicked,
        // or on `Escape`: clear reply first, else clear staged draft attachments.
        if refs.cancel_reply_button.clicked(actions) {
            self.clear_replying_to(cx);
            self.redraw(cx);
        } else if text_input.escaped(actions) {
            if self.replying_to.is_some() {
                self.clear_replying_to(cx);
                self.redraw(cx);
            } else if !self.staged_attachments.is_empty() {
                self.staged_attachments.clear();
                self.sync_draft_attachment_strip(cx);
                self.refresh_send_button_enabled(cx);
                self.redraw(cx);
            }
        }

        // Everything below here requires the current room/thread kind.
        let (Some(timeline_kind), Some(room_screen_widget_uid)) =
            (self.timeline_kind.clone(), self.room_screen_widget_uid)
        else {
            return;
        };

        if self.button(cx, ids!(restore_draft)).clicked(actions) {
            if refs.input_bar.visible() && !refs.editing_pane.is_currently_shown(cx) {
                self.restore_next_draft(cx, &timeline_kind);
            }
            return;
        }

        let open_popup_menu_button = refs.open_popup_menu_button;
        if open_popup_menu_button.clicked(actions) || self.button(cx, ids!(mobile_more_button)).clicked(actions) {
            let button_rect = if self.mobile {
                self.button(cx, ids!(mobile_more_button)).area().rect(cx)
            } else { open_popup_menu_button.area().rect(cx) };
            cx.widget_action(
                room_screen_widget_uid,
                RoomInputPopupMenuAction::Show { button_rect },
            );
        }

        // The composer toolbar shortcuts. Each one goes through the text input
        // as an ordinary edit, so `@` and `/` open the same popups typing does.
        if self.button(cx, ids!(send_attachment_button)).clicked(actions) {
            self.open_file_picker(cx, timeline_kind.clone());
        }
        if self.button(cx, ids!(at_mention_button)).clicked(actions) {
            mentionable_text_input.insert_at_cursor(cx, "@");
        }
        if self.button(cx, ids!(slash_command_button)).clicked(actions) {
            if timeline_kind.thread_root_event_id().is_some() {
                enqueue_popup_notification(
                    "Slash commands are only supported in the main room timeline.",
                    PopupKind::Warning,
                    Some(4.0),
                );
            } else {
                mentionable_text_input.insert_at_cursor(cx, "/");
            }
        }
        if self.button(cx, ids!(emoji_picker_button)).clicked(actions)
            || self.button(cx, ids!(mobile_emoji_button)).clicked(actions) {
            self.is_emoji_picker_expanded = !self.is_emoji_picker_expanded;
            self.view.view(cx, ids!(emoji_picker_popup)).set_visible(cx, self.is_emoji_picker_expanded);
            self.redraw(cx);
        }
        if self.is_emoji_picker_expanded {
            for (button_id, emoji) in [
                (ids!(emoji_smile_button), "😀"),
                (ids!(emoji_joy_button), "😂"),
                (ids!(emoji_thumbsup_button), "👍"),
                (ids!(emoji_heart_button), "❤️"),
                (ids!(emoji_fire_button), "🔥"),
                (ids!(emoji_party_button), "🎉"),
                (ids!(emoji_think_button), "🤔"),
                (ids!(emoji_clap_button), "👏"),
            ] {
                if self.button(cx, button_id).clicked(actions) {
                    mentionable_text_input.insert_at_cursor(cx, emoji);
                }
            }
        }

        // Handle the send location button being clicked.
        if refs.send_location_button.clicked(actions) {
            let location_preview = self.location_preview(cx, ids!(location_preview));
            if let Some((coords, _system_time_opt)) = location_preview.get_current_data() {
                let geo_uri = format!("{}{},{}", utils::GEO_URI_SCHEME, coords.latitude, coords.longitude);
                let message = RoomMessageEventContent::new(
                    MessageType::Location(
                        LocationMessageEventContent::new(geo_uri.clone(), geo_uri)
                    )
                );
                let replied_to = self.replying_to.take().and_then(|(event_tl_item, _emb)|
                    event_tl_item.event_id().map(|event_id| {
                        let enforce_thread = if timeline_kind.thread_root_event_id().is_some() {
                            EnforceThread::Threaded(ReplyWithinThread::Yes)
                        } else {
                            EnforceThread::MaybeThreaded
                        };
                        Reply {
                            event_id: event_id.to_owned(),
                            enforce_thread,
                            add_mentions: AddMentions::Yes,
                        }
                    })
                ).or_else(||
                    timeline_kind.thread_root_event_id().map(|thread_root_event_id|
                        Reply {
                            event_id: thread_root_event_id.clone(),
                            enforce_thread: EnforceThread::Threaded(ReplyWithinThread::No),
                            add_mentions: AddMentions::No,
                        }
                    )
                );
                submit_async_request(MatrixRequest::SendMessage {
                    completion: None,
                    routing: None,
                    timeline_kind: timeline_kind.clone(),
                    message,
                    replied_to,
                    #[cfg(feature = "tsp")]
                    sign_with_tsp: self.is_tsp_signing_enabled(cx),
                });

                self.clear_replying_to(cx);
                location_preview.clear();
                location_preview.redraw(cx);
            }
        }

        // Keyboard events still reach a hidden input bar (like the send msg shortcut),
        // so we have to ignore them unless the user is allowed to send a message.
        let can_post = refs.input_bar.visible();

        // Handle the send message button being clicked, or a `Returned` action
        // from the message text input, which already respects the user's app setting.
        let send_on_enter = cx.global::<AppPreferencesGlobal>().0.send_on_enter;
        let returned = text_input.returned(actions).is_some()
            || text_input.key_down_unhandled(actions).is_some_and(|ke| {
                matches!(ke.key_code, KeyCode::ReturnKey | KeyCode::NumpadEnter)
                    && !ke.modifiers.alt
                    && if send_on_enter {
                        !ke.modifiers.shift && !ke.modifiers.control && !ke.modifiers.logo
                    } else {
                        ke.modifiers.is_primary() && !ke.modifiers.shift
                    }
            });

        if can_post
            && self.staging_in_flight == 0
            && (refs.send_message_button.clicked(actions) || returned)
        {
            self.cancel_dictation(cx);
            let entered_text = mentionable_text_input.text().trim().to_string();
            let has_staged = !self.staged_attachments.is_empty();

            if !entered_text.is_empty() && !has_staged {
                match mentionable_text_input.parse_input(&entered_text) {
                    SlashCommandOutcome::Message(message) => {
                        let settings = crate::agent_access::current();
                        let routing = match crate::agent_access::routing::directives(&settings, crate::sliding_sync::current_user_id().as_deref(), timeline_kind.room_id(), cx.get_global::<RoomsListRef>().is_direct_room(timeline_kind.room_id()).unwrap_or(false), &message, self.replying_to.as_ref().map(|(event, _)|event.sender())) {
                            Ok(routing) => routing,
                            Err(error) => {enqueue_popup_notification(error, PopupKind::Error, Some(5.0)); return;}
                        };
                        let replied_to = self.build_reply_metadata(&timeline_kind);
                        let completion = self.track_composer_send(cx, &mentionable_text_input);
                        submit_async_request(MatrixRequest::SendMessage {
                            completion: Some(completion),
                            routing,
                            timeline_kind: timeline_kind.clone(),
                            message,
                            replied_to,
                            #[cfg(feature = "tsp")]
                            sign_with_tsp: self.is_tsp_signing_enabled(cx),
                        });

                        self.clear_replying_to(cx);
                        mentionable_text_input.set_text(cx, "");
                        self.enable_send_message_button(cx, false);
                    }
                    SlashCommandOutcome::Action(action) => {
                        self.run_slash_command_action(cx, action, timeline_kind.room_id(), room_screen_widget_uid);
                        mentionable_text_input.set_text(cx, "");
                        self.enable_send_message_button(cx, false);
                    }
                    // Keep the text around so the user can fix the command and try again.
                    SlashCommandOutcome::Error(error) => {
                        enqueue_popup_notification(error, PopupKind::Error, Some(8.0));
                    }
                }
            } else if entered_text.is_empty() && has_staged {
                if !self.check_if_upload_in_progress() {
                    #[cfg(feature = "tsp")]
                    if self.is_tsp_signing_enabled(cx) {
                        enqueue_popup_notification(
                            "TSP-signed attachment uploads are not supported yet.",
                            PopupKind::Warning,
                            Some(5.0),
                        );
                        return;
                    }
                    let first_in_reply_to = self
                        .replying_to
                        .as_ref()
                        .and_then(|(event_tl_item, _)| event_tl_item.event_id().map(ToOwned::to_owned));
                    let completion = self.track_composer_send(cx, &mentionable_text_input);
                    let staged = std::mem::take(&mut self.staged_attachments);
                    let uploads = staged
                        .into_iter()
                        .enumerate()
                        .map(|(idx, att)| {
                            let upload_id = next_file_upload_attempt_id();
                            let upload = AttachmentUpload {
                                timeline_kind: timeline_kind.clone(),
                                file_data: FileUploadMetadata {
                                    source: att.source,
                                    caption: None,
                                    mime_type: att.mime_type,
                                    preview: FilePreview::None,
                                    size: att.size,
                                },
                                in_reply_to: if idx == 0 { first_in_reply_to.clone() } else { None },
                                #[cfg(feature = "tsp")]
                                sign_with_tsp: false,
                            };
                            (upload_id, upload)
                        })
                        .collect();

                    self.clear_replying_to(cx);
                    self.sync_draft_attachment_strip(cx);
                    self.enable_send_message_button(cx, false);
                    text_input.set_key_focus(cx);
                    submit_async_request(MatrixRequest::SendComposerBatch {
                        completion,
                        timeline_kind: timeline_kind.clone(),
                        uploads,
                        trailing_message: None,
                    });
                }
            } else if !entered_text.is_empty() && has_staged {
                match mentionable_text_input.parse_input(&entered_text) {
                    SlashCommandOutcome::Message(message) => {
                        if self.check_if_upload_in_progress() {
                            return;
                        }
                        #[cfg(feature = "tsp")]
                        if self.is_tsp_signing_enabled(cx) {
                            enqueue_popup_notification(
                                "TSP-signed attachment uploads are not supported yet.",
                                PopupKind::Warning,
                                Some(5.0),
                            );
                            return;
                        }
                        let settings = crate::agent_access::current();
                        let routing = match crate::agent_access::routing::directives(
                            &settings,
                            crate::sliding_sync::current_user_id().as_deref(),
                            timeline_kind.room_id(),
                            cx.get_global::<RoomsListRef>()
                                .is_direct_room(timeline_kind.room_id())
                                .unwrap_or(false),
                            &message,
                            self.replying_to.as_ref().map(|(event, _)| event.sender()),
                        ) {
                            Ok(routing) => routing,
                            Err(error) => {
                                enqueue_popup_notification(error, PopupKind::Error, Some(5.0));
                                return;
                            }
                        };
                        let replied_to = self.build_reply_metadata(&timeline_kind);
                        #[cfg(feature = "tsp")]
                        let sign_with_tsp = self.is_tsp_signing_enabled(cx);
                        let completion = self.track_composer_send(cx, &mentionable_text_input);
                        let staged = std::mem::take(&mut self.staged_attachments);
                        let uploads = staged
                            .into_iter()
                            .map(|att| {
                                let upload_id = next_file_upload_attempt_id();
                                let upload = AttachmentUpload {
                                    timeline_kind: timeline_kind.clone(),
                                    file_data: FileUploadMetadata {
                                        source: att.source,
                                        caption: None,
                                        mime_type: att.mime_type,
                                        preview: FilePreview::None,
                                        size: att.size,
                                    },
                                    in_reply_to: None,
                                    #[cfg(feature = "tsp")]
                                    sign_with_tsp: false,
                                };
                                (upload_id, upload)
                            })
                            .collect();

                        self.clear_replying_to(cx);
                        mentionable_text_input.set_text(cx, "");
                        self.sync_draft_attachment_strip(cx);
                        self.enable_send_message_button(cx, false);
                        text_input.set_key_focus(cx);
                        submit_async_request(MatrixRequest::SendComposerBatch {
                            completion,
                            timeline_kind: timeline_kind.clone(),
                            uploads,
                            trailing_message: Some(TrailingTextMessage {
                                routing,
                                message,
                                replied_to,
                                #[cfg(feature = "tsp")]
                                sign_with_tsp,
                            }),
                        });
                    }
                    SlashCommandOutcome::Action(_) => {
                        enqueue_popup_notification(
                            crate::i18n::tr("Send or remove your staged images before running a slash command."),
                            PopupKind::Warning,
                            Some(5.0),
                        );
                    }
                    SlashCommandOutcome::Error(error) => {
                        enqueue_popup_notification(error, PopupKind::Error, Some(8.0));
                    }
                }
            }
        }

        // If the user starts/stops typing in the message input box,
        // send a typing notice to the room and update the send_message_button state.
        // Read the final composer after sending/slash commands have cleared it.
        // Programmatic clears do not emit TextInput::Changed.
        let is_text_input_empty = text_input.text().is_empty();
        if let Some(typing) = self.typing_broadcast.observe(can_post && text_input.changed(actions).is_some(), is_text_input_empty || !can_post) {
            submit_async_request(MatrixRequest::SendTypingNotice {room_id: timeline_kind.room_id().clone(), typing});
        }
        // Only restyle the button when its enabled state actually changes,
        // not on every actions pass.
        let has_staged_attachments = !self.staged_attachments.is_empty();
        let should_enable = (!is_text_input_empty || has_staged_attachments) && self.staging_in_flight == 0;
        if should_enable != self.is_send_enabled {
            self.enable_send_message_button(cx, should_enable);
        }

        // Handle the user pressing the up arrow in an empty message input box
        // to edit their latest sent message.
        if can_post && is_text_input_empty && self.staged_attachments.is_empty() {
            if let Some(KeyEvent {
                key_code: KeyCode::ArrowUp,
                modifiers: KeyModifiers { shift: false, control: false, alt: false, logo: false },
                ..
            }) = text_input.key_down_unhandled(actions) {
                cx.widget_action(
                    room_screen_widget_uid, 
                    MessageAction::EditLatest,
                );
            }
        }

        // When the hide animation fully completes, restore the replying preview.
        if refs.editing_pane.was_hidden(actions) {
            self.on_editing_pane_hidden(cx);
        }
    }

    /// Runs the given slash command action within this room.
    fn run_slash_command_action(
        &mut self,
        cx: &mut Cx,
        action: SlashCommandAction,
        room_id: &OwnedRoomId,
        room_screen_widget_uid: WidgetUid,
    ) {
        let profile_of = |user_id| UserProfile {
            user_id,
            username: None,
            avatar_state: AvatarState::Unknown,
        };
        match action {
            SlashCommandAction::InviteAgent => {
                cx.action(crate::home::invite_modal::InviteModalAction::Open(utils::RoomNameId::empty(room_id.clone())));
            }
            SlashCommandAction::LeaveRoom => {
                let room_details = match cx.get_global::<RoomsListRef>().get_room_name(room_id) {
                    Some(room_name_id) => BasicRoomDetails::Name(room_name_id),
                    None => BasicRoomDetails::RoomId(utils::RoomNameId::empty(room_id.clone())),
                };
                cx.action(JoinLeaveRoomModalAction::Open {
                    kind: JoinLeaveModalKind::LeaveRoom(room_details),
                    show_tip: false,
                });
            }
            SlashCommandAction::InviteUser(user_id) => {
                // The result arrives later as a popup; say at once that it started.
                enqueue_popup_notification(
                    crate::i18n::format("Inviting {user} to this room…", &[("user", user_id.to_string())]),
                    PopupKind::Info,
                    Some(4.0),
                );
                submit_async_request(MatrixRequest::InviteUser {
                    room_id: room_id.clone(),
                    user_id,
                })
            }
            SlashCommandAction::OpenDirectMessage(user_id) => {
                submit_async_request(MatrixRequest::OpenOrCreateDirectMessage {
                    user_profile: profile_of(user_id),
                    // Don't just create a new DM room, we want to first get confirmation
                    // from the user just like we do for the normal Direct Message button.
                    allow_create: false,
                })
            }
            SlashCommandAction::ShowUserProfile(user_id) => {
                // Only the RoomScreen owns the user profile pane, so it has to handle this.
                cx.widget_action(
                    room_screen_widget_uid,
                    ShowUserProfileAction::ShowUserProfile(UserProfileAndRoomId {
                        user_profile: profile_of(user_id),
                        room_id: room_id.clone(),
                    }),
                )
            }
            SlashCommandAction::BlockUser { user_id, block } => {
                cx.action(BlockUserModalAction::Open(BlockUserRequest {
                    user_id,
                    display_name: None,
                    block,
                    reject_invite_to: None,
                }))
            }
            SlashCommandAction::SetDisplayName(new_display_name) => {
                submit_async_request(MatrixRequest::SetDisplayName {
                    new_display_name: Some(new_display_name),
                })
            }
        }
    }

    fn show_current_location_preview(&mut self, cx: &mut Cx) {
        if let Err(_e) = init_location_subscriber(cx) {
            error!("Failed to initialize location subscriber");
            enqueue_popup_notification(
                "Couldn't start location services. Please try again.",
                PopupKind::Error,
                None,
            );
        }
        self.view.location_preview(cx, ids!(location_preview)).show(cx);
        self.redraw(cx);
    }

    /// Shows a preview of the given event that the user is currently replying to
    /// above the message input bar.
    ///
    /// If `grab_key_focus` is true, this will also automatically focus the keyboard
    /// on the message input box so that the user can immediately start typing their reply.
    fn show_replying_to(
        &mut self,
        cx: &mut Cx,
        replying_to: (EventTimelineItem, EmbeddedEvent),
        timeline_kind: &TimelineKind,
        grab_key_focus: bool,
    ) {
        // When the user clicks the reply button next to a message, we need to:
        // 1. Populate and show the ReplyingPreview, of course.
        let replying_preview = self.view(cx, ids!(replying_preview));
        let (replying_preview_username, _) = replying_preview
            .avatar(cx, ids!(reply_preview_content.preview_content.reply_preview_avatar))
            .set_avatar_and_get_username(
                cx,
                timeline_kind,
                replying_to.0.sender(),
                Some(replying_to.0.sender_profile()),
                replying_to.0.event_id(),
                true,
            );

        replying_preview
            .label(cx, ids!(reply_preview_content.preview_content.reply_preview_username))
            .set_text(cx, replying_preview_username.as_str());

        populate_preview_of_timeline_item(
            cx,
            &replying_preview.html_or_plaintext(cx, ids!(reply_preview_content.preview_content.reply_preview_body)),
            replying_to.0.content(),
            replying_to.0.sender(),
            &replying_preview_username,
            true,
        );

        replying_preview.set_visible(cx, true);
        let reply_preview_content = replying_preview.widget(cx, ids!(reply_preview_content));
        reply_preview_content.set_visible(cx, true);
        reply_preview_content.as_collapsible_preview().reset_measured_height();
        reply_preview_content.view(cx, ids!(preview_content)).redraw_texture_cache();
        self.replying_to = Some(replying_to);

        // 2. Hide other views that are irrelevant to a reply, e.g.,
        //    the `EditingPane` would improperly cover up the ReplyPreview.
        self.editing_pane(cx, ids!(editing_pane)).force_reset_hide(cx);
        self.on_editing_pane_hidden(cx);
        // 3. Automatically focus the keyboard on the message input box
        //    so that the user can immediately start typing their reply
        //    without having to manually click on the message input box.
        if grab_key_focus {
            self.text_input(cx, ids!(input_bar.mentionable_text_input.text_input)).set_key_focus(cx);
        }
        self.button(cx, ids!(cancel_reply_button)).reset_hover(cx);
        self.redraw(cx);
    }

    fn build_reply_metadata(&self, timeline_kind: &TimelineKind) -> Option<Reply> {
        self.replying_to
            .as_ref()
            .and_then(|(event_tl_item, _emb)| {
                event_tl_item.event_id().map(|event_id| {
                    let enforce_thread = if timeline_kind.thread_root_event_id().is_some() {
                        EnforceThread::Threaded(ReplyWithinThread::Yes)
                    } else {
                        EnforceThread::MaybeThreaded
                    };
                    Reply {
                        event_id: event_id.to_owned(),
                        enforce_thread,
                        add_mentions: AddMentions::Yes,
                    }
                })
            })
            .or_else(|| {
                timeline_kind.thread_root_event_id().map(|thread_root_event_id| Reply {
                    event_id: thread_root_event_id.clone(),
                    enforce_thread: EnforceThread::Threaded(ReplyWithinThread::No),
                    add_mentions: AddMentions::No,
                })
            })
    }

    fn track_composer_send(
        &mut self,
        cx: &mut Cx,
        input: &MentionableTextInputRef,
    ) -> ComposerSendCompletion {
        let (completion, result) = ComposerSendCompletion::channel();
        #[cfg(feature = "tsp")]
        let sign_with_tsp = self.is_tsp_signing_enabled(cx);
        self.pending_sends.push_back(PendingComposerSend {
            completion: result,
            draft: ComposerDraft {
                #[cfg(feature = "tsp")]
                sign_with_tsp,
                input: input.save_state(),
                replying_to: self.replying_to.take(),
                staged_attachments: self.staged_attachments.clone(),
            },
        });
        self.view.label(cx, ids!(pending_send_notice)).set_visible(cx, true);
        completion
    }

    fn poll_pending_sends(&mut self, cx: &mut Cx) {
        use tokio::sync::oneshot::error::TryRecvError;
        if self.pending_sends.is_empty() { return; }
        let previous_len = self.pending_sends.len();
        for _ in 0..previous_len {
            let mut send = self.pending_sends.pop_front().unwrap();
            match send.completion.try_recv() {
                Err(TryRecvError::Empty) => self.pending_sends.push_back(send),
                Ok(ComposerSendOutcome::Queued) => {}
                Ok(ComposerSendOutcome::FailedAfterUploads(sent_uploads)) => {
                    let drain_n = sent_uploads.min(send.draft.staged_attachments.len());
                    send.draft.staged_attachments.drain(..drain_n);
                    self.unsent_drafts.push_back(send.draft);
                }
                Ok(ComposerSendOutcome::Failed) => {
                    self.unsent_drafts.push_back(send.draft);
                }
                Err(TryRecvError::Closed) => {
                    enqueue_popup_notification(
                        crate::i18n::tr("Send interrupted. Check the conversation before retrying."),
                        PopupKind::Error,
                        None,
                    );
                    self.unsent_drafts.push_back(send.draft);
                }
            }
        }
        if self.pending_sends.len() != previous_len {
            self.update_send_status(cx);
        }
    }

    fn update_send_status(&mut self, cx: &mut Cx) {
        self.view.label(cx, ids!(pending_send_notice)).set_visible(cx, !self.pending_sends.is_empty());
        self.button(cx, ids!(restore_draft)).set_visible(cx, !self.unsent_drafts.is_empty());
    }

    fn restore_next_draft(&mut self, cx: &mut Cx, kind: &TimelineKind) {
        let input = self.mentionable_text_input(cx, ids!(mentionable_text_input));
        if !input.text().is_empty() || self.replying_to.is_some() || !self.staged_attachments.is_empty() {
            enqueue_popup_notification(crate::i18n::tr("Finish or clear your current draft before restoring another."),
                PopupKind::Info, Some(5.0));
            return;
        }
        if let Some(draft) = self.unsent_drafts.pop_front() {
            input.restore_state(cx, draft.input);
            #[cfg(feature = "tsp")]
            self.view.check_box(cx, ids!(tsp_sign_checkbox)).set_active(cx, draft.sign_with_tsp, Animate::No);
            if let Some(reply) = draft.replying_to {
                self.show_replying_to(cx, reply, kind, true);
            }
            self.staged_attachments = draft.staged_attachments;
            self.sync_draft_attachment_strip(cx);
            self.refresh_send_button_enabled(cx);
            self.update_send_status(cx);
            self.redraw(cx);
        }
    }

    /// Fills the input bar with the content of a message that failed to send (so the user can retry it).
    fn restore_unsent_message(
        &mut self,
        cx: &mut Cx,
        message: &RoomMessageEventContent,
        replied_to: Option<(EventTimelineItem, EmbeddedEvent)>,
        timeline_kind: &TimelineKind,
    ) {
        self.cancel_dictation(cx);
        match &message.msgtype {
            // don't do this for locations, which might already be outdates
            MessageType::Location(_) => { }
            msgtype => {
                let restored = match msgtype {
                    MessageType::Emote(emote) => format!("/me {}", emote.body),
                    MessageType::Notice(notice) => format!("/notice {}", notice.body),
                    // Escape a leading slash so it isn't treated as a command
                    MessageType::Text(text) if text.body.starts_with('/') => format!("/{}", text.body),
                    other => other.body().to_owned(),
                };
                let mentionable_text_input = self.mentionable_text_input(cx, ids!(mentionable_text_input));
                let existing = mentionable_text_input.markdown_text();
                let new_text = if existing.trim().is_empty() {
                    restored
                } else {
                    format!("{existing}\n{restored}")
                };
                mentionable_text_input.set_text(cx, &new_text);
                self.enable_send_message_button(cx, true);
            }
        }

        if let Some(replied_to) = replied_to {
            self.show_replying_to(cx, replied_to, timeline_kind, false);
        }
        self.redraw(cx);
    }

    /// Puts a draft the assistant left for this room into the composer. It
    /// only fills the text (after any unsent text of the person's own); the
    /// person decides whether to send it.
    fn take_assistant_draft(&mut self, cx: &mut Cx) {
        let Some(TimelineKind::MainRoom { room_id }) = self.timeline_kind.as_ref() else { return };
        let Some(draft) = crate::assistant::take_draft(room_id.as_str()) else { return };
        self.cancel_dictation(cx);
        // A leading slash would run as a command when the person sends it.
        let draft = if draft.starts_with('/') { format!("/{draft}") } else { draft };
        let input = self.mentionable_text_input(cx, ids!(mentionable_text_input));
        let existing = input.markdown_text();
        let text = if existing.trim().is_empty() { draft } else { format!("{existing}\n{draft}") };
        input.set_text(cx, &text);
        self.enable_send_message_button(cx, true);
        self.redraw(cx);
    }

    /// Clears (and makes invisible) the preview of the message
    /// that the user is currently replying to.
    fn clear_replying_to(&mut self, cx: &mut Cx) {
        self.view(cx, ids!(replying_preview)).set_visible(cx, false);
        self.replying_to = None;
    }

    /// Shows the editing pane to allow the user to edit the given event.
    fn show_editing_pane(
        &mut self,
        cx: &mut Cx,
        behavior: ShowEditingPaneBehavior,
        timeline_kind: TimelineKind,
    ) {
        // The editing pane covers the message box, so dictation into it ends here.
        self.cancel_dictation(cx);
        // Cache the input_bar's natural height before the animation shrinks it.
        let input_bar_height = self.view.view(cx, ids!(input_bar)).area().rect(cx).size.y;
        if input_bar_height > 0.0 {
            self.input_bar_natural_height = input_bar_height;
        }

        // Hide the replying preview and location preview while the editing
        // pane is shown. The input_bar is not hidden; instead it is slid out
        // of view in draw_walk using the EditingPane's slide value.
        let replying_preview = self.view.view(cx, ids!(replying_preview));
        self.was_replying_preview_visible = replying_preview.visible();
        replying_preview.set_visible(cx, false);
        self.view.location_preview(cx, ids!(location_preview)).clear();

        let editing_pane = self.view.editing_pane(cx, ids!(editing_pane));
        match behavior {
            ShowEditingPaneBehavior::ShowNew { event_tl_item } => {
                editing_pane.show(cx, event_tl_item, timeline_kind);
            }
            ShowEditingPaneBehavior::RestoreExisting { editing_pane_state } => {
                editing_pane.restore_state(cx, editing_pane_state, timeline_kind);
            }
        };

        self.redraw(cx);
    }

    /// This should be invoked after the EditingPane has been fully hidden.
    fn on_editing_pane_hidden(&mut self, cx: &mut Cx) {
        // Restore the replying_preview (which would've been hidden when the editing pane was shown).
        if self.was_replying_preview_visible && self.replying_to.is_some() {
            self.view.view(cx, ids!(replying_preview)).set_visible(cx, true);
            self.view.widget(cx, ids!(replying_preview.reply_preview_content)).set_visible(cx, true);
        }
        self.redraw(cx);
        // We don't need to do anything with the editing pane itself here,
        // because it has already been hidden by the time this function gets called.
    } 

    /// Updates the room state to set which mode and views are shown in the RoomInputBar.
    fn update_room_state(
        &mut self,
        cx: &mut Cx,
        room_id: &OwnedRoomId,
        tombstone_info: Option<&SuccessorRoomDetails>,
        user_power_levels: UserPowerLevels,
    ) {
        // If the room is tombstoned, that takes precedence over anything else.
        let mode = match tombstone_info {
            Some(successor) => RoomInputBarMode::Tombstoned { room_id, successor },
            None if user_power_levels.can_send_message() => RoomInputBarMode::Input,
            None => RoomInputBarMode::CannotSend,
        };
        self.view.view(cx, ids!(input_bar))
            .set_visible(cx, matches!(mode, RoomInputBarMode::Input));
        self.view.view(cx, ids!(can_not_send_message_notice))
            .set_visible(cx, matches!(mode, RoomInputBarMode::CannotSend));

        let tombstone_footer = self.tombstone_footer(cx, ids!(tombstone_footer));
        if let RoomInputBarMode::Tombstoned { room_id, successor } = mode {
            tombstone_footer.show(cx, room_id, successor);
        } else {
            tombstone_footer.hide(cx);
        }

        // The user can't post here anymore, so cancel any in-progress edit, reply, input, etc.
        if !matches!(mode, RoomInputBarMode::Input) {
            self.cancel_dictation(cx);
            self.editing_pane(cx, ids!(editing_pane)).force_reset_hide(cx);
            self.was_replying_preview_visible = false;
            self.clear_replying_to(cx);
            self.staged_attachments.clear();
            self.staging_in_flight = 0;
            self.sync_draft_attachment_strip(cx);
            self.view.location_preview(cx, ids!(location_preview)).clear();
        }

        let can_notify = user_power_levels.can_notify_room();
        self.mentionable_text_input(cx, ids!(mentionable_text_input))
            .set_can_notify_room(cx, can_notify);
        self.mentionable_text_input(cx, ids!(editing_pane.editing_content.edit_text_input))
            .set_can_notify_room(cx, can_notify);
    }

    /// Enables or disables (grays out) the send_message_button.
    ///
    /// When enabled, the button color is set based on the room's encryption state.
    fn enable_send_message_button(&mut self, cx: &mut Cx, enable: bool) {
        self.is_send_enabled = enable;
        let mut send_message_button = self.view.button(cx, ids!(send_message_button));
        // The send button is the teal accent whenever there is something to send,
        // for encrypted and unencrypted rooms alike (the lock badge on the icon
        // carries the encryption state); greyed out otherwise.
        let (fg_color, bg_color) = if enable {
            (self.appearance.on_accent, self.appearance.accent)
        } else {
            (
                self.appearance.role("color.content.disabled"),
                self.appearance.field,
            )
        };
        if self.mobile {
            send_message_button.set_visible(cx, enable);
            self.view.button(cx, ids!(mobile_more_button)).set_visible(cx, !enable);
        }
        script_apply_eval!(cx, send_message_button, {
            enabled: #(enable),
            draw_icon.color: #(fg_color),
            draw_bg.color: #(bg_color),
        });
    }

    /// Updates the send button (icon + color style) and empty message text
    /// based on this room's encryption status.
    fn update_encryption_state(&mut self, cx: &mut Cx, is_encrypted: bool) {
        self.is_encrypted = is_encrypted;

        // The send button carries a closed-lock badge when encrypted
        // and an opened-lock badge when not encrypted.
        let mut send_message_button = self.view.button(cx, ids!(send_message_button));
        let empty_text: &str;
        if is_encrypted {
            script_apply_eval!(cx, send_message_button, {
                draw_icon.svg: mod.widgets.ICON_SEND_ENCRYPTED,
            });
            empty_text = crate::i18n::tr("Write an encrypted message (in Markdown)…");
        } else {
            script_apply_eval!(cx, send_message_button, {
                draw_icon.svg: mod.widgets.ICON_SEND_UNENCRYPTED,
            });
            empty_text = crate::i18n::tr("Write a message (in Markdown)…");
        }

        self.text_input(cx, ids!(input_bar.mentionable_text_input.text_input))
            .set_empty_text(cx, if self.mobile {
                if is_encrypted { crate::i18n::tr("Message") } else { crate::i18n::tr("Message (unencrypted)") }
            } else { empty_text }.to_string());

        let enable = self.is_send_enabled;
        self.enable_send_message_button(cx, enable);
    }

    /// Returns true if the TSP signing checkbox is checked, false otherwise.
    ///
    /// If TSP is not enabled, this will always return false.
    #[cfg(feature = "tsp")]
    fn is_tsp_signing_enabled(&self, cx: &mut Cx) -> bool {
        self.view.check_box(cx, ids!(tsp_sign_checkbox)).active(cx)
    }

    /// Checks and returns whether this room/timeline already has an in-progress upload.
    ///
    /// If so, it returns true and shows the user a warning popup.
    fn check_if_upload_in_progress(&self) -> bool {
        if !self.view.child_by_path(ids!(upload_progress_view)).as_upload_progress_view().has_active_upload() {
            return false;
        }
        enqueue_popup_notification(
            "Finish or cancel your current upload before starting another one.",
            PopupKind::Warning,
            Some(7.0),
        );
        true
    }

    /// Shows the native file picker dialog to select a file to be uploaded.
    fn open_file_picker(
        &mut self,
        cx: &mut Cx,
        timeline_kind: TimelineKind,
    ) {
        if self.check_if_upload_in_progress() {
            return;
        }

        let on_picked = self.upload_picker_callback(cx, timeline_kind);
        handle_picker_launch_errors(
            robius_file_picker::FileDialog::new().pick_file(on_picked)
        );
    }

    /// Shows the native media picker dialog to select a photo or video to be uploaded.
    fn open_photo_video_picker(
        &mut self,
        cx: &mut Cx,
        timeline_kind: TimelineKind,
    ) {
        if self.check_if_upload_in_progress() {
            return;
        }

        let on_picked = self.upload_picker_callback(cx, timeline_kind);
        handle_picker_launch_errors(
            robius_file_picker::FileDialog::new().pick_image_or_video(on_picked)
        );
    }

    /// Updates visibility and textures of the inline `draft_attachment_strip` chips and spinner.
    fn sync_draft_attachment_strip(&mut self, cx: &mut Cx) {
        let show_strip = !self.staged_attachments.is_empty() || self.staging_in_flight > 0;
        self.view.view(cx, ids!(draft_attachment_strip)).set_visible(cx, show_strip);
        self.view
            .view(cx, ids!(draft_attachment_strip.draft_staging_spinner))
            .set_visible(cx, self.staging_in_flight > 0);

        for idx in 0..MAX_STAGED_ATTACHMENTS {
            let chip = self.view.view(cx, draft_chip_ids(idx));
            let thumb = self.view.image(cx, draft_chip_thumb_ids(idx));
            if let Some(att) = self.staged_attachments.get(idx) {
                chip.set_visible(cx, true);
                let cache_key = format!("draft-chip-{}", att.id);
                let _ = utils::load_image_with_cache_key(
                    &thumb,
                    cx,
                    std::path::Path::new(&cache_key),
                    Arc::clone(&att.thumb_png),
                );
            } else {
                chip.set_visible(cx, false);
                crate::memory_budget::release_image(cx, &thumb);
            }
        }
        self.redraw(cx);
    }

    fn refresh_send_button_enabled(&mut self, cx: &mut Cx) {
        let is_text_empty = self
            .child_refs(cx)
            .mentionable_text_input
            .text_input_ref()
            .text()
            .is_empty();
        let should_enable =
            (!is_text_empty || !self.staged_attachments.is_empty()) && self.staging_in_flight == 0;
        if should_enable != self.is_send_enabled {
            self.enable_send_message_button(cx, should_enable);
        }
    }

    /// Processes a completed `Event::Clipboard` read for a pending composer paste.
    ///
    /// Prioritizes images (`content.image`, image paths in `content.files`, `file://` image URIs
    /// in `content.text`, and Linux non-PNG fallback) and rolls back/suppresses accompanying
    /// file-path text without breaking ordinary pure-text paste.
    fn handle_clipboard_reply(
        &mut self,
        cx: &mut Cx,
        pending: PendingPaste,
        content: &makepad_widgets::makepad_platform::clipboard_read::ClipboardContent,
    ) {
        let refs = self.child_refs(cx).clone();
        let mentionable_text_input = refs.mentionable_text_input;
        let text_input = mentionable_text_input.text_input_ref();

        if let Some(source) = extract_clipboard_image_sources(content) {
            let Some(timeline_kind) = self.timeline_kind.clone() else {
                return;
            };
            if !refs.input_bar.visible() || refs.editing_pane.is_currently_shown(cx) {
                return;
            }
            // Roll back or suppress any accompanying file path/URI pasted by the HAL.
            if pending.saw_hal_text_paste {
                mentionable_text_input.restore_state(cx, pending.saved_input_state);
            } else if pending.hal_pastes_text
                && content.text.as_deref().is_some_and(|t| !t.is_empty())
            {
                self.suppress_next_hal_text_paste = true;
            }

            let remaining = MAX_STAGED_ATTACHMENTS.saturating_sub(self.staged_attachments.len());
            if remaining == 0 {
                enqueue_popup_notification(
                    crate::i18n::format(
                        "You can attach up to {max} images per message.",
                        &[("max", MAX_STAGED_ATTACHMENTS.to_string())],
                    ),
                    PopupKind::Warning,
                    Some(4.0),
                );
                text_input.set_key_focus(cx);
                return;
            }

            if spawn_stage_clipboard_source(
                crate::account_session::epoch(),
                self.widget_uid(),
                timeline_kind,
                pending.paste_id,
                source,
                remaining,
            ) {
                self.staging_in_flight = self.staging_in_flight.saturating_add(1);
                self.sync_draft_attachment_strip(cx);
                self.refresh_send_button_enabled(cx);
            } else {
                enqueue_popup_notification(
                    "Failed to start image clipboard worker.",
                    PopupKind::Error,
                    Some(5.0),
                );
            }
            text_input.set_key_focus(cx);
            return;
        }

        // Linux non-PNG fallback (Wayland `wl-paste` / X11 `arboard`) when Makepad's PNG-only
        // clipboard read returned no image and no text. Kept speculative so an empty clipboard
        // never flashes the 60px strip spinner or disables text sending.
        #[cfg(target_os = "linux")]
        if content.text.is_none()
            && refs.input_bar.visible()
            && !refs.editing_pane.is_currently_shown(cx)
            && let Some(timeline_kind) = self.timeline_kind.clone()
        {
            let _ = spawn_stage_linux_clipboard_fallback(
                crate::account_session::epoch(),
                self.widget_uid(),
                timeline_kind,
                pending.paste_id,
            );
            text_input.set_key_focus(cx);
            return;
        }

        // Pure text paste via Shift+Insert (where Wayland HAL does not emit Event::TextInput).
        if !pending.saw_hal_text_paste
            && !pending.hal_pastes_text
            && let Some(text) = content.text.as_deref().filter(|t| !t.is_empty())
        {
            mentionable_text_input.insert_at_cursor(cx, text);
            self.refresh_send_button_enabled(cx);
        }
    }

    fn upload_picker_callback(
        &self,
        _cx: &mut Cx,
        timeline_kind: TimelineKind,
    ) -> impl FnOnce(robius_file_picker::Result<Option<robius_file_picker::PickedFile>>) + Send + 'static {
        let in_reply_to = self.replying_to
            .as_ref()
            .and_then(|(event_tl_item, _embedded_event)| event_tl_item.event_id().map(ToOwned::to_owned));
        #[cfg(feature = "tsp")]
        let sign_with_tsp = self.is_tsp_signing_enabled(_cx);

        // `robius-file-picker` ensures that this `on_picked` callback runs on a bg thread.
        let epoch = crate::account_session::epoch();
        move |result| handle_picked_file(epoch, result, move |file_data| {
            Ok(PendingUpload::Attachment(AttachmentUpload {
                timeline_kind,
                file_data,
                in_reply_to,
                #[cfg(feature = "tsp")]
                sign_with_tsp,
            }))
        })
    }
}

impl RoomInputBarRef {
    #[cfg(test)]
    pub(crate) fn matrix_link_context(&self) -> Option<TimelineKind> {
        self.borrow().and_then(|inner|inner.timeline_kind.clone())
    }

    /// Shows a preview of the given event that the user is currently replying to
    /// above the message input bar.
    pub fn show_replying_to(
        &self,
        cx: &mut Cx,
        replying_to: (EventTimelineItem, EmbeddedEvent),
        timeline_kind: &TimelineKind,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.show_replying_to(cx, replying_to, timeline_kind, true);
    }

    /// Fills the input bar with the content of a message that failed to send (so the user can retry it).
    pub fn restore_unsent_message(
        &self,
        cx: &mut Cx,
        message: &RoomMessageEventContent,
        replied_to: Option<(EventTimelineItem, EmbeddedEvent)>,
        timeline_kind: &TimelineKind,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.restore_unsent_message(cx, message, replied_to, timeline_kind);
    }

    /// Shows the editing pane to allow the user to edit the given event.
    pub fn show_editing_pane(
        &self,
        cx: &mut Cx,
        event_tl_item: EventTimelineItem,
        timeline_kind: TimelineKind,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.show_editing_pane(
            cx,
            ShowEditingPaneBehavior::ShowNew { event_tl_item },
            timeline_kind,
        );
    }

    /// See [`RoomInputBar::update_room_state()`].
    pub fn update_room_state(
        &self,
        cx: &mut Cx,
        room_id: &OwnedRoomId,
        tombstone_info: Option<&SuccessorRoomDetails>,
        user_power_levels: UserPowerLevels,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.update_room_state(cx, room_id, tombstone_info, user_power_levels);
    }

    /// Updates the message input's placeholder based on this room's encryption status.
    pub fn update_encryption_state(&self, cx: &mut Cx, is_encrypted: bool) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.update_encryption_state(cx, is_encrypted);
    }

    /// Opens the native picker to upload a photo or video into this room.
    pub fn open_photo_video_picker(
        &self,
        cx: &mut Cx,
        timeline_kind: TimelineKind,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.open_photo_video_picker(cx, timeline_kind);
    }

    /// Opens the native picker to upload a file into this room.
    pub fn open_file_picker(
        &self,
        cx: &mut Cx,
        timeline_kind: TimelineKind,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.open_file_picker(cx, timeline_kind);
    }

    /// Shows the preview flow for sending the current location into this room.
    pub fn show_current_location_preview(&self, cx: &mut Cx) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.show_current_location_preview(cx);
    }

    /// Forwards the result of an edit request to the `EditingPane` widget
    /// within this `RoomInputBar`.
    pub fn handle_edit_result(
        &self,
        cx: &mut Cx,
        timeline_event_item_id: TimelineEventItemId,
        edit_result: Result<(), matrix_sdk_ui::timeline::Error>,
    ) {
        let Some(inner) = self.borrow_mut() else { return };
        inner.editing_pane(cx, ids!(editing_pane))
            .handle_edit_result(cx, timeline_event_item_id, edit_result);
    }

    /// Tells this RoomInputBar which room or thread it is being shown beneath.
    pub fn set_room_context(
        &self,
        cx: &mut Cx,
        room_screen_widget_uid: WidgetUid,
        timeline_kind: TimelineKind,
        room_members: Option<Arc<Vec<RoomMember>>>,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };
        let room_id = timeline_kind.room_id().to_owned();
        if inner.timeline_kind.as_ref() != Some(&timeline_kind) {
            inner.stop_typing();
            inner.cancel_dictation(cx);
        }
        inner.room_screen_widget_uid = Some(room_screen_widget_uid);
        inner.timeline_kind = Some(timeline_kind);
        inner.mentionable_text_input(cx, ids!(mentionable_text_input))
            .set_room_context(cx, room_id.clone(), room_members.clone());
        inner.mentionable_text_input(cx, ids!(editing_pane.editing_content.edit_text_input))
            .set_room_context(cx, room_id, room_members);
    }

    /// Save a snapshot of the UI state of this `RoomInputBar`.
    ///
    /// If speech recognition is running, this will stop it and release the microphone.
    pub fn save_state(&self) -> RoomInputBarState {
        let Some(mut inner) = self.borrow_mut() else { return Default::default() };
        inner.stop_typing();
        let saved = RoomInputBarState {
            pending_sends: std::mem::take(&mut inner.pending_sends),
            unsent_drafts: std::mem::take(&mut inner.unsent_drafts),
            staged_attachments: std::mem::take(&mut inner.staged_attachments),
            was_replying_preview_visible: inner.was_replying_preview_visible,
            replying_to: inner.replying_to.clone(),
            editing_pane_state: inner.child_by_path(ids!(editing_pane)).as_editing_pane().save_state(),
            mentionable_input_state: inner.child_by_path(ids!(input_bar.mentionable_text_input)).as_mentionable_text_input().save_state(),
            upload: inner.child_by_path(ids!(upload_progress_view)).as_upload_progress_view().save_state(),
        };
        inner.staging_in_flight = 0;
        inner.pending_paste = None;
        inner.pre_keydown_paste_state = None;
        inner.suppress_next_hal_text_paste = false;
        if let Some(speech) = &inner.speech {
            speech.cancel();
        }
        // Clear the location preview. We don't save this state because the
        // current location might change by the next time the user opens this same room.
        inner.child_by_path(ids!(location_preview)).as_location_preview().clear();
        saved
    }

    /// Restore the UI state of this `RoomInputBar` from the given state snapshot.
    pub fn restore_state(
        &self,
        cx: &mut Cx,
        timeline_kind: TimelineKind,
        saved_state: RoomInputBarState,
        user_power_levels: UserPowerLevels,
        tombstone_info: Option<&SuccessorRoomDetails>,
        is_encrypted: bool,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.cancel_dictation(cx);
        let RoomInputBarState {
            pending_sends,
            unsent_drafts,
            staged_attachments,
            was_replying_preview_visible,
            mentionable_input_state,
            replying_to,
            editing_pane_state,
            upload,
        } = saved_state;
        inner.pending_sends = pending_sends;
        inner.unsent_drafts = unsent_drafts;
        inner.staged_attachments = staged_attachments;
        inner.staging_in_flight = 0;
        inner.pending_paste = None;
        inner.pre_keydown_paste_state = None;
        inner.suppress_next_hal_text_paste = false;
        inner.update_send_status(cx);

        // Note: we do *not* restore the location preview state here; see `save_state()`.

        // 0. Apply this room's encryption state.
        inner.update_encryption_state(cx, is_encrypted);

        // 1. Restore the state of the MentionableTextInput.
        inner.mentionable_text_input(cx, ids!(input_bar.mentionable_text_input))
            .restore_state(cx, mentionable_input_state);

        // 2. Restore the state of the replying-to preview.
        if let Some(replying_to) = replying_to {
            inner.show_replying_to(cx, replying_to, &timeline_kind, false);
        } else {
            inner.clear_replying_to(cx);
        }
        inner.was_replying_preview_visible = was_replying_preview_visible;

        // 3. Restore the state of the editing pane.
        if let Some(editing_pane_state) = editing_pane_state {
            inner.show_editing_pane(
                cx,
                ShowEditingPaneBehavior::RestoreExisting { editing_pane_state },
                timeline_kind.clone(),
            );
        } else {
            inner.editing_pane(cx, ids!(editing_pane)).force_reset_hide(cx);
            inner.on_editing_pane_hidden(cx);
        }

        // 4. Restore the state of the upload progress view.
        inner.child_by_path(ids!(upload_progress_view))
            .as_upload_progress_view()
            .restore_state(cx, upload);

        // 5. Apply this room's tombstone state and the user's power levels.
        inner.update_room_state(cx, timeline_kind.room_id(), tombstone_info, user_power_levels);
        inner.sync_draft_attachment_strip(cx);
        inner.refresh_send_button_enabled(cx);
        inner.poll_pending_sends(cx);
    }

    /// See [`UploadProgressView::on_timeline_reconnected()`].
    pub fn on_timeline_reconnected(&self, cx: &mut Cx) {
        let Some(inner) = self.borrow() else { return };
        inner.child_by_path(ids!(upload_progress_view))
            .as_upload_progress_view()
            .on_timeline_reconnected(cx);
    }

    /// Hides the upload progress view for the given upload attempt.
    pub fn hide_upload_progress(&self, cx: &mut Cx, upload_id: FileUploadAttemptId) {
        let Some(inner) = self.borrow() else { return };
        inner.child_by_path(ids!(upload_progress_view))
            .as_upload_progress_view()
            .hide(cx, upload_id);
    }

    /// Marks the given upload as having been added to the send queue.
    pub fn set_upload_as_queued(
        &self,
        cx: &mut Cx,
        upload_id: FileUploadAttemptId,
        transaction_id: OwnedTransactionId,
        is_encrypted: bool,
    ) {
        let Some(inner) = self.borrow() else { return };
        inner.child_by_path(ids!(upload_progress_view))
            .as_upload_progress_view()
            .set_as_queued(cx, upload_id, transaction_id, is_encrypted);
    }

    /// Updates the upload progress bar for the given upload attempt.
    pub fn set_upload_progress(
        &self,
        cx: &mut Cx,
        upload_id: FileUploadAttemptId,
        current_bytes: usize,
        total_bytes: usize,
    ) {
        let Some(inner) = self.borrow() else { return };
        inner.child_by_path(ids!(upload_progress_view))
            .as_upload_progress_view()
            .set_progress(cx, upload_id, current_bytes, total_bytes);
    }

    /// Shows an upload error, offering a Retry button if `retryable_upload` is `Some`.
    pub fn show_upload_error(
        &self,
        cx: &mut Cx,
        upload_id: FileUploadAttemptId,
        error: &str,
        retryable_upload: Option<AttachmentUpload>,
    ) {
        let Some(inner) = self.borrow() else { return };
        inner.child_by_path(ids!(upload_progress_view))
            .as_upload_progress_view()
            .show_error(cx, upload_id, error, retryable_upload);
    }

    /// Handles a started file upload and clears only the reply captured for this upload.
    pub fn handle_file_upload_started(
        &self,
        cx: &mut Cx,
        upload_id: FileUploadAttemptId,
        file_name: &str,
        in_reply_to: Option<&OwnedEventId>,
        abort_handle: futures_util::future::AbortHandle,
        timeline_kind: TimelineKind,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };

        inner.child_by_path(ids!(upload_progress_view))
            .as_upload_progress_view()
            .show(cx, upload_id, file_name, abort_handle, timeline_kind);

        if let Some(in_reply_to) = in_reply_to {
            let should_clear_reply = inner
                .replying_to
                .as_ref()
                .and_then(|(event_tl_item, _embedded_event)| event_tl_item.event_id())
                .is_some_and(|current_reply_event_id| current_reply_event_id == in_reply_to);
            if should_clear_reply {
                inner.clear_replying_to(cx);
            }
        }
    }

    /// Returns whether TSP signing is enabled.
    #[cfg(feature = "tsp")]
    pub fn is_tsp_signing_enabled(&self, cx: &mut Cx) -> bool {
        let Some(inner) = self.borrow() else { return false };
        inner.is_tsp_signing_enabled(cx)
    }
}

/// The saved UI state of a `RoomInputBar` widget.
#[derive(Default)]
pub struct RoomInputBarState {
    unsent_drafts: VecDeque<ComposerDraft>,
    pending_sends: VecDeque<PendingComposerSend>,
    staged_attachments: Vec<StagedAttachment>,
    /// Whether or not the `replying_preview` widget was shown.
    was_replying_preview_visible: bool,
    /// The state of the MentionableTextInput within this input bar.
    mentionable_input_state: MentionableTextInputState,
    /// The event that the user is currently replying to, if any.
    replying_to: Option<(EventTimelineItem, EmbeddedEvent)>,
    /// The state of the `EditingPane`, if any message was being edited.
    editing_pane_state: Option<EditingPaneState>,
    /// The upload in progress for this room, if any,
    /// which keeps working in the background even while the room is hidden.
    upload: Option<UploadState>,
}

/// Defines what to do when showing the `EditingPane` from the `RoomInputBar`.
#[allow(clippy::large_enum_variant)]
enum ShowEditingPaneBehavior {
    /// Show a new edit session, e.g., when first clicking "edit" on a message.
    ShowNew {
        event_tl_item: EventTimelineItem,
    },
    /// Restore the state of an `EditingPane` that already existed, e.g., when
    /// reopening a room that had an `EditingPane` open when it was closed.
    RestoreExisting {
        editing_pane_state: EditingPaneState,
    },
}

fn draft_chip_ids(idx: usize) -> &'static [LiveId] {
    match idx {
        0 => ids!(draft_attachment_strip.draft_chip_0),
        1 => ids!(draft_attachment_strip.draft_chip_1),
        2 => ids!(draft_attachment_strip.draft_chip_2),
        3 => ids!(draft_attachment_strip.draft_chip_3),
        4 => ids!(draft_attachment_strip.draft_chip_4),
        5 => ids!(draft_attachment_strip.draft_chip_5),
        6 => ids!(draft_attachment_strip.draft_chip_6),
        _ => ids!(draft_attachment_strip.draft_chip_7),
    }
}

fn draft_chip_thumb_ids(idx: usize) -> &'static [LiveId] {
    match idx {
        0 => ids!(draft_attachment_strip.draft_chip_0.thumb_button.thumb),
        1 => ids!(draft_attachment_strip.draft_chip_1.thumb_button.thumb),
        2 => ids!(draft_attachment_strip.draft_chip_2.thumb_button.thumb),
        3 => ids!(draft_attachment_strip.draft_chip_3.thumb_button.thumb),
        4 => ids!(draft_attachment_strip.draft_chip_4.thumb_button.thumb),
        5 => ids!(draft_attachment_strip.draft_chip_5.thumb_button.thumb),
        6 => ids!(draft_attachment_strip.draft_chip_6.thumb_button.thumb),
        _ => ids!(draft_attachment_strip.draft_chip_7.thumb_button.thumb),
    }
}

fn draft_chip_thumb_button_ids(idx: usize) -> &'static [LiveId] {
    match idx {
        0 => ids!(draft_attachment_strip.draft_chip_0.thumb_button),
        1 => ids!(draft_attachment_strip.draft_chip_1.thumb_button),
        2 => ids!(draft_attachment_strip.draft_chip_2.thumb_button),
        3 => ids!(draft_attachment_strip.draft_chip_3.thumb_button),
        4 => ids!(draft_attachment_strip.draft_chip_4.thumb_button),
        5 => ids!(draft_attachment_strip.draft_chip_5.thumb_button),
        6 => ids!(draft_attachment_strip.draft_chip_6.thumb_button),
        _ => ids!(draft_attachment_strip.draft_chip_7.thumb_button),
    }
}

fn draft_chip_remove_button_ids(idx: usize) -> &'static [LiveId] {
    match idx {
        0 => ids!(draft_attachment_strip.draft_chip_0.remove_overlay.remove_button),
        1 => ids!(draft_attachment_strip.draft_chip_1.remove_overlay.remove_button),
        2 => ids!(draft_attachment_strip.draft_chip_2.remove_overlay.remove_button),
        3 => ids!(draft_attachment_strip.draft_chip_3.remove_overlay.remove_button),
        4 => ids!(draft_attachment_strip.draft_chip_4.remove_overlay.remove_button),
        5 => ids!(draft_attachment_strip.draft_chip_5.remove_overlay.remove_button),
        6 => ids!(draft_attachment_strip.draft_chip_6.remove_overlay.remove_button),
        _ => ids!(draft_attachment_strip.draft_chip_7.remove_overlay.remove_button),
    }
}

#[cfg(test)]
mod typing_broadcast_tests {
    use super::TypingBroadcast;
    #[test]
    fn programmatic_send_clear_stops_typing_without_a_changed_action() {
        let mut state=TypingBroadcast::default();
        assert_eq!(state.observe(true,false),Some(true));
        assert_eq!(state.observe(false,false),None);
        assert_eq!(state.observe(false,true),Some(false));
        assert_eq!(state.observe(false,true),None);
        assert_eq!(state.observe(true,false),Some(true));
        assert_eq!(state.observe(true,true),Some(false));
    }
}

#[cfg(test)]
mod composer_send_tests {
    use super::*;

    /// Each composer layout names its own icon-only buttons, in the UI language. The
    /// desktop `RoomInputBar` and the `MobileRoomInputBar` have different buttons.
    fn assert_icon_button_names(mobile: bool, buttons: &[(&[LiveId], &str, &str)]) {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let bar = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
            vm.bx.captured_errors = Some(Vec::new());
            let value = if mobile {
                script_eval!(vm, { mod.widgets.MobileRoomInputBar {} })
            } else {
                script_eval!(vm, { mod.widgets.RoomInputBar {} })
            };
            let widget = WidgetRef::script_from_value(vm, value);
            assert!(vm.take_errors().is_empty());
            widget
        });
        let name = |cx: &mut Cx, path: &[LiveId]| {
            let button = bar.button(cx, path);
            let mut node = makepad_widgets::makepad_platform::a11y_tree::Node::default();
            let Some(inner) = button.borrow() else {
                panic!("composer button {path:?} missing (mobile: {mobile})");
            };
            inner.semantics(cx, &mut node);
            node.name.as_str().to_owned()
        };
        for (path, english, _) in buttons {
            assert_eq!(name(&mut cx, path), *english, "{path:?} (mobile: {mobile})");
        }
        crate::i18n::refresh_ui_in_language(&mut cx, &bar, crate::i18n::Language::Chinese);
        for (path, _, chinese) in buttons {
            assert_eq!(name(&mut cx, path), *chinese, "{path:?} (mobile: {mobile})");
        }
        crate::i18n::refresh_ui_in_language(&mut cx, &bar, crate::i18n::Language::English);
        for (path, english, _) in buttons {
            assert_eq!(name(&mut cx, path), *english, "{path:?} (mobile: {mobile})");
        }
    }

    #[test]
    fn composer_icon_buttons_name_themselves_in_the_ui_language() {
        assert_icon_button_names(false, &[
            (ids!(send_message_button), "Send message", "发送消息"),
            (ids!(send_attachment_button), "Attach a file", "添加附件"),
            (ids!(emoji_picker_button), "Insert emoji", "插入表情"),
            (ids!(open_popup_menu_button), "More options", "更多选项"),
            (ids!(at_mention_button), "Mention someone", "提及成员"),
            (ids!(slash_command_button), "Insert a command", "插入命令"),
            (ids!(speech_button), "Dictate a message", "语音输入消息"),
        ]);
    }

    #[test]
    fn mobile_composer_icon_buttons_name_themselves_in_the_ui_language() {
        assert_icon_button_names(true, &[
            (ids!(mobile_emoji_button), "Insert emoji", "插入表情"),
            (ids!(mobile_more_button), "More options", "更多选项"),
            (ids!(send_message_button), "Send message", "发送消息"),
        ]);
    }

    #[test]
    fn pending_sends_follow_the_room_and_resolve_independently() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let bar = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
            vm.bx.captured_errors = Some(Vec::new());
            let value = script_eval!(vm, { mod.widgets.RoomInputBar {} });
            let widget = WidgetRef::script_from_value(vm, value);
            assert!(vm.take_errors().is_empty());
            widget.as_room_input_bar()
        });
        let mut composer = bar.borrow_mut().unwrap();
        let input = composer.child_refs(&mut cx).mentionable_text_input.clone();
        let notice = composer.view.label(&mut cx, ids!(pending_send_notice));
        input.set_text(&mut cx, "first");
        let first = composer.track_composer_send(&mut cx, &input);
        input.set_text(&mut cx, "/me second");
        #[cfg(feature = "tsp")]
        let signing = composer.view.check_box(&mut cx, ids!(tsp_sign_checkbox));
        #[cfg(feature = "tsp")]
        signing.set_active(&mut cx, true, Animate::No);
        let second = composer.track_composer_send(&mut cx, &input);
        #[cfg(feature = "tsp")]
        signing.set_active(&mut cx, false, Animate::No);
        input.set_text(&mut cx, "");
        drop(composer);

        let saved = bar.save_state();
        assert_eq!(saved.pending_sends.len(), 2);
        assert!(bar.borrow().unwrap().pending_sends.is_empty());
        let room = TimelineKind::MainRoom { room_id: ruma::room_id!("!composer:example.org").to_owned() };
        bar.restore_state(&mut cx, room.clone(), saved, UserPowerLevels::all(), None, false);
        let mut composer = bar.borrow_mut().unwrap();
        first.finish(ComposerSendOutcome::Queued);
        composer.poll_pending_sends(&mut cx);
        assert!(notice.visible());
        assert!(input.text().is_empty());

        second.finish(ComposerSendOutcome::Failed);
        composer.poll_pending_sends(&mut cx);
        assert!(!notice.visible());
        assert!(input.text().is_empty());
        composer.restore_next_draft(&mut cx, &room);
        assert_eq!(input.text(), "/me second");

        #[cfg(feature = "tsp")]
        assert!(composer.is_tsp_signing_enabled(&mut cx));
        let interrupted = composer.track_composer_send(&mut cx, &input);
        input.set_text(&mut cx, "new draft");
        drop(interrupted);
        composer.poll_pending_sends(&mut cx);
        composer.poll_pending_sends(&mut cx);
        assert!(!notice.visible());
        assert_eq!(input.text(), "new draft");
        composer.restore_next_draft(&mut cx, &room);
        assert_eq!(input.text(), "new draft");
        assert_eq!(composer.unsent_drafts.len(), 1);
        input.set_text(&mut cx, "");
        composer.restore_next_draft(&mut cx, &room);
        assert_eq!(input.text(), "/me second");
        assert!(composer.unsent_drafts.is_empty());
    }

    fn sample_png_bytes() -> Vec<u8> {
        let img = ::image::RgbaImage::from_pixel(16, 16, ::image::Rgba([80, 160, 240, 255]));
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, ::image::ImageFormat::Png).unwrap();
        buf.into_inner()
    }

    fn new_test_input_bar(cx: &mut Cx) -> (RoomInputBarRef, TimelineKind) {
        let bar = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
            vm.bx.captured_errors = Some(Vec::new());
            let value = script_eval!(vm, { mod.widgets.RoomInputBar {} });
            let widget = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "RoomInputBar script errors: {errors:?}");
            widget.as_room_input_bar()
        });
        let room = TimelineKind::MainRoom {
            room_id: ruma::room_id!("!paste-test:example.org").to_owned(),
        };
        bar.set_room_context(cx, WidgetUid(999), room.clone(), None);
        bar.update_room_state(cx, room.room_id(), None, UserPowerLevels::all());
        (bar, room)
    }

    #[test]
    fn pasting_image_with_hal_text_paste_rolls_back_garbage_path_while_preserving_existing_mentions() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let (bar, _room) = new_test_input_bar(&mut cx);
        let png = sample_png_bytes();

        // Populate draft text with an @mention and focus the text input.
        let (bar_uid, req_id, paste_id) = {
            let mut composer = bar.borrow_mut().unwrap();
            let refs = composer.child_refs(&mut cx).clone();
            refs.mentionable_text_input.set_text(&mut cx, "@agent check this ");
            let input = refs.mentionable_text_input.text_input_ref();
            input.set_key_focus(&mut cx);

            // Simulate Ctrl+V (or Cmd+V on macOS) keydown -> PendingPaste snapshots the draft.
            let modifiers = if cfg!(target_vendor = "apple") {
                KeyModifiers { logo: true, ..Default::default() }
            } else {
                KeyModifiers { control: true, ..Default::default() }
            };
            let key_down = Event::KeyDown(KeyEvent {
                key_code: KeyCode::KeyV,
                is_repeat: false,
                modifiers,
                time: 0.0,
            });
            composer.handle_event(&mut cx, &key_down, &mut Scope::empty());
            let pending = composer.pending_paste.as_ref().expect("pending_paste should be set");
            let req = pending.request;
            let pid = pending.paste_id;

            // Simulate the platform HAL pasting the unwanted file path text into TextInput.
            // (In a headless Cx without a GPU draw pass, TextInput's area is Area::Empty so
            // Event::TextInput alone won't hit TextInput; mirror the text mutation here while
            // still routing Event::TextInput through RoomInputBar so saw_hal_text_paste flips.)
            let text_paste = Event::TextInput(TextInputEvent {
                input: "/tmp/shot.png".into(),
                replace_last: false,
                was_paste: true,
                composition: None,
                full_state_sync: None,
                replace_range: None,
            });
            composer.handle_event(&mut cx, &text_paste, &mut Scope::empty());
            refs.mentionable_text_input.insert_at_cursor(&mut cx, "/tmp/shot.png");
            // Verify HAL pasted text landed before clipboard reply arrived.
            assert!(refs.mentionable_text_input.text().contains("/tmp/shot.png"));

            // Now deliver Event::Clipboard containing BOTH the PNG image and the file path text.
            let clip_event = Event::Clipboard(
                makepad_widgets::makepad_platform::clipboard_read::ClipboardEvent {
                    request: req,
                    content: Arc::new(
                        makepad_widgets::makepad_platform::clipboard_read::ClipboardContent {
                            supported: true,
                            text: Some("/tmp/shot.png".into()),
                            image: Some(
                                makepad_widgets::makepad_platform::clipboard_read::ClipboardImage::Png(
                                    Arc::new(png.clone()),
                                ),
                            ),
                            files: Vec::new(),
                        },
                    ),
                },
            );
            composer.handle_event(&mut cx, &clip_event, &mut Scope::empty());

            // Garbage path must already be rolled back, keeping only the prior @mention text!
            assert_eq!(refs.mentionable_text_input.text(), "@agent check this ");
            assert_eq!(composer.staging_in_flight, 1);
            (composer.widget_uid(), req, pid)
        };
        let _ = req_id;

        // Deliver the staged attachment result back to RoomInputBar.
        let staged = crate::room::draft_attachment::stage_encoded_image_bytes(
            "shot.png".into(),
            "image/png".into(),
            png,
        )
        .unwrap();
        let actions = cx.capture_actions(|cx| {
            cx.action(DraftAttachmentAction::Staged {
                epoch: crate::account_session::epoch(),
                bar_uid,
                timeline_kind: _room.clone(),
                paste_id,
                is_speculative: false,
                result: Ok(vec![staged]),
            });
        });
        {
            let mut composer = bar.borrow_mut().unwrap();
            composer.handle_actions(&mut cx, &actions);
            let refs = composer.child_refs(&mut cx).clone();
            assert_eq!(refs.mentionable_text_input.text(), "@agent check this ");
            assert_eq!(composer.staged_attachments.len(), 1);
            assert_eq!(composer.staging_in_flight, 0);
            assert!(composer.is_send_enabled);
            assert!(composer.view.view(&mut cx, ids!(draft_attachment_strip)).visible());
            assert!(composer.view.view(&mut cx, draft_chip_ids(0)).visible());
        }
    }

    #[test]
    fn macos_text_input_before_keydown_rolls_back_image_path_and_preserves_next_pure_text_paste() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let (bar, room) = new_test_input_bar(&mut cx);
        let png = sample_png_bytes();
        let modifiers = if cfg!(target_vendor = "apple") {
            KeyModifiers { logo: true, ..Default::default() }
        } else {
            KeyModifiers { control: true, ..Default::default() }
        };

        let (bar_uid, paste_id) = {
            let mut composer = bar.borrow_mut().unwrap();
            let refs = composer.child_refs(&mut cx).clone();
            refs.mentionable_text_input.set_text(&mut cx, "@agent ");
            refs.mentionable_text_input.text_input_ref().set_key_focus(&mut cx);

            // 1. macOS AppKit order: Event::TextInput(was_paste: true) arrives BEFORE KeyDown(KeyV).
            let text_paste = Event::TextInput(TextInputEvent {
                input: "shot.png".into(),
                replace_last: false,
                was_paste: true,
                composition: None,
                full_state_sync: None,
                replace_range: None,
            });
            composer.handle_event(&mut cx, &text_paste, &mut Scope::empty());
            refs.mentionable_text_input.insert_at_cursor(&mut cx, "shot.png");
            assert!(refs.mentionable_text_input.text().contains("shot.png"));

            // 2. Then KeyDown(KeyV) arrives and picks up `pre_keydown_paste_state`.
            let key_down = Event::KeyDown(KeyEvent {
                key_code: KeyCode::KeyV,
                is_repeat: false,
                modifiers,
                time: 0.0,
            });
            composer.handle_event(&mut cx, &key_down, &mut Scope::empty());
            let pending = composer.pending_paste.as_ref().expect("pending_paste set");
            assert!(pending.saw_hal_text_paste);
            let req = pending.request;
            let pid = pending.paste_id;

            // 3. Clipboard reply with BOTH image and text rolls back "shot.png" and does NOT arm suppress!
            let clip_event = Event::Clipboard(
                makepad_widgets::makepad_platform::clipboard_read::ClipboardEvent {
                    request: req,
                    content: Arc::new(
                        makepad_widgets::makepad_platform::clipboard_read::ClipboardContent {
                            supported: true,
                            text: Some("shot.png".into()),
                            image: Some(
                                makepad_widgets::makepad_platform::clipboard_read::ClipboardImage::Png(
                                    Arc::new(png.clone()),
                                ),
                            ),
                            files: Vec::new(),
                        },
                    ),
                },
            );
            composer.handle_event(&mut cx, &clip_event, &mut Scope::empty());
            assert_eq!(refs.mentionable_text_input.text(), "@agent ");
            assert!(!composer.suppress_next_hal_text_paste);

            // 4. Subsequent pure-text Cmd+V (`TextInput -> KeyDown -> Clipboard(text)`) is NOT swallowed!
            let pure_text_paste = Event::TextInput(TextInputEvent {
                input: "hello".into(),
                replace_last: false,
                was_paste: true,
                composition: None,
                full_state_sync: None,
                replace_range: None,
            });
            composer.handle_event(&mut cx, &pure_text_paste, &mut Scope::empty());
            assert!(composer.pre_keydown_paste_state.is_some());
            refs.mentionable_text_input.insert_at_cursor(&mut cx, "hello");
            composer.handle_event(&mut cx, &key_down, &mut Scope::empty());
            let req2 = composer.pending_paste.as_ref().unwrap().request;
            let clip_text = Event::Clipboard(
                makepad_widgets::makepad_platform::clipboard_read::ClipboardEvent {
                    request: req2,
                    content: Arc::new(
                        makepad_widgets::makepad_platform::clipboard_read::ClipboardContent {
                            supported: true,
                            text: Some("hello".into()),
                            image: None,
                            files: Vec::new(),
                        },
                    ),
                },
            );
            composer.handle_event(&mut cx, &clip_text, &mut Scope::empty());
            assert!(refs.mentionable_text_input.text().contains("hello"));
            assert!(refs.mentionable_text_input.text().contains("@agent "));
            (composer.widget_uid(), pid)
        };

        // Also verify cross-room guard: an action for another room is ignored!
        let other_room = TimelineKind::MainRoom {
            room_id: ruma::room_id!("!other-room:example.org").to_owned(),
        };
        let staged = crate::room::draft_attachment::stage_encoded_image_bytes(
            "shot.png".into(),
            "image/png".into(),
            png,
        )
        .unwrap();
        let wrong_room_actions = cx.capture_actions(|cx| {
            cx.action(DraftAttachmentAction::Staged {
                epoch: crate::account_session::epoch(),
                bar_uid,
                timeline_kind: other_room,
                paste_id,
                is_speculative: false,
                result: Ok(vec![staged.clone()]),
            });
        });
        {
            let mut composer = bar.borrow_mut().unwrap();
            composer.handle_actions(&mut cx, &wrong_room_actions);
            assert!(composer.staged_attachments.is_empty());
            assert_eq!(composer.staging_in_flight, 1);
        }
        let right_room_actions = cx.capture_actions(|cx| {
            cx.action(DraftAttachmentAction::Staged {
                epoch: crate::account_session::epoch(),
                bar_uid,
                timeline_kind: room,
                paste_id,
                is_speculative: false,
                result: Ok(vec![staged]),
            });
        });
        {
            let mut composer = bar.borrow_mut().unwrap();
            composer.handle_actions(&mut cx, &right_room_actions);
            assert_eq!(composer.staged_attachments.len(), 1);
            assert_eq!(composer.staging_in_flight, 0);
        }
    }

    #[test]
    fn async_clipboard_before_hal_text_paste_suppresses_garbage_path_without_affecting_next_paste() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let (bar, _room) = new_test_input_bar(&mut cx);
        let png = sample_png_bytes();
        let modifiers = if cfg!(target_vendor = "apple") {
            KeyModifiers { logo: true, ..Default::default() }
        } else {
            KeyModifiers { control: true, ..Default::default() }
        };

        let mut composer = bar.borrow_mut().unwrap();
        let refs = composer.child_refs(&mut cx).clone();
        refs.mentionable_text_input.set_text(&mut cx, "keep ");
        refs.mentionable_text_input.text_input_ref().set_key_focus(&mut cx);

        // 1. KeyDown(KeyV)
        let key_down = Event::KeyDown(KeyEvent {
            key_code: KeyCode::KeyV,
            is_repeat: false,
            modifiers,
            time: 0.0,
        });
        composer.handle_event(&mut cx, &key_down, &mut Scope::empty());
        let req = composer.pending_paste.as_ref().unwrap().request;

        // 2. Clipboard reply (image + garbage text) arrives BEFORE TextInput(was_paste: true).
        let clip_event = Event::Clipboard(
            makepad_widgets::makepad_platform::clipboard_read::ClipboardEvent {
                request: req,
                content: Arc::new(
                    makepad_widgets::makepad_platform::clipboard_read::ClipboardContent {
                        supported: true,
                        text: Some("/tmp/garbage.png".into()),
                        image: Some(
                            makepad_widgets::makepad_platform::clipboard_read::ClipboardImage::Png(
                                Arc::new(png),
                            ),
                        ),
                        files: Vec::new(),
                    },
                ),
            },
        );
        composer.handle_event(&mut cx, &clip_event, &mut Scope::empty());
        assert!(composer.suppress_next_hal_text_paste);

        // 3. Trailing HAL TextInput(was_paste: true) is swallowed and disarms the flag.
        let trailing_paste = Event::TextInput(TextInputEvent {
            input: "/tmp/garbage.png".into(),
            replace_last: false,
            was_paste: true,
            composition: None,
            full_state_sync: None,
            replace_range: None,
        });
        composer.handle_event(&mut cx, &trailing_paste, &mut Scope::empty());
        assert!(!composer.suppress_next_hal_text_paste);
        assert_eq!(refs.mentionable_text_input.text(), "keep ");
    }

    #[test]
    fn empty_text_with_staged_image_enables_send_and_submits_on_enter() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let (bar, room) = new_test_input_bar(&mut cx);
        let staged = crate::room::draft_attachment::stage_encoded_image_bytes(
            "clip.png".into(),
            "image/png".into(),
            sample_png_bytes(),
        )
        .unwrap();

        let text_input_uid = {
            let mut composer = bar.borrow_mut().unwrap();
            let bar_uid = composer.widget_uid();
            composer.staging_in_flight = 1;
            let actions = cx.capture_actions(|cx| {
                cx.action(DraftAttachmentAction::Staged {
                    epoch: crate::account_session::epoch(),
                    bar_uid,
                    timeline_kind: room.clone(),
                    paste_id: 1,
                    is_speculative: false,
                    result: Ok(vec![staged]),
                });
            });
            composer.handle_actions(&mut cx, &actions);

            let refs = composer.child_refs(&mut cx).clone();
            assert!(refs.mentionable_text_input.text().is_empty());
            assert_eq!(composer.staged_attachments.len(), 1);
            assert!(composer.is_send_enabled);
            refs.mentionable_text_input.text_input_ref().widget_uid()
        };

        // Simulate Enter (`TextInputAction::Returned("", ...)`) with empty text!
        let return_actions = cx.capture_actions(|cx| {
            cx.widget_action(
                text_input_uid,
                TextInputAction::Returned(String::new(), KeyModifiers::default()),
            );
        });
        {
            let mut composer = bar.borrow_mut().unwrap();
            composer.handle_actions(&mut cx, &return_actions);
            assert!(composer.staged_attachments.is_empty());
            assert!(!composer.is_send_enabled);
            assert!(!composer.view.view(&mut cx, ids!(draft_attachment_strip)).visible());
            assert_eq!(composer.pending_sends.len(), 1);
        }
    }

    #[test]
    fn batch_partial_failure_drains_sent_uploads_from_restorable_draft() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let (bar, room) = new_test_input_bar(&mut cx);
        let png = sample_png_bytes();
        let first_img = crate::room::draft_attachment::stage_encoded_image_bytes(
            "first.png".into(),
            "image/png".into(),
            png.clone(),
        )
        .unwrap();
        let second_img = crate::room::draft_attachment::stage_encoded_image_bytes(
            "second.png".into(),
            "image/png".into(),
            png,
        )
        .unwrap();

        let mut composer = bar.borrow_mut().unwrap();
        let input = composer.child_refs(&mut cx).mentionable_text_input.clone();
        input.set_text(&mut cx, "follow-up text");
        composer.staged_attachments = vec![first_img, second_img];
        let completion = composer.track_composer_send(&mut cx, &input);
        composer.staged_attachments.clear();
        input.set_text(&mut cx, "");

        // Simulate upload #1 succeeded, upload #2 failed.
        completion.finish(ComposerSendOutcome::FailedAfterUploads(1));
        composer.poll_pending_sends(&mut cx);
        assert_eq!(composer.unsent_drafts.len(), 1);

        composer.restore_next_draft(&mut cx, &room);
        assert_eq!(input.text(), "follow-up text");
        assert_eq!(composer.staged_attachments.len(), 1);
        assert_eq!(composer.staged_attachments[0].filename, "second.png");
    }
}
