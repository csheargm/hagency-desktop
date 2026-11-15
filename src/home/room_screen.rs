//! The `RoomScreen` widget is the UI view that displays a single room or thread's timeline
//! of events (messages，state changes, etc.), along with an input bar at the bottom.
use crate::moderation::ReportTarget;
use crate::moderation_modal::{ModerationModalAction, ModerationRequest};
use crate::home::identity_reset_banner::{IdentityReset, IdentityResetBannerWidgetExt};

use super::shared_permission_notice::SharedPermissionNoticeWidgetRefExt;
use crate::theme::Snapshot as ThemeSnapshot;
use super::agent_runtime_notice::AgentRuntimeNoticeWidgetRefExt;
use super::room_memory::card::MemoryProposalCardWidgetRefExt;
use super::room_skills::card::SkillProposalCardWidgetRefExt;
use crate::miniapps::action_room::ActionRoomBoardWidgetExt;
use std::{
    borrow::Cow,
    cell::RefCell,
    ops::{DerefMut, Range},
    sync::Arc,
};
use crate::mini_app::{MiniAppCardWidgetRefExt, SharedMiniApp};
use crate::forwarding::{ForwardAction, ForwardBundle, ForwardCardWidgetRefExt, ForwardMessage};
use crate::home::mobile_chat_info::MobileChatInfoWidgetExt;
use crate::shared::navigation_bar_button::NavigationBarButtonWidgetExt;

use hashbrown::{HashMap, HashSet};
use imbl::Vector;
use makepad_widgets::{image_cache::ImageBuffer, makepad_platform::event::finger::TouchState, *};
use matrix_sdk::reqwest::StatusCode;
use matrix_sdk::{
    OwnedServerName, media::{MediaFormat, MediaRequestParameters}, room::{RoomMember, reply::{EnforceThread, Reply}}, ruma::{
        EventId, MatrixToUri, MatrixUri, OwnedEventId, OwnedMxcUri, OwnedRoomId, OwnedTransactionId, RoomId, UserId, events::{
            receipt::Receipt,
            room::{
                ImageInfo, MediaSource, message::{
                    AudioMessageEventContent, EmoteMessageEventContent, FileMessageEventContent, FormattedBody, ImageMessageEventContent, KeyVerificationRequestEventContent, LocationMessageEventContent, MessageFormat, MessageType, NoticeMessageEventContent, ReplyWithinThread, RoomMessageEventContent, TextMessageEventContent, VideoMessageEventContent
                }
            },
            sticker::StickerEventContent,
        }, matrix_uri::MatrixId, uint
    }
};
use matrix_sdk_ui::timeline::{
    self, EmbeddedEvent, EncryptedMessage, EventSendState, EventTimelineItem, InReplyToDetails, LiveLocationState, MemberProfileChange, MsgLikeContent, MsgLikeKind, OtherMessageLike, PollState, RoomMembershipChange, TimelineDetails, TimelineEventItemId, TimelineItem, TimelineItemContent, TimelineItemKind, VirtualTimelineItem,
};
use ruma::{OwnedUserId, api::client::receipt::create_receipt::v3::ReceiptType, events::{AnyRedactionEvent, AnySyncMessageLikeEvent, AnySyncTimelineEvent, StateEventContentChange, SyncMessageLikeEvent, room::member::MembershipState,
    },
};

use matrix_sdk_ui::sync_service::State;
use crate::{
    app::{AppStateAction, SelectedRoom}, avatar_cache, event_preview::{plaintext_body_of_timeline_item, text_preview_of_encrypted_message, text_preview_of_member_profile_change, text_preview_of_other_message_like, text_preview_of_other_state, text_preview_of_room_membership_change, text_preview_of_timeline_item}, home::{edited_indicator::EditedIndicatorWidgetRefExt, link_preview::{LinkPreviewCache, LinkPreviewRef, LinkPreviewWidgetRefExt}, loading_pane::LoadingPaneWidgetExt, room_image_viewer::{fetch_full_image_for_viewer, get_image_name_and_filesize}, rooms_list::{RoomsListAction, RoomsListRef}, rooms_list_header::RoomsListHeaderAction, tombstone_footer::SuccessorRoomDetails}, media_cache::{MediaCache, MediaCacheEntry}, profile::{
        user_profile::{ShowUserProfileAction, UserProfile, UserProfileAndRoomId, UserProfilePaneAction, UserProfilePaneInfo, UserProfileSlidingPaneRef, UserProfileSlidingPaneWidgetExt},
        user_profile_cache,
    },
    room::{reply_preview::{CollapsiblePreviewRef, CollapsiblePreviewWidgetRefExt}, room_input_bar::{RoomInputBarState, RoomInputBarWidgetRefExt}, typing_notice::TypingNoticeWidgetExt},
    shared::{
        attachment_download::{
            enqueue_already_downloading_notification, DownloadDisplayState, DownloadKind,
            DownloadableAttachment, PendingDownload, PendingDownloadState,
            TimelineUpdateSenderOption, TransferKind, media_source_mxc, start_attachment_download,
            start_attachment_share,
        },
        avatar::{AvatarState, AvatarWidgetRefExt},
        confirmation_modal::ConfirmationModalContent,
        context_menu::ContextMenuClosed,
        file_upload_modal::FileUploadAttemptId,
        hover_highlight::handle_hover_hit,
        html_or_plaintext::{
            HtmlOrPlaintextRef, HtmlOrPlaintextWidgetExt, HtmlOrPlaintextWidgetRefExt,
            RobrixHtmlLinkAction,
        },
        image_viewer::{ImageViewerAction, ImageViewerMetaData, LoadState},
        jump_to_bottom_button::{
            JumpToBottomButtonRef, JumpToBottomButtonWidgetExt, UnreadMessageCount, SCROLL_TO_BOTTOM_SPEED,
        },
        popup_list::{PopupKind, enqueue_popup_notification},
        restore_status_view::RestoreStatusViewWidgetExt,
        room_input_popup_menu::{
            RoomInputPopupMenuAction, RoomInputPopupMenuRef, RoomInputPopupMenuWidgetExt,
        },
        text_or_image::{TextOrImageAction, TextOrImageRef, TextOrImageWidgetRefExt},
        timestamp::TimestampWidgetRefExt,
    },
    sliding_sync::{BackwardsPaginateUntilEventRequest, MatrixRequest, PaginationDirection, TimelineEndpoints, TimelineKind, TimelineRequestSender, UserPowerLevels, submit_async_request, take_timeline_endpoints, TimelineEndpointsRecreated}, utils::{self, MEDIA_THUMBNAIL_FORMAT, RoomNameId, unix_time_millis_to_datetime}
};
use crate::home::event_reaction_list::ReactionListWidgetRefExt;
use crate::home::room_read_receipt::AvatarRowWidgetRefExt;
use crate::home::failed_send_banner::{BlockedSend, FailedSendBannerWidgetExt};
use crate::home::send_status_indicator::{self, SendStatusIndicatorAction, SendStatusIndicatorRef, SendStatusIndicatorWidgetExt};
use crate::room::room_input_bar::RoomInputBarWidgetExt;
use crate::settings::app_preferences::{AppPreferencesGlobal, MarkAsReadBehavior, preferred_receipt_type};

use rangemap::RangeSet;

#[cfg(feature = "agent_chat")]
use crate::agent_chat::{
    approval::{ApprovalAction, ApprovalDecisionState, ApprovalMessage, ApprovalUiState, current_unix_time_millis},
    approval_card::{AgentApprovalCardWidgetRefExt, ApprovalCardState},
    presentation::AgentMessagePresentation,
    ApprovalVerdictResult,
};
use super::{event_reaction_list::ReactionData, loading_pane::LoadingPaneRef, new_message_context_menu::{MessageAbilities, MessageDetails}, room_read_receipt::{self, populate_read_receipts, MAX_VISIBLE_AVATARS_IN_READ_RECEIPT}};

/// The maximum number of timeline items to search through
/// when looking for a particular event.
///
/// This is a safety measure to prevent the main UI thread
/// from getting into a long-running loop if an event cannot be found quickly.
const MAX_ITEMS_TO_SEARCH_THROUGH: usize = 100;

/// The max size (width or height) of a blurhash image to decode.
/// Blurhash is a blurred placeholder — it is designed to be decoded at a small
/// size and then stretched by the GPU. Decoding at large sizes is extremely
/// expensive (CPU-bound, O(width*height)) and completely unnecessary since the
/// result is inherently blurry. A 32×32 decode is ~240x faster than 500×500
/// while being visually indistinguishable when scaled up.
const BLURHASH_IMAGE_MAX_SIZE: u32 = 32;

/// How long after scrolling/interaction stops before we send read receipts.
const READ_RECEIPT_SEND_DELAY: f64 = 0.5;

/// The timeout/delay between pagination finishing and us showing an error.
const JUMP_SEARCH_NOT_FOUND_DELAY: f64 = 2.0;

/// The limit of automatic back pagination rounds before we give up。
///
/// Basically this is needed to avoid getting rate limited by the homeserver,
/// as the matrix sdk can repeatedly back paginate a bunch of redacted events
/// that don't actually add any items to our timeline, but we're still scrolled
/// all the way up to the top of the timeline so we keep endlessly and instantly
/// requesting more back pagination.
const MAX_BACKWARDS_PAGINATIONS_WITHOUT_PROGRESS: usize = 5;


pub(crate) static UNNAMED_ROOM: &str = "Unnamed Room";

// TODO(R4): room_screen.rs is far over budget; split on the Message widget seam
// (the snapshot's room_screen/message_item.rs) in its own refactor session.
pub(crate) mod hover_toolbar;
use self::hover_toolbar::{MessageHoverToolbarWidgetRefExt, ToolbarButton, toolbar_action};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*


    mod.widgets.COLOR_BG = mod.widgets.RINX_PAGE
    mod.widgets.COLOR_OVERLAY_BG = #x000000d8
    mod.widgets.COLOR_READ_MARKER = mod.widgets.RINX_ACCENT

    mod.widgets.REACTION_TEXT_COLOR = mod.widgets.RINX_ACCENT

    mod.widgets.COLOR_THREAD_SUMMARY_BG = mod.widgets.RINX_FIELD
    mod.widgets.COLOR_THREAD_SUMMARY_BG_HOVER = mod.widgets.RINX_HOVER
    mod.widgets.COLOR_THREAD_SUMMARY_BORDER = mod.widgets.RINX_BORDER
    mod.widgets.COLOR_THREAD_SUMMARY_REPLY_COUNT = mod.widgets.RINX_MUTED

    // An empty view that takes up no space in the portal list.
    mod.widgets.Empty = View { }

    // A download button or loading spinner shown beneath a message.
    mod.widgets.MessageDownloadSection = View {
        visible: false,
        width: Fill, height: Fit,
        flow: Flow.Right{wrap: true},
        spacing: 8,
        wrap_spacing: 8,
        margin: Inset{top: 8, bottom: 2}

        open_attachment_button := RobrixIconButton {
            visible: false height: mod.widgets.SETTINGS_BUTTON_HEIGHT
            padding: Inset{left: 12 right: 12} margin: 0
            draw_icon.svg: crate_resource("self://resources/icons/eye_open.svg")
            icon_walk: Walk{width: 16 height: 16}
            text: #(crate::i18n::tr("Open")) i18n_text: "Open"
        }

        download_button := RobrixIconButton {
            height: mod.widgets.SETTINGS_BUTTON_HEIGHT,
            padding: Inset{left: 12, right: 12}
            margin: 0
            draw_icon.svg: (ICON_DOWNLOAD)
            icon_walk: Walk{width: 16, height: 16}
            text: #(crate::i18n::tr("Download")) i18n_text: "Download"
        }

        share_button := RobrixIconButton {
            height: mod.widgets.SETTINGS_BUTTON_HEIGHT,
            padding: Inset{left: 12, right: 12}
            margin: 0
            draw_icon.svg: (ICON_SHARE)
            icon_walk: Walk{width: 16, height: 16}
            text: #(crate::i18n::tr("Share")) i18n_text: "Share"
        }

        downloading_view := View {
            visible: false,
            width: Fit, height: mod.widgets.SETTINGS_BUTTON_HEIGHT
            flow: Right,
            align: Align{y: 0.5}
            spacing: 8,
            padding: Inset{left: 12, right: 6}

            spinner := LoadingSpinner {
                width: 16, height: 16
                draw_bg.color: (COLOR_ACTIVE_PRIMARY)
            }
            status_label := Label {
                width: Fit, height: Fit,
                padding: 0
                margin: 0
                draw_text +: {
                    text_style: REGULAR_TEXT { font_size: (11 * mod.widgets.RINX_TEXT_SCALE) },
                    color: (COLOR_ACTIVE_PRIMARY)
                }
                text: #(crate::i18n::tr("Downloading…")) i18n_text: "Downloading…"
            }
            cancel_button := RobrixNegativeIconButton {
                height: mod.widgets.SETTINGS_BUTTON_HEIGHT,
                padding: Inset{left: 12, right: 12}
                margin: 0
                draw_icon.svg: (ICON_CLOSE)
                icon_walk: Walk{width: 16, height: 16}
                text: #(crate::i18n::tr("Cancel")) i18n_text: "Cancel"
            }
        }

        success_button := RobrixPositiveIconButton {
            visible: false,
            height: mod.widgets.SETTINGS_BUTTON_HEIGHT,
            padding: Inset{left: 12, right: 12}
            margin: 0
            draw_icon.svg: (ICON_CHECKMARK)
            icon_walk: Walk{width: 16, height: 16}
            text: #(crate::i18n::tr("Downloaded")) i18n_text: "Downloaded"
        }

        failure_button := RobrixNegativeIconButton {
            visible: false,
            height: mod.widgets.SETTINGS_BUTTON_HEIGHT,
            padding: Inset{left: 12, right: 12}
            margin: 0
            draw_icon.svg: (ICON_CLOSE)
            icon_walk: Walk{width: 16, height: 16}
            text: #(crate::i18n::tr("Download Failed")) i18n_text: "Download Failed"
        }
    }

    // Preserve the reply card; stack its metadata to leave more horizontal
    // room for the two-line latest-reply preview.
    mod.widgets.ThreadRootSummary = RoundedView {
        visible: false
        width: Fill
        height: Fit
        flow: Right
        align: Align{x: 0.0, y: 0.5}
        spacing: 8
        margin: Inset{top: 5}
        padding: 12
        cursor: MouseCursor.Hand
        show_bg: true
        draw_bg +: {
            color: mod.widgets.COLOR_THREAD_SUMMARY_BG
            border_radius: 4
            border_size: 1.5
            border_color: mod.widgets.COLOR_THREAD_SUMMARY_BORDER
        }
        View {
            width: Fit height: Fit
            flow: Down spacing: 2
            align: Align{x: 0.5}
            Icon {
                width: 25 height: 25
                draw_icon +: {
                    svg: crate_resource("self://resources/icons/double_chat.svg")
                    color: mod.widgets.COLOR_THREAD_SUMMARY_REPLY_COUNT
                }
                icon_walk: Walk{width: 25 height: 25}
            }
            thread_summary_count := Label {
                width: Fit padding: 0
                draw_text +: {
                    text_style: USERNAME_TEXT_STYLE {font_size: (11 * mod.widgets.RINX_TEXT_SCALE)}
                    color: mod.widgets.COLOR_THREAD_SUMMARY_REPLY_COUNT
                }
                text: ""
            }
        }
        thread_summary_latest := MessageHtml {
            max_lines: 2
            text_overflow: Ellipsis
        }
    }

    // The view used for each text-based message event in a room's timeline.
    mod.widgets.Message = set_type_default() do #(Message::register_widget(vm)) {

        width: Fill,
        height: Fit,
        margin: 0.0
        flow: Down,
        cursor: MouseCursor.Default,
        padding: 0.0,
        spacing: 0.0

        show_bg: true
        draw_bg +: {
            highlight: instance(0.0)
            hover: instance(0.0)
            color: instance((COLOR_PRIMARY)) // default color)
            color_hover: instance(COLOR_LIST_ITEM_BG_HOVER)

            mentions_bar_color: instance((COLOR_PRIMARY))
            mentions_bar_width: instance(4.0)

            pixel: fn() {
                // Multiply rather than replace, so a mention-highlighted message
                // keeps its yellow on hover, just darker.
                let base_color = mix(
                    self.color,
                    self.color * self.color_hover,
                    self.hover
                );

                let with_highlight = mix(
                    base_color,
                    mod.widgets.RINX_SELECTED,
                    self.highlight
                );

                let sdf = Sdf2d.viewport(self.pos * self.rect_size);

                // draw bg
                sdf.rect(0., 0., self.rect_size.x, self.rect_size.y);
                sdf.fill(with_highlight);

                // Most messages have no marker. Skip its SDF and blend work
                // across the whole message when the marker has zero width.
                if self.mentions_bar_width > 0.0 {
                    sdf.rect(0., 0., self.mentions_bar_width, self.rect_size.y);
                    sdf.fill(self.mentions_bar_color);
                }

                return sdf.result;
            }
        }

        animator: Animator{
            highlight: {
                default: @off
                off: AnimatorState{
                    redraw: true,
                    from: { all: Forward {duration: 2.0} }
                    ease: ExpDecay {d1: 0.80, d2: 0.97}
                    apply: { draw_bg: {highlight: 0.0} }
                }
                on: AnimatorState{
                    redraw: true,
                    from: { all: Forward {duration: 0.5} }
                    ease: ExpDecay {d1: 0.80, d2: 0.97}
                    apply: { draw_bg: {highlight: 1.0} }
                }
            }
            bg_hover: {
                default: @off
                off: AnimatorState{
                    redraw: true,
                    from: { all: Snap }
                    apply: { draw_bg: {hover: 0.0} }
                }
                on: AnimatorState{
                    redraw: true,
                    from: { all: Snap }
                    apply: { draw_bg: {hover: 1.0} }
                }
            }
        }

        // Floats at the top-right while the mouse hovers; drawn by `Message::draw_walk`.
        hover_toolbar: mod.widgets.MessageHoverToolbar {}

        // A preview of the earlier message that this message was in reply to.
        replied_to_message := mod.widgets.RepliedToMessage {
            flow: Down
            margin: Inset{ bottom: 3, top: 10 }
            preview_content +: {
                margin +: { left: 29 }
                padding +: { bottom: 10 }
            }
        }

        body := View {
            width: Fill,
            height: Fit
            flow: Right,
            padding: Inset{top: 0, bottom: 10, left: (1.5 * mod.widgets.RINX_GUTTER), right: (1.5 * mod.widgets.RINX_GUTTER)},

            profile := View {
                align: Align{x: 0.5, y: 0.0} // centered horizontally, top aligned
                width: 49.0,
                height: Fit,
                margin: Inset{top: 4.5, right: 10}
                flow: Down,
                avatar := Avatar {
                    width: 32,
                    height: 32,
                }
                timestamp := Timestamp {
                    margin: Inset{ top: 5.9 }
                }
                tsp_sign_indicator := TspSignIndicator { }
            }

            content := View {
                width: Fill,
                height: Fit
                flow: Down,
                padding: 0.0

                username_view := View {
                    flow: Right,
                    width: Fill,
                    height: Fit,
                    align: Align{y: 0.5} spacing: 5 padding: Inset{top: 8 bottom: 7}
                    username := Label {
                        width: Fit{max: FitBound.Rel{base: Base.Line, factor: 0.8}},
                        flow: Flow.Right { wrap: false },
                        padding: 0,
                        margin: 0,
                        max_lines: 1
                        text_overflow: Ellipsis
                        draw_text +: {
                            text_style: USERNAME_TEXT_STYLE {},
                            color: (USERNAME_TEXT_COLOR)
                        }
                        text: #(crate::i18n::tr("<Username not available>"))
                    }
                    agent_badge := mod.widgets.AgentBadge {}
                    agent_usage_toggle := mod.widgets.AgentUsage {width: Fit show_details: false}
                }

                message := HtmlOrPlaintext { width: Fill{max: mod.widgets.RINX_READING_WIDTH} selectable: true }
                mini_app_card := mod.widgets.MiniAppCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                forward_card := mod.widgets.ForwardCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_approval_card := mod.widgets.AgentApprovalCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_question_card := mod.widgets.AgentQuestionCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_question_card_1 := mod.widgets.AgentQuestionCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_question_card_2 := mod.widgets.AgentQuestionCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_run_card := mod.widgets.AgentRunCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_run_card_1 := mod.widgets.AgentRunCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_run_card_2 := mod.widgets.AgentRunCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                octos_action_card := mod.widgets.OctosActionCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                gitfab_stage_card := mod.widgets.GitfabStageCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                memory_proposal_card := mod.widgets.MemoryProposalCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                skill_proposal_card := mod.widgets.SkillProposalCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_reply := mod.widgets.AgentReply {width: Fill}
                agent_usage := mod.widgets.AgentUsage {width: Fill{max: mod.widgets.RINX_READING_WIDTH} show_toggle: false}
                link_preview_view := mod.widgets.LinkPreview {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                download_section := mod.widgets.MessageDownloadSection {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                edited_indicator := EditedIndicator {}
                delivery_status := View {
                    width: Fill,
                    height: Fit
                    flow: Right,
                    reaction_list := mod.widgets.ReactionList { }
                    avatar_row := mod.widgets.AvatarRow {}
                    send_status_indicator := mod.widgets.SendStatusIndicator {}
                }
                thread_root_summary := mod.widgets.ThreadRootSummary {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
            }
        }
    }

    let MobileMessageProfile = View {
        width: 40 height: Fit flow: Down spacing: 3
        avatar := MobileAvatar {width: 40 height: 40}
        tsp_sign_indicator := TspSignIndicator {}
    }
    let MobileMessageContent = View {
        width: 250 height: Fit flow: Down spacing: 4
        username_view := View {
            width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 4
            username := Label {
                width: Fit{max: FitBound.Rel{base: Base.Line, factor: 0.8}} max_lines: 1 text_overflow: Ellipsis padding: 0
                draw_text +: {color: mod.widgets.RINX_MUTED text_style: theme.font_regular {font_size: (9 * mod.widgets.RINX_TEXT_SCALE)}}
            }
            agent_badge := mod.widgets.AgentBadge {}
            agent_usage_toggle := mod.widgets.AgentUsage {width: Fit show_details: false}
        }
        bubble := RoundedView {
            width: Fill height: Fit flow: Down padding: 10
            draw_bg +: {color: mod.widgets.RINX_INCOMING border_radius: theme.corner_radius}
            message := HtmlOrPlaintext {
                selectable: true
                plaintext_view +: {pt_label +: {draw_text +: {color: mod.widgets.RINX_INK text_style: theme.font_regular {font_size: mod.widgets.MOBILE_MESSAGE_FONT_SIZE}}}}
                html_view +: {html +: {font_size: mod.widgets.MOBILE_MESSAGE_FONT_SIZE font_color: mod.widgets.RINX_INK}}
            }
            mini_app_card := mod.widgets.MiniAppCard {}
                forward_card := mod.widgets.ForwardCard {}
                agent_approval_card := mod.widgets.AgentApprovalCard {}
                agent_question_card := mod.widgets.AgentQuestionCard {}
                agent_question_card_1 := mod.widgets.AgentQuestionCard {}
                agent_question_card_2 := mod.widgets.AgentQuestionCard {}
                agent_run_card := mod.widgets.AgentRunCard {}
                agent_run_card_1 := mod.widgets.AgentRunCard {}
                agent_run_card_2 := mod.widgets.AgentRunCard {}
                octos_action_card := mod.widgets.OctosActionCard {}
                gitfab_stage_card := mod.widgets.GitfabStageCard {}
                memory_proposal_card := mod.widgets.MemoryProposalCard {}
                skill_proposal_card := mod.widgets.SkillProposalCard {}
                agent_reply := mod.widgets.AgentReply {}
                agent_usage := mod.widgets.AgentUsage {show_toggle: false}
            link_preview_view := mod.widgets.LinkPreview {font_size: mod.widgets.MOBILE_MESSAGE_FONT_SIZE}
            download_section := mod.widgets.MessageDownloadSection {}
            edited_indicator := EditedIndicator {}
        }
        mobile_reply_preview := mod.widgets.MobileRepliedToMessage {}
        View {
            width: Fill height: Fit flow: Right
            reaction_list := mod.widgets.ReactionList {}
            avatar_row := mod.widgets.AvatarRow {}
            send_status_indicator := mod.widgets.SendStatusIndicator {}
        }
        thread_root_summary := mod.widgets.ThreadRootSummary {}
    }
    mod.widgets.MobileMessage = mod.widgets.Message {
        mobile_bubble: true
        draw_bg +: {color: mod.widgets.RINX_PAGE mentions_bar_color: mod.widgets.RINX_PAGE mentions_bar_width: 0}
        body := View {
            width: Fill height: Fit flow: Right spacing: 10 padding: Inset{left: 12 right: 12 top: 8 bottom: 8}
            profile := MobileMessageProfile {}
            content := MobileMessageContent {}
            View {width: Fill height: 1}
        }
    }
    mod.widgets.MobileOwnMessage = mod.widgets.Message {
        mobile_bubble: true
        draw_bg +: {color: mod.widgets.RINX_PAGE mentions_bar_color: mod.widgets.RINX_PAGE mentions_bar_width: 0}
        body := View {
            width: Fill height: Fit flow: Right spacing: 10 padding: Inset{left: 12 right: 12 top: 8 bottom: 8}
            View {width: Fill height: 1}
            content := MobileMessageContent {
                align: Align{x: 1}
                username_view.visible: false
                bubble +: {draw_bg.color: mod.widgets.RINX_OUTGOING}
            }
            profile := MobileMessageProfile {}
        }
    }


    // In a desktop window your own messages sit on the right, your avatar at the edge, as on
    // a phone; everyone else's keep the reading layout on the left.
    let OwnMessageProfile = View {
        width: 49.0 height: Fit flow: Down
        align: Align{x: 0.5, y: 0.0}
        margin: Inset{top: 4.5}
        avatar := Avatar {width: 32, height: 32}
        timestamp := Timestamp {margin: Inset{top: 5.9}}
        tsp_sign_indicator := TspSignIndicator {}
    }
    mod.widgets.OwnMessage = mod.widgets.Message {
        mobile_bubble: true
        body := View {
            width: Fill height: Fit flow: Right spacing: 10
            padding: Inset{top: 0, bottom: 10, left: (1.5 * mod.widgets.RINX_GUTTER), right: (1.5 * mod.widgets.RINX_GUTTER)}
            View {width: Fill height: 1}
            content := MobileMessageContent {
                align: Align{x: 1}
                margin: Inset{top: 4.5}
                username_view.visible: false
                bubble +: {
                    draw_bg.color: mod.widgets.RINX_OUTGOING
                    message +: {
                        plaintext_view +: {pt_label +: {draw_text +: {text_style: theme.font_regular {font_size: mod.widgets.MESSAGE_FONT_SIZE}}}}
                        html_view +: {html +: {font_size: mod.widgets.MESSAGE_FONT_SIZE}}
                    }
                    link_preview_view +: {font_size: mod.widgets.MESSAGE_FONT_SIZE}
                }
            }
            profile := OwnMessageProfile {}
        }
    }

    mod.widgets.MobileMiniAppMessage = mod.widgets.MobileMessage {}
    mod.widgets.MobileOwnMiniAppMessage = mod.widgets.MobileOwnMessage {
        body.content.bubble.draw_bg.color: mod.widgets.RINX_SURFACE
    }
    mod.widgets.OwnMiniAppMessage = mod.widgets.OwnMessage {
        body.content.bubble.draw_bg.color: mod.widgets.RINX_SURFACE
    }
    mod.widgets.MiniAppMessage = mod.widgets.Message {}

    // Shared heap sizing objects for image thumbnails in chat timelines.
    // Mutated in place by `AppPreferences::on_thumbnail_max_height_changed`.
    mod.widgets.IMG_MSG_FIT = Fit{max: FitBound.Abs(112.0)}
    mod.widgets.IMG_MSG_WIDTH_FILL = Fill{max: 168.0}

    let MobileImageContent = View {
        width: 260 height: Fit flow: Down spacing: 4
        username_view := View {
            width: Fill height: Fit flow: Right
            username := Label {
                width: Fill max_lines: 1 text_overflow: Ellipsis padding: 0
                draw_text +: {color: mod.widgets.RINX_MUTED text_style: theme.font_regular {font_size: (9 * mod.widgets.RINX_TEXT_SCALE)}}
            }
            agent_badge := mod.widgets.AgentBadge {}
        }
        message := View {
            width: Fill height: Fit flow: Down
            caption_view := View {
                visible: false width: Fill height: Fit margin: Inset{bottom: 5}
                caption := HtmlOrPlaintext { selectable: true }
            }
            image := TextOrImage {
                image_view +: { image +: {
                    width: (mod.widgets.IMG_MSG_WIDTH_FILL)
                    height: (mod.widgets.IMG_MSG_FIT)
                } }
            }
        }
        download_section := mod.widgets.MessageDownloadSection {}
        edited_indicator := EditedIndicator {}
        mobile_reply_preview := mod.widgets.MobileRepliedToMessage {}
        View {
            width: Fill height: Fit flow: Right
            reaction_list := mod.widgets.ReactionList {}
            avatar_row := mod.widgets.AvatarRow {}
            send_status_indicator := mod.widgets.SendStatusIndicator {}
        }
        thread_root_summary := mod.widgets.ThreadRootSummary {}
    }
    mod.widgets.MobileImageMessage = mod.widgets.Message {
        mobile_media: true
        draw_bg +: {color: mod.widgets.RINX_PAGE mentions_bar_color: mod.widgets.RINX_PAGE mentions_bar_width: 0}
        body := View {
            width: Fill height: Fit flow: Right spacing: 10 padding: Inset{left: 12 right: 12 top: 8 bottom: 8}
            profile := MobileMessageProfile {}
            content := MobileImageContent {}
            View {width: Fill height: 1}
        }
    }
    mod.widgets.MobileOwnImageMessage = mod.widgets.Message {
        mobile_media: true
        draw_bg +: {color: mod.widgets.RINX_PAGE mentions_bar_color: mod.widgets.RINX_PAGE mentions_bar_width: 0}
        body := View {
            width: Fill height: Fit flow: Right spacing: 10 padding: Inset{left: 12 right: 12 top: 8 bottom: 8}
            View {width: Fill height: 1}
            content := MobileImageContent {
                align: Align{x: 1.0}
                username_view.visible: false
                message +: {
                    align: Align{x: 1.0}
                    image +: {
                        align: Align{x: 1.0}
                        image_view +: { align: Align{x: 1.0} }
                    }
                }
            }
            profile := MobileMessageProfile {}
        }
    }
    mod.widgets.OwnImageMessage = mod.widgets.Message {
        mobile_media: true
        body := View {
            width: Fill height: Fit flow: Right spacing: 10
            padding: Inset{top: 0, bottom: 10, left: (1.5 * mod.widgets.RINX_GUTTER), right: (1.5 * mod.widgets.RINX_GUTTER)}
            View {width: Fill height: 1}
            content := MobileImageContent {
                margin: Inset{top: 4.5}
                align: Align{x: 1.0}
                username_view.visible: false
                message +: {
                    align: Align{x: 1.0}
                    image +: {
                        align: Align{x: 1.0}
                        image_view +: { align: Align{x: 1.0} }
                    }
                }
            }
            profile := OwnMessageProfile {}
        }
    }

    // The view used for a condensed message that came right after another message
    // from the same sender, and thus doesn't need to display the sender's profile again.
    mod.widgets.CondensedMessage = mod.widgets.Message {
        padding: Inset{ top: 2.0, bottom: 2.0 }
        replied_to_message +: {
            preview_content +: {
                margin: Inset{ left: 58, bottom: 5.0 }
            }
        }
        body := View {
            width: Fill,
            height: Fit
            flow: Right,
            padding: Inset{ top: 0, bottom: 2.5, left: (1.5 * mod.widgets.RINX_GUTTER), right: (1.5 * mod.widgets.RINX_GUTTER) },
            profile := View {
                align: Align{x: 0.5, y: 0.0} // centered horizontally, top aligned
                width: 49.0,
                height: Fit,
                flow: Down,
                timestamp := Timestamp {
                    margin: Inset{top: 2.5}
                }
                tsp_sign_indicator := TspSignIndicator { }
            }
            content := View {
                width: Fill,
                height: Fit,
                flow: Down,
                padding: Inset{ left: 10.0 }

                username_view := View {
                    visible: false width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 5
                    username := Label {width: Fit{max: FitBound.Rel{base: Base.Line, factor: 0.8}} max_lines: 1 text_overflow: Ellipsis draw_text +: {text_style: USERNAME_TEXT_STYLE {} color: (USERNAME_TEXT_COLOR)}}
                    agent_usage_toggle := mod.widgets.AgentUsage {width: Fit show_details: false}
                }

                message := HtmlOrPlaintext { width: Fill{max: mod.widgets.RINX_READING_WIDTH} selectable: true }
                mini_app_card := mod.widgets.MiniAppCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                forward_card := mod.widgets.ForwardCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_approval_card := mod.widgets.AgentApprovalCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_question_card := mod.widgets.AgentQuestionCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_question_card_1 := mod.widgets.AgentQuestionCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_question_card_2 := mod.widgets.AgentQuestionCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_run_card := mod.widgets.AgentRunCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_run_card_1 := mod.widgets.AgentRunCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_run_card_2 := mod.widgets.AgentRunCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                octos_action_card := mod.widgets.OctosActionCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                gitfab_stage_card := mod.widgets.GitfabStageCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                memory_proposal_card := mod.widgets.MemoryProposalCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                skill_proposal_card := mod.widgets.SkillProposalCard {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                agent_reply := mod.widgets.AgentReply {width: Fill}
                agent_usage := mod.widgets.AgentUsage {width: Fill{max: mod.widgets.RINX_READING_WIDTH} show_toggle: false}
                link_preview_view := mod.widgets.LinkPreview {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                download_section := mod.widgets.MessageDownloadSection {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                edited_indicator := EditedIndicator {}
                delivery_status := View {
                    width: Fill,
                    height: Fit
                    flow: Right,
                    reaction_list := mod.widgets.ReactionList { }
                    avatar_row := mod.widgets.AvatarRow {}
                    send_status_indicator := mod.widgets.SendStatusIndicator {}
                }
                thread_root_summary := mod.widgets.ThreadRootSummary {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
            }
        }
    }

    // The view used for each static image-based message event in a room's timeline.
    // This excludes stickers and other animated GIFs, video clips, audio clips, etc.
    mod.widgets.ImageMessage = mod.widgets.Message {
        body +: {
            content +: {
                message := View {
                    width: Fill{max: mod.widgets.RINX_READING_WIDTH}, height: Fit,
                    flow: Down,
                    caption_view := View {
                        visible: false,
                        width: Fill, height: Fit,
                        margin: Inset{ bottom: 5.0 }
                        caption := HtmlOrPlaintext { selectable: true }
                    }
                    image := TextOrImage {
                        image_view +: { image +: {
                            width: (mod.widgets.IMG_MSG_WIDTH_FILL)
                            height: (mod.widgets.IMG_MSG_FIT)
                        } }
                    }
                }
                download_section := mod.widgets.MessageDownloadSection {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                edited_indicator := EditedIndicator {}
                delivery_status := View {
                    width: Fill,
                    height: Fit,
                    flow: Right,
                    reaction_list := mod.widgets.ReactionList { }
                    avatar_row := mod.widgets.AvatarRow {}
                    send_status_indicator := mod.widgets.SendStatusIndicator {}
                }
                thread_root_summary := mod.widgets.ThreadRootSummary {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
            }

        }
    }

    // The view used for a condensed image message that came right after another message
    // from the same sender, and thus doesn't need to display the sender's profile again.
    // This excludes stickers and other animated GIFs, video clips, audio clips, etc.
    mod.widgets.CondensedImageMessage = mod.widgets.CondensedMessage {
        body +: {
            content +: {
                message := View {
                    width: Fill{max: mod.widgets.RINX_READING_WIDTH}, height: Fit,
                    flow: Down,
                    caption_view := View {
                        visible: false,
                        width: Fill, height: Fit,
                        margin: Inset{ bottom: 5.0 }
                        caption := HtmlOrPlaintext { selectable: true }
                    }
                    image := TextOrImage {
                        image_view +: { image +: {
                            width: (mod.widgets.IMG_MSG_WIDTH_FILL)
                            height: (mod.widgets.IMG_MSG_FIT)
                        } }
                    }
                }
                download_section := mod.widgets.MessageDownloadSection {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
                edited_indicator := EditedIndicator {}
                delivery_status := View {
                    width: Fill,
                    height: Fit,
                    flow: Right,
                    reaction_list := mod.widgets.ReactionList { }
                    avatar_row := mod.widgets.AvatarRow {}
                    send_status_indicator := mod.widgets.SendStatusIndicator {}
                }
                thread_root_summary := mod.widgets.ThreadRootSummary {width: Fill{max: mod.widgets.RINX_READING_WIDTH}}
            }
        }
    }


    // The view used for each state event (non-messages) in a room's timeline.
    // The timestamp, profile picture, and text are all very small.
    mod.widgets.SmallStateEvent = View {
        width: Fill,
        height: Fit,
        flow: Down,
        margin: Inset{ top: 4.0, bottom: 4.0}
        padding: Inset{ top: 1.0, bottom: 1.0, right: 10.0 }
        spacing: 0.0
        cursor: MouseCursor.Default

        system_updates := RinxButton {visible: false width: Fill height: 36 margin: Inset{left: 12 right: 12}}

        body := View {
            width: Fill,
            height: Fit
            flow: Right,
            padding: Inset{ left: 7.0, top: 2.0, bottom: 2.0 }
            spacing: 5.0

            left_container := View {
                align: Align{x: 0.5, y: 0}
                width: 70.0,
                height: Fit

                timestamp := Timestamp {
                    margin: Inset{top: 3}
                }
            }

            avatar := Avatar {
                width: 19.,
                height: 19.,
                margin: 0

                text_view +: {
                    text +: {
                        draw_text +: {
                            text_style: TITLE_TEXT { font_size: (7.0 * mod.widgets.RINX_TEXT_SCALE) }
                        }
                    }
                }
            }

            // Show an invite button only for a `Knocked` room membership change.
            // All other small state events will not show this button.
            invite_user_button := RobrixPositiveIconButton {
                visible: false
                margin: Inset{ top: -1.5, left: 2, right: 2}
                padding: Inset{top: 4, bottom: 4, left: 9, right: 9}
                draw_bg +: {
                    border_size: 0.75
                }
                draw_icon.svg: (ICON_ADD_USER)
                draw_text.text_style: SMALL_STATE_TEXT_STYLE {}
                icon_walk: Walk{width: 15, height: Fit, margin: Inset{right: -4}}
                text: #(crate::i18n::tr("Invite to Room")) i18n_text: "Invite to Room"
            }

            content := Label {
                width: Fill,
                height: Fit
                flow: Flow.Right{wrap: true},
                margin: Inset{top: 2.5}
                padding: Inset{ top: 0.0, bottom: 0.0, left: 0.0, right: 0.0 }
                draw_text +: {
                    text_style: SMALL_STATE_TEXT_STYLE {},
                    color: (SMALL_STATE_TEXT_COLOR)
                }
                text: ""
            }

            avatar_row := mod.widgets.AvatarRow {}
        }
    }


    mod.widgets.MobileStateEvent = mod.widgets.SmallStateEvent {
        padding: Inset{left: 28 right: 28 top: 3 bottom: 3}
        body +: {
            padding: 0
            left_container.visible: false
            avatar.visible: false
            content +: {
                align: Align{x: 0.5 y: 0.5}
                margin: 0
                draw_text +: {color: mod.widgets.RINX_MUTED text_style: theme.font_regular {font_size: (9 * mod.widgets.RINX_TEXT_SCALE)}}
            }
        }
    }

    // The view used for each day divider in a room's timeline.
    // The date text is centered between two horizontal lines.
    mod.widgets.DateDivider = View {
        width: Fill,
        height: Fit,
        margin: Inset{top: 7.0, bottom: 7.0}
        flow: Right,
        padding: Inset{left: 7.0, right: 7.0},
        spacing: 0.0,
        align: Align{x: 0.5, y: 0.5} // center horizontally and vertically

        left_line := LineH { }

        date := Label {
            padding: Inset{left: 7.0, right: 7.0}
            draw_text +: {
                text_style: TEXT_SUB {},
                color: (COLOR_DIVIDER_DARK)
            }
            text: #(crate::i18n::tr("<date>"))
        }

        right_line := LineH { }
    }

    // The view used for the divider indicating where the user's last-viewed message is.
    // This is implemented as a DateDivider with a different color and a fixed text label.
    mod.widgets.ReadMarker = mod.widgets.DateDivider {
        left_line := LineH {
            draw_bg.color: (mod.widgets.COLOR_READ_MARKER)
        }

        date := Label {
            draw_text.color: (mod.widgets.COLOR_READ_MARKER)
            text: #(crate::i18n::tr("New Messages")) i18n_text: "New Messages"
        }

        right_line := LineH {
            draw_bg.color: (mod.widgets.COLOR_READ_MARKER)
        }
    }

    mod.widgets.MobileDateDivider = mod.widgets.DateDivider {
        left_line.visible: false right_line.visible: false
        padding: 6
        date +: {draw_text +: {color: mod.widgets.RINX_MUTED text_style: theme.font_regular {font_size: (9 * mod.widgets.RINX_TEXT_SCALE)}}}
    }
    mod.widgets.MobileReadMarker = mod.widgets.MobileDateDivider {date.text: #(crate::i18n::tr("New Messages")) date.i18n_text: "New Messages"}


    // The top space is used to display a loading message while the room is being paginated.
    mod.widgets.TopSpace = SolidView {
        visible: false,
        width: Fill,
        height: Fit,
        align: Align{x: 0.5, y: 0}
        flow: Right,
        show_bg: true,
        draw_bg.color: (RBX_HIGHLIGHT_NEW), // mostly opaque light green

        label := Label {
            width: Fill,
            height: Fit,
            align: Align{x: 0.5, y: 0.5},
            flow: Flow.Right { wrap: true },
            padding: Inset{ top: 10.0, bottom: 7.0, left: 15.0, right: 15.0 }
            draw_text +: {
                text_style: MESSAGE_TEXT_STYLE { font_size: (10 * mod.widgets.RINX_TEXT_SCALE) },
                color: (TIMESTAMP_TEXT_COLOR)
            }
            text: #(crate::i18n::tr("Loading earlier messages...")) i18n_text: "Loading earlier messages..."
        }
    }

    mod.widgets.Timeline = #(ChatTimeline::register_widget(vm)) {
        width: Fill,
        height: Fill,
        align: Align{x: 0.5, y: 0.0} // center horizontally, align to top vertically
        flow: Overlay,
        new_batch: true

        list := PortalList {
            scroll_bar: mod.widgets.ChatScrollBar {}
            height: Fill,
            width: Fill
            flow: Down

            auto_tail: true, // set to `true` to lock the view to the last item.
            // only bounce at the end, not the start because that triggers back pagination.
            bounce_at_start: false,
            bounce_at_end: true,
            // The room samples the final scroll position after layout.
            emit_scroll_actions: false,
            // Prefetch older history shortly before the user actually hits the top.
            reached_start_margin: 2,
            // A message row is expensive to build (its cards, its text). The rows near the
            // view stay alive, so reading back and forth does not build each one again.
            keep_invisible_rows: 30,
            // TODO: enable `reuse_items: true` once Makepad's Html/TextFlow widget
            //   properly resets all internal state during `script_apply(Reload)`.
            //   Currently, stale TextFlow layout state (particularly related to
            //   list items) leaks through when a widget is recycled, causing
            //   excessive whitespace in HTML messages with `<ul>`/`<ol>` lists.

            // Below, we must place all of the possible templates (views) that can be used in the portal list.
            MobileMessage := mod.widgets.MobileMessage {}
            MobileOwnMessage := mod.widgets.MobileOwnMessage {}
            MobileMiniAppMessage := mod.widgets.MobileMiniAppMessage {}
            MobileOwnMiniAppMessage := mod.widgets.MobileOwnMiniAppMessage {}
            MiniAppMessage := mod.widgets.MiniAppMessage {}
            MobileImageMessage := mod.widgets.MobileImageMessage {}
            MobileOwnImageMessage := mod.widgets.MobileOwnImageMessage {}
            OwnMessage := mod.widgets.OwnMessage {}
            OwnMiniAppMessage := mod.widgets.OwnMiniAppMessage {}
            OwnImageMessage := mod.widgets.OwnImageMessage {}
            Message := mod.widgets.Message {}
            CondensedMessage := mod.widgets.CondensedMessage {}
            ImageMessage := mod.widgets.ImageMessage {}
            CondensedImageMessage := mod.widgets.CondensedImageMessage {}
            SmallStateEvent := mod.widgets.SmallStateEvent {}
            MobileStateEvent := mod.widgets.MobileStateEvent {}
            Empty := mod.widgets.Empty {}
            DateDivider := mod.widgets.DateDivider {}
            ReadMarker := mod.widgets.ReadMarker {}
            MobileDateDivider := mod.widgets.MobileDateDivider {}
            MobileReadMarker := mod.widgets.MobileReadMarker {}
        }

        // A jump to bottom button (with an unread message badge) that is shown
        // when the timeline is not at the bottom.
        jump_to_bottom_button := JumpToBottomButton { }
    }


    mod.widgets.RoomScreen = #(RoomScreen::register_widget(vm)) {
        width: Fill, height: Fill,
        cursor: MouseCursor.Default,
        flow: Down,
        spacing: 0.0

        // A WeChat-style title bar naming the open chat. Only the desktop dock's
        // single-pane template enables it, where no tab bar shows the room name.
        desktop_chat_header := SolidView {
            visible: false
            width: Fill, height: 52
            flow: Down
            show_bg: true
            draw_bg.color: (COLOR_PRIMARY)

            View {
                width: Fill, height: Fill
                flow: Right
                padding: Inset{left: 20, right: 8}
                align: Align{y: 0.5}
                desktop_thread_back := NavigationBarButton {
                    tooltip_below: true
                    visible: false width: 32 height: 32 padding: 8
                    tooltip_text: #(crate::i18n::tr("Back to Room"))
                    icon := Icon {icon_walk: Walk{width: 16 height: 16} draw_icon +: {svg: ICON_ARROW_BACK color: mod.widgets.RINX_INK}}
                }
                desktop_chat_title := Label {
                    width: Fill, height: Fit
                    flow: Flow.Right{wrap: false}
                    draw_text +: {
                        color: mod.widgets.RINX_INK
                        text_style: theme.font_bold {font_size: (13 * mod.widgets.RINX_TEXT_SCALE)}
                    }
                    text: ""
                }
                // Hidden unless HAGENCY_CALL_URL names an Element Call app.
                desktop_call_button := NavigationBarButton {
                    tooltip_below: true
                    visible: false width: 36 height: 36 padding: 8
                    tooltip_text: #(crate::i18n::tr("Start a voice or video call"))
                    Icon {icon_walk: Walk{width: 20 height: 20} draw_icon +: {svg: crate_resource("self://resources/icons/video_call.svg") color: mod.widgets.RINX_INK}}
                }
                desktop_history_search := NavigationBarButton {
                    tooltip_below: true
                    width: 36 height: 36 padding: 8
                    tooltip_text: #(crate::i18n::tr("Search Chat History"))
                    Icon {icon_walk: Walk{width: 20 height: 20} draw_icon +: {svg: ICON_SEARCH color: mod.widgets.RINX_INK}}
                }
                desktop_history_media := NavigationBarButton {
                    tooltip_below: true
                    width: 36 height: 36 padding: 8
                    tooltip_text: #(crate::i18n::tr("Shared Attachments"))
                    Icon {icon_walk: Walk{width: 20 height: 20} draw_icon +: {svg: ICON_ADD_ATTACHMENT color: mod.widgets.RINX_INK}}
                }
                desktop_chat_info_button := RinxRoomInfoToggleButton {}
            }
            LineH { draw_bg.color: #x00000014 }
        }

        // Persistent widgets drawn as the final timeline row, not header children.
        // Keeping them outside recycled list templates preserves pending approvals.
        agent_status: View {
            width: Fill height: Fit flow: Down
            padding: Inset{left: 24 right: 24 top: 8 bottom: 16}
            View {
                width: Fill{max: mod.widgets.RINX_READING_WIDTH} height: Fit flow: Down spacing: 8
                agent_runtime_notice := mod.widgets.AgentRuntimeNotice {}
                shared_permission_notice := mod.widgets.SharedPermissionNotice {}
            }
        }

        actions_board := mod.widgets.ActionRoomBoard {}

        room_screen_wrapper := View {width: Fill height: Fill flow: Overlay
            room_columns := View {width: Fill height: Fill flow: Right
                chat_center := SolidView {width: Fill height: Fill flow: Overlay draw_bg.color: (COLOR_PRIMARY_DARKER)
            restore_status_view := RestoreStatusView {}

            // This used to be a KeyboardView wrapper, but now the on-screen keyboard shift
            // is handled by the top-level Window.
            timeline_and_input_bar := View {
                width: Fill, height: Fill,
                flow: Down,

                // First, display the timeline of all messages/events.
                timeline := mod.widgets.Timeline { }

                // Below that, display a typing notice when other users in the room are typing.
                typing_notice := TypingNotice { }
                identity_reset_banner := IdentityResetBanner { }

                // Below that, warn about a failed message that is holding up this room's send queue.
                failed_send_banner := FailedSendBanner { }

                room_input_bar := RoomInputBar { }
            }

            // Note: here, we're within a View that has an Overlay flow,
            // so the order that we define the below views determines which one is on top.

            // The top space should be displayed as an overlay at the top of the timeline.
            top_space := mod.widgets.TopSpace { }

            // The room's history on a desktop: over the room's own timeline and input bar,
            // so that the room list on one side and the room's information on the other
            // stay in view. Its cursor keeps presses off the timeline. A member's profile
            // and the panes after it lie on top of it.
            history_overlay := View {visible: false width: Fill height: Fill cursor: MouseCursor.Default
                history_panel := RoomHistoryPanel {padding: Inset{top: 0 bottom: 0}}
            }

            // The user profile sliding pane should be displayed on top of other "static" subviews
            // (on top of all other views that are always visible).
            user_profile_sliding_pane := mod.widgets.UserProfileSlidingPane { }

            // The loading pane appears while the user is waiting for something in the room screen
            // to finish loading, e.g., when loading an older replied-to message.
            loading_pane := LoadingPane { }

            // The popup menu for uploading/sending other content to this room,
            // which is controlled by actions from the RoomInputBar.
            room_input_popup_menu := RoomInputPopupMenu { }



            /*
             * TODO: add the action bar back in as a series of floating buttons.
             *
            message_action_bar_popup := PopupNotification {
                align: Align{x: 0.0, y: 0.0}
                content: {
                    height: Fit,
                    width: Fit,
                    show_bg: false,
                    align: Align{
                        x: 0.5,
                        y: 0.5
                    }

                    message_action_bar := MessageActionBar {}
                }
            }
            */
                }
                desktop_chat_info_panel := SolidView {visible: false width: 280 height: Fill flow: Right draw_bg.color: mod.widgets.RINX_BORDER
                    View {width: 1 height: Fill}
                    desktop_chat_info_card := View {width: Fill height: Fill desktop_chat_info := MobileChatInfo {history_in_room: true summary.summary_details.visible: false}}
                }
            }
            compact_chat_info_panel := View {visible: false width: Fill height: Fill flow: Right align: Align{x: 1.0}
                compact_chat_info_card := SolidView {width: 280 height: Fill draw_bg.color: mod.widgets.RINX_SURFACE
                    compact_chat_info := MobileChatInfo {history_in_room: true summary.summary_details.visible: false}
                }
            }
        }
    }
}

/// A mouse press captured by a message belongs to selection (or its link), while
/// touch gestures must still be allowed to pan the timeline over child widgets.
#[derive(Script, ScriptHook, Widget)]
pub struct ChatTimeline {
    #[source] source: ScriptObjectRef,
    #[deref] view: View,
}

impl Widget for ChatTimeline {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let capture_overload = match event {
            Event::MouseDown(_) => Some(false),
            Event::TouchUpdate(update) if update.touches.iter().any(|t| t.state == TouchState::Start) => Some(true),
            _ => None,
        };
        if let Some(capture_overload) = capture_overload {
            let mut list = self.view.portal_list(cx, ids!(list));
            let at_end = list.is_at_end();
            script_apply_eval!(cx, list, { capture_overload: #(capture_overload) });
            // Applying PortalList properties re-arms auto-tail; a press while
            // reading older messages must keep the viewport at that position.
            list.set_tail_range(at_end);
        }
        self.view.handle_event(cx, event, scope);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }
}

/// Tracks when the user has seen a timeline event, for sending read receipts.
///
/// A short timer starts upon direct user interaction with the timeline.
/// When the timer fires, receipts are sent for the visible events,
/// unless the user was scrolling up towards earlier/older messages.
#[derive(Default)]
struct ReadReceiptState {
    timer: Timer,
    /// Whether the pending timer came from direct user input (`true`)
    /// or programmatic movement (`false`).
    from_user_input: bool,
    /// What made an automatic (non-user) pending timer start, if it did.
    /// Programmatic movement alone never sends receipts; only these triggers do.
    automatic: Option<AutoReadTrigger>,
    /// Decides when the visible messages count as read without direct interaction.
    auto: AutoReadState,
    /// The timeline's `user_scroll_travel` when the timer was started.
    user_scroll_travel_at_timer_start: f64,
    /// The timeline's `user_scroll_travel` when we last sampled it.
    last_user_scroll_travel: f64,
    last_drawn_position: (usize, f64),
}

impl ReadReceiptState {
    /// Starts the read receipt timer for a direct user interaction.
    ///
    /// If a timer was already running, it gets restarted because that means
    /// the scrolling action has continued.
    fn start_timer(&mut self, cx: &mut Cx, portal_list: &PortalListRef) {
        let was_already_pending = !self.timer.is_empty() && self.from_user_input;
        cx.stop_timer(self.timer);
        self.timer = cx.start_timeout(READ_RECEIPT_SEND_DELAY);
        self.from_user_input = true;
        self.automatic = None;
        if !was_already_pending {
            self.user_scroll_travel_at_timer_start = portal_list.user_scroll_travel();
        }
    }

    /// Starts the read receipt timer for an automatic trigger, see [`AutoReadState`].
    ///
    /// A pending user interaction keeps its own send and scroll travel baseline;
    /// its timer only restarts, as a timer this widget missed would otherwise stay pending.
    fn start_auto_timer(&mut self, cx: &mut Cx, portal_list: &PortalListRef, trigger: AutoReadTrigger) {
        cx.stop_timer(self.timer);
        self.timer = cx.start_timeout(READ_RECEIPT_SEND_DELAY);
        if self.from_user_input {
            return;
        }
        if self.automatic.is_none() {
            self.user_scroll_travel_at_timer_start = portal_list.user_scroll_travel();
        }
        self.automatic = Some(self.automatic.unwrap_or_default().merge(trigger));
    }

    /// Whether a read receipt send is waiting for its timer.
    fn has_pending_send(&self) -> bool {
        !self.timer.is_empty() && (self.from_user_input || self.automatic.is_some())
    }

    /// Cancels any pending read receipt send.
    fn cancel_timer(&mut self, cx: &mut Cx) {
        cx.stop_timer(self.timer);
        self.clear();
    }

    /// Forgets a pending read receipt send, but doesn't stop the timer.
    fn clear(&mut self) {
        self.timer = Timer::empty();
        self.from_user_input = false;
        self.automatic = None;
    }

    /// Reacts to the timeline having scrolled, based on whether the user
    /// caused the movement and in which direction.
    fn handle_scroll(&mut self, cx: &mut Cx, portal_list: &PortalListRef) {
        let user_travel = portal_list.user_scroll_travel();
        let position = (portal_list.first_id(), portal_list.scroll_position());
        if position == self.last_drawn_position && user_travel == self.last_user_scroll_travel {
            return;
        }
        self.last_drawn_position = position;
        let did_scroll_up = user_travel > self.last_user_scroll_travel;
        let did_scroll_down = user_travel < self.last_user_scroll_travel;
        self.last_user_scroll_travel = user_travel;
        if did_scroll_up {
            // Scrolling up to earlier messages doesn't mean the user read them!
            // they might've just been scrolling up to find an old message quickly.
            self.cancel_timer(cx);
            self.auto.on_history_view();
        }
        else if did_scroll_down {
            self.start_timer(cx, portal_list);
            self.auto.on_user_returned();
        }
        // If this movement wasn't from a user interaction, restart the timer
        // unless we're at the bottom of a room where new messages are being appended.
        else if !self.timer.is_empty() && !portal_list.is_at_end() {
            cx.stop_timer(self.timer);
            self.timer = cx.start_timeout(READ_RECEIPT_SEND_DELAY);
        }
    }

    /// If this is a timer event, clears the pending send and returns whether
    /// read receipts should actually be sent for the currently-visible events.
    ///
    /// An automatic send is returned as such, so the caller can check that
    /// the conditions for it still hold.
    fn should_send_on_timer_event(&mut self, event: &Event, portal_list: &PortalListRef) -> Option<ReceiptSendReason> {
        self.timer.is_event(event)?;
        let reason = if self.from_user_input {
            Some(ReceiptSendReason::UserInput)
        } else {
            self.automatic.map(ReceiptSendReason::Automatic)
        };
        let did_scroll_up = portal_list.user_scroll_travel() > self.user_scroll_travel_at_timer_start;
        self.clear();
        reason.filter(|_| !did_scroll_up)
    }

    /// Reads the last user scroll travel when a new timeline is first shown.
    fn on_timeline_shown(&mut self, portal_list: &PortalListRef) {
        self.last_user_scroll_travel = portal_list.user_scroll_travel();
        self.last_drawn_position = (portal_list.first_id(), portal_list.scroll_position());
        self.auto.on_shown();
    }
}

/// Why a read receipt timer fired with receipts to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReceiptSendReason {
    UserInput,
    Automatic(AutoReadTrigger),
}

/// What asks for the visible messages to be marked as read without a direct interaction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum AutoReadTrigger {
    #[default]
    None,
    /// New messages arrived; they count as read only while the view is at the bottom.
    NewItems,
    /// The timeline was opened; whatever it shows first counts as read.
    Opened,
}

impl AutoReadTrigger {
    /// Combines two pending triggers, keeping the less restrictive one.
    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Opened, _) | (_, Self::Opened) => Self::Opened,
            (Self::NewItems, _) | (_, Self::NewItems) => Self::NewItems,
            _ => Self::None,
        }
    }
}

/// What the timeline looks like at the moment an automatic read receipt is considered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct AutoReadView {
    /// The user only marks rooms as read by hand.
    manual: bool,
    /// Something covers the messages or moves them: a pane, menu or modal,
    /// a jump or search through history, or the room isn't the selected one.
    blocked: bool,
    /// This timeline's own items have been laid out and at least one is visible.
    has_visible_items: bool,
    /// The newest message is in view.
    at_end: bool,
}

/// Marks a timeline as read when the user is plainly looking at it: when it opens
/// and when new messages arrive at its bottom, but only while the window has focus.
///
/// Every decision is made after a draw of this timeline, so a receipt never
/// relies on another room's layout or on a timeline that isn't loaded yet.
struct AutoReadState {
    /// Whether the window showing this timeline has focus.
    window_focused: bool,
    /// The pending automatic trigger, kept until a draw can act on it.
    trigger: AutoReadTrigger,
    /// The user (or a jump) moved to earlier messages; this suppresses automatic
    /// receipts until the user scrolls back down or clicks the messages.
    viewing_history: bool,
    /// The last draw showed this timeline's items, unobstructed, in a focused window,
    /// and no messages have arrived since. Only then may hiding it send receipts.
    seen_at_last_draw: bool,
}

impl Default for AutoReadState {
    fn default() -> Self {
        // Focus events only arrive on a change, so assume focus until told otherwise.
        Self { window_focused: true, trigger: AutoReadTrigger::None, viewing_history: false, seen_at_last_draw: false }
    }
}

impl AutoReadState {
    /// The timeline was shown (opened, or switched to).
    fn on_shown(&mut self) {
        self.trigger = AutoReadTrigger::Opened;
        self.viewing_history = false;
        self.seen_at_last_draw = false;
    }

    /// The timeline was hidden; nothing carries over to the next one.
    fn on_hidden(&mut self) {
        self.trigger = AutoReadTrigger::None;
        self.viewing_history = false;
        self.seen_at_last_draw = false;
    }

    /// New messages were appended to the timeline.
    fn on_new_items(&mut self) {
        self.trigger = self.trigger.merge(AutoReadTrigger::NewItems);
        self.seen_at_last_draw = false;
    }

    /// The user scrolled up, or the view jumped to an earlier message.
    fn on_history_view(&mut self) {
        self.viewing_history = true;
    }

    /// The user scrolled down or clicked the messages.
    fn on_user_returned(&mut self) {
        self.viewing_history = false;
    }

    /// Updates the window focus from `event`; returns `true` if focus came back
    /// while an automatic receipt is still waiting, so the caller should redraw.
    fn on_window_event(&mut self, event: &Event, own_window: Option<WindowId>) -> bool {
        let was_focused = self.window_focused;
        self.window_focused = window_focus_after(event, own_window, was_focused);
        !was_focused && self.window_focused && self.trigger != AutoReadTrigger::None
    }

    /// Whether an automatic receipt may be sent now, given the view.
    fn may_send(&self, view: AutoReadView) -> bool {
        !view.manual && self.window_focused && !view.blocked && !self.viewing_history
    }

    /// Considers the pending trigger after a draw of this timeline.
    /// Returns the trigger to schedule a receipt for, consuming it.
    fn on_drawn(&mut self, view: AutoReadView) -> Option<AutoReadTrigger> {
        self.seen_at_last_draw = view.has_visible_items && self.may_send(view);
        if view.manual {
            self.trigger = AutoReadTrigger::None;
            return None;
        }
        let trigger = self.trigger;
        let ready = match trigger {
            AutoReadTrigger::None => false,
            AutoReadTrigger::NewItems => view.at_end,
            AutoReadTrigger::Opened => true,
        };
        if !ready || !view.has_visible_items || !self.may_send(view) {
            return None;
        }
        self.trigger = AutoReadTrigger::None;
        Some(trigger)
    }

    /// A timer for an automatic receipt fired but the receipt couldn't be sent;
    /// keep its trigger for the next draw.
    fn on_auto_send_deferred(&mut self, trigger: AutoReadTrigger) {
        self.trigger = self.trigger.merge(trigger);
    }

    /// Whether to send the receipts for the visible messages right before
    /// this timeline is hidden, so a quick switch doesn't lose them:
    /// a send was still waiting for its timer, or the user was looking at the bottom.
    fn should_flush_on_hide(&self, view: AutoReadView, send_pending: bool) -> bool {
        self.seen_at_last_draw
            && view.has_visible_items
            && self.may_send(view)
            && (send_pending || view.at_end)
    }
}

/// Whether the room `room_id` is the one in view, given the app's selection and layout.
///
/// On desktop, another top-level tab (Contacts, Moments, Settings, ...) covers the chat
/// pane, so Home or a Space must be selected too. On mobile, a room opened from any tab
/// is pushed onto the navigation stack without changing the selected tab, and going
/// back changes the selected room, so the selected room alone tells.
fn room_in_view(app: &crate::app::AppState, room_id: Option<&OwnedRoomId>, desktop: bool) -> bool {
    use crate::home::navigation_tab_bar::SelectedTab;
    app.selected_room.as_ref().is_some_and(|r| Some(r.room_id()) == room_id)
        && (!desktop || matches!(app.selected_tab, SelectedTab::Home | SelectedTab::Space { .. }))
}

/// Returns whether the window showing a timeline has focus after `event`.
///
/// `own_window` is that window, if known yet; until then, any window counts.
fn window_focus_after(event: &Event, own_window: Option<WindowId>, focused: bool) -> bool {
    let is_own = |id: &WindowId| own_window.is_none_or(|own| own == *id);
    match event {
        Event::WindowGotFocus(id) => is_own(id),
        Event::WindowLostFocus(id) if is_own(id) => false,
        Event::Foreground => true,
        Event::Background => false,
        _ => focused,
    }
}


/// Returns the user's display name in the given room, falling back to their user ID.
fn display_name_or_user_id(cx: &mut Cx, room_id: &OwnedRoomId, user_id: OwnedUserId) -> String {
    user_profile_cache::get_user_display_name_for_room(cx, user_id.clone(), Some(room_id), false)
        .into_option()
        .unwrap_or_else(|| user_id.to_string())
}

/// Searches backwards from `max_idx` through at most `limit` items
/// for the item with the given event ID.
pub(crate) fn index_of_event(
    items: &Vector<Arc<TimelineItem>>,
    event_id: &EventId,
    max_idx: usize,
    limit: usize,
) -> Option<usize> {
    items
        .focus()
        .narrow(..max_idx)
        .into_iter()
        .rev()
        .take(limit)
        .position(|i| i.as_event()
            .and_then(|e| e.event_id())
            .is_some_and(|ev_id| ev_id == event_id)
        )
        .map(|position| max_idx.saturating_sub(position).saturating_sub(1))
}

/// The main widget that displays a single Matrix room.
#[derive(Script, Widget)]
pub struct RoomScreen {
    #[find] #[deref] view: View,
    #[find] #[live] agent_status: WidgetRef,
    #[rust] agent_status_drawn: bool,

    /// The name and ID of the currently-shown room, if any.
    #[rust] room_name_id: Option<RoomNameId>,
    #[rust] chat_info_requested: bool,
    #[rust] chat_info_inline: bool,
    /// The open or closed look last given to the room information toggle's icon; `None` until
    /// the first layout and after the widget tree is applied again. Patching the icon on every
    /// draw asks for another draw every time, so the window would never go idle.
    #[rust] chat_info_icon_open: Option<bool>,
    /// The timeline currently displayed by this RoomScreen, if any.
    #[rust] timeline_kind: Option<TimelineKind>,
    #[rust] timeline_epoch: u64,
    /// The persistent UI-relevant states for the room that this widget is currently displaying.
    #[rust] tl_state: Option<TimelineUiState>,
    /// The set of pinned events in this room.
    #[rust] pinned_events: Vec<OwnedEventId>,
    /// Whether this room has been successfully loaded (received from the homeserver).
    #[rust] is_loaded: bool,
    #[rust] restore: restore::RoomRestore,
    /// A flag to set key focus for the text input after it has been drawn.
    #[rust] focus_input_bar_on_show: bool,
    /// After a reply preview collapses, redraw until the list is fills the viewport.
    #[rust] relayout_redraws_left: u8,
    #[rust] relayout_last_first_id: usize,
    #[rust] relayout_last_scroll: f64,
    #[rust] cached_refs: Option<RoomScreenWidgetRefs>,
    /// Decides when to send read receipts; see [`ReadReceiptState`].
    #[rust] read_receipt_state: ReadReceiptState,
    /// The user whose read receipt we're currently waiting to jump to, if any.
    /// This lets us ignore a response that arrives after the user gave up on it.
    #[rust] pending_read_receipt_jump: Option<OwnedUserId>,
    #[rust] pending_history_jump: Option<OwnedEventId>,
    #[rust] matrix_link_ticket: Option<crate::matrix_links::Ticket>,
    #[rust] history_jump_started: bool,
    /// Fires when a background search for a jumped-to event has gone quiet.
    #[rust] jump_search_timer: Timer,
}

/// Cached references to RoomScreen child widgets used in every event handler.
#[derive(Clone)]
struct RoomScreenWidgetRefs {
    portal_list: PortalListRef,
    user_profile_sliding_pane: UserProfileSlidingPaneRef,
    loading_pane: LoadingPaneRef,
    room_input_popup_menu: RoomInputPopupMenuRef,
    jump_to_bottom_button: JumpToBottomButtonRef,
}

impl Drop for RoomScreen {
    fn drop(&mut self) {
        // This ensures that the `TimelineUiState` instance owned by this room is *always* returned
        // back to the timeline state store, which ensures that its UI state(s) are not lost
        // and that other RoomScreen instances can show this room in the future.
        // RoomScreen will be dropped whenever its widget instance is destroyed, e.g.,
        // when a Tab is closed or the app is resized to a different AdaptiveView layout.
        self.hide_timeline();
    }
}

impl ScriptHook for RoomScreen {
    fn on_after_apply(&mut self, _: &mut ScriptVm, _: &Apply, _: &mut Scope, _: ScriptValue) {
        // An apply (first build, theme change) puts the information toggle's icon back to its
        // declared look; the next layout gives it the current one again.
        self.chat_info_icon_open = None;
    }

    fn on_after_reload(&mut self, vm: &mut ScriptVm) {
        // A script reload changes the RoomScreen's children; invalidate the ones we cached.
        self.cached_refs = None;
        self.chat_info_icon_open = None;
        vm.with_cx_mut(|cx| {
            if let Some(tl_state) = &mut self.tl_state.as_mut() {
                // Clear the timeline's drawn items caches and redraw it.
                tl_state.content_drawn_since_last_update.clear();
                tl_state.profile_drawn_since_last_update.clear();
                // The reapply also resets the RoomInputBar, so we need to re-update its state.
                let room_input_bar = self.view.room_input_bar(cx, ids!(room_input_bar));
                room_input_bar.update_room_state(
                    cx,
                    tl_state.kind.room_id(),
                    tl_state.tombstone_info.as_ref(),
                    tl_state.user_power,
                );
                // Restore the send button's flag, colors, and encryption state too.
                room_input_bar.update_encryption_state(cx, tl_state.is_encrypted);
                self.view.redraw(cx);
            }
        });
    }
}

impl Widget for RoomScreen {
    // Handle events and actions for the RoomScreen widget and its inner Timeline view.
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        if matches!(event, Event::WindowGotFocus(_) | Event::WindowLostFocus(_) | Event::Foreground | Event::Background) {
            let own_window = self.cached_refs.as_ref().and_then(|refs| cx.get_window_id_of(&refs.portal_list.area()));
            // Focus came back to a timeline with messages it has yet to mark as read.
            if self.read_receipt_state.auto.on_window_event(event, own_window) {
                self.redraw(cx);
            }
        }
        // Skip event handling if this RoomScreen is uninitialized (a background dock tab after dock restore).
        if self.tl_state.is_none() && self.room_name_id.is_none() {
            return;
        }
        if self.matrix_link_ticket.as_ref().is_some_and(|ticket| !ticket.is_current()) {
            self.matrix_link_ticket = None;
            self.pending_history_jump = None;
            self.history_jump_started = false;
            self.loading_pane(cx, ids!(loading_pane)).hide(cx);
        }
        if self.handle_room_restore(cx, event, _scope) {
            return;
        }
        let had_agent_status = self.has_agent_status(cx);
        let notice=self.agent_status.agent_runtime_notice(cx,ids!(agent_runtime_notice));
        if let Some(app)=_scope.data.get::<crate::app::AppState>() {
            let selected=app.selected_room.as_ref().is_some_and(|r|Some(r.room_id())==self.room_name_id.as_ref().map(|r|r.room_id()))
                && matches!(app.selected_tab,crate::home::navigation_tab_bar::SelectedTab::Home | crate::home::navigation_tab_bar::SelectedTab::Space {..});
            notice.set_active(cx,selected);
            self.agent_status.shared_permission_notice(cx,ids!(shared_permission_notice)).set_active(cx,selected);
            if !selected {self.agent_status_drawn = false;}
        }
        // Continue polling while scrolled into history, but do not let stale
        // off-screen hit areas receive input. MouseUp still releases capture.
        if self.agent_status_drawn || !event.requires_visibility() {
            notice.handle_event(cx,event,&mut Scope::empty());
            self.agent_status.shared_permission_notice(cx,ids!(shared_permission_notice)).handle_event(cx,event,&mut Scope::empty());
        }
        if had_agent_status != self.has_agent_status(cx) {
            self.view.redraw(cx);
        }
        let board = self.view.action_room_board(cx, ids!(actions_board));
        if let Event::Actions(actions) = event {
            for action in actions {
                if let Some(crate::miniapps::MiniAppsAction::OpenActionsRoom(target)) = action.downcast_ref()
                    && crate::sliding_sync::current_user_id().as_ref() == Some(&target.account)
                    && matches!(&self.timeline_kind, Some(TimelineKind::MainRoom { room_id }) if room_id == &target.room_id) {
                    board.select(cx, Some(target.room_id.clone()));
                }
            }
        }
        board.handle_event(cx, event, &mut Scope::empty());
        if let Event::Actions(actions) = event
            && self.view.navigation_bar_button(cx, ids!(desktop_thread_back)).clicked(actions)
            && matches!(self.timeline_kind, Some(TimelineKind::Thread {..}))
            && let Some(room_name_id) = self.room_name_id.clone() {
            cx.widget_action(self.widget_uid(), RoomsListAction::Selected(SelectedRoom::JoinedRoom {room_name_id}));
            return;
        }
        if let Event::Actions(actions) = event
            && self.view.navigation_bar_button(cx, ids!(desktop_chat_info_button)).clicked(actions) {
            board.show_history(cx);
        }
        self.view.view(cx, ids!(room_screen_wrapper)).set_visible(cx, !board.active());
        if board.active() {
            // Room information remains reachable while the board owns the body.
            self.view.view(cx, ids!(desktop_chat_header)).handle_event(cx, event, &mut Scope::empty());
            return;
        }
        self.handle_desktop_chat_info(cx, event);

        let room_screen_widget_uid = self.widget_uid();
        let RoomScreenWidgetRefs {
            portal_list,
            user_profile_sliding_pane,
            loading_pane,
            room_input_popup_menu,
            jump_to_bottom_button,
        } = self.cached_widget_refs(cx);

        let is_pane_shown = loading_pane.is_currently_shown(cx)
            || user_profile_sliding_pane.is_currently_shown(cx);
        let is_popup_menu_open = room_input_popup_menu.is_open();

        // Only direct interaction with the timeline itself can send a read receipt;
        // the direction of any scrolling gets checked later via `user_scroll_travel()`.
        let interaction_pos = match event {
            Event::MouseDown(e) => Some(e.abs),
            Event::Scroll(e) if e.scroll.y != 0.0 => Some(e.abs),
            Event::TouchUpdate(e) => e.touches.first()
                .filter(|t| matches!(t.state, TouchState::Start))
                .map(|t| t.abs),
            _ => None,
        };
        if interaction_pos.is_some_and(|pos| portal_list.area().rect(cx).contains(pos))
            // Interactions aimed at one of our own panes don't count, nor do those aimed
            // at an app-level overlay (modals and menus block scrolling while open).
            && !is_pane_shown
            && !is_popup_menu_open
            && cx.is_scrolling_allowed_within(&portal_list.area())
        {
            self.read_receipt_state.start_timer(cx, &portal_list);
            // Clicking the messages means the user is reading what they show.
            if !matches!(event, Event::Scroll(_)) {
                self.read_receipt_state.auto.on_user_returned();
            }
        }
        // Programmatic movement alone (e.g. auto-tailing new messages) never sends receipts:
        // only direct user input does, or an automatic trigger whose conditions still hold.
        match self.read_receipt_state.should_send_on_timer_event(event, &portal_list) {
            Some(ReceiptSendReason::UserInput) if !loading_pane.is_currently_shown(cx) => {
                self.send_read_receipts_for_visible_events(cx, &portal_list);
            }
            Some(ReceiptSendReason::Automatic(trigger)) => {
                let selected = self.shows_selected_room(cx, _scope);
                let view = self.auto_read_view(cx, &portal_list, selected);
                let at_bottom_if_needed = trigger != AutoReadTrigger::NewItems || view.at_end;
                if view.has_visible_items && at_bottom_if_needed && self.read_receipt_state.auto.may_send(view) {
                    self.send_read_receipts_for_visible_events(cx, &portal_list);
                } else {
                    self.read_receipt_state.auto.on_auto_send_deferred(trigger);
                }
            }
            _ => {}
        }

        // If pagination has completed, we wait for a bit to ensure that the new events get delivered to this timeline.
        if self.jump_search_timer.is_event(event).is_some() {
            self.jump_search_timer = Timer::empty();
            let search_target = loading_pane.searching_for();
            // Process pending timeline updates, since they might include the event we're looking for.
            self.process_timeline_updates(cx, &portal_list);
            // If we didn't find it and nothing else changed, we have to assume the search is over (unsuccessfully).
            if let Some(target_event_id) = search_target
                && loading_pane.is_searching_for(&target_event_id)
                && self.jump_search_timer.is_empty()
                && !self.tl_state.as_ref().is_some_and(|tl| tl.is_paginating)
            {
                warning!("Couldn't find event {target_event_id} in room {:?}", self.room_id());
                loading_pane.search_failed(cx);
            }
        }

        // Redraw agent-chat approval cards whose deadline just passed.
        #[cfg(feature = "agent_chat")]
        if self.tl_state.as_ref().is_some_and(|tl| tl.agent_chat_expiry_timer.is_event(event).is_some()) {
            self.on_agent_chat_expiry_timer(cx);
        }

        // Handle actions here before processing timeline updates.
        // Normally (in most other widgets), the order of event handling doesn't matter much.
        // However, since actions may refer to a specific timeline item's index,
        // we want to handle those before processing any updates that might change
        // the set of timeline indices (which would invalidate the index values in any actions).
        if let Event::Actions(actions) = event {
            if let Some(action) = room_input_popup_menu.selected(actions) {
                self.handle_room_input_popup_menu_action(cx, action);
            }

            for (index, wr) in portal_list.items_with_actions(actions) {
                // Handle a hover-in action on the reaction list: show a reaction summary.
                let reaction_list = wr.reaction_list(cx, ids!(reaction_list));
                if let RoomScreenTooltipActions::HoverInReactionButton {
                    widget_rect,
                    reaction_data,
                } = reaction_list.hovered_in(actions) {
                    let Some(_tl_state) = self.tl_state.as_ref() else { continue };
                    let tooltip_text_arr: Vec<String> = reaction_data.reaction_senders
                        .iter()
                        .map(|(sender, _react_info)| {
                            user_profile_cache::get_user_display_name_for_room(
                                cx,
                                sender.clone(),
                                Some(&reaction_data.room_id),
                                true,
                            )
                            .into_option()
                            .unwrap_or_else(|| sender.to_string())
                        })
                        .collect();

                    let mut tooltip_text = utils::human_readable_list(&tooltip_text_arr, MAX_VISIBLE_AVATARS_IN_READ_RECEIPT);
                    tooltip_text.push_str(&crate::i18n::format(" reacted with: {0}", &[("0", (reaction_data.reaction).to_string())]));
                    cx.widget_action(
                        room_screen_widget_uid, 
                        TooltipAction::HoverIn {
                            text: tooltip_text,
                            widget_rect,
                            options: CalloutTooltipOptions {
                                position: TooltipPosition::Bottom,
                                ..Default::default()
                            },
                        },
                    );
                }

                // Handle a hover-out action on the reaction list or avatar row.
                let avatar_row_ref = wr.avatar_row(cx, ids!(avatar_row));
                if (reaction_list.hovered_out(actions) || avatar_row_ref.hover_out(actions))
                    // Don't hover out if any current actions are about to hover in and show the tooltip.
                    && !actions.iter().any(|a| matches!(
                        a.as_widget_action().and_then(|wa| wa.action.downcast_ref::<TooltipAction>()),
                        Some(TooltipAction::HoverIn { .. })
                    ))
                {
                    cx.widget_action(
                        room_screen_widget_uid, 
                        TooltipAction::HoverOut,
                    );
                }

                // Handle a hover-in action on the avatar row: show a read receipts summary.
                if let RoomScreenTooltipActions::HoverInReadReceipt {
                    widget_rect,
                    read_receipts
                } = avatar_row_ref.hover_in(actions) {
                    let Some(room_id) = self.room_id() else { return; };
                    let tooltip_text= room_read_receipt::populate_tooltip(cx, read_receipts, room_id);
                    cx.widget_action(
                        room_screen_widget_uid, 
                        TooltipAction::HoverIn {
                            text: tooltip_text,
                            widget_rect,
                            options: CalloutTooltipOptions {
                                position: TooltipPosition::Left,
                                ..Default::default()
                            },
                        },
                    );
                }

                // Handle an image or undownloaded image card within the message being clicked.
                let content_message = wr.text_or_image(cx, ids!(content.message.image));
                match actions.find_widget_action(content_message.widget_uid()).cast() {
                    TextOrImageAction::Clicked(mxc_uri) => {
                        let texture = content_message.get_texture(cx);
                        self.handle_image_click(
                            cx,
                            mxc_uri,
                            texture,
                            index,
                        );
                        continue;
                    }
                    TextOrImageAction::LoadRequested(media_source) => {
                        self.load_image_in_place(cx, &portal_list, media_source, Some(index));
                        continue;
                    }
                    TextOrImageAction::None => {}
                }

                // Handle the invite_user_button (in a SmallStateEvent) being clicked.
                if wr.button(cx, ids!(invite_user_button)).clicked(actions) {
                    let Some(tl) = self.tl_state.as_ref() else { continue };
                    if !tl.user_power.can_invite() { continue; }
                    if let Some(event_tl_item) = tl.items.get(index).and_then(|item| item.as_event()) {
                        let user_id = event_tl_item.sender().to_owned();
                        let username = if let TimelineDetails::Ready(profile) = event_tl_item.sender_profile() {
                            profile.display_name.as_deref().unwrap_or(user_id.as_str())
                        } else {
                            user_id.as_str()
                        };
                        let room_id = tl.kind.room_id().clone();
                        let content = ConfirmationModalContent {
                            title_text: crate::i18n::tr("Send Invitation").into(),
                            body_text: crate::i18n::format("Are you sure you want to invite {username} to this room?", &[("username", (username).to_string())]).into(),
                            accept_button_text: Some(crate::i18n::tr("Invite").into()),
                            on_accept_clicked: Some(Box::new(move |_cx| {
                                submit_async_request(MatrixRequest::InviteUser { room_id, user_id });
                            })),
                            ..Default::default()
                        };
                        cx.action(InviteAction::ShowInviteConfirmationModal(RefCell::new(Some(content))));
                    }
                }
            }

            self.handle_message_actions(cx, actions, &portal_list, &loading_pane);

            for action in actions {
                // If the backend sync task rebuilt this room's timeline, our timeline update receiver is dead,
                // so we need to get a new one.
                if let Some(TimelineEndpointsRecreated { room_id }) = action.downcast_ref()
                    && self.timeline_kind.as_ref().is_some_and(|k| k.room_id() == room_id)
                {
                    if self.tl_state.is_none() { self.show_timeline(cx); }
                    else { self.reconnect_timeline_endpoints(cx, true); }
                    continue;
                }

                if let Some(AppStateAction::RoomNameUpdated(new_room_name)) = action.downcast_ref()
                    && let Some(room_name_id) = self.room_name_id.as_mut()
                    && room_name_id.room_id() == new_room_name.room_id()
                {
                    *room_name_id = new_room_name.clone();
                    continue;
                }

                if let Some(crate::sliding_sync::TimelineCacheEvicted(kind, channel)) = action.downcast_ref() {
                    timeline_state_store::release_history(kind, *channel);
                    continue;
                }

                // Handle actions related to restoring the previously-saved state of rooms.
                if let Some(AppStateAction::RoomLoadedSuccessfully { room_name_id, ..}) = action.downcast_ref() {
                    if self.room_name_id.as_ref().is_some_and(|rn| rn.room_id() == room_name_id.room_id()) {
                        // `set_displayed_room()` does nothing if the room_name_id is unchanged, so we clear it first.
                        self.room_name_id = None;
                        let thread_root_event_id = self.timeline_kind.as_ref()
                            .and_then(|k| k.thread_root_event_id().cloned());
                        self.set_displayed_room(cx, room_name_id, thread_root_event_id);
                        return;
                    }
                }

                if matches!(action.downcast_ref::<crate::agent_access::AgentAccessAction>(), Some(crate::agent_access::AgentAccessAction::Changed)) {
                    if let Some(tl)=self.tl_state.as_mut() {tl.profile_drawn_since_last_update.clear();tl.content_drawn_since_last_update.clear();}
                    self.view.redraw(cx);
                }
                if matches!(
                    action.downcast_ref::<crate::settings::app_preferences::AppPreferencesAction>(),
                    Some(crate::settings::app_preferences::AppPreferencesAction::AutoDownloadImagesChanged(_))
                ) {
                    if let Some(tl) = self.tl_state.as_mut() {
                        tl.content_drawn_since_last_update.clear();
                    }
                    timeline_state_store::clear_drawn_content_for_all_stored();
                    portal_list.redraw(cx);
                }
                #[cfg(feature = "agent_chat")]
                if let Some(changed) = action.downcast_ref::<crate::agent_access::room_roster::RoomRosterChanged>()
                    && changed.epoch == crate::account_session::epoch()
                    && self.timeline_kind.as_ref().is_some_and(|kind| kind.room_id() == &changed.room)
                {
                    if let Some(tl) = self.tl_state.as_mut() {
                        tl.profile_drawn_since_last_update.clear();
                        tl.content_drawn_since_last_update.clear();
                    }
                    self.view.redraw(cx);
                }
                // Shared-execution requests and Agent questions arrive and resolve
                // outside the timeline: re-populate so their cards appear, update and
                // disappear in place.
                if action.downcast_ref::<crate::hagency::pending_approvals::PendingApprovalsChanged>().is_some()
                    || action.downcast_ref::<crate::hagency::pending_approvals::PendingApprovalDecided>().is_some()
                    || action.downcast_ref::<crate::hagency::pending_questions::PendingQuestionsChanged>().is_some()
                    || action.downcast_ref::<crate::hagency::resend_offers::ResendOffersChanged>().is_some()
                    || action.downcast_ref::<crate::sliding_sync::SendAgainFailed>().is_some()
                {
                    if let Some(tl) = self.tl_state.as_mut() {
                        tl.content_drawn_since_last_update.clear();
                        self.view.redraw(cx);
                    }
                }
                // Handle the outcome of sending an agent-chat approval verdict.
                #[cfg(feature = "agent_chat")]
                if let Some(changed) = action.downcast_ref::<crate::agent_chat::approval_runtime::ApprovalStateChanged>() {
                    if self.room_id() == Some(&changed.room) && let Some(tl) = self.tl_state.as_mut() {
                        tl.content_drawn_since_last_update.clear();
                        self.view.redraw(cx);
                    }
                }
                #[cfg(feature = "agent_chat")]
                if let Some(result) = action.downcast_ref::<ApprovalVerdictResult>() {
                    self.handle_agent_chat_verdict_result(cx, result);
                }

                // Handle InviteResultAction to show popup notifications.
                if let Some(InviteResultAction::Agent { room_id, epoch, result, .. }) = action.downcast_ref() {
                    if *epoch == crate::account_session::epoch() && self.room_name_id.as_ref().is_some_and(|rn| rn.room_id() == room_id) {
                        let (text, kind) = match result {
                            Ok(true) => ("Agent joined this room. In group chats, @ the Agent to ask it to reply.", PopupKind::Success),
                            Ok(false) => ("The request is saved. The Agent is still joining. You can close this panel or check its status.", PopupKind::Info),
                            Err(code) => (super::mobile_chat_info::agent_binding_error(code), PopupKind::Error),
                        };
                        enqueue_popup_notification(crate::i18n::tr(text), kind, Some(8.0));
                    }
                }
                if let Some(InviteResultAction::Sent { room_id, .. }) = action.downcast_ref() {
                    // Only handle if this is for the current room.
                    if self.room_name_id.as_ref().is_some_and(|rn| rn.room_id() == room_id) {
                        enqueue_popup_notification(
                            crate::i18n::tr("Sent invite successfully."),
                            PopupKind::Success,
                            Some(4.0),
                        );
                    }
                }
                if let Some(InviteResultAction::Failed { room_id, error, .. }) = action.downcast_ref() {
                    // Only handle if this is for the current room.
                    if self.room_name_id.as_ref().is_some_and(|rn| rn.room_id() == room_id) {
                        enqueue_popup_notification(
                            crate::i18n::format("Failed to send invite.\n\nError: {error}", &[("error", (error).to_string())]),
                            PopupKind::Error,
                            None,
                        );
                    }
                }

                // When transitioning from offline to online, abort all pending downloads
                // and clear stale `Requested`/`Failed` entries from per-room caches so they can be re-fetched.
                if let Some(RoomsListHeaderAction::StateUpdate(new_state)) = action.downcast_ref() {
                    if matches!(new_state, State::Offline) {
                        if let Some(tl) = self.tl_state.as_mut() {
                            // Tell the worker to abort every in-flight download
                            // for this room before we drop them from local state.
                            for entry in tl.pending_downloads.drain(..) {
                                submit_async_request(MatrixRequest::CancelDownload(entry.mxc));
                            }
                            self.view.portal_list(cx, ids!(timeline.list)).redraw(cx);
                        }
                    } else if let Some(tl) = self.tl_state.as_mut() {
                        tl.media_cache.clear_all_pending_and_failed_requests();
                        crate::shared::inline_image::clear_all_pending_and_failed_requests();
                        tl.link_preview_cache.clear_all_pending_and_failed_requests();
                        tl.content_drawn_since_last_update.clear();
                        self.view.portal_list(cx, ids!(timeline.list)).redraw(cx);
                    }
                    continue;
                }

                // Handle the highlight animation for a message.
                let Some(tl) = self.tl_state.as_mut() else { continue };
                if let MessageHighlightAnimationState::Pending { item_id } = tl.message_highlight_animation_state {
                    if portal_list.smooth_scroll_reached(actions) {
                        cx.widget_action(
                            room_screen_widget_uid, 
                            MessageAction::HighlightMessage(item_id),
                        );
                        tl.message_highlight_animation_state = MessageHighlightAnimationState::Off;
                        // Adjust the scrolled-to item's position to be slightly beneath the top of the viewport.
                        // portal_list.set_first_id_and_scroll(portal_list.first_id(), 15.0);
                    }
                }
            }

            // Pagination and smooth-scroll completion still use their own list actions.
            self.send_pagination_request_on_reached_start(cx, actions, &portal_list);
            jump_to_bottom_button.handle_click(cx, &portal_list, actions);
        }

        if let Event::Signal = event {
            self.process_timeline_updates(cx, &portal_list);

            // Ideally we would do this elsewhere on the main thread, because it's not room-specific,
            // but it doesn't hurt to do it here.
            // TODO: move this up a layer to something higher in the UI tree,
            //       and wrap it in a `if let Event::Signal` conditional.
            user_profile_cache::process_user_profile_updates(cx);
            avatar_cache::process_avatar_updates(cx);
        }

        if self.tl_state.is_some() && !matches!(event, Event::Draw(_)) {
            if let Some(event_id) = self.pending_history_jump.clone() {
                let index = self.tl_state.as_ref().and_then(|tl| tl.items.iter().position(|item| item.as_event().is_some_and(|ev| ev.event_id() == Some(&event_id))));
                if let Some(index) = index {
                    // A restored stack view may not have drawn any PortalList items yet.
                    // An absolute position survives its first draw; smooth_scroll_to does not.
                    portal_list.set_tail_range(false);
                    portal_list.set_first_id_and_scroll(index, 0.0);
                    if loading_pane.is_searching_for(&event_id) {loading_pane.hide(cx);}
                    self.pending_history_jump = None;
                    self.history_jump_started = false;
                    cx.widget_action(room_screen_widget_uid, MessageAction::HighlightMessage(index));
                    self.redraw(cx);
                } else if !self.history_jump_started {
                    self.history_jump_started = true;
                    self.jump_to_event(cx, &event_id, None, "the selected search result".into(), &portal_list, &loading_pane);
                } else if !loading_pane.is_searching_for(&event_id) {
                    self.pending_history_jump = None;
                    self.history_jump_started = false;
                }
            }
        }

        // Forward the event to the inner timeline view, but capture any actions it produces
        // such that we can handle the ones relevant to only THIS RoomScreen widget right here and now,
        // ensuring they are not mistakenly handled by other RoomScreen widget instances.
        // When an overlay pane is shown, all "interactive" user inputs are only forwarded to it.
        // The popup menu allows events to fall through, but they do dismiss it.
        // Input over the desktop chat info panel belongs to it alone, not to the timeline beneath it.
        let is_over_chat_info_panel = !is_pane_shown && self.is_over_desktop_chat_info(cx, event);
        let mut actions_generated_within_this_room_screen = cx.capture_actions(|cx| {
            if is_over_chat_info_panel {
                self.view.view(cx, self.info_panel_id()).handle_event(cx, event, &mut Scope::empty());
            } else if is_pane_shown && utils::is_interactive_hit_event(event) {
                if loading_pane.is_currently_shown(cx) {
                    loading_pane.handle_event(cx, event, &mut Scope::empty());
                } else {
                    user_profile_sliding_pane.handle_event(cx, event, &mut Scope::empty());
                }
            } else if is_popup_menu_open && room_input_popup_menu.is_event_within_popup_menu(cx, event) {
                room_input_popup_menu.handle_event(cx, event, &mut Scope::empty());
            } else {
                // The board receives events above, including when its chat
                // fallback is visible. Never dispatch the same input twice.
                self.view.view(cx, ids!(desktop_chat_header)).handle_event(cx, event, &mut Scope::empty());
                self.view.view(cx, ids!(room_screen_wrapper)).handle_event(cx, event, &mut Scope::empty());
            }
        });
        // Handle disclosures in the room-local capture. Native pointer actions
        // are consumed here before the app routes higher-level room actions.
        let disclosure_rows = portal_list.items_with_actions(&actions_generated_within_this_room_screen);
        let mut handled_disclosures = HashSet::new();
        for (index, wr) in disclosure_rows {
            if !handled_disclosures.insert(index) { continue; }
            if wr.button(cx, ids!(system_updates)).clicked(&actions_generated_within_this_room_screen) {
                if let Some(tl) = self.tl_state.as_mut() {
                    if let Some(event) = tl.items.get(index).and_then(|item| item.as_event()) {
                        let id = event.identifier();
                        if !tl.expanded_system_updates.remove(&id) { tl.expanded_system_updates.insert(id); }
                        tl.system_update_groups = None;
                    }
                }
                self.relayout_redraws_left = 12;
                self.relayout_last_first_id = usize::MAX;
                cx.redraw_all();
            }
        }
        // Here, we handle and remove any general actions that are relevant to only this RoomScreen.
        // Removing the handled actions ensures they are not mistakenly handled by other RoomScreen widget instances.
        actions_generated_within_this_room_screen.retain(|action| {
            if self.handle_link_clicked(cx, action, &user_profile_sliding_pane) {
                return false;
            }

            // Handle actions related to the room input popup menu.
            match action.as_widget_action().cast() {
                RoomInputPopupMenuAction::None => {}
                room_popup_menu_action => {
                    self.handle_room_input_popup_menu_action(cx, room_popup_menu_action);
                    return false;
                }
            }

            // Handle the action that requests to show the user profile sliding pane.
            if let ShowUserProfileAction::ShowUserProfile(profile_and_room_id) = action.as_widget_action().cast() {
                self.show_user_profile(
                    cx,
                    &user_profile_sliding_pane,
                    UserProfilePaneInfo {
                        profile_and_room_id,
                        room_name: self.room_name_id.as_ref().map_or_else(
                            || UNNAMED_ROOM.to_string(),
                            |r| r.to_string(),
                        ),
                        room_member: None,
                    },
                );
            }

            // Handle a request to jump to a given user's latest read receipt (last-seen event).
            if let UserProfilePaneAction::JumpToReadReceipt(user_id) = action.as_widget_action().cast() {
                let Some(timeline_kind) = self.tl_state.as_ref().map(|tl| tl.kind.clone()) else {
                    error!("BUG: can't jump to {user_id}'s read receipt with no timeline kind.");
                    return false;
                };
                submit_async_request(MatrixRequest::GetUserReadReceipt {
                    timeline_kind,
                    user_id: user_id.clone(),
                });
                self.pending_read_receipt_jump = Some(user_id);
                return false;
            }

            /*
            match action.as_widget_action().widget_uid_eq(room_screen_widget_uid).cast() {
                MessageAction::ActionBarClose => {
                    let message_action_bar_popup = self.popup_notification(cx, ids!(message_action_bar_popup));
                    let message_action_bar = message_action_bar_popup.message_action_bar(cx, ids!(message_action_bar));

                    // close only if the active message is requesting it to avoid double closes.
                    if let Some(message_widget_uid) = message_action_bar.message_widget_uid() {
                        if action.as_widget_action().widget_uid_eq(message_widget_uid).is_some() {
                            message_action_bar_popup.close(cx);
                        }
                    }
                }
                MessageAction::ActionBarOpen { item_id, message_rect } => {
                    let message_action_bar_popup = self.popup_notification(cx, ids!(message_action_bar_popup));
                    let message_action_bar = message_action_bar_popup.message_action_bar(cx, ids!(message_action_bar));

                    let margin_x = 50.;

                    let coords = dvec2(
                        (message_rect.pos.x + message_rect.size.x) - margin_x,
                        message_rect.pos.y,
                    );

                    script_apply_eval!(cx, message_action_bar_popup, {
                        content +: { margin +: { left: #(coords.x), top: #(coords.y) } }
                    });

                    if let Some(message_widget_uid) = action.as_widget_action().map(|a| a.widget_uid) {
                        message_action_bar_popup.open(cx);
                        message_action_bar.initialize_with_data(cx, widget_uid, message_widget_uid, item_id);
                    }
                }
                _ => {}
            }
            */

            // Keep all unhandled actions so we can add them back to the global action list below.
            true
        });
        // Add back any unhandled actions to the global action list.
        cx.extend_actions(actions_generated_within_this_room_screen);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.agent_status.agent_runtime_notice(cx,ids!(agent_runtime_notice)).set_room(cx,self.room_name_id.as_ref().map(|r|r.room_id().as_str()).unwrap_or(""));
        self.agent_status.shared_permission_notice(cx,ids!(shared_permission_notice)).set_room(cx,self.room_name_id.as_ref().map(|r|r.room_id().as_str()).unwrap_or(""),self.timeline_kind.as_ref().and_then(|k|k.thread_root_event_id()).map(|id|id.as_str()).unwrap_or(""));
        self.update_desktop_chat_header(cx);
        let available = cx.peek_walk_turtle(walk).size.x;
        self.layout_desktop_chat_info(cx, available);
        // If the room isn't loaded yet, we show the restore status label only.
        if !self.is_loaded {
            self.agent_status_drawn = false;
            if self.room_name_id.is_none() {
                return DrawStep::done();
            }
            let mut restore_status_view = self.view.restore_status_view(cx, ids!(restore_status_view));
            return restore_status_view.draw(cx, scope);
        }
        if self.tl_state.is_none() {
            self.agent_status_drawn = false;
            // Tl_state may not be ready after dock loading.
            // If return DrawStep::done() inside self.view.draw_walk, turtle will misalign and panic.
            return DrawStep::done();
        }


        // Recovery can finish while Settings covers this cached page.
        let RoomScreenWidgetRefs { portal_list: list, jump_to_bottom_button, .. } =
            self.cached_widget_refs(cx);
        self.process_timeline_updates(cx, &list);

        let room_screen_widget_uid = self.widget_uid();
        let has_agent_status = self.has_agent_status(cx);
        let mut drew_timeline = false;
        while let Some(subview) = self.view.draw_walk(cx, scope, walk).step() {
            // Here, we only need to handle drawing the portal list.
            let portal_list_ref = subview.as_portal_list();
            let Some(mut list_ref) = portal_list_ref.borrow_mut() else {
                error!("!!! RoomScreen::draw_walk(): BUG: expected a PortalList widget, but got something else");
                continue;
            };
            let Some(tl_state) = self.tl_state.as_mut() else {
                return DrawStep::done();
            };

            drew_timeline = true;
            // Set the portal list's range based on the number of timeline items.
            let cleared_through = super::chat_actions::cleared_through(tl_state.kind.room_id());
            tl_state.refresh_system_update_groups(cleared_through);
            let system_updates = tl_state.system_update_groups.as_ref().unwrap();
            let tl_items = &tl_state.items;
            let last_item_id = tl_items.len();

            let list = list_ref.deref_mut();
            list.set_item_range(cx, 0, last_item_id + usize::from(has_agent_status));
            list.set_skipped_ranges(&system_updates.skipped);
            self.agent_status_drawn = false;

            while let Some(item_id) = list.next_visible_item(cx) {
                if item_id == last_item_id && has_agent_status {
                    self.agent_status.draw_all(cx, scope);
                    self.agent_status_drawn = true;
                    continue;
                }
                let item = {
                    let tl_idx = item_id;
                    let Some(timeline_item) = tl_items.get(tl_idx) else {
                        // This shouldn't happen (unless the timeline gets corrupted or some other weird error),
                        // but we can always safely fill the item with an empty widget that takes up no space.
                        list.item(cx, item_id, id!(Empty));
                        continue;
                    };
                    if cleared_through.is_some_and(|cutoff| {
                        timeline_item.as_event().map(|e| u64::from(e.timestamp().0) <= cutoff)
                            .unwrap_or_else(|| !tl_items.iter().skip(tl_idx + 1).find_map(|i| i.as_event())
                                .is_some_and(|e| u64::from(e.timestamp().0) > cutoff))
                    }) {
                        list.item(cx, item_id, id!(Empty)).draw_all(cx, scope);
                        continue;
                    }

                    let system_group = system_updates.group_at(tl_idx);
                    if system_group.is_some_and(|group| group.range.start != tl_idx && !group.expanded) {
                        list.item(cx, item_id, id!(Empty)).draw_all(cx, scope);
                        continue;
                    }
                    let group_header = system_group.filter(|group| group.range.start == tl_idx)
                        .map(|group| (group.range.len(), group.expanded));

                    // Determine whether this item's content and profile have been drawn since the last update.
                    // Pass this state to each of the `populate_*` functions so they can attempt to re-use
                    // an item in the timeline's portallist that was previously populated, if one exists.
                    let item_drawn_status = ItemDrawnStatus {
                        content_drawn: tl_state.content_drawn_since_last_update.contains(&tl_idx),
                        profile_drawn: tl_state.profile_drawn_since_last_update.contains(&tl_idx),
                    };
                    let (item, item_new_draw_status) = match timeline_item.kind() {
                        TimelineItemKind::Event(event_tl_item) => match event_tl_item.content() {
                            TimelineItemContent::MsgLike(msg_like_content) => {
                                if (tl_state.kind.thread_root_event_id().is_none()
                                    && msg_like_content.thread_root.is_some())
                                    || is_agent_run_status(&msg_like_content.kind)
                                {
                                    // An Agent run's status event is shown by its run card on the
                                    // request (`populate_agent_run_cards`), never as its own message.
                                    // Hide threaded replies from the main room timeline UI.
                                    (list.item(cx, item_id, id!(Empty)), ItemDrawnStatus::both_drawn())
                                } else {
                                    match &msg_like_content.kind {
                                        MsgLikeKind::Message(_)
                                        | MsgLikeKind::Sticker(_)
                                        | MsgLikeKind::Redacted => {
                                            let prev_event = tl_idx.checked_sub(1).and_then(|i| tl_items.get(i));
                                            let is_newest_sent = tl_state.index_of_last_own_sent == Some(tl_idx);
                                            let is_blocked_by_failed_send = tl_state.index_of_first_own_failed.is_some_and(|i| i < tl_idx);
                                            populate_message_view(
                                                cx,
                                                list,
                                                item_id,
                                                &tl_state.kind,
                                                event_tl_item,
                                                msg_like_content,
                                                prev_event,
                                                &mut tl_state.media_cache,
                                                &mut tl_state.link_preview_cache,
                                                &tl_state.fetched_thread_summaries,
                                                &mut tl_state.pending_thread_summary_fetches,
                                                &tl_state.user_power,
                                                &self.pinned_events,
                                                &tl_state.pending_downloads,
                                                &tl_state.expanded_reply_previews,
                                                &tl_state.explicitly_requested_images,
                                                #[cfg(feature = "agent_chat")]
                                                &mut tl_state.agent_chat_approvals,
                                                is_newest_sent,
                                                is_blocked_by_failed_send,
                                                tl_state.is_encrypted,
                                                item_drawn_status,
                                                room_screen_widget_uid,
                                            )
                                        },
                                        // TODO: properly implement `Poll` as a regular Message-like timeline item.
                                        MsgLikeKind::Poll(poll_state) => populate_small_state_event(
                                            cx,
                                            list,
                                            item_id,
                                            &tl_state.kind,
                                            event_tl_item,
                                            poll_state,
                                            item_drawn_status,
                                            group_header,
                                            tl_state.user_power.can_invite(),
                                        ),
                                        MsgLikeKind::UnableToDecrypt(utd) => populate_small_state_event(
                                            cx,
                                            list,
                                            item_id,
                                            &tl_state.kind,
                                            event_tl_item,
                                            utd,
                                            item_drawn_status,
                                            group_header,
                                            tl_state.user_power.can_invite(),
                                        ),
                                        MsgLikeKind::LiveLocation(live_loc) => populate_small_state_event(
                                            cx,
                                            list,
                                            item_id,
                                            &tl_state.kind,
                                            event_tl_item,
                                            live_loc,
                                            item_drawn_status,
                                            group_header,
                                            tl_state.user_power.can_invite(),
                                        ),
                                        MsgLikeKind::Other(other) => populate_small_state_event(
                                            cx,
                                            list,
                                            item_id,
                                            &tl_state.kind,
                                            event_tl_item,
                                            other,
                                            item_drawn_status,
                                            group_header,
                                            tl_state.user_power.can_invite(),
                                        ),
                                    }
                                }
                            },
                            TimelineItemContent::MembershipChange(membership_change) => {
                                // Hide timeline entries that show duplicate join/leaves, unless it has a reason.
                                let should_hide = membership_change.change() == Some(timeline::MembershipChange::None)
                                    && matches!(
                                        membership_change.content(),
                                        StateEventContentChange::Original { content, .. }
                                            if content.membership == MembershipState::Join
                                            || (content.membership == MembershipState::Leave
                                                && content.reason.is_none())
                                    );
                                if should_hide {
                                    (list.item(cx, item_id, id!(Empty)), ItemDrawnStatus::both_drawn())
                                } else {
                                    populate_small_state_event(
                                        cx,
                                        list,
                                        item_id,
                                        &tl_state.kind,
                                        event_tl_item,
                                        membership_change,
                                        item_drawn_status,
                                        group_header,
                                        tl_state.user_power.can_invite(),
                                    )
                                }
                            }
                            TimelineItemContent::ProfileChange(profile_change) => populate_small_state_event(
                                cx,
                                list,
                                item_id,
                                &tl_state.kind,
                                event_tl_item,
                                profile_change,
                                item_drawn_status,
                                group_header,
                                tl_state.user_power.can_invite(),
                            ),
                            TimelineItemContent::OtherState(other) => {
                                // Don't shown noisy updates like policy rules, server ACLs, space links, custom state events, etc.
                                // We could always make this configurable, e.g., some kind of dev mode.
                                let should_hide = matches!(
                                    other.content(),
                                    timeline::AnyOtherStateEventContentChange::PolicyRuleRoom(_)
                                    | timeline::AnyOtherStateEventContentChange::PolicyRuleServer(_)
                                    | timeline::AnyOtherStateEventContentChange::PolicyRuleUser(_)
                                    | timeline::AnyOtherStateEventContentChange::RoomServerAcl(_)
                                    | timeline::AnyOtherStateEventContentChange::SpaceChild(_)
                                    | timeline::AnyOtherStateEventContentChange::SpaceParent(_)
                                    | timeline::AnyOtherStateEventContentChange::_Custom { .. }
                                );
                                if should_hide {
                                    (list.item(cx, item_id, id!(Empty)), ItemDrawnStatus::both_drawn())
                                } else {
                                    populate_small_state_event(
                                        cx,
                                        list,
                                        item_id,
                                        &tl_state.kind,
                                        event_tl_item,
                                        other,
                                        item_drawn_status,
                                        group_header,
                                        tl_state.user_power.can_invite(),
                                    )
                                }
                            }
                            _unhandled => {
                                let item = list.item(cx, item_id, id!(SmallStateEvent));
                                item.label(cx, ids!(content))
                                    .set_text(cx, &plaintext_body_of_timeline_item(event_tl_item));
                                (item, ItemDrawnStatus::both_drawn())
                            }
                        }
                        TimelineItemKind::Virtual(VirtualTimelineItem::DateDivider(millis)) => {
                            let template = if super::home_screen::effective_is_desktop(cx) { id!(DateDivider) } else { id!(MobileDateDivider) };
                            let (item, existed) = list.item_with_existed(cx, item_id, template);
                            if !(existed && item_drawn_status.content_drawn) {
                                let text = unix_time_millis_to_datetime(*millis)
                                    // format the time as a shortened date (Sat, Sept 5, 2021)
                                    .map(|dt| format!("{}", dt.date_naive().format(crate::i18n::date_format())))
                                    .unwrap_or_else(|| format!("{:?}", millis));
                                item.label(cx, ids!(date)).set_text(cx, &text);
                            }
                            (item, ItemDrawnStatus::both_drawn())
                        }
                        TimelineItemKind::Virtual(VirtualTimelineItem::ReadMarker) => {
                            let template = if super::home_screen::effective_is_desktop(cx) { id!(ReadMarker) } else { id!(MobileReadMarker) };
                            let item = list.item(cx, item_id, template);
                            (item, ItemDrawnStatus::both_drawn())
                        }
                        TimelineItemKind::Virtual(VirtualTimelineItem::TimelineStart) => {
                            let item = list.item(cx, item_id, id!(Empty));
                            (item, ItemDrawnStatus::both_drawn())
                        }
                    };

                    // Now that we've drawn the item, add its index to the set of drawn items.
                    if item_new_draw_status.content_drawn {
                        tl_state.content_drawn_since_last_update.insert(tl_idx .. tl_idx + 1);
                    }
                    if item_new_draw_status.profile_drawn {
                        tl_state.profile_drawn_since_last_update.insert(tl_idx .. tl_idx + 1);
                    }
                    item
                };
                item.draw_all(cx, scope);
            }

            // If the list is not filling the viewport, we need to back paginate the timeline
            // until we have enough events items to fill the viewport.
            if !tl_state.fully_paginated
                && !tl_state.is_paginating
                && !tl_state.is_backwards_pagination_stalled()
                && !list.is_filling_viewport()
            {
                log!("Automatically paginating timeline to fill viewport for room {:?}", self.room_name_id);
                tl_state.is_paginating = true;
                submit_async_request(MatrixRequest::PaginateTimeline {
                    timeline_kind: tl_state.kind.clone(),
                    num_events: 50,
                    direction: PaginationDirection::Backwards,
                });
            }
        }

        if drew_timeline {
            self.read_receipt_state.handle_scroll(cx, &list);
            jump_to_bottom_button.update_visibility_after_draw(cx, &list);
            // Only now is the list laid out for this timeline's own items.
            let selected = self.shows_selected_room(cx, scope);
            let view = self.auto_read_view(cx, &list, selected);
            if let Some(trigger) = self.read_receipt_state.auto.on_drawn(view) {
                self.read_receipt_state.start_auto_timer(cx, &list, trigger);
            }
        }

        // Arm (or re-arm) the timer for the earliest live approval card just drawn.
        #[cfg(feature = "agent_chat")]
        self.schedule_agent_chat_expiry(cx);

        // If this RoomScreen was just drawn for the first time after being opened for
        // a "Reply In Thread", then then focus on the text input in the RoomInputBar.
        if self.focus_input_bar_on_show && !self.view.action_room_board(cx, ids!(actions_board)).active() {
            self.focus_input_bar_on_show = false;
            self.view.room_input_bar(cx, ids!(room_input_bar)).set_key_focus(cx);
        }

        // After a reply preview is collapsed, the timeline portallist will have empty space at the top.
        // We need to keep drawing it until it's filled.
        if self.relayout_redraws_left > 0 {
            self.relayout_redraws_left -= 1;
            let (first_id, scroll) = {
                let list = self.view.portal_list(cx, ids!(timeline.list));
                (list.first_id(), list.scroll_position())
            };
            if first_id != self.relayout_last_first_id
                || (scroll - self.relayout_last_scroll).abs() > 0.5
            {
                self.relayout_last_first_id = first_id;
                self.relayout_last_scroll = scroll;
                self.redraw(cx);
            } else {
                self.relayout_redraws_left = 0;
            }
        }

        DrawStep::done()
    }
}

impl RoomScreen {
    fn has_agent_status(&self, cx: &mut Cx) -> bool {
        self.agent_status.widget(cx, ids!(agent_runtime_notice)).visible()
            || self.agent_status.widget(cx, ids!(shared_permission_notice)).visible()
    }

    fn room_id(&self) -> Option<&OwnedRoomId> {
        self.room_name_id.as_ref().map(|r| r.room_id())
    }

    fn show_room_input_popup_menu(&mut self, cx: &mut Cx, button_rect: Rect) {
        let popup_menu = self.room_input_popup_menu(cx, ids!(room_input_popup_menu));
        let room_screen_rect = self.view(cx, ids!(room_screen_wrapper)).area().rect(cx);
        let margin = Inset {
            left: (button_rect.pos.x - room_screen_rect.pos.x)
                .clamp(0.0, (room_screen_rect.size.x - 235.0 - 8.0).max(0.0)),
            top: 0.0,
            right: 0.0,
            bottom: room_screen_rect.pos.y + room_screen_rect.size.y
                - button_rect.pos.y
                + 9.0
        };

        let mut main_content = popup_menu.view(cx, ids!(main_content));
        script_apply_eval!(cx, main_content, {
            margin: #(margin)
        });
        popup_menu.show(cx);
        self.view.redraw(cx);
    }

    fn handle_room_input_popup_menu_action(
        &mut self,
        cx: &mut Cx,
        action: RoomInputPopupMenuAction,
    ) {
        let room_input_bar = self.view.room_input_bar(cx, ids!(room_input_bar));
        match action {
            RoomInputPopupMenuAction::Show { button_rect } => {
                self.show_room_input_popup_menu(cx, button_rect);
            }
            RoomInputPopupMenuAction::UploadPhotoOrVideo => {
                let Some(timeline_kind) = self.timeline_kind.clone() else { return };
                room_input_bar.open_photo_video_picker(cx, timeline_kind);
            }
            RoomInputPopupMenuAction::UploadFile => {
                let Some(timeline_kind) = self.timeline_kind.clone() else { return };
                room_input_bar.open_file_picker(cx, timeline_kind);
            }
            RoomInputPopupMenuAction::SendCurrentLocation => {
                room_input_bar.show_current_location_preview(cx);
            }
            RoomInputPopupMenuAction::ArticleEditor => crate::system_apps::open_article(cx),
            RoomInputPopupMenuAction::ShareMiniApp => {
                if let Some(timeline) = self.timeline_kind.clone() {
                    cx.action(crate::mini_app::MiniAppAction::Compose(timeline));
                }
            }
            RoomInputPopupMenuAction::None => {}
        }
    }

    /// Processes all pending background updates to the currently-shown timeline.
    ///
    /// Redraws this RoomScreen view if any updates were applied.
    fn process_timeline_updates(&mut self, cx: &mut Cx, portal_list: &PortalListRef) {
        let top_space = self.view(cx, ids!(top_space));
        let jump_to_bottom_button = self.jump_to_bottom_button(cx, ids!(jump_to_bottom_button));
        let loading_pane = self.view.loading_pane(cx, ids!(loading_pane));
        let curr_first_id = portal_list.first_id();
        let ui = self.widget_uid();
        let Some(tl) = self.tl_state.as_mut() else { return };

        let mut done_loading = false;
        let mut items_changed = false;
        let mut should_continue_backwards_pagination = false;
        let mut typing_users = None;
        let mut identity_resets = None;
        let mut jump_to_read_receipt = None;
        let mut num_updates = 0;
        let mut appended = false;
        while let Ok(update) = tl.update_receiver.try_recv() {
            num_updates += 1;
            let update = match update {
                // When an existing timeline is reconnected (new channels/tasks in the backend),
                // it sends a `FirstUpdate` that includes the new channel endpoints.
                // We differentiate this from the initial `FirstUpdate` that occurs when the timeline
                // is first created by checking to see if we have any timeline items.
                // If we do, we just treat it as a `NewItems` update instead, which maintains the user's scroll anchor.
                TimelineUpdate::FirstUpdate { initial_items } if !tl.items.is_empty() => {
                    let len = initial_items.len();
                    TimelineUpdate::NewItems {
                        new_items: initial_items,
                        changed_indices: 0..len,
                        clear_cache: true,
                        is_append: false,
                    }
                }
                update => update,
            };
            match update {
                TimelineUpdate::FirstUpdate { initial_items } => {
                    tl.content_drawn_since_last_update.clear();
                    tl.profile_drawn_since_last_update.clear();
                    // Upon first showing a timeline, assume it's not fully paginated nor currently paginating.
                    tl.fully_paginated = false;
                    tl.is_paginating = false;
                    tl.num_backwards_pagination_rounds_without_progress = 0;
                    // Set the portal list to the very bottom of the timeline.
                    portal_list.set_first_id_and_scroll(initial_items.len().saturating_sub(1), 0.0);
                    portal_list.set_tail_range(true);
                    jump_to_bottom_button.update_visibility(cx, true);

                    tl.replace_items(initial_items);
                    items_changed = true;
                    done_loading = true;
                }
                TimelineUpdate::NewItems { new_items, changed_indices, is_append, clear_cache } => {
                    // Membership events arrive after the initial information panel fetch.
                    // Refresh only for newly observed changes, retaining invitation state.
                    let scan = if clear_cache {
                        0..new_items.len()
                    } else {
                        changed_indices.start.min(new_items.len())..changed_indices.end.min(new_items.len())
                    };
                    let mut prior_membership_ids: Option<std::collections::HashSet<&matrix_sdk::ruma::EventId>> = None;
                    let membership_changed = new_items
                        .iter()
                        .skip(scan.start)
                        .take(scan.len())
                        .any(|item| {
                            item.as_event().is_some_and(|event| {
                                matches!(
                                    event.content(),
                                    TimelineItemContent::MembershipChange(_) | TimelineItemContent::ProfileChange(_)
                                ) && {
                                    let ids = prior_membership_ids.get_or_insert_with(|| {
                                        tl.items
                                            .iter()
                                            .filter_map(|old| old.as_event())
                                            .filter(|prior| {
                                                matches!(
                                                    prior.content(),
                                                    TimelineItemContent::MembershipChange(_)
                                                        | TimelineItemContent::ProfileChange(_)
                                                )
                                            })
                                            .filter_map(|prior| prior.event_id())
                                            .collect()
                                    });
                                    match event.event_id() {
                                        Some(id) => !ids.contains(id),
                                        None => !tl.items.iter().any(|old| {
                                            old.as_event().is_some_and(|prior| prior.event_id().is_none())
                                        }),
                                    }
                                }
                            })
                        });
                    if membership_changed {
                        // The composer keeps its own member snapshot. Refresh it
                        // along with the information sidebar when people join,
                        // leave or change their profile in this open Room.
                        submit_async_request(MatrixRequest::GetRoomMembers {
                            timeline_kind: tl.kind.clone(),
                            memberships: matrix_sdk::RoomMemberships::JOIN,
                            local_only: true,
                        });
                        cx.action(crate::home::mobile_chat_info::ChatMembershipChanged {
                            room_id: tl.kind.room_id().to_owned(),
                            epoch: crate::account_session::epoch(),
                        });
                    }
                    if new_items.is_empty() {
                        if !tl.items.is_empty() {
                            log!("process_timeline_updates(): timeline (had {} items) was cleared for room {}", tl.items.len(), tl.kind.room_id());
                            // For now, we paginate a cleared timeline in order to be able to show something at least.
                            // A proper solution would be what's described below, which would be to save a few event IDs
                            // and then either focus on them (if we're not close to the end of the timeline)
                            // or paginate backwards until we find them (only if we are close the end of the timeline).
                            should_continue_backwards_pagination = true;
                        }

                        // If the bottom of the timeline (the last event) is visible, then we should
                        // set the timeline to live mode.
                        // If the bottom of the timeline is *not* visible, then we should
                        // set the timeline to Focused mode.

                        // TODO: Save the event IDs of the top 3 items before we apply this update,
                        //       which indicates this timeline is in the process of being restored,
                        //       such that we can jump back to that position later after applying this update.

                        // TODO: here we need to re-build the timeline via TimelineBuilder
                        //       and set the TimelineFocus to one of the above-saved event IDs.

                        // TODO: the docs for `TimelineBuilder::with_focus()` claim that the timeline's focus mode
                        //       can be changed after creation, but I do not see any methods to actually do that.
                        //       <https://matrix-org.github.io/matrix-rust-sdk/matrix_sdk_ui/timeline/struct.TimelineBuilder.html#method.with_focus>
                        //
                        //       As such, we probably need to create a new async request enum variant
                        //       that tells the background async task to build a new timeline
                        //       (either in live mode or focused mode around one or more events)
                        //       and then replaces the existing timeline in ALL_ROOMS_INFO with the new one.
                    }

                    let prior_items_changed = clear_cache || changed_indices.start <= curr_first_id;

                    if new_items.len() == tl.items.len() {
                        // log!("process_timeline_updates(): no jump necessary for updated timeline of same length: {}", items.len());
                    }
                    // If the prior items changed, we need to find the new index of an item that was visible
                    // in the timeline viewport so that we can maintain the scroll position of that item,
                    // which ensures that the timeline doesn't jump around unexpectedly and ruin the user's experience.
                    // This must be attempted before the jump below, because a re-created timeline can be
                    // shorter than the old scroll index while still containing the anchored event.
                    else if let Some((curr_item_idx, new_item_idx, new_item_scroll, _event_id)) =
                        prior_items_changed.then(||
                            find_new_item_matching_current_item(cx, portal_list, curr_first_id, &tl.items, &new_items)
                        )
                        .flatten()
                    {
                        if curr_item_idx != new_item_idx {
                            log!("process_timeline_updates(): jumping view from event index {curr_item_idx} to new index {new_item_idx}, scroll {new_item_scroll}, event ID {_event_id}");
                            portal_list.set_first_id_and_scroll(new_item_idx, new_item_scroll);
                            // Hide the tooltip when the timeline jumps, as a hover-out event won't occur.
                            cx.widget_action(ui,  RoomScreenTooltipActions::HoverOut);
                        }
                    }
                    else if curr_first_id > new_items.len() {
                        log!("process_timeline_updates(): jumping to bottom: curr_first_id {} is out of bounds for {} new items", curr_first_id, new_items.len());
                        portal_list.set_first_id_and_scroll(new_items.len().saturating_sub(1), 0.0);
                        portal_list.set_tail_range(true);
                        jump_to_bottom_button.update_visibility(cx, true);
                    }
                    //
                    // TODO: after a user is (un)blocked, all timelines are cleared. Handle that here.
                    //
                    else {
                        // warning!("!!! Couldn't find new event with matching ID for ANY event currently visible in the portal list");
                    }

                    // If the last event in the timeline was even partially visible, we auto-tail it to the end.
                    let list_height = portal_list.area().rect(cx).size.y;
                    let bottom_was_visible = tl.items.len().checked_sub(1).is_some_and(|last_id|
                        portal_list.position_of_item(cx, last_id).is_some_and(|pos| pos < list_height)
                    );
                    if is_append {
                        appended = true;
                        if bottom_was_visible {
                            portal_list.smooth_scroll_to_end(cx, SCROLL_TO_BOTTOM_SPEED, None);
                        }
                        // Otherwise the append is off-screen, so flag it on the jump to bottom button.
                        // We only show unread message badges on the jump to bottom button for main room timelines,
                        // because the matrix SDK doesn't currently support querying unread message counts for threads.
                        else if matches!(tl.kind, TimelineKind::MainRoom { .. }) {
                            // Immediately show the unread badge with no count while we fetch the actual count in the background.
                            jump_to_bottom_button.show_unread_message_badge(cx, UnreadMessageCount::Unknown);
                            submit_async_request(MatrixRequest::GetNumberUnreadMessages{
                                timeline_kind: tl.kind.clone(),
                            });
                        }
                    }

                    if prior_items_changed {
                        // update the loading pane with the number of new items we back-paginated
                        loading_pane.paginated_more_events(cx, new_items.len().saturating_sub(tl.items.len()));
                    }

                    if clear_cache {
                        tl.content_drawn_since_last_update.clear();
                        tl.profile_drawn_since_last_update.clear();
                        let has_more_history = !tl.fully_paginated;
                        tl.fully_paginated = false;
                        tl.is_paginating = false;
                        // If the top of the timeline is still visible after getting new items,
                        // go ahead and fetch more items proactively so that the user
                        // doesn't have to do some kind of annoying scroll-up gesture again.
                        if has_more_history && portal_list.first_id() <= 2 {
                            // If we're searching for an older event, we need to keep paginating.
                            if loading_pane.is_searching() {
                                should_continue_backwards_pagination = true;
                            }
                            // Otherwise, we should only continue if we're actually getting more events.
                            // If we're not, we're going to get rate limited if we keep auto-requesting
                            // more back paginations instantly.
                            else {
                                let did_add_older_events = {
                                    let oldest_before = tl.items.iter().find_map(|i| i.as_event()?.event_id());
                                    let oldest_after = new_items.iter().find_map(|i| i.as_event()?.event_id());
                                    oldest_after != oldest_before
                                };
                                if did_add_older_events {
                                    tl.num_backwards_pagination_rounds_without_progress = 0;
                                    should_continue_backwards_pagination = true;
                                } else if !tl.is_backwards_pagination_stalled() {
                                    tl.num_backwards_pagination_rounds_without_progress += 1;
                                    should_continue_backwards_pagination = true;
                                } else {
                                    warning!("Giving up on automatic back-pagination for {}.", tl.kind.room_id());
                                }
                            }
                        }
                    } else {
                        tl.content_drawn_since_last_update.remove(changed_indices.clone());
                        tl.profile_drawn_since_last_update.remove(changed_indices.clone());
                        // log!("process_timeline_updates(): changed_indices: {changed_indices:?}, items len: {}\ncontent drawn: {:#?}\nprofile drawn: {:#?}", items.len(), tl.content_drawn_since_last_update, tl.profile_drawn_since_last_update);
                    }
                    tl.replace_items(new_items);
                    items_changed = true;
                    done_loading = true;
                }
                TimelineUpdate::NewUnreadMessagesCount(unread_messages_count) => {
                    // We only show unread message badges on the jump to bottom button for main room timelines,
                    // because the matrix SDK doesn't currently support querying unread message counts for threads.
                    if matches!(tl.kind, TimelineKind::MainRoom { .. }) {
                        jump_to_bottom_button.show_unread_message_badge(cx, unread_messages_count);
                    }
                }
                TimelineUpdate::TargetEventFound { target_event_id, index } => {
                    // log!("Target event found in room {}: {target_event_id}, index: {index}", tl.kind.room_id());
                    // Ignore a target-event-found result if we're no longer waiting on it.
                    if !loading_pane.is_searching_for(&target_event_id) {
                        continue;
                    }
                    // Stop & reset the timeout timer now that we've found it.
                    cx.stop_timer(self.jump_search_timer);
                    self.jump_search_timer = Timer::empty();

                    // sanity check: ensure the target event is in the timeline at the given `index`.
                    let item = tl.items.get(index);
                    let is_valid = item.is_some_and(|item|
                        item.as_event()
                            .is_some_and(|ev| ev.event_id() == Some(&target_event_id))
                    );

                    // log!("TargetEventFound: is_valid? {is_valid}. room {}, event {target_event_id}, index {index} of {}\n  --> item: {item:?}", tl.kind.room_id(), tl.items.len());
                    if is_valid {
                        // We successfully found the target event, so we can close the loading pane,
                        // reset the loading panestate to `None`, and stop issuing backwards pagination requests.
                        loading_pane.hide(cx);

                        // NOTE: this code was copied from the `MessageAction::JumpToRelated` handler;
                        //       we should deduplicate them at some point.
                        if self.pending_history_jump.as_ref() == Some(&target_event_id) {
                            portal_list.set_tail_range(false);
                            portal_list.set_first_id_and_scroll(index, 0.0);
                            self.pending_history_jump = None;
                            self.history_jump_started = false;
                            cx.widget_action(ui, MessageAction::HighlightMessage(index));
                        } else {
                            let speed = 50.0;
                            portal_list.smooth_scroll_to(cx, index, speed, None, 10.0);
                            // start highlight animation.
                            tl.message_highlight_animation_state = MessageHighlightAnimationState::Pending {
                                item_id: index
                            };
                        }
                    }
                    else {
                        // Here, the target event was not found in the current timeline,
                        // or we found it previously but it is no longer in the timeline (or has moved),
                        // which means we encountered an error and are unable to jump to the target event.
                        error!("Target event index {index} of {} is out of bounds for room {}", tl.items.len(), tl.kind.room_id());
                        // Show this error in the loading pane, which should already be open.
                        loading_pane.search_failed(cx);
                    }

                    should_continue_backwards_pagination = false;

                    // redraw now before any other items get added to the timeline list.
                    self.view.redraw(cx);
                }
                TimelineUpdate::PaginationRunning(direction) => {
                    if direction == PaginationDirection::Backwards {
                        tl.is_paginating = true;
                        top_space.set_visible(cx, true);
                        done_loading = false;
                        // if we started another round of backwards pagination, reset the timeout timer.
                        cx.stop_timer(self.jump_search_timer);
                        self.jump_search_timer = Timer::empty();
                    } else {
                        error!("Unexpected PaginationRunning update in the Forwards direction");
                    }
                }
                TimelineUpdate::PaginationError { error, direction } => {
                    error!("Pagination error ({direction}) in {:?}: {error:?}", self.room_name_id);
                    let room_name = self.room_name_id.as_ref().map(|r| r.to_string());
                    enqueue_popup_notification(
                        utils::stringify_pagination_error(&error, room_name.as_deref().unwrap_or(UNNAMED_ROOM)),
                        PopupKind::Error,
                        Some(10.0),
                    );
                    tl.is_paginating = false;
                    // We could automatically retry here after a failure, but it's not
                    // really that valuable when the user can just try to scroll again.
                    tl.pending_reached_start = false;
                    // If we got an error from this round of back pagination (and we weren't searching for an older event),
                    // back off to avoid getting rate limited.
                    if direction == PaginationDirection::Backwards && !loading_pane.is_searching() {
                        tl.num_backwards_pagination_rounds_without_progress =
                            tl.num_backwards_pagination_rounds_without_progress.saturating_add(1);
                    }
                    done_loading = true;
                    // Start the timeout timer upon a failure to back-paginate more.
                    if direction == PaginationDirection::Backwards && loading_pane.is_searching() {
                        self.jump_search_timer = cx.start_timeout(JUMP_SEARCH_NOT_FOUND_DELAY);
                    }
                }
                TimelineUpdate::PaginationIdle { fully_paginated, direction } => {
                    if direction == PaginationDirection::Backwards {
                        // Don't set `done_loading` to `true` here, because we want to keep the top space visible
                        // (with the "loading" message) until the corresponding `NewItems` update is received.
                        tl.fully_paginated = fully_paginated;
                        tl.is_paginating = false;
                        if fully_paginated {
                            tl.pending_reached_start = false;
                            done_loading = true;
                            if loading_pane.is_searching() {
                                self.jump_search_timer = cx.start_timeout(JUMP_SEARCH_NOT_FOUND_DELAY);
                            }
                        } else {
                            if tl.pending_reached_start || portal_list.first_id() <= 2 {
                                tl.pending_reached_start = false;
                                if !tl.is_backwards_pagination_stalled() {
                                    should_continue_backwards_pagination = true;
                                }
                            }
                            // A search keeps paginating wherever the user is scrolled, since a
                            // round can add no items at all if the timeline filters them all out.
                            if loading_pane.is_searching() {
                                should_continue_backwards_pagination = true;
                                cx.stop_timer(self.jump_search_timer);
                                self.jump_search_timer = Timer::empty();
                            }
                        }
                    } else {
                        error!("Unexpected PaginationIdle update in the Forwards direction");
                    }
                }
                TimelineUpdate::EventDetailsFetched {event_id, result } => {
                    if let Err(_e) = result {
                        error!("Failed to fetch details fetched for event {event_id} in room {}. Error: {_e:?}", tl.kind.room_id());
                    }
                    // Here, to be most efficient, we could redraw only the updated event,
                    // but for now we just fall through and let the final `redraw()` call re-draw the whole timeline view.
                }
                TimelineUpdate::ThreadSummaryDetailsFetched {
                    thread_root_event_id,
                    timeline_item_index,
                    num_replies,
                    latest_reply_preview_text,
                } => {
                    tl.pending_thread_summary_fetches.remove(&thread_root_event_id);
                    tl.fetched_thread_summaries.insert(
                        thread_root_event_id.clone(),
                        FetchedThreadSummary {
                            num_replies,
                            latest_reply_preview_text,
                        },
                    );
                    let event_id_matches_at_index = tl.items
                        .get(timeline_item_index)
                        .and_then(|item| item.as_event())
                        .and_then(|ev| ev.event_id())
                        .is_some_and(|id| id == thread_root_event_id);
                    if event_id_matches_at_index {
                        tl.content_drawn_since_last_update
                            .remove(timeline_item_index .. timeline_item_index + 1);
                    } else {
                        tl.content_drawn_since_last_update.clear();
                    }
                }
                TimelineUpdate::RoomMembersSynced => {
                    // log!("process_timeline_updates(): room members fetched for room {}", tl.kind.room_id());
                    // Now that the full room members list has been synced in the background,
                    // we need to actually get the new list for use in this room screen.
                    submit_async_request(MatrixRequest::GetRoomMembers {
                        timeline_kind: tl.kind.clone(),
                        memberships: matrix_sdk::RoomMemberships::JOIN,
                        local_only: true,
                    });
                    // Here, to be most efficient, we could redraw only the user avatars and names in the timeline,
                    // but for now we just fall through and let the final `redraw()` call re-draw the whole timeline view.
                }
                TimelineUpdate::RoomMembersListFetched { members } => {
                    // Store room members directly in TimelineUiState
                    tl.room_members = Some(Arc::new(members));
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .set_room_context(cx, ui, tl.kind.clone(), tl.room_members.clone());
                },
                TimelineUpdate::MediaFetched(_request) => {
                    log!("process_timeline_updates(): media fetched for room {}", tl.kind.room_id());
                    // Here, to be most efficient, we could redraw only the media items in the timeline,
                    // but for now we just fall through and let the final `redraw()` call re-draw the whole timeline view.
                }
                TimelineUpdate::MessageEdited { timeline_event_item_id: timeline_event_id, result } => {
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .handle_edit_result(cx, timeline_event_id, result);
                }
                TimelineUpdate::PinResult { result, pin, .. } => {
                    let (message, auto_dismissal_duration, kind) = match &result {
                        Ok(true) => (
                            format!("Successfully {} event.", if pin { "pinned" } else { "unpinned" }),
                            Some(4.0),
                            PopupKind::Success
                        ),
                        Ok(false) => (
                            format!("Message was already {}.", if pin { "pinned" } else { "unpinned" }),
                            Some(4.0),
                            PopupKind::Info
                        ),
                        Err(e) => (
                            format!("Failed to {} event. Error: {e}", if pin { "pin" } else { "unpin" }),
                            None,
                            PopupKind::Error
                        ),
                    };
                    enqueue_popup_notification(message, kind, auto_dismissal_duration);
                }
                TimelineUpdate::IdentityResets(resets) => identity_resets = Some(resets),
                TimelineUpdate::TypingUsers { users } => {
                    // This update loop should be kept tight & fast, so all we do here is
                    // save the list of typing users for future use after the loop exits.
                    // Then, we "process" it later (by turning it into a string) after the
                    // update loop has completed, which avoids unnecessary expensive work
                    // if the list of typing users gets updated many times in a row.
                    typing_users = Some(users);
                }
                TimelineUpdate::PinnedEvents(pinned_events) => {
                    self.pinned_events = pinned_events;
                    // We need to redraw any events that might have been pinned or unpinned
                    // in order to have all events properly reflect their pinned state.
                    // However, it's intractable to find exactly which events in the timeline
                    // had a change in their pinned state, so we just clear all draw caches.
                    tl.content_drawn_since_last_update.clear();
                    tl.profile_drawn_since_last_update.clear();
                }
                TimelineUpdate::UserPowerLevels(user_power_levels) => {
                    tl.user_power = user_power_levels;
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .update_room_state(cx, tl.kind.room_id(), tl.tombstone_info.as_ref(), user_power_levels);
                    // We need to redraw all events in order to reflect the new power levels,
                    // e.g., for the message context menu to be correctly populated.
                    tl.content_drawn_since_last_update.clear();
                    tl.profile_drawn_since_last_update.clear();
                }
                TimelineUpdate::Tombstoned(successor_room_details) => {
                    tl.tombstone_info = Some(successor_room_details);
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .update_room_state(cx, tl.kind.room_id(), tl.tombstone_info.as_ref(), tl.user_power);
                }
                TimelineUpdate::RoomEncrypted => {
                    tl.is_encrypted = true;
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .update_encryption_state(cx, true);
                }
                TimelineUpdate::ReadReceiptSendFailed { receipt_type, event_id } => {
                    let last_sent = if matches!(receipt_type, ReceiptType::FullyRead) {
                        &mut tl.last_sent_fully_read
                    } else {
                        &mut tl.last_sent_read_receipt
                    };
                    // Only clear it if a newer receipt hasn't replaced it already.
                    if last_sent.as_deref() == Some(&event_id) {
                        *last_sent = None; // allow this receipt to be re-sent later
                    }
                }
                TimelineUpdate::UserReadReceiptFetched { user_id, event_id } => {
                    if self.pending_read_receipt_jump.take_if(|u| *u == user_id).is_none() {
                        continue;
                    }
                    let name = display_name_or_user_id(cx, tl.kind.room_id(), user_id);
                    if let Some(event_id) = event_id {
                        jump_to_read_receipt = Some((event_id, format!("the latest event seen by {name}")));
                    } else {
                        enqueue_popup_notification(
                            format!("Couldn't find the last-seen event of {name} in this {}.", tl.kind.desc()),
                            PopupKind::Error,
                            Some(6.0),
                        );
                    }
                }
                TimelineUpdate::LinkPreviewFetched => {
                    // fall through to this item being redrawn
                }
                TimelineUpdate::FileUploadStarted { upload_id, file_name, in_reply_to, abort_handle } => {
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .handle_file_upload_started(cx, upload_id, &file_name, in_reply_to.as_ref(), abort_handle, tl.kind.clone());
                }
                TimelineUpdate::FileUploadQueuing { upload_id, transaction_id } => {
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .set_upload_as_queued(cx, upload_id, transaction_id, tl.is_encrypted);
                }
                TimelineUpdate::FileUploadProgress { upload_id, current_bytes, total_bytes } => {
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .set_upload_progress(cx, upload_id, current_bytes, total_bytes);
                }
                TimelineUpdate::LocalEchoProgress { new_items } => {
                    // we don't have to do anything except update the timeline items and redraw.
                    tl.replace_items(new_items);
                    portal_list.redraw(cx);
                }
                TimelineUpdate::SendFailedBeforeBeingQueued { message, replied_to } => {
                    // Every message in a separate thread also has a `replied_to` field,
                    // which is just there to indicate that its part of a threaded reply to the thread room message.
                    // Obviously those shouldn't be treated as a "reply" to restore as the replying_preview.
                    let real_reply = replied_to.as_ref().filter(
                        |reply| !matches!(reply.enforce_thread, EnforceThread::Threaded(ReplyWithinThread::No))
                    );
                    let replied_to_item = real_reply
                        .and_then(|reply| index_of_event(&tl.items, &reply.event_id, tl.items.len(), MAX_ITEMS_TO_SEARCH_THROUGH))
                        .and_then(|index| tl.items.get(index)?.as_event().cloned())
                        .map(|event_tl_item| {
                            let replied_to_info = EmbeddedEvent::from_timeline_item(&event_tl_item);
                            (event_tl_item, replied_to_info)
                        });
                    if real_reply.is_some() && replied_to_item.is_none() {
                        enqueue_popup_notification(
                            "Your unsent reply was restored, but the message you were replying to is no longer loaded. Please reply to it again.",
                            PopupKind::Warning,
                            Some(10.0),
                        );
                    }
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .restore_unsent_message(cx, &message, replied_to_item, &tl.kind);
                }
                TimelineUpdate::FileUploadError { upload_id, error, retryable_upload } => {
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .show_upload_error(cx, upload_id, &error, retryable_upload);
                }
                TimelineUpdate::FileUploadComplete { upload_id } => {
                    self.view.room_input_bar(cx, ids!(room_input_bar))
                        .hide_upload_progress(cx, upload_id);
                }
                TimelineUpdate::AttachmentDownloadFinished(mxc, result) => {
                    if let Some(entry) = tl.pending_downloads.iter_mut().find(|p| p.mxc == mxc) {
                        entry.state = match result {
                            Ok(()) => PendingDownloadState::JustSucceeded,
                            Err(_) => PendingDownloadState::JustFailed,
                        };
                    }
                    portal_list.redraw(cx);
                }
                TimelineUpdate::AttachmentDownloadReset(mxc) => {
                    tl.pending_downloads.retain(|p| p.mxc != mxc);
                    portal_list.redraw(cx);
                }
            }
        }

        if items_changed {
            (tl.index_of_last_own_sent, tl.index_of_first_own_failed) =
                own_send_indices(&tl.items, tl.kind.thread_root_event_id().is_none());
        }
        if appended {
            self.read_receipt_state.auto.on_new_items();
        }

        let blocked_send = tl.index_of_first_own_failed
            .and_then(|i| tl.items.get(i))
            .and_then(|item| item.as_event())
            .and_then(|event| match event.send_state() {
                Some(EventSendState::SendingFailed { error, .. }) => Some(BlockedSend {
                    timeline_kind: tl.kind.clone(),
                    timeline_event_id: event.identifier(),
                    error: error.clone(),
                }),
                _ => None,
            });

        if should_continue_backwards_pagination {
            tl.is_paginating = true;
            submit_async_request(MatrixRequest::PaginateTimeline {
                timeline_kind: tl.kind.clone(),
                num_events: 50,
                direction: PaginationDirection::Backwards,
            });
        }

        if done_loading {
            top_space.set_visible(cx, false);
        }

        self.view.failed_send_banner(cx, ids!(failed_send_banner))
            .show_or_hide(cx, blocked_send);

        if let Some(resets) = identity_resets {
            self.view.identity_reset_banner(cx, ids!(identity_reset_banner)).show_or_hide(cx, resets.into_iter().next());
        }

        if let Some(users) = typing_users {
            self.view
                .typing_notice(cx, ids!(typing_notice))
                .show_or_hide(cx, &users);
        }

        if let Some((event_id, searching_for)) = jump_to_read_receipt {
            // This jump supersedes any search already showing, so close that one out first.
            loading_pane.hide(cx);
            self.jump_to_event(cx, &event_id, None, searching_for, portal_list, &loading_pane);
        }

        if num_updates > 0 {
            // log!("Applied {} timeline updates for room {}, redrawing with {} items...", num_updates, tl.kind.room_id(), tl.items.len());
            self.redraw(cx);
        }
    }


    /// Handles a link being clicked in any child widgets of this RoomScreen.
    ///
    /// Returns `true` if the given `action` was handled as a link click.
    fn handle_link_clicked(
        &mut self,
        cx: &mut Cx,
        action: &Action,
        pane: &UserProfileSlidingPaneRef,
    ) -> bool {
        // A closure that handles both MatrixToUri and MatrixUri links,
        // and returns whether the link was handled.
        let mut handle_matrix_link = |id: &MatrixId, _via: &[OwnedServerName]| -> bool {
            match id {
                MatrixId::User(user_id) => {
                    let Some(room_name_id) = self.room_name_id.as_ref() else {
                        return false;
                    };
                    // There is no synchronous way to get the user's full profile info
                    // including the details of their room membership,
                    // so we fill in with the details we *do* know currently,
                    // show the UserProfileSlidingPane, and then after that,
                    // the UserProfileSlidingPane itself will fire off
                    // an async request to get the rest of the details.
                    self.show_user_profile(
                        cx,
                        pane,
                        UserProfilePaneInfo {
                            profile_and_room_id: UserProfileAndRoomId {
                                user_profile: UserProfile {
                                    user_id: user_id.to_owned(),
                                    username: None,
                                    avatar_state: AvatarState::Unknown,
                                },
                                room_id: room_name_id.room_id().clone(),
                            },
                            room_name: room_name_id.to_string(),
                            // TODO: use the extra `via` parameters
                            room_member: None,
                        },
                    );
                    true
                }
                _ => false,
            }
        };

        if let HtmlLinkAction::Clicked { url, .. } = action.as_widget_action().cast() {
            if !crate::matrix_links::is_user_profile_link(&url) && crate::matrix_links::open(&url) { return true; }
            let mut link_was_handled = false;
            if let Ok(matrix_to_uri) = MatrixToUri::parse(&url) {
                link_was_handled |= handle_matrix_link(matrix_to_uri.id(), matrix_to_uri.via());
            }
            else if let Ok(matrix_uri) = MatrixUri::parse(&url) {
                link_was_handled |= handle_matrix_link(matrix_uri.id(), matrix_uri.via());
            }

            if !link_was_handled && !crate::shared::web_browser::open_chat_link(cx, &url) {
                log!("Opening URL \"{}\"", url);
                if let Err(e) = robius_open::Uri::new(&url).open() {
                    error!("Failed to open URL {:?}. Error: {:?}", url, e);
                    enqueue_popup_notification(
                        crate::i18n::format("Could not open URL: {url}", &[("url", (url).to_string())]),
                        PopupKind::Error,
                        Some(10.0),
                    );
                }
            }
            true
        }
        else if let RobrixHtmlLinkAction::ClickedMatrixLink { url, matrix_id, via, .. } = action.as_widget_action().cast() {
            if !crate::matrix_links::is_user_profile_link(&url) && crate::matrix_links::open(&url) { return true; }
            let link_was_handled = handle_matrix_link(&matrix_id, &via);
            if !link_was_handled {
                log!("Opening URL \"{}\"", url);
                if let Err(e) = robius_open::Uri::new(&url).open() {
                    error!("Failed to open URL {:?}. Error: {:?}", url, e);
                    enqueue_popup_notification(
                        crate::i18n::format("Could not open URL: {url}", &[("url", (url).to_string())]),
                        PopupKind::Error,
                        Some(10.0),
                    );
                }
            }
            true
        }
        else {
            false
        }
    }

    /// Loads an undownloaded image in-place into `MediaCache` + SQLite without opening an OS Save-As dialog.
    fn load_image_in_place(
        &mut self,
        cx: &mut Cx,
        portal_list: &PortalListRef,
        media_source: MediaSource,
        item_id: Option<usize>,
    ) {
        let Some(tl) = self.tl_state.as_mut() else { return };
        let mxc = media_source_mxc(&media_source).clone();
        tl.explicitly_requested_images.insert(mxc);
        tl.media_cache.force_fetch_full_file(&media_source);
        if let Some(id) = item_id {
            tl.content_drawn_since_last_update.remove(id..id.saturating_add(1));
        } else {
            tl.content_drawn_since_last_update.clear();
        }
        portal_list.redraw(cx);
    }

    /// Handles image clicks in message content by opening the image viewer.
    fn handle_image_click(
        &mut self,
        cx: &mut Cx,
        mxc_uri: Option<MediaSource>,
        texture: Option<Texture>,
        item_id: usize,
    ) {
        let Some(media_source) = mxc_uri else {
            return;
        };
        let Some(tl_state) = self.tl_state.as_ref() else { return };
        let Some(event_tl_item) = tl_state.items.get(item_id).and_then(|item| item.as_event()) else { return };

        let timestamp_millis = event_tl_item.timestamp();
        let (image_name, image_file_size) = get_image_name_and_filesize(event_tl_item);
        let cached_full_bytes = tl_state.media_cache.get_loaded_file(&media_source);
        let downloadable = Some(DownloadableAttachment {
            media_source: media_source.clone(),
            filename: image_name.clone(),
            size: (image_file_size > 0).then_some(image_file_size),
            kind: DownloadKind::Image,
        });
        cx.action(ImageViewerAction::Show(LoadState::Loading(
            texture.clone(),
            Some(ImageViewerMetaData {
                image_name,
                image_file_size,
                timestamp: unix_time_millis_to_datetime(timestamp_millis),
                avatar_parameter: Some((
                    tl_state.kind.clone(),
                    event_tl_item.clone(),
                )),
                downloadable,
            }),
        )));

        if let Some(bytes) = cached_full_bytes {
            // Already loaded in RAM under MediaFormat::File: decode & display immediately with 0 network calls.
            cx.action(ImageViewerAction::Show(LoadState::Loaded(bytes)));
        } else {
            fetch_full_image_for_viewer(media_source);
        }
    }

    /// Looks up the event specified by the given message details in the given timeline.
    ///
    /// This will first try an instant index-based lookup via `details.item_id`,
    /// and then fall back to searching the timeline in reverse for the `details.event_id`
    /// if the index is "stale", meaning the timeline items have changed (e.g., due to pagination)
    /// since the message context menu was opened or the `MessageAction` was received by the `RoomScreen`.
    ///
    /// We search in reverse because it is far more likely that the user is interacting
    /// with an event that is close to the end of the timeline.
    fn find_event_in_timeline<'a>(
        items: &'a Vector<Arc<TimelineItem>>,
        details: &MessageDetails,
    ) -> Option<&'a EventTimelineItem> {
        let Some(target_event_id) = details.event_id() else {
            // A local echo doesn't have an event ID yet, so we can only find it via its index.
            return items.get(details.item_id)?.as_event()
                .filter(|ev| ev.identifier() == details.timeline_event_id);
        };
        if let Some(event) = items.get(details.item_id)
            .and_then(|item| item.as_event())
            .filter(|ev| ev.event_id().is_some_and(|id| id == target_event_id))
        {
            return Some(event);
        }
        let index = index_of_event(items, target_event_id, items.len(), MAX_ITEMS_TO_SEARCH_THROUGH)?;
        items.get(index).and_then(|item| item.as_event())
    }

    /// Registers a pending download for a media transfer (e.g., download, share)
    /// and shows the loading spinner, then calls `start` to kick off the transfer.
    ///
    /// Does nothing if the transfer was already in progress.
    fn begin_media_transfer(
        &mut self,
        cx: &mut Cx,
        portal_list: &PortalListRef,
        info: &DownloadableAttachment,
        kind: TransferKind,
        start: fn(DownloadableAttachment, TimelineUpdateSenderOption),
    ) {
        let Some(tl) = self.tl_state.as_mut() else { return };
        let mxc = media_source_mxc(&info.media_source);
        if tl.pending_downloads.iter().any(|p| &p.mxc == mxc) {
            enqueue_already_downloading_notification();
            return;
        }
        tl.pending_downloads.push(PendingDownload {
            mxc: mxc.clone(),
            state: PendingDownloadState::InProgress,
            kind,
        });
        portal_list.redraw(cx);
        let update_sender = tl.media_cache.timeline_update_sender().cloned();
        start(info.clone(), update_sender);
    }

    /// Handles any [`MessageAction`]s received by this RoomScreen.
    fn handle_message_actions(
        &mut self,
        cx: &mut Cx,
        actions: &ActionsBuf,
        portal_list: &PortalListRef,
        loading_pane: &LoadingPaneRef,
    ) {
        let room_screen_widget_uid = self.widget_uid();
        for action in actions {
            match action.as_widget_action().widget_uid_eq(room_screen_widget_uid).cast_ref() {
                #[cfg(feature = "agent_chat")]
                MessageAction::AgentChatApprovalDecision { details, action } => {
                    self.handle_agent_chat_approval_decision(cx, details, action);
                }
                MessageAction::SelectForward(details) => {
                    if let (Some(tl), Some(selected)) = (&self.tl_state, details.event_id()) {
                        let cutoff = super::chat_actions::cleared_through(tl.kind.room_id());
                        let messages: Vec<_> = tl.items.iter().filter_map(|i| i.as_event())
                            .filter(|e| cutoff.is_none_or(|t| u64::from(e.timestamp().0) > t))
                            .filter_map(ForwardMessage::from_event).collect();
                        if messages.iter().any(|m| &m.event_id == selected) {
                            cx.action(ForwardAction::Select {
                                title: self.room_name_id.as_ref().map(|r| r.display().to_string()).unwrap_or_else(|| "Chat history".into()),
                                messages, selected: selected.clone(),
                            });
                        }
                    }
                }
                MessageAction::React { details, reaction } => {
                    let Some(tl) = self.tl_state.as_ref() else { return };
                    let Some(event) = Self::find_event_in_timeline(&tl.items, details) else {continue};
                    if !tl.user_power.can_send_reaction() {continue;}
                    let reactions = Some(event.reactions());
                    super::event_reaction_list::toggle_reaction(cx, &tl.kind, &details.timeline_event_id, reactions, reaction);
                }
                MessageAction::Reply(details) => {
                    let Some(tl) = self.tl_state.as_ref() else { return };
                    if let Some(event_tl_item) = Self::find_event_in_timeline(&tl.items, details).cloned() {
                        let replied_to_info = EmbeddedEvent::from_timeline_item(&event_tl_item);
                        self.view.room_input_bar(cx, ids!(room_input_bar))
                            .show_replying_to(cx, (event_tl_item, replied_to_info), &tl.kind);
                    }
                    else {
                        enqueue_popup_notification(
                            "Could not find message in timeline to reply to. Please try again.",
                            PopupKind::Error,
                            Some(5.0),
                        );
                        error!("MessageAction::Reply: couldn't find event [{}] {:?} to reply to in room {:?}",
                            details.item_id,
                            details.timeline_event_id,
                            self.room_id(),
                        );
                    }
                }
                MessageAction::ReplyInThread(details) => {
                    let Some(room_name_id) = self.room_name_id.clone() else {
                        error!("BUG: MessageAction::ReplyInThread: room_name_id was None in room {:?}", self.room_id());
                        continue;
                    };
                    // If this message was already part of a thread, use that thread root.
                    // If not, use the message's event ID as the root for a new thread.
                    let Some(thread_root_event_id) = details.thread_root_event_id.clone()
                        .or_else(|| details.event_id().cloned())
                    else {
                        enqueue_popup_notification(
                            "Cannot reply in thread to an unsent message.",
                            PopupKind::Error,
                            Some(5.0),
                        );
                        continue;
                    };
                    let thread_kind = TimelineKind::Thread {
                        room_id: room_name_id.room_id().clone(),
                        thread_root_event_id: thread_root_event_id.clone(),
                    };
                    if self.timeline_kind.as_ref() == Some(&thread_kind) {
                        // We're already viewing this thread, so just focus the input bar.
                        self.focus_input_bar_on_show = true;
                        self.redraw(cx);
                    } else {
                        // Emit an action to open the thread's RoomScreen
                        // and tell it to grab key focus once it's drawn.
                        input_bar_focus::request(cx, thread_kind);
                        cx.widget_action(
                            room_screen_widget_uid,
                            RoomsListAction::Selected(SelectedRoom::Thread {
                                room_name_id,
                                thread_root_event_id,
                            }),
                        );
                    }
                }
                MessageAction::Edit(details) => {
                    let Some(tl) = self.tl_state.as_ref() else { return };
                    if let Some(event_tl_item) = Self::find_event_in_timeline(&tl.items, details) {
                        self.view.room_input_bar(cx, ids!(room_input_bar))
                            .show_editing_pane(
                                cx,
                                event_tl_item.clone(),
                                tl.kind.clone(),
                            );
                    }
                    else {
                        enqueue_popup_notification(
                            "Could not find message in timeline to edit. Please try again.",
                            PopupKind::Error,
                            Some(5.0),
                        );
                        error!("MessageAction::Edit: couldn't find event [{}] {:?} to edit in room {:?}",
                            details.item_id,
                            details.timeline_event_id,
                            self.room_id(),
                        );
                    }
                }
                MessageAction::EditLatest => {
                    let Some(tl) = self.tl_state.as_ref() else { return };
                    if let Some(latest_sent_msg) = tl.items
                        .iter()
                        .rev()
                        .take(MAX_ITEMS_TO_SEARCH_THROUGH)
                        .find_map(|item| item.as_event().filter(|ev| ev.is_editable()).cloned())
                    {
                        self.view.room_input_bar(cx, ids!(room_input_bar))
                            .show_editing_pane(
                                cx,
                                latest_sent_msg,
                                tl.kind.clone(),
                            );
                    }
                    else {
                        enqueue_popup_notification(
                            "No recent message available to edit. Please manually select a message to edit.",
                            PopupKind::Warning,
                            Some(5.0),
                        );
                    }
                }
                MessageAction::Pin(details) => {
                    let Some(tl) = self.tl_state.as_ref() else { return };
                    if let Some(event_id) = details.event_id() {
                        submit_async_request(MatrixRequest::PinEvent {
                            timeline_kind: tl.kind.clone(),
                            event_id: event_id.clone(),
                            pin: true,
                        });
                    } else {
                        enqueue_popup_notification(
                            "This event cannot be pinned.",
                            PopupKind::Error,
                            Some(5.0),
                        );
                    }
                }
                MessageAction::Unpin(details) => {
                    let Some(tl) = self.tl_state.as_ref() else { return };
                    if let Some(event_id) = details.event_id() {
                        submit_async_request(MatrixRequest::PinEvent {
                            timeline_kind: tl.kind.clone(),
                            event_id: event_id.clone(),
                            pin: false,
                        });
                    } else {
                        enqueue_popup_notification(
                            "This event cannot be unpinned.",
                            PopupKind::Error,
                            Some(5.0),
                        );
                    }
                }
                MessageAction::CopySelectedText(text) => {
                    cx.copy_to_clipboard(text);
                }
                MessageAction::CopyText(details) => {
                    let Some(tl) = self.tl_state.as_ref() else { return };
                    if let Some(event_tl_item) = Self::find_event_in_timeline(&tl.items, details) {
                        cx.copy_to_clipboard(&plaintext_body_of_timeline_item(event_tl_item));
                    }
                    else {
                        enqueue_popup_notification(
                            "Could not find message in timeline to copy text from. Please try again.",
                            PopupKind::Error,
                            Some(5.0),
                        );
                        error!("MessageAction::CopyText: couldn't find event [{}] {:?} to copy text from in room {}",
                            details.item_id,
                            details.timeline_event_id,
                            tl.kind.room_id(),
                        );
                    }
                }
                #[cfg(feature = "agent_chat")]
                MessageAction::ExportAnswer { details, pdf } => {
                    let Some(tl) = self.tl_state.as_ref() else { continue };
                    if let Some(event) = Self::find_event_in_timeline(&tl.items, details) {
                        crate::agent_chat::answer_export::open(plaintext_body_of_timeline_item(event), *pdf);
                    } else {
                        enqueue_popup_notification(crate::i18n::tr("Could not find the answer to export. Please try again."), PopupKind::Error, Some(5.0));
                    }
                }
                MessageAction::CopyHtml(details) => {
                    let Some(tl) = self.tl_state.as_ref() else { return };
                    // The logic for getting the formatted body of a message is the same
                    // as the logic used in `populate_message_view()`.
                    let mut success = false;
                    if let Some(event_tl_item) = Self::find_event_in_timeline(&tl.items, details) {
                        if let Some(message) = event_tl_item.content().as_message() {
                            match message.msgtype() {
                                MessageType::Text(TextMessageEventContent { formatted: Some(FormattedBody { body, .. }), .. })
                                | MessageType::Notice(NoticeMessageEventContent { formatted: Some(FormattedBody { body, .. }), .. })
                                | MessageType::Emote(EmoteMessageEventContent { formatted: Some(FormattedBody { body, .. }), .. })
                                | MessageType::Image(ImageMessageEventContent { formatted: Some(FormattedBody { body, .. }), .. })
                                | MessageType::File(FileMessageEventContent { formatted: Some(FormattedBody { body, .. }), .. })
                                | MessageType::Audio(AudioMessageEventContent { formatted: Some(FormattedBody { body, .. }), .. })
                                | MessageType::Video(VideoMessageEventContent { formatted: Some(FormattedBody { body, .. }), .. })
                                | MessageType::VerificationRequest(KeyVerificationRequestEventContent { formatted: Some(FormattedBody { body, .. }), .. }) =>
                                {
                                    cx.copy_to_clipboard(body);
                                    success = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    if !success {
                        enqueue_popup_notification(
                            "Could not find message in timeline to copy HTML from. Please try again.",
                            PopupKind::Error,
                            Some(5.0),
                        );
                        error!("MessageAction::CopyHtml: couldn't find event [{}] {:?} to copy HTML from in room {}",
                            details.item_id,
                            details.timeline_event_id,
                            tl.kind.room_id(),
                        );
                    }
                }
                MessageAction::CopyLink(details) => {
                    let Some(tl) = self.tl_state.as_ref() else { return };
                    if let Some(event_id) = details.event_id() {
                        let matrix_to_uri = tl.kind.room_id().matrix_to_event_uri(event_id.clone());
                        cx.copy_to_clipboard(&matrix_to_uri.to_string());
                    } else {
                        enqueue_popup_notification(
                            "Couldn't create permalink to message. Please try again.",
                            PopupKind::Error,
                            Some(5.0),
                        );
                        error!("MessageAction::CopyLink: no `event_id`: [{}] {:?} in room {}",
                            details.item_id,
                            details.timeline_event_id,
                            tl.kind.room_id(),
                        );
                    }
                }
                MessageAction::ViewSource(details) => {
                    let Some(tl) = self.tl_state.as_ref() else { continue };
                    let Some(event_tl_item) = Self::find_event_in_timeline(&tl.items, details) else {
                        enqueue_popup_notification(
                            "Could not find message in timeline to view source.",
                            PopupKind::Error,
                            Some(5.0),
                        );
                        continue;
                    };
                    // Get the latest JSON from the event and pretty-print it
                    let latest_json: Option<String> = event_tl_item
                        .latest_json()
                        .and_then(|raw_event| serde_json::to_value(raw_event).ok())
                        .and_then(|value| serde_json::to_string_pretty(&value).ok());

                    let event_id = event_tl_item.event_id().map(|e| e.to_owned());

                    cx.action(super::event_source_modal::EventSourceModalAction::Open {
                        room_id: tl.kind.room_id().clone(),
                        event_id,
                        latest_json,
                    });
                }
                MessageAction::JumpToRelated(details) => {
                    let Some(related_event_id) = details.related_event_id.as_ref() else {
                        error!("BUG: MessageAction::JumpToRelated had no related event ID.\n{details:#?}");
                        enqueue_popup_notification(
                            "Could not find related message or event in timeline.",
                            PopupKind::Error,
                            Some(5.0),
                        );
                        continue;
                    };
                    // Get the sender of the replied-to event so we can show it in the loading pane.
                    let replied_to_sender_and_room = self.tl_state.as_ref().and_then(|tl| {
                        let sender = tl.items.get(details.item_id)
                            .and_then(|item| item.as_event())
                            .and_then(|ev| match ev.content() {
                                TimelineItemContent::MsgLike(msg_like) => msg_like.in_reply_to.as_ref(),
                                _ => None,
                            })
                            .and_then(|reply| match &reply.event {
                                TimelineDetails::Ready(replied_to) => Some(replied_to.sender.clone()),
                                _ => None,
                            })?;
                        Some((sender, tl.kind.room_id().clone()))
                    });
                    let searching_for = match replied_to_sender_and_room {
                        Some((sender, room_id)) => format!(
                            "the message from {}", display_name_or_user_id(cx, &room_id, sender),
                        ),
                        None => String::from("the replied-to message"),
                    };
                    self.jump_to_event(
                        cx,
                        related_event_id,
                        Some(details.item_id),
                        searching_for,
                        portal_list,
                        loading_pane
                    );
                }
                MessageAction::ToggleReplyPreviewExpanded(message_id) => {
                    if let Some(tl) = self.tl_state.as_mut() {
                        if !tl.expanded_reply_previews.remove(message_id) {
                            tl.expanded_reply_previews.insert(message_id.clone());
                        }
                    }

                    // If we collapsed the preview, redraw until the list fills the viewport again.
                    self.relayout_redraws_left = 12; // but not more than 12 times
                    self.relayout_last_first_id = usize::MAX;
                    self.redraw(cx);
                }
                MessageAction::JumpToEvent(event_id) => {
                    self.jump_to_event(
                        cx,
                        event_id,
                        None,
                        String::from("the message you're replying to"),
                        portal_list,
                        loading_pane
                    );
                }
                MessageAction::OpenThread(thread_root_event_id) => {
                    let Some(room_name_id) = self.room_name_id.as_ref().cloned() else {
                        error!("### ERROR: MessageAction::OpenThread: thread_root_event_id: {thread_root_event_id}, but room_name_id was None!");
                        continue
                    };
                    cx.widget_action(
                        room_screen_widget_uid, 
                        RoomsListAction::Selected(SelectedRoom::Thread {
                            room_name_id,
                            thread_root_event_id: thread_root_event_id.clone(),
                        }),
                    );
                }
                MessageAction::Redact(details) => {
                    let Some(tl) = self.tl_state.as_ref() else {return};
                    let Some(event) = Self::find_event_in_timeline(&tl.items, details) else {continue};
                    let timeline_event_id = details.timeline_event_id.clone();
                    let timeline_kind = tl.kind.clone();
                    if matches!(timeline_event_id, TimelineEventItemId::TransactionId(_)) {
                        submit_async_request(MatrixRequest::RedactMessage {timeline_kind, timeline_event_id, reason: None});
                        continue;
                    }
                    if event.is_own() && !tl.user_power.can_redact_own()
                        || !event.is_own() && !tl.user_power.can_redact_others() {continue;}
                    let sender_name = (!event.is_own()).then(|| display_name_or_user_id(cx, tl.kind.room_id(), event.sender().to_owned()));
                    cx.action(ModerationModalAction::Open(ModerationRequest::DeleteMessage {timeline_kind, timeline_event_id, sender_name}));
                }
                MessageAction::RetrySend(details) => {
                    let Some(tl) = self.tl_state.as_ref() else { return };
                    submit_async_request(MatrixRequest::RetrySend {
                        timeline_kind: tl.kind.clone(),
                        timeline_event_id: details.timeline_event_id.clone(),
                    });
                }
                MessageAction::Report(details) => {
                    let Some(tl) = self.tl_state.as_ref() else {return};
                    if Self::find_event_in_timeline(&tl.items, details).is_none() {continue;}
                    let Some(event_id) = details.event_id() else {continue};
                    cx.action(ModerationModalAction::Open(ModerationRequest::Report(ReportTarget {
                        room_id: tl.kind.room_id().clone(), event_id: event_id.clone(),
                    })));
                }

                MessageAction::DownloadAttachment(info) => {
                    let is_previewable_image = info.kind == DownloadKind::Image
                        && info.size.is_none_or(|s| s <= crate::memory_budget::IMAGE_FILE_BYTES as u64)
                        && !self.tl_state.as_ref().is_some_and(|tl| {
                            tl.media_cache.is_failed_too_large(&info.media_source)
                                || tl.media_cache.get_loaded_file(&info.media_source).is_some()
                        });
                    if is_previewable_image {
                        self.load_image_in_place(cx, portal_list, info.media_source.clone(), None);
                    } else {
                        self.begin_media_transfer(cx, portal_list, info, TransferKind::Download, start_attachment_download);
                    }
                }
                MessageAction::PreviewAttachment(info) => {
                    use crate::shared::attachment_download::{start_document_preview, start_markdown_preview, start_media_playback, start_theme_preview};
                    let preview = match info.kind {
                        DownloadKind::Theme => start_theme_preview,
                        DownloadKind::Markdown => start_markdown_preview,
                        kind if kind.can_play() => start_media_playback,
                        kind if kind.can_preview() => start_document_preview,
                        _ => continue,
                    };
                    self.begin_media_transfer(cx, portal_list, info, TransferKind::Preview, preview);
                }
                MessageAction::ShareAttachment(info) => {
                    self.begin_media_transfer(cx, portal_list, info, TransferKind::Share, start_attachment_share);
                }
                MessageAction::CancelDownload(mxc) => {
                    submit_async_request(MatrixRequest::CancelDownload(mxc.clone()));
                    if let Some(tl) = self.tl_state.as_mut()
                        && let Some(i) = tl.pending_downloads.iter().position(|p| &p.mxc == mxc)
                    {
                        tl.pending_downloads.swap_remove(i);
                        portal_list.redraw(cx);
                    }
                }
                // This is handled within the Message widget itself.
                MessageAction::HighlightMessage(..) => { }
                // This is handled by the top-level App itself.
                MessageAction::OpenMessageContextMenu { .. } => { }
                // This isn't yet handled, as we need to completely redesign it.
                MessageAction::ActionBarOpen { .. } => { }
                // This isn't yet handled, as we need to completely redesign it.
                MessageAction::ActionBarClose => { }
                MessageAction::None => { }
            }
        }
    }

    /// Jumps to the target event ID in this timeline by smooth scrolling to it.
    ///
    /// This function searches backwards from the given `max_tl_idx` in the timeline
    /// for the given `event_id`. If found, it smooth-scrolls the portal list to that event.
    /// If not found, it displays the loading pane and starts a background search for the event.
    fn jump_to_event(
        &mut self,
        cx: &mut Cx,
        target_event_id: &OwnedEventId,
        max_tl_idx: Option<usize>,
        searching_for: String,
        portal_list: &PortalListRef,
        loading_pane: &LoadingPaneRef,
    ) {
        // Jumping to an event isn't really a user scroll action, so don't send read receipts based on jumps.
        self.read_receipt_state.cancel_timer(cx);
        self.read_receipt_state.auto.on_history_view();
        let Some(tl) = self.tl_state.as_mut() else { return };
        let max_tl_idx = max_tl_idx.unwrap_or_else(|| tl.items.len());

        // Attempt to find the index of replied-to message in the timeline.
        // Start from the current item's index (`tl_idx`) and search backwards,
        // since we know the related message must come before the current item.
        let related_msg_tl_index = index_of_event(&tl.items, target_event_id, max_tl_idx, MAX_ITEMS_TO_SEARCH_THROUGH);

        if let Some(index) = related_msg_tl_index {
            // A search, receipt or reply jump must reveal a target inside a folded run.
            let cleared_through = super::chat_actions::cleared_through(tl.kind.room_id());
            tl.refresh_system_update_groups(cleared_through);
            if let Some(group) = tl.system_update_groups.as_ref().and_then(|groups| groups.group_at(index))
                && !group.expanded
                && let Some(event) = tl.items[group.range.start].as_event()
            {
                tl.expanded_system_updates.insert(event.identifier());
                tl.system_update_groups = None;
                cx.redraw_all();
            }
            // log!("The related message {replied_to_event} was immediately found in room {}, scrolling to from index {reply_message_item_id} --> {index} (first ID {}).", tl.kind.room_id(), portal_list.first_id());
            let speed = 50.0;
            portal_list.smooth_scroll_to(cx, index, speed, None, 10.0);
            // start highlight animation.
            tl.message_highlight_animation_state = MessageHighlightAnimationState::Pending {
                item_id: index
            };
        } else {
            log!("The related event {target_event_id} wasn't immediately available in room {}, searching for it in the background...", tl.kind.room_id());
            cx.stop_timer(self.jump_search_timer);
            self.jump_search_timer = Timer::empty();
            // The main logic is handled in `process_timeline_updates()`, the only
            // place where we receive updates to the timeline from background tasks.
            loading_pane.start_search(
                cx,
                target_event_id.clone(),
                searching_for,
                tl.kind.desc(),
                tl.request_sender.clone(),
            );

            tl.request_sender.send_if_modified(|req| {
                if let Some(existing) = req.backwards_paginate.iter_mut().find(|r| &r.room_id == tl.kind.room_id()) {
                    warning!("Unexpected: room {} already had an existing timeline request in progress, event: {:?}", tl.kind.room_id(), existing.target_event_id);
                    // We might as well re-use this existing request...
                    existing.target_event_id = target_event_id.clone();
                } else {
                    req.backwards_paginate.push(BackwardsPaginateUntilEventRequest {
                        room_id: tl.kind.room_id().clone(),
                        target_event_id: target_event_id.clone(),
                        // avoid re-searching through items we already searched through.
                        starting_index: max_tl_idx.saturating_sub(MAX_ITEMS_TO_SEARCH_THROUGH),
                        current_tl_len: tl.items.len(),
                    });
                }
                true
            });

            // Don't unconditionally start backwards pagination here, because we want to give the
            // background `timeline_subscriber_handler` task a chance to process the request first
            // and search our locally-known timeline history for the replied-to message.
        }
        self.redraw(cx);
    }

    /// Shows the user profile sliding pane with the given avatar info.
    fn show_user_profile(
        &mut self,
        cx: &mut Cx,
        pane: &UserProfileSlidingPaneRef,
        info: UserProfilePaneInfo,
    ) {
        // TODO(R4): over budget; desktop profiles open in the right-hand region (see `profile_route`).
        if crate::profile::profile_route::open_in_side(cx, info.clone()) { return; }
        pane.set_info(cx, info);
        pane.show(cx);
        self.redraw(cx);
    }

    /// Invoke this when this timeline is being shown,
    /// e.g., when the user navigates to this timeline.
    fn show_timeline(&mut self, cx: &mut Cx) {
        let kind = self.timeline_kind.clone()
            .expect("BUG: Timeline::show_timeline(): no timeline_kind was set.");
        let room_id = kind.room_id().clone();
        let owner = self.widget_uid();
        self.timeline_epoch = crate::account_session::epoch();
        crate::sliding_sync::note_timeline_interest(&kind, owner, true);

        let (mut tl_state, is_first_time_being_loaded) = match timeline_state_store::take(cx, &kind, owner) {
            timeline_state_store::TakeResult::Taken(existing) => (existing, false),
            timeline_state_store::TakeResult::AlreadyTaken { owner: current_owner } => {
                error!("RoomScreen::show_timeline(): timeline {kind} is already taken by widget {current_owner:?}");
                return;
            }
            timeline_state_store::TakeResult::Missing => {
                let Some(timeline_endpoints) = take_timeline_endpoints(&kind) else {
                    if let Some(thread_root_event_id) = kind.thread_root_event_id() {
                        submit_async_request(MatrixRequest::CreateThreadTimeline {
                            room_id: room_id.clone(),
                            thread_root_event_id: thread_root_event_id.clone(),
                        });
                        return;
                    }
                    return;
                };
                let TimelineEndpoints {
                    update_receiver,
                    update_sender,
                    request_sender,
                    successor_room,
                    is_encrypted,
                } = timeline_endpoints;

                // Start with the basic tombstone info, and fetch the full details
                // if the room has been tombstoned.
                let tombstone_info = if let Some(sr) = successor_room {
                    submit_async_request(MatrixRequest::GetSuccessorRoomDetails {
                        tombstoned_room_id: room_id.clone(),
                    });
                    Some(SuccessorRoomDetails::Basic(sr))
                } else {
                    None
                };

                let tl_state = TimelineUiState {
                    kind,
                    // Initially, we assume the user has all power levels by default.
                    // This avoids unexpectedly hiding any UI elements that should be visible to the user.
                    // This doesn't mean that the user can actually perform all actions;
                    // the power levels will be updated from the homeserver once the room is opened.
                    user_power: UserPowerLevels::assumed_until_fetched(),
                    is_encrypted,
                    // Room members start as None and get populated when fetched from the server
                    room_members: None,
                    // We assume timelines being viewed for the first time haven't been fully paginated.
                    fully_paginated: false,
                    is_paginating: false,
                    items: Vector::new(),
                    index_of_last_own_sent: None,
                    index_of_first_own_failed: None,
                    content_drawn_since_last_update: RangeSet::new(),
                    profile_drawn_since_last_update: RangeSet::new(),
                    update_receiver,
                    request_sender,
                    media_cache: MediaCache::new(Some(update_sender.clone())),
                    link_preview_cache: LinkPreviewCache::new(Some(update_sender)),
                    fetched_thread_summaries: HashMap::new(),
                    pending_thread_summary_fetches: HashSet::new(),
                    saved_state: SavedState::default(),
                    message_highlight_animation_state: MessageHighlightAnimationState::default(),
                    pending_reached_start: false,
                    num_backwards_pagination_rounds_without_progress: 0,
                    last_sent_read_receipt: None,
                    last_sent_fully_read: None,
                    tombstone_info,
                    pending_downloads: SmallVec::new(),
                    expanded_reply_previews: HashSet::new(),
                    explicitly_requested_images: HashSet::new(),
                    expanded_system_updates: HashSet::new(),
                    system_update_groups: None,
                    #[cfg(feature = "agent_chat")]
                    agent_chat_approvals: ApprovalUiState::default(),
                    #[cfg(feature = "agent_chat")]
                    agent_chat_expiry_timer: Timer::empty(),
                    #[cfg(feature = "agent_chat")]
                    agent_chat_expiry_deadline_millis: None,
                };
                timeline_state_store::mark_taken(cx, &tl_state.kind, owner);
                (tl_state, true)
            }
        };

        // A retained or newly built timeline is sufficient even when the sidebar
        // hasn't consumed its room-list update yet.
        self.is_loaded = true;
        self.restore.clear(cx);
        self.view.restore_status_view(cx, ids!(restore_status_view)).set_visible(cx, false);

        // Kick off a back pagination request if it's the first time loading this room,
        // because we want to show the user some messages as soon as possible
        // when they first open the room, and there might not be any messages yet.
        if is_first_time_being_loaded {
            if !tl_state.fully_paginated && !tl_state.is_paginating {
                log!("Sending a first-time backwards pagination request for {}", tl_state.kind);
                tl_state.is_paginating = true;
                submit_async_request(MatrixRequest::PaginateTimeline {
                    timeline_kind: tl_state.kind.clone(),
                    num_events: 50,
                    direction: PaginationDirection::Backwards,
                });
            }

            // Even though we specify that room member profiles should be lazy-loaded,
            // the matrix server still doesn't consistently send them to our client properly.
            // So we kick off a request to fetch the room members here upon first viewing the room.
            submit_async_request(MatrixRequest::SyncRoomMemberList {
                timeline_kind: tl_state.kind.clone(),
            });
        }

        // Clear the previous room's typing notice and stop its animation.
        self.view.typing_notice(cx, ids!(typing_notice)).clear(cx);
        self.view.identity_reset_banner(cx, ids!(identity_reset_banner)).show_or_hide(cx, None);
        // If the room is loaded, we need to get a few key states:
        // 1. Get the current user's power levels for this room so that we can
        //    show/hide UI elements based on the user's permissions.
        // 2. Get the list of members in this room (from the SDK's local cache).
        // 3. Subscribe to our own user's read receipts so that unread counts
        //    refresh when our read position advances (from any device).
        // 4. Subscribe to typing notices again, now that the room is being shown.
        if self.is_loaded {
            submit_async_request(MatrixRequest::GetRoomPowerLevels {
                room_id: tl_state.kind.room_id().clone(),
            });
            submit_async_request(MatrixRequest::GetRoomMembers {
                timeline_kind: tl_state.kind.clone(),
                memberships: matrix_sdk::RoomMemberships::JOIN,
                // Fetch from the local cache, as we already requested to sync
                // the room members from the homeserver above.
                local_only: true,
            });
            // Only main room timelines can subscribe to typing notices, pinned events,
            // and read receipt changes (the SDK has no per-thread unread counts).
            if matches!(tl_state.kind, TimelineKind::MainRoom { .. }) {
                subscribe_to_room_updates(&tl_state.kind, true);
                // The matrix spec says that opening a room should clear the marked-as-unread flag.
                if cx.global::<AppPreferencesGlobal>().0.mark_as_read_behavior != MarkAsReadBehavior::Manual {
                    submit_async_request(MatrixRequest::SetUnreadFlag {
                        room_id: room_id.clone(),
                        mark_as_unread: false,
                    });
                }
            }
        }

        let restored_in_history = tl_state.saved_state.first_index_and_scroll.is_some()
            && !tl_state.saved_state.was_at_end;
        // Now, restore the visual state of this timeline from its previously-saved state.
        self.restore_state(cx, &mut tl_state);

        // Store the tl_state for this room into this RoomScreen widget,
        // such that it can be accessed in future functions like event/draw handlers.
        self.tl_state = Some(tl_state);

        // Tell the background subscriber that this timeline is now open (if it was previously closed).
        if let Some(tl) = self.tl_state.as_ref() {
            crate::sliding_sync::update_timeline_visibility(&tl.kind, &tl.update_receiver, &tl.request_sender, true);
        }

        let list = self.portal_list(cx, ids!(list));
        self.read_receipt_state.on_timeline_shown(&list);
        // Reopening where the user left off in earlier messages isn't reading the new ones.
        if restored_in_history || self.pending_history_jump.is_some() {
            self.read_receipt_state.auto.on_history_view();
        }

        // Now that we have restored the TimelineUiState into this RoomScreen widget,
        // we can proceed to processing pending background updates.
        // We first need to check that we have the latest endpoints, to get the latest updates.
        self.reconnect_timeline_endpoints(cx, false);
        self.process_timeline_updates(cx, &list);

        self.redraw(cx);
    }

    /// Sets this timeline's endpoints to the latest ones created by the backend task,
    /// if there are any new ones.
    ///
    /// `take_timeline_endpoints()` only returns `Some` when a fresh unclaimed channel exists,
    /// so it's safe to call this repeatedly as a check.
    fn reconnect_timeline_endpoints(&mut self, cx: &mut Cx, resubscribe: bool) {
        let Some(tl) = self.tl_state.as_mut() else { return };
        // An invalidated state means we destructed the timeline on purpose
        // (e.g., for a left/banned room or a closed thread),
        // so don't take the endpoints for it even if they're available.
        if timeline_state_store::is_invalidated(&tl.kind) {
            return;
        }
        let Some(TimelineEndpoints {
            update_sender,
            update_receiver,
            request_sender,
            successor_room,
            is_encrypted,
        }) = take_timeline_endpoints(&tl.kind) else {
            // If a room timeline was rebuilt, its thread timelines were also dropped,
            // so we need to ask the backend to recreate them for us.
            if let Some(thread_root_event_id) = tl.kind.thread_root_event_id() {
                submit_async_request(MatrixRequest::CreateThreadTimeline {
                    room_id: tl.kind.room_id().clone(),
                    thread_root_event_id: thread_root_event_id.clone(),
                });
            }
            return;
        };

        log!("Reconnecting timeline {} to its newly-created backend channel.", tl.kind);

        // Transfer over any pending jump-to-event searches so it isn't silently dropped.
        let mut pending_searches = Vec::new();
        tl.request_sender.send_if_modified(|req| {
            pending_searches = std::mem::take(&mut req.backwards_paginate);
            false
        });
        tl.update_receiver = update_receiver;
        tl.request_sender = request_sender;
        if !pending_searches.is_empty() {
            tl.request_sender.send_if_modified(|req| {
                req.backwards_paginate = pending_searches;
                true
            });
        }
        tl.media_cache.set_timeline_update_sender(update_sender.clone());
        tl.link_preview_cache.set_timeline_update_sender(update_sender);
        tl.is_encrypted = is_encrypted;
        if tl.tombstone_info.is_none() && let Some(successor_room) = successor_room {
            submit_async_request(MatrixRequest::GetSuccessorRoomDetails {
                tombstoned_room_id: tl.kind.room_id().clone(),
            });
            tl.tombstone_info = Some(SuccessorRoomDetails::Basic(successor_room));
        }
        // If `tl_state` was Some here, it means the timeline is being shown (it's visible),
        // so inform the subscribers of that status.
        crate::sliding_sync::update_timeline_visibility(&tl.kind, &tl.update_receiver, &tl.request_sender, true);
        let reconnected_sender = tl.request_sender.clone();
        let timeline_kind = tl.kind.clone();
        // Re-subscribe to things needed for this main room timeline to be properly updated
        // while it's open. The previously-created async tasks for these things are either dead
        // or still running but with the old channel endpoints, so they're useless either way.
        if resubscribe {
            subscribe_to_room_updates(&timeline_kind, true);
        }
        let loading_pane = self.loading_pane(cx, ids!(loading_pane));
        // Also update the loading pane's timeline request sender.
        loading_pane.set_timeline_request_sender(reconnected_sender);
        // If the loading pane was searching for an older event, the in-progress pagination request
        // might've been cancelled while the timeline was being re-created. So we restart it here.
        if loading_pane.is_searching() {
            if let Some(tl) = self.tl_state.as_mut() {
                tl.is_paginating = true;
            }
            submit_async_request(MatrixRequest::PaginateTimeline {
                timeline_kind,
                num_events: 50,
                direction: PaginationDirection::Backwards,
            });
        }
        // The bkgd upload task still holds the old channel endpoints, so let the upload
        // progress view deal with whatever upload it was showing.
        self.view.room_input_bar(cx, ids!(room_input_bar)).on_timeline_reconnected(cx);
        self.redraw(cx);
    }

    /// Invoke this when this RoomScreen/timeline is being hidden or no longer being shown.
    fn hide_timeline(&mut self) {
        let Some(timeline_kind) = self.timeline_kind.clone() else { return };
        // A retained tab can drop after teardown, even after another account
        // has opened the same room. Its draft and subscriptions belong to it.
        if self.timeline_epoch != crate::account_session::epoch()
            || (self.tl_state.is_some() && !timeline_state_store::owns(&timeline_kind, self.widget_uid()))
        {
            self.tl_state = None;
            return;
        }
        crate::sliding_sync::note_timeline_interest(&timeline_kind, self.widget_uid(), false);
        if self.tl_state.is_none() {
            crate::sliding_sync::retire_hidden_timeline(&timeline_kind);
            return;
        }

        // Don't send read receipts if we're hiding the timeline.
        // (Callers with a `cx` flush the due ones first, see `flush_read_receipts_before_hide`.)
        self.read_receipt_state.clear();
        self.read_receipt_state.auto.on_hidden();
        // Closing/hiding the room should cancel any pending jump/search.
        self.pending_read_receipt_jump = None;
        self.matrix_link_ticket = None;
        self.pending_history_jump = None;
        self.history_jump_started = false;
        self.jump_search_timer = Timer::empty();
        // Live approval deadlines are re-tracked when the timeline is shown again.
        #[cfg(feature = "agent_chat")]
        if let Some(tl) = self.tl_state.as_mut() {
            tl.agent_chat_expiry_timer = Timer::empty();
            tl.agent_chat_expiry_deadline_millis = None;
        }

        // Tell the background subscriber that this timeline is now closed.
        if let Some(tl) = self.tl_state.as_ref() {
            crate::sliding_sync::update_timeline_visibility(&tl.kind, &tl.update_receiver, &tl.request_sender, false);
        }

        self.save_state();
        crate::sliding_sync::retire_hidden_timeline(&timeline_kind);

        // When closing a room view, we do the following with non-persistent states.
        // (This should be the inverse of what's done in `show_timeline()`.)
        // * Unsubscribe from typing notices, since we don't care about them
        //   when a given room isn't visible.
        // * Unsubscribe from updates to this room's pinned events, for the same reason.
        // * Unsubscribe from updates to our own user's read receipts, for the same reason.
        subscribe_to_room_updates(&timeline_kind, false);
    }

    /// Removes the current room's visual UI state from this widget
    /// and saves it to the timeline state store such that it can be restored later.
    ///
    /// Note: after calling this function, the widget's `tl_state` will be `None`.
    fn save_state(&mut self) {
        let Some(mut tl) = self.tl_state.take() else {
            error!("Timeline::save_state(): skipping due to missing state, room {:?}, {:?}", self.timeline_kind, self.room_name_id.as_ref().map(|r| r.display_name()));
            return;
        };

        let portal_list = self.child_by_path(ids!(timeline.list)).as_portal_list();
        let room_input_bar = self.child_by_path(ids!(room_input_bar)).as_room_input_bar();
        log!("Saving state for room {:?}\n\t{:?}\n\tfirst_id: {:?}, scroll: {}", self.room_name_id.as_ref().map(|r| r.display_name()), self.timeline_kind, portal_list.first_id(), portal_list.scroll_position());
        let state = SavedState {
            anchor: tl.items.iter().skip(portal_list.first_id()).find_map(|item| item.as_event().and_then(|event| event.event_id()).map(ToOwned::to_owned)),
            first_index_and_scroll: Some((portal_list.first_id(), portal_list.scroll_position())),
            was_at_end: portal_list.is_at_end(),
            room_input_bar_state: room_input_bar.save_state(),
        };
        tl.saved_state = state;
        // Clear room_members to avoid wasting memory (in case this room is never re-opened).
        tl.room_members = None;
        // Store this Timeline's `TimelineUiState` until a RoomScreen shows it again.
        timeline_state_store::put_back(self.widget_uid(), tl);
    }

    /// Restores the previously-saved visual UI state of this room.
    ///
    /// Note: this accepts a direct reference to the timeline's UI state,
    /// so this function must not try to re-obtain it by accessing `self.tl_state`.
    fn restore_state(&mut self, cx: &mut Cx, tl_state: &mut TimelineUiState) {
        let SavedState {
            first_index_and_scroll,
            was_at_end,
            anchor,
            room_input_bar_state,
        } = &mut tl_state.saved_state;

        // 1. Restore the position of the timeline.
        let portal_list = self.portal_list(cx, ids!(timeline.list));
        if let Some((first_index, scroll_from_first_id)) = first_index_and_scroll {
            log!("Restoring state for room {:?}: first_id: {:?}, scroll: {}", self.room_name_id, first_index, scroll_from_first_id);
            portal_list.set_first_id_and_scroll(*first_index, *scroll_from_first_id);
            portal_list.set_tail_range(*was_at_end);
        } else {
            // If the first index is not set, then the timeline has not yet been scrolled by the user,
            // so we reset the portal list's scroll position and set it to "tail" (track) the bottom.
            // The explicit reset is necessary when the same RoomScreen widget is reused for a
            // different room (e.g., via stack navigation view alternation), otherwise the portal list
            // would retain the previous room's scroll position which may be out of bounds.
            log!("Restoring state for room {:?}: first_id: None, scroll: None", self.room_name_id);
            portal_list.set_first_id_and_scroll(0, 0.0);
            portal_list.set_tail_range(true);
        }

        if tl_state.items.is_empty() && !*was_at_end {
            self.pending_history_jump = anchor.clone();
            self.history_jump_started = false;
        }
        // 2. Restore the state of the room input bar.
        let room_input_bar = self.child_by_path(ids!(room_input_bar)).as_room_input_bar();
        let saved_room_input_bar_state = std::mem::take(room_input_bar_state);
        room_input_bar.restore_state(
            cx,
            tl_state.kind.clone(),
            saved_room_input_bar_state,
            tl_state.user_power,
            tl_state.tombstone_info.as_ref(),
            tl_state.is_encrypted,
        );
    }

    /// The request for the room's history that is this screen's to answer: one its own
    /// controls made (the buttons of its header, or one of its two information panels,
    /// which say so with an action of their own that the app doesn't hear), or one made
    /// elsewhere for the room whose own timeline this screen shows.
    fn room_history_request(&mut self, cx: &mut Cx, actions: &Actions) -> Option<(RoomNameId, super::room_history::HistoryFilter)> {
        use super::room_history::{HistoryFilter, RoomHistoryAction};
        let search = self.view.navigation_bar_button(cx, ids!(desktop_history_search)).clicked(actions);
        let media = self.view.navigation_bar_button(cx, ids!(desktop_history_media)).clicked(actions);
        if search || media {
            return Some((self.room_name_id.clone()?, if search {HistoryFilter::Messages} else {HistoryFilter::Media}));
        }
        let panels = [
            self.view.widget(cx, ids!(desktop_chat_info)).widget_uid(),
            self.view.widget(cx, ids!(compact_chat_info)).widget_uid(),
        ];
        let own_room = match &self.timeline_kind {
            Some(TimelineKind::MainRoom {room_id}) => Some(room_id),
            _ => None,
        };
        actions.iter().find_map(|action| match action.as_widget_action() {
            Some(action) if panels.contains(&action.widget_uid) => match action.action.downcast_ref() {
                Some(RoomHistoryAction::Open {room, filter}) => Some((room.clone(), *filter)),
                _ => None,
            },
            Some(_) => None,
            None => match action.downcast_ref() {
                Some(RoomHistoryAction::OpenInRoom {room, filter}) if own_room == Some(room.room_id()) => Some((room.clone(), *filter)),
                _ => None,
            },
        })
    }

    /// Shows the room's history over this screen's timeline: on a desktop the view that
    /// covers the whole window would also cover the room list beside the chat.
    fn open_room_history(&mut self, cx: &mut Cx, room: &RoomNameId, filter: super::room_history::HistoryFilter) {
        use super::room_history::RoomHistoryPanelWidgetExt;
        self.view.room_history_panel(cx, ids!(history_overlay.history_panel)).open_in_place(cx, room, filter);
        self.view.view(cx, ids!(history_overlay)).set_visible(cx, true);
        self.view.redraw(cx);
    }

    /// Takes the room's history off this screen and drops what it had loaded.
    fn close_room_history(&mut self, cx: &mut Cx) {
        use super::room_history::RoomHistoryPanelWidgetExt;
        let overlay = self.view.view(cx, ids!(history_overlay));
        if !overlay.visible() { return }
        self.view.room_history_panel(cx, ids!(history_overlay.history_panel)).close_in_place();
        overlay.set_visible(cx, false);
        self.view.redraw(cx);
    }

    /// Sets this `RoomScreen` widget to display the timeline for the given room.
    /// Opens, closes or dismisses the desktop chat info panel.
    fn handle_desktop_chat_info(&mut self, cx: &mut Cx, event: &Event) {
        // The room's history is this screen's to show with or without the desktop header.
        if let Event::Actions(actions) = event {
            use super::room_history::RoomHistoryPanelWidgetExt;
            // Only the panel of this screen closes this screen's history.
            if self.view.room_history_panel(cx, ids!(history_overlay.history_panel)).take_close_request() {
                self.close_room_history(cx);
            }
            if let Some((room, filter)) = self.room_history_request(cx, actions) {
                self.open_room_history(cx, &room, filter);
                return;
            }
        }
        if !self.view.view(cx, ids!(desktop_chat_header)).visible() { return; }
        let room_id = self.room_name_id.as_ref().map(|r| r.room_id().clone());
        if let Event::Actions(actions) = event
            && call_link::handle_call_button(&self.view.navigation_bar_button(cx, ids!(desktop_call_button)), actions, room_id.as_deref()) { return; }
        if let Event::Actions(actions) = event
            && self.view.navigation_bar_button(cx, ids!(desktop_chat_info_button)).clicked(actions) {
            self.set_desktop_chat_info_visible(cx, !self.chat_info_requested);
            return;
        }
        if self.chat_info_inline || !self.chat_info_requested { return; }
        let dismiss = match event {
            Event::KeyDown(KeyEvent {key_code: KeyCode::Escape, ..}) => true,
            Event::MouseDown(e) if !self.view.user_profile_sliding_pane(cx, ids!(user_profile_sliding_pane)).is_currently_shown(cx) => {
                let card = self.view.view(cx, ids!(compact_chat_info_card)).area().rect(cx);
                let button = self.view.navigation_bar_button(cx, ids!(desktop_chat_info_button)).area().rect(cx);
                self.view.area().rect(cx).contains(e.abs) && !card.contains(e.abs) && !button.contains(e.abs)
            }
            _ => false,
        };
        if dismiss { self.set_desktop_chat_info_visible(cx, false); }
    }
    fn info_panel_id(&self) -> &'static [LiveId] {
        if self.chat_info_inline {ids!(desktop_chat_info_panel)} else {ids!(compact_chat_info_panel)}
    }
    fn is_over_desktop_chat_info(&self, cx: &mut Cx, event: &Event) -> bool {
        let abs = match event { Event::Scroll(e) => e.abs, Event::MouseDown(e) => e.abs,
            Event::MouseMove(e) => e.abs, Event::MouseUp(e) => e.abs, _ => return false };
        let id = if self.chat_info_inline {ids!(desktop_chat_info_card)} else {ids!(compact_chat_info_card)};
        self.view.view(cx, self.info_panel_id()).visible() && self.view.view(cx, id).area().rect(cx).contains(abs)
    }
    fn set_desktop_chat_info_visible(&mut self, cx: &mut Cx, visible: bool) {
        self.chat_info_requested = visible;
        let available = self.view.area().rect(cx).size.x;
        self.layout_desktop_chat_info(cx, available);
        self.view.redraw(cx);
    }
    fn layout_desktop_chat_info(&mut self, cx: &mut Cx, available: f64) {
        let desktop = self.view.view(cx, ids!(desktop_chat_header)).visible();
        let inline = available >= 600.0;
        // Resizing down preserves the timeline and input; a narrow information
        // pane is opened only by an explicit click, never by room selection.
        if self.chat_info_inline && !inline { self.chat_info_requested = false; }
        self.chat_info_inline = inline;
        let show = desktop && self.chat_info_requested;
        let toggle = self.view.navigation_bar_button(cx, ids!(desktop_chat_info_button));
        toggle.set_selected(cx, show);
        if let Some(mut button) = toggle.borrow_mut() {
            button.set_tooltip_text(crate::i18n::tr(if show {"Hide room information"} else {"Show room information"}));
        }
        // This runs on every draw. Only a change of state patches the icon: a patch asks for a
        // redraw, and one asked for while drawing is drawn in the next frame.
        if self.chat_info_icon_open != Some(show) {
            self.chat_info_icon_open = Some(show);
            let mut icon = self.view.icon(cx, ids!(desktop_chat_info_button.icon));
            if show {
                script_apply_eval!(cx, icon, {
                    draw_icon +: {svg: mod.widgets.ICON_PANEL_RIGHT_OPEN color: mod.widgets.RINX_ACCENT}
                });
            } else {
                script_apply_eval!(cx, icon, {
                    draw_icon +: {svg: mod.widgets.ICON_PANEL_RIGHT color: mod.widgets.RINX_INK}
                });
            }
        }
        for (panel_id, info_id, visible) in [
            (ids!(desktop_chat_info_panel), ids!(desktop_chat_info), show && inline),
            (ids!(compact_chat_info_panel), ids!(compact_chat_info), show && !inline),
        ] {
            let panel = self.view.view(cx, panel_id);
            let was_visible = panel.visible();
            let info = self.view.mobile_chat_info(cx, info_id);
            if was_visible && !visible {
                info.close_picker(cx);
            }
            panel.set_visible(cx, visible);
            if visible && let Some(room) = self.room_name_id.clone() {
                info.update_room(cx, room, !was_visible);
            }
        }
        let card = self.view.view(cx, ids!(compact_chat_info_card));
        if let Some(mut card) = card.borrow_mut() { card.walk.width = Size::Fixed(available.clamp(0.0, 280.0)); }
    }

    /// Fills in the desktop single-pane title bar, if this instance has one enabled.
    fn update_desktop_chat_header(&mut self, cx: &mut Cx) {
        let header = self.view.view(cx, ids!(desktop_chat_header));
        if !header.visible() { return }
        self.view.navigation_bar_button(cx, ids!(desktop_thread_back)).set_visible(cx, self.room_name_id.is_some() && matches!(self.timeline_kind, Some(TimelineKind::Thread {..})));
        call_link::sync_call_button(cx, &self.view.navigation_bar_button(cx, ids!(desktop_call_button)), self.room_name_id.as_ref().map(|r| r.room_id().as_ref()));
        let Some(room_name_id) = self.room_name_id.as_ref() else { return };
        let title = match self.timeline_kind {
            Some(TimelineKind::Thread { .. }) => format!("{room_name_id} · {}", crate::i18n::tr("Thread")),
            _ => room_name_id.to_string(),
        };
        let label = header.label(cx, ids!(desktop_chat_title));
        if label.text() != title {
            label.set_text(cx, &title);
        }
    }

    pub fn set_displayed_room(
        &mut self,
        cx: &mut Cx,
        room_name_id: &RoomNameId,
        thread_root_event_id: Option<OwnedEventId>,
    ) {
        let timeline_kind = if let Some(thread_root_event_id) = thread_root_event_id {
            TimelineKind::Thread {
                room_id: room_name_id.room_id().clone(),
                thread_root_event_id,
            }
        } else {
            TimelineKind::MainRoom {
                room_id: room_name_id.room_id().clone(),
            }
        };

        // If we opened this timelien to reply in thread, give the text input key focus.
        if input_bar_focus::take_if_matches(cx, &timeline_kind) {
            self.focus_input_bar_on_show = true;
        }

        // If this timeline is already displayed, we don't need to do anything major,
        // but we do need update the `room_name_id` in case it has changed/cleared.
        if self.tl_state.is_some() && self.timeline_kind.as_ref().is_some_and(|k| k == &timeline_kind) {
            self.room_name_id = Some(room_name_id.clone());
            return;
        }
        // Before anything of this timeline is torn down, send what it showed.
        self.flush_read_receipts_before_hide(cx);
        // Another room's history has no place over this one.
        self.close_room_history(cx);

        self.view.typing_notice(cx, ids!(typing_notice)).clear(cx);
        self.view.identity_reset_banner(cx, ids!(identity_reset_banner)).show_or_hide(cx, None);
        crate::memory_budget::release_tree(cx, &self.child_by_path(ids!(timeline.list)));
        // A screen that is still waiting for this same conversation (its room just
        // became known, or the backend just built its timeline) only retries here.
        // Hiding it would retire the timeline it is about to take; the backend then
        // builds it again and signals, and the next signal retires it again.
        let retrying_same_conversation =
            self.tl_state.is_none() && self.timeline_kind.as_ref() == Some(&timeline_kind);
        if !retrying_same_conversation {
            self.hide_timeline();
            self.restore.clear(cx);
            self.is_loaded = false;
        }
        // Opening or restoring a conversation gives the timeline the full width.
        // Information is shown only after an explicit click on its header icon.
        self.chat_info_requested = false;
        self.chat_info_inline = true;
        self.view.mobile_chat_info(cx, ids!(desktop_chat_info)).clear();
        self.view.mobile_chat_info(cx, ids!(compact_chat_info)).clear();
        // Reset the the state of the inner loading pane.
        self.loading_pane(cx, ids!(loading_pane)).hide(cx);
        // Reset the user profile sliding pane so a previous room's open profile
        // pane doesn't remain shown when this RoomScreen is reused for a new room.
        self.user_profile_sliding_pane(cx, ids!(user_profile_sliding_pane)).reset(cx);

        self.room_name_id = Some(room_name_id.clone());
        self.timeline_kind = Some(timeline_kind.clone());
        #[cfg(feature = "agent_chat")]
        crate::agent_access::room_roster::request(room_name_id.room_id());
        self.view.action_room_board(cx, ids!(actions_board)).select(cx,
            if matches!(timeline_kind, TimelineKind::MainRoom { .. }) { Some(room_name_id.room_id().clone()) } else { None });
        self.view.view(cx, ids!(room_screen_wrapper)).set_visible(cx, true);

        // Tell the room input bar which room/thread we're now displaying.
        // The list of room members is None for now, it'll get updated later.
        self.view.room_input_bar(cx, ids!(room_input_bar))
            .set_room_context(cx, self.widget_uid(), timeline_kind.clone(), None);

        if !retrying_same_conversation || self.restore.status.is_none() {
            self.begin_room_restore(cx);
        }
    }

    pub fn hide_displayed_room(&mut self, cx: &mut Cx) {
        self.flush_read_receipts_before_hide(cx);
        self.close_room_history(cx);
        crate::memory_budget::release_tree(cx, &self.child_by_path(ids!(timeline.list)));
        self.view.typing_notice(cx, ids!(typing_notice)).clear(cx);
        self.view.identity_reset_banner(cx, ids!(identity_reset_banner)).show_or_hide(cx, None);
        self.view.action_room_board(cx, ids!(actions_board)).select(cx, None);
        self.hide_timeline();
        // Dropping the loading pane state cancels any in-progress event search.
        self.loading_pane(cx, ids!(loading_pane)).hide(cx);
        self.room_name_id = None;
        self.timeline_kind = None;
        self.pinned_events.clear();
        self.is_loaded = false;
        self.restore.clear(cx);
        self.view.restore_status_view(cx, ids!(restore_status_view)).set_visible(cx, false);
        self.redraw(cx);
    }

    /// Whether this RoomScreen shows the app's selected room; `true` without app state.
    fn shows_selected_room(&self, cx: &mut Cx, scope: &mut Scope) -> bool {
        let desktop = super::home_screen::effective_is_desktop(cx);
        let Some(app) = scope.data.get::<crate::app::AppState>() else { return true };
        room_in_view(app, self.room_name_id.as_ref().map(|r| r.room_id()), desktop)
    }

    /// Describes this timeline for [`AutoReadState`], from its last layout.
    fn auto_read_view(&mut self, cx: &mut Cx, portal_list: &PortalListRef, selected: bool) -> AutoReadView {
        let RoomScreenWidgetRefs { user_profile_sliding_pane, loading_pane, room_input_popup_menu, .. } =
            self.cached_widget_refs(cx);
        let manual = cx.global::<AppPreferencesGlobal>().0.mark_as_read_behavior == MarkAsReadBehavior::Manual;
        let blocked = !selected
            || loading_pane.is_currently_shown(cx)
            || loading_pane.is_searching()
            || user_profile_sliding_pane.is_currently_shown(cx)
            || room_input_popup_menu.is_open()
            || self.pending_history_jump.is_some()
            || self.view.action_room_board(cx, ids!(actions_board)).active()
            || !cx.is_scrolling_allowed_within(&portal_list.area());
        let has_items = self.tl_state.as_ref().is_some_and(|tl| !tl.items.is_empty());
        AutoReadView {
            manual,
            blocked,
            has_visible_items: has_items && portal_list.visible_items() > 0,
            at_end: portal_list.is_at_end(),
        }
    }

    /// Sends the receipts this timeline is due before it gets hidden: a pending
    /// timer's, or those for a bottom the user is looking at. A timeline that was
    /// never drawn with its items sends nothing, as its layout isn't its own yet.
    fn flush_read_receipts_before_hide(&mut self, cx: &mut Cx) {
        if self.tl_state.is_none() {
            return;
        }
        let portal_list = self.cached_widget_refs(cx).portal_list;
        // The room is being left, so whether it was the selected one no longer applies.
        let view = self.auto_read_view(cx, &portal_list, true);
        let send_pending = self.read_receipt_state.has_pending_send();
        if self.read_receipt_state.auto.should_flush_on_hide(view, send_pending) {
            self.send_read_receipts_for_visible_events(cx, &portal_list);
        }
        self.read_receipt_state.cancel_timer(cx);
    }

    /// Sends read receipts for the events the user has seen in the timeline.
    ///
    /// This should only be called once the user has plainly seen them:
    /// after a direct timeline interaction, or for an [`AutoReadState`] trigger.
    fn send_read_receipts_for_visible_events(
        &mut self,
        cx: &mut Cx,
        portal_list: &PortalListRef,
    ) {
        if cx.global::<AppPreferencesGlobal>().0.mark_as_read_behavior == MarkAsReadBehavior::Manual {
            return;
        }
        let Some(tl_state) = self.tl_state.as_mut() else { return };
        if tl_state.items.is_empty() { return; }

        // If we're at the very bottom of the timeline, mark everything as read.
        let index_of_last_seen = if portal_list.is_at_end() {
            Some(tl_state.items.len() - 1)
        } else {
            let visible_count = portal_list.visible_items();
            if visible_count == 0 { return; }
            let first_index = portal_list.first_id();
            let list_rect = portal_list.area().rect(cx);
            if list_rect.size.y <= 0.0 { return; }
            // A small tolerance so an item flush with the bottom edge counts as seen.
            let viewport_bottom = list_rect.pos.y + list_rect.size.y + 1.0;
            let last_drawn = std::cmp::min(
                first_index + visible_count.saturating_sub(1),
                tl_state.items.len() - 1,
            );
            // A message counts as seen once its bottom edge is fully within the portallist viewport.
            let mut found = None;
            for index in (first_index ..= last_drawn).rev() {
                let Some((_, item_widget)) = portal_list.get_item(index) else { continue };
                let rect = item_widget.area().rect(cx);
                if rect.size.y <= 0.0 { continue; }
                if rect.pos.y + rect.size.y <= viewport_bottom {
                    found = Some(index);
                    break;
                }
            }
            found
        };
        let Some(index_of_last_seen) = index_of_last_seen else { return };

        // The read receipt target is the nearest *real* event at or above that item
        // (we ignore virtual items like day dividers, the read marker, and local echoes).
        let target_event_id = (0 ..= index_of_last_seen).rev().find_map(|index|
            tl_state.items
                .get(index)
                .and_then(|item| item.as_event())
                .and_then(|ev| ev.event_id())
                .map(|ev_id| ev_id.to_owned())
        );
        let Some(target_event_id) = target_event_id else { return };

        if tl_state.last_sent_read_receipt.as_deref() != Some(&target_event_id) {
            tl_state.last_sent_read_receipt = Some(target_event_id.clone());
            submit_async_request(MatrixRequest::ReadReceipt {
                timeline_kind: tl_state.kind.clone(),
                event_id: target_event_id.clone(),
                receipt_type: preferred_receipt_type(),
            });
        }

        // FullyRead moves the room-wide read marker; do NOT send it from a thread.
        if !matches!(tl_state.kind, TimelineKind::MainRoom { .. }) { return; }
        // A "New Messages" marker still below what we've seen means there are
        // unread messages further down, so don't claim to have read past it.
        // (No marker at all just means the fully-read event isn't loaded.)
        let num_items_below_view = tl_state.items.len() - 1 - index_of_last_seen;
        let is_marker_below_view = tl_state.items
            .iter()
            .rev()
            .take(num_items_below_view)
            .any(|item| matches!(item.kind(), TimelineItemKind::Virtual(VirtualTimelineItem::ReadMarker)));
        if is_marker_below_view { return; }

        // Never move the marker backwards past a FullyRead we already sent.
        // Look backwards from the end to find the last-sent FullyRead event.
        let mut advances = true;
        if let Some(last_sent_id) = tl_state.last_sent_fully_read.as_deref() {
            for item in tl_state.items.iter().rev() {
                let Some(ev_id) = item.as_event().and_then(|ev| ev.event_id()) else { continue };
                if ev_id == last_sent_id {
                    advances = false;
                    break;
                }
                if ev_id == target_event_id {
                    break;
                }
            }
        }
        if advances {
            tl_state.last_sent_fully_read = Some(target_event_id.clone());
            submit_async_request(MatrixRequest::ReadReceipt {
                timeline_kind: tl_state.kind.clone(),
                event_id: target_event_id,
                receipt_type: ReceiptType::FullyRead,
            });
        }
    }

    /// Returns the widget refs used on every event, caching them if None.
    fn cached_widget_refs(&mut self, cx: &mut Cx) -> RoomScreenWidgetRefs {
        if let Some(refs) = &self.cached_refs {
            // The adaptive room view may not have materialized on the first
            // event. Never retain an empty reference for all later interactions.
            if !refs.portal_list.is_empty() && !refs.user_profile_sliding_pane.is_empty()
                && !refs.loading_pane.is_empty() && !refs.room_input_popup_menu.is_empty() {
                return refs.clone();
            }
        }
        let refs = RoomScreenWidgetRefs {
            portal_list: self.portal_list(cx, ids!(timeline.list)),
            user_profile_sliding_pane: self.user_profile_sliding_pane(cx, ids!(user_profile_sliding_pane)),
            loading_pane: self.loading_pane(cx, ids!(loading_pane)),
            room_input_popup_menu: self.room_input_popup_menu(cx, ids!(room_input_popup_menu)),
            jump_to_bottom_button: self.jump_to_bottom_button(cx, ids!(jump_to_bottom_button)),
        };
        self.cached_refs = Some(refs.clone());
        refs
    }

    /// Sends a backwards pagination request if the first item(s) in the timeline are visible.
    fn send_pagination_request_on_reached_start(
        &mut self,
        _cx: &mut Cx,
        actions: &ActionsBuf,
        portal_list: &PortalListRef,
    ) {
        let Some(tl) = self.tl_state.as_mut() else { return };
        if !portal_list.reached_start(actions) { return };
        if tl.fully_paginated { return };
        if tl.is_paginating {
            tl.pending_reached_start = true;
            return;
        }
        // If the user manually scrolled up again, they want back pagination to occur.
        tl.num_backwards_pagination_rounds_without_progress = 0;

        log!("Timeline hit first item, sending back pagination request for room {}", tl.kind);
        tl.is_paginating = true;
        submit_async_request(MatrixRequest::PaginateTimeline {
            timeline_kind: tl.kind.clone(),
            num_events: 50,
            direction: PaginationDirection::Backwards,
        });
    }
}

#[cfg(feature = "agent_chat")]
impl RoomScreen {
    /// Handles a click on a decision button of an agent-chat approval card:
    /// records the decision locally, redraws the card, and sends the verdict.
    fn handle_agent_chat_approval_decision(
        &mut self,
        cx: &mut Cx,
        details: &MessageDetails,
        action: &ApprovalAction,
    ) {
        let Some(tl) = self.tl_state.as_mut() else { return };
        let Some(event_tl_item) = Self::find_event_in_timeline(&tl.items, details) else {
            error!("AgentChatApprovalDecision: couldn't find event {:?} in {}", details.timeline_event_id, tl.kind);
            return;
        };
        let Some(event_id) = event_tl_item.event_id().map(ToOwned::to_owned) else { return };
        // A shared-execution request is decided through authenticated management,
        // never by a chat message. The card already filtered the offered actions.
        let in_room_timeline = matches!(tl.kind, TimelineKind::MainRoom { .. });
        // A message that ended without a turn is sent again as a new one.
        if action.id == "send_again" {
            let room = tl.kind.room_id().to_string();
            if let Some(offer) = crate::hagency::resend_offers::for_event(&room, event_id.as_str()) {
                if !crate::hagency::resend_offers::send(&room, &offer) {
                    enqueue_popup_notification(crate::i18n::tr("This message can no longer be sent again."), PopupKind::Error, Some(5.0));
                }
                // The notice at the end of the timeline offers the same message.
                cx.action(crate::hagency::resend_offers::ResendOffersChanged);
            }
            tl.content_drawn_since_last_update.remove(details.item_id .. details.item_id + 1);
            self.view.portal_list(cx, ids!(timeline.list)).redraw(cx);
            return;
        }
        // The review of a run whose outcome is unknown, from the card on the
        // reader's own message.
        if action.id == crate::home::shared_permission_notice::REVIEW_RECORDS {
            let own = event_tl_item.is_own();
            crate::home::shared_permission_notice::review_from_card(cx, tl.kind.room_id().as_str(), event_id.as_str(), own);
            return;
        }
        if let Some(pending) = crate::hagency::pending_approvals::for_event(tl.kind.room_id(), event_id.as_str(), in_room_timeline) {
            let decision = match action.id.as_str() {
                "approve_once" | "approve_session" | "deny" => action.id.as_str(),
                _ => return,
            };
            if crate::hagency::pending_approvals::decide(&pending.row, decision) {
                // The notice at the end of the timeline shows the same request.
                cx.action(crate::hagency::pending_approvals::PendingApprovalsChanged);
            }
            tl.content_drawn_since_last_update.remove(details.item_id .. details.item_id + 1);
            self.view.portal_list(cx, ids!(timeline.list)).redraw(cx);
            return;
        }
        let Some(ApprovalMessage::Request(request)) = crate::agent_chat::approval_message_of(event_tl_item) else {
            return;
        };
        let bridge_user_id = event_tl_item.sender().to_owned();
        let timeline_kind = tl.kind.clone();
        let now = current_unix_time_millis();
        let item_range = details.item_id .. details.item_id + 1;
        let pending = matches!(
            crate::agent_chat::approval_runtime::decision(timeline_kind.room_id(), &event_id, &request, now),
            ApprovalDecisionState::Pending,
        );
        if !pending {
            tl.agent_chat_approvals.untrack_live(&event_id);
            tl.content_drawn_since_last_update.remove(item_range);
            self.view.portal_list(cx, ids!(timeline.list)).redraw(cx);
            enqueue_popup_notification(
                "This approval request has already expired or been decided.",
                PopupKind::Error,
                Some(5.0),
            );
            return;
        }
        let Some(chosen) = request.action(&action.id).cloned() else { return };
        let claim = match crate::agent_chat::approval_runtime::claim(timeline_kind.room_id(), event_tl_item, &request, &chosen) {
            Ok(claim) => claim,
            Err(error) => {enqueue_popup_notification(error, PopupKind::Error, Some(5.0));return;}
        };
        let content = request.verdict_content(&chosen, &event_id);
        tl.agent_chat_approvals.mark_sending(&event_id, chosen);
        tl.content_drawn_since_last_update.remove(item_range);
        self.view.portal_list(cx, ids!(timeline.list)).redraw(cx);
        submit_async_request(MatrixRequest::SendAgentChatApprovalVerdict {
            claim,
            timeline_kind,
            content,
            bridge_user_id,
            source_event_id: event_id,
        });
    }

    /// Applies the outcome of a verdict send to the card that initiated it.
    fn handle_agent_chat_verdict_result(&mut self, cx: &mut Cx, result: &ApprovalVerdictResult) {
        let (room_id, source_event_id) = match result {
            ApprovalVerdictResult::Sent { room_id, source_event_id }
            | ApprovalVerdictResult::Failed { room_id, source_event_id, .. } => (room_id, source_event_id),
        };
        if self.room_id() != Some(room_id) {
            return;
        }
        let Some(tl) = self.tl_state.as_mut() else { return };
        match result {
            ApprovalVerdictResult::Sent { .. } => {
                tl.agent_chat_approvals.mark_sent(source_event_id);
            }
            ApprovalVerdictResult::Failed { error, .. } => {
                tl.agent_chat_approvals.mark_send_failed(source_event_id);
                enqueue_popup_notification(
                    format!("Failed to send the approval verdict.\n\nError: {error}"),
                    PopupKind::Error,
                    None,
                );
            }
        }
        if let Some(index) = index_of_event(&tl.items, source_event_id, tl.items.len(), MAX_ITEMS_TO_SEARCH_THROUGH) {
            tl.content_drawn_since_last_update.remove(index .. index + 1);
        }
        self.view.portal_list(cx, ids!(timeline.list)).redraw(cx);
    }

    /// Arms a timer for the earliest live approval deadline, if it changed.
    fn schedule_agent_chat_expiry(&mut self, cx: &mut Cx) {
        let Some(tl) = self.tl_state.as_mut() else { return };
        let next_deadline = tl.agent_chat_approvals.earliest_live_deadline_millis();
        if next_deadline == tl.agent_chat_expiry_deadline_millis {
            return;
        }
        cx.stop_timer(tl.agent_chat_expiry_timer);
        tl.agent_chat_expiry_deadline_millis = next_deadline;
        tl.agent_chat_expiry_timer = next_deadline
            .map(|deadline| {
                let millis = deadline.saturating_sub(current_unix_time_millis()).max(1);
                cx.start_timeout(millis as f64 / 1000.0)
            })
            .unwrap_or_else(Timer::empty);
    }

    /// Redraws every approval card whose deadline has passed, then re-arms the timer.
    fn on_agent_chat_expiry_timer(&mut self, cx: &mut Cx) {
        let Some(tl) = self.tl_state.as_mut() else { return };
        tl.agent_chat_expiry_timer = Timer::empty();
        tl.agent_chat_expiry_deadline_millis = None;
        let expired = tl.agent_chat_approvals.expire_live(current_unix_time_millis());
        for event_id in &expired {
            if let Some(index) = index_of_event(&tl.items, event_id, tl.items.len(), MAX_ITEMS_TO_SEARCH_THROUGH) {
                tl.content_drawn_since_last_update.remove(index .. index + 1);
            }
        }
        if !expired.is_empty() {
            self.view.portal_list(cx, ids!(timeline.list)).redraw(cx);
        }
        self.schedule_agent_chat_expiry(cx);
    }
}

impl RoomScreenRef {
    #[cfg(test)]
    pub(crate) fn assert_matrix_link_target(&self, cx: &Cx, navigation: &crate::matrix_links::Navigation) {
        let inner=self.borrow().expect("linked native RoomScreen");
        let expected=match &navigation.selected {
            crate::app::SelectedRoom::Thread {room_name_id,thread_root_event_id} => TimelineKind::Thread {
                room_id:room_name_id.room_id().clone(),thread_root_event_id:thread_root_event_id.clone()},
            selected => TimelineKind::MainRoom {room_id:selected.room_id().clone()},
        };
        assert_eq!(inner.timeline_kind.as_ref(),Some(&expected));
        assert_eq!(inner.pending_history_jump,navigation.event);
        assert_eq!(inner.view.room_input_bar(cx,ids!(room_input_bar)).matrix_link_context(),Some(expected));
        assert!(inner.matrix_link_ticket.as_ref().is_some_and(|ticket|ticket.is_current()));
    }
    #[cfg(test)]
    pub(crate) fn assert_matrix_link_cancelled(&self) {
        let inner=self.borrow().unwrap();
        assert!(inner.pending_history_jump.is_none());
        assert!(inner.matrix_link_ticket.is_none());
    }

    pub(crate) fn jump_to_matrix_event(&self, cx: &mut Cx, event: OwnedEventId, ticket: crate::matrix_links::Ticket) {
        if !ticket.is_current() { return; }
        self.jump_to_history_event(cx, event);
        if let Some(mut inner) = self.borrow_mut() { inner.matrix_link_ticket = Some(ticket); }
    }
    pub fn jump_to_history_event(&self, cx: &mut Cx, event: OwnedEventId) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.view.action_room_board(cx, ids!(actions_board)).show_history(cx);
            inner.view.view(cx, ids!(room_screen_wrapper)).set_visible(cx, true);
            inner.matrix_link_ticket = None;
            inner.pending_history_jump = Some(event);
            inner.history_jump_started = false;
            inner.redraw(cx);
            SignalToUI::set_ui_signal();
        }
    }
    /// See [`RoomScreen::set_displayed_room()`].
    pub fn set_displayed_room(
        &self,
        cx: &mut Cx,
        room_name_id: &RoomNameId,
        thread_root_event_id: Option<OwnedEventId>,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.set_displayed_room(cx, room_name_id, thread_root_event_id);
    }

    /// Sends the read receipts this room is due before its dock tab is hidden or closed,
    /// which, unlike switching rooms within it, doesn't otherwise tell the RoomScreen.
    pub fn flush_read_receipts_before_hide(&self, cx: &mut Cx) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.flush_read_receipts_before_hide(cx);
    }

    pub fn hide_displayed_room(&self, cx: &mut Cx) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.hide_displayed_room(cx);
    }
}


/// Subscribes to or unsubscribes from room-level updates that are needed
/// while a main room's timeline is open and being shown.
///
/// Does nothing for thread-specific timelines.
fn subscribe_to_room_updates(timeline_kind: &TimelineKind, subscribe: bool) {
    if !matches!(timeline_kind, TimelineKind::MainRoom { .. }) {
        return;
    }
    let room_id = timeline_kind.room_id();
    submit_async_request(MatrixRequest::SubscribeToOwnUserReadReceiptsChanged {
        room_id: room_id.clone(),
        subscribe,
    });
    submit_async_request(MatrixRequest::SubscribeToTypingNotices {
        room_id: room_id.clone(),
        subscribe,
    });
    submit_async_request(MatrixRequest::SubscribeToPinnedEvents {
        room_id: room_id.clone(),
        subscribe,
    });
    submit_async_request(MatrixRequest::SubscribeToIdentityResets { room_id: room_id.clone(), subscribe });
}


/// Actions for the room screen's tooltip.
#[derive(Clone, Debug, Default)]
pub enum RoomScreenTooltipActions {
    /// Mouse over event when the mouse is over the read receipt.
    HoverInReadReceipt {
        /// The rect of the moused over widget
        widget_rect: Rect,
        /// Includes the list of users who have seen this event
        read_receipts: indexmap::IndexMap<matrix_sdk::ruma::OwnedUserId, Receipt>,
    },
    /// Mouse over event when the mouse is over the reaction button.
    HoverInReactionButton {
        /// The rectangle (bounds) of the hovered-over widget.
        widget_rect: Rect,
        /// Includes the list of users who have reacted to the emoji.
        reaction_data: ReactionData,
    },
    /// Mouse out event and clear tooltip.
    HoverOut,
    #[default]
    None,
}

/// A message that is sent from a background async task to a room's timeline view
/// for the purpose of update the Timeline UI contents or metadata.
pub enum TimelineUpdate {
    /// The very first update a given room's timeline receives.
    FirstUpdate {
        /// The initial list of timeline items (events) for a room.
        initial_items: Vector<Arc<TimelineItem>>,
    },
    /// The content of a room's timeline was updated in the background.
    NewItems {
        /// The entire list of timeline items (events) for a room.
        new_items: Vector<Arc<TimelineItem>>,
        /// The range of indices in the `items` list that have been changed in this update
        /// and thus must be removed from any caches of drawn items in the timeline.
        /// Any items outside of this range are assumed to be unchanged and need not be redrawn.
        changed_indices: Range<usize>,
        /// An optimization that informs the UI whether the changes to the timeline
        /// resulted in new items being *appended to the end* of the timeline.
        is_append: bool,
        /// Whether to clear the entire cache of drawn items in the timeline.
        /// This supersedes `index_of_first_change` and is used when the entire timeline is being redrawn.
        clear_cache: bool,
    },
    /// Only the upload progress of local echoes (pending message) changed.
    LocalEchoProgress {
        new_items: Vector<Arc<TimelineItem>>,
    },
    /// The updated number of unread messages in the room.
    NewUnreadMessagesCount(UnreadMessageCount),
    /// The target event ID was found at the given `index` in the timeline items vector.
    ///
    /// This means that the RoomScreen widget can scroll the timeline up to this event,
    /// and the background `timeline_subscriber_handler` async task can stop looking for this event.
    TargetEventFound {
        target_event_id: OwnedEventId,
        index: usize,
    },
    /// A notice that the background task doing pagination for this room is currently running
    /// a pagination request in the given direction, and is waiting for that request to complete.
    PaginationRunning(PaginationDirection),
    /// An error occurred while paginating the timeline for this room.
    PaginationError {
        error: timeline::Error,
        direction: PaginationDirection,
    },
    /// A notice that the background task doing pagination for this room has become idle,
    /// meaning that it has completed its recent pagination request(s).
    PaginationIdle {
        /// If `true`, the start of the timeline has been reached, meaning that
        /// there is no need to send further pagination requests.
        fully_paginated: bool,
        direction: PaginationDirection,
    },
    /// A notice that event details have been fetched from the server,
    /// including a `result` that indicates whether the request was successful.
    EventDetailsFetched {
        event_id: OwnedEventId,
        result: Result<(), matrix_sdk_ui::timeline::Error>,
    },
    /// A notice that fresh thread-summary details were fetched for a thread root.
    ThreadSummaryDetailsFetched {
        thread_root_event_id: OwnedEventId,
        timeline_item_index: usize,
        num_replies: Option<u32>,
        latest_reply_preview_text: Option<String>,
    },
    /// The result of a request to edit a message in this timeline.
    MessageEdited {
        timeline_event_item_id: TimelineEventItemId,
        result: Result<(), matrix_sdk_ui::timeline::Error>,
    },
    /// A notice that the room's members have been fetched from the server,
    /// though the success or failure of the request is not yet known until the client
    /// requests the member info via a timeline event's `sender_profile()` method.
    RoomMembersSynced,
    /// A notice that the room's full member list has been fetched from the server,
    /// includes a complete list of room members that can be shared across components.
    /// This is different from RoomMembersSynced which only indicates members were fetched
    /// but doesn't provide the actual data.
    RoomMembersListFetched {
        members: Vec<RoomMember>,
    },
    /// A notice with an option of Media Request Parameters that one or more requested media items (images, videos, etc.)
    /// that should be displayed in this timeline have now been fetched and are available.
    MediaFetched(MediaRequestParameters),
    /// Members whose changed cryptographic identities need acknowledgement.
    IdentityResets(Vec<IdentityReset>),
    /// A notice that one or more members of this room are currently typing.
    TypingUsers {
        /// The list of users (their displayable name) who are currently typing in this room.
        users: Vec<String>,
    },
    /// The result of a pin/unpin request ([`MatrixRequest::PinEvent`]).
    PinResult {
        event_id: OwnedEventId,
        result: Result<bool, matrix_sdk::Error>,
        pin: bool,
    },
    /// An update containing the set of pinned events in this room.
    PinnedEvents(Vec<OwnedEventId>),
    /// An update containing the currently logged-in user's power levels for this room.
    UserPowerLevels(UserPowerLevels),
    /// A notice that this room has been changed to use encryption.
    /// It's only possible to go from unencrypted --> encrypted, not the other way.
    RoomEncrypted,
    /// A read receipt failed to send, so the UI should allow retrying it.
    ReadReceiptSendFailed {
        receipt_type: ReceiptType,
        event_id: OwnedEventId,
    },
    /// The search for the given user's read receipt (last-seen event) finished.
    UserReadReceiptFetched {
        user_id: OwnedUserId,
        /// Their last-seen event ID (which we should now jump to),
        /// or `None` if we couldn't find it.
        event_id: Option<OwnedEventId>,
    },
    /// A notice that the given room has been tombstoned (closed)
    /// and replaced by the given successor room.
    Tombstoned(SuccessorRoomDetails),
    /// A notice that link preview data for a URL has been fetched and is now available.
    LinkPreviewFetched,
    /// A file upload has been started in the background for this timeline.
    FileUploadStarted {
        upload_id: FileUploadAttemptId,
        file_name: String,
        in_reply_to: Option<OwnedEventId>,
        abort_handle: futures_util::future::AbortHandle,
    },
    /// The file being uploaded was read from storage and handed to the send queue.
    /// This means that we have to discard the local echo message if we cancel it.
    FileUploadQueuing {
        upload_id: FileUploadAttemptId,
        transaction_id: OwnedTransactionId,
    },
    /// There's an update on the progress for a specific file upload attempt.
    FileUploadProgress {
        upload_id: FileUploadAttemptId,
        current_bytes: usize,
        total_bytes: usize,
    },
    /// A message failed before it even reached the send queue,
    /// so we should restore/redisplay it in the room input bar.
    SendFailedBeforeBeingQueued {
        message: RoomMessageEventContent,
        replied_to: Option<Reply>,
    },
    /// An error occurred during a specific file-upload attempt.
    FileUploadError {
        upload_id: FileUploadAttemptId,
        error: String,
        /// The upload to resubmit if the error was retry-able, otherwise `None`.
        retryable_upload: Option<crate::shared::file_upload_modal::AttachmentUpload>,
    },
    /// The room input bar is done showing this upload's status (either success or failure).
    ///
    /// At this point, the upload status view can be hidden, as the
    /// message's send indicator will show its status from here on out.
    FileUploadComplete {
        upload_id: FileUploadAttemptId,
    },
    /// Download finished. `Ok` if bytes hit disk, `Err(msg)` otherwise.
    /// The inline button briefly shows a success/failure indicator, then
    /// `AttachmentDownloadReset` clears the entry from `pending_downloads`.
    AttachmentDownloadFinished(OwnedMxcUri, Result<(), String>),
    /// Drop the entry so the inline button goes back to its default "Download …" label.
    AttachmentDownloadReset(OwnedMxcUri),
}

/// Stores timeline UI state that is not currently owned by a `RoomScreen`.
mod timeline_state_store {
    use super::*;

    /// The current ownership state for a timeline's UI state.
    #[allow(clippy::large_enum_variant)]
    enum StateEntry {
        /// No widget is displaying this timeline, so its state is parked here,
        /// and can be taken by another `RoomScreen` in the future.
        Stored(TimelineUiState),
        /// A `RoomScreen` is displaying this timeline, so it's not available.
        Taken {
            /// The widget UID of the RoomScreen that is currently displaying this timeline.
            owner: WidgetUid,
            /// A flag indicating that this timeline's backend async task that handles
            /// timeline sync & updates was closed while the timeline was still being shown.
            /// See [`put_back()`] for more info. 
            invalidated: bool,
        },
    }

    /// Result of trying to take ownership of a timeline's UI state.
    #[allow(clippy::large_enum_variant)]
    pub(super) enum TakeResult {
        /// A previously-saved state existed and has been taken by the caller.
        Taken(TimelineUiState),
        /// Another widget already took this timeline state and is displaying it.
        AlreadyTaken { owner: WidgetUid },
        /// No saved state exists, so a new `TimelineUiState` can be created
        /// from newly-available timeline endpoints.
        Missing,
    }

    thread_local! {
        /// All timeline states (for timelines that have been shown),
        /// one per room/thread timeline. Only relevant from the main UI thread.
        static TIMELINE_STATES: RefCell<HashMap<TimelineKind, StateEntry>> = RefCell::new(HashMap::new());
    }

    pub(super) fn release_history(kind: &TimelineKind, channel: usize) {
        TIMELINE_STATES.with_borrow_mut(|states| {
            if let Some(StateEntry::Stored(state)) = states.get_mut(kind) {
                if state.update_receiver.identity() > channel { return; }
                state.replace_items(Vector::new());
                state.room_members = None;
                state.fetched_thread_summaries.clear();
                state.pending_thread_summary_fetches.clear();
                state.media_cache.clear();
                state.link_preview_cache.clear();
                state.content_drawn_since_last_update.clear();
                state.profile_drawn_since_last_update.clear();
                state.expanded_reply_previews.clear();
                state.expanded_system_updates.clear();
                state.saved_state.first_index_and_scroll = None;
                state.fully_paginated = false;
                state.is_paginating = false;
            }
        });
    }

    /// Attempts to take ownership of the saved UI state for `kind`.
    pub(super) fn take(_cx: &mut Cx, kind: &TimelineKind, owner: WidgetUid) -> TakeResult {
        TIMELINE_STATES.with_borrow_mut(|states| {
            match states.remove(kind) {
                Some(StateEntry::Stored(state)) => {
                    states.insert(kind.clone(), StateEntry::Taken { owner, invalidated: false });
                    TakeResult::Taken(state)
                }
                Some(StateEntry::Taken { owner: current_owner, invalidated }) => {
                    states.insert(kind.clone(), StateEntry::Taken { owner: current_owner, invalidated });
                    TakeResult::AlreadyTaken { owner: current_owner }
                }
                None => TakeResult::Missing,
            }
        })
    }

    /// Records that `owner` has created and taken ownership of a new timeline state.
    ///
    /// This is only supposed to be used when a new timeline is created by taking
    /// the backend timeline endpoints.
    pub(super) fn mark_taken(_cx: &mut Cx, kind: &TimelineKind, owner: WidgetUid) {
        TIMELINE_STATES.with_borrow_mut(|states| {
            match states.insert(kind.clone(), StateEntry::Taken { owner, invalidated: false }) {
                Some(StateEntry::Stored(_)) => {
                    error!("RoomScreen::show_timeline(): timeline {kind} unexpectedly had a stored state while creating a new state");
                }
                Some(StateEntry::Taken { owner: current_owner, .. }) if current_owner != owner => {
                    error!("RoomScreen::show_timeline(): timeline {kind} was already taken by widget {current_owner:?}, but widget {owner:?} created a new state");
                }
                Some(StateEntry::Taken { .. }) | None => {}
            }
        });
    }

    pub(super) fn owns(kind: &TimelineKind, owner: WidgetUid) -> bool {
        TIMELINE_STATES.with_borrow(|states| matches!(
            states.get(kind), Some(StateEntry::Taken { owner: current, .. }) if *current == owner
        ))
    }

    /// Puts a timeline's UI state back into the store after a `RoomScreen` hides it,
    /// which allows a future RoomScreen to take it again.
    ///
    /// Note: this function gets called from drop handlers so it can't take `&mut Cx`,
    ///       but those drop handlers are only reachable from the main UI thread anyway.
    pub(super) fn put_back(owner: WidgetUid, state: TimelineUiState) {
        let kind = state.kind.clone();
        TIMELINE_STATES.with_borrow_mut(|states| {
            match states.get(&kind) {
                Some(StateEntry::Taken { owner: current, invalidated }) if *current == owner => {
                    if *invalidated {
                        states.remove(&kind);
                        return;
                    }
                }
                _ => return,
            }
            states.insert(kind, StateEntry::Stored(state));
        });
    }

    /// Drops every stored timeline state and `Taken` marker.
    ///
    /// This is used when all timeline UI state is being reset globally, such as
    /// during logout or session teardown.
    pub(super) fn clear_all(_cx: &mut Cx) {
        TIMELINE_STATES.with_borrow_mut(|states| {
            states.clear();
        });
    }

    /// Marks the given timeline's cached UI state as invalidated because we closed/stopped
    /// the corresponding backend async timeline sync loop task for it.
    ///
    /// This ensures that a new timeline (and async sync task) will be re-created for it
    /// the next time that we want to show it.
    pub(super) fn invalidate(_cx: &mut Cx, kind: &TimelineKind) {
        TIMELINE_STATES.with_borrow_mut(|states| {
            if let Some(StateEntry::Taken { invalidated, .. }) = states.get_mut(kind) {
                // If this timeline is currently being shown (it was `Taken`), just set the flag
                // so it'll be dropped (see `put_back()`) when it's hidden by the RoomScreen.
                *invalidated = true;
                return;
            }

            // Otherwise, if it's not being shown, just remove it now.
            states.remove(kind);
        });
    }

    /// Invalidates the states of a room's main timeline and all of its thread timelines,
    /// e.g., for when that room has been left or banned.
    pub(super) fn invalidate_entire_room(_cx: &mut Cx, room_id: &RoomId) {
        TIMELINE_STATES.with_borrow_mut(|states| {
            states.retain(|kind, entry| {
                if kind.room_id() != room_id {
                    return true;
                }
                // Same as `invalidate()`: keep the shown UI state but flag it
                // such that `put_back()` drops it when the RoomScreen hides it.
                if let StateEntry::Taken { invalidated, .. } = entry {
                    *invalidated = true;
                    true
                } else {
                    false
                }
            });
        });
    }

    /// Clears `content_drawn_since_last_update` on every cached timeline state so image/media
    /// preference toggles take effect immediately when switching rooms.
    pub(super) fn clear_drawn_content_for_all_stored() {
        TIMELINE_STATES.with_borrow_mut(|states| {
            for entry in states.values_mut() {
                if let StateEntry::Stored(tl) = entry {
                    tl.content_drawn_since_last_update.clear();
                }
            }
        });
    }

    /// Returns `true` if the given timeline's state was invalidated while a RoomScreen was still displaying it,
    /// meaning we deliberately destructed it (and therefore it shouldn't be auto-reconnected to new endpoints).
    pub(super) fn is_invalidated(kind: &TimelineKind) -> bool {
        TIMELINE_STATES.with_borrow(|states| {
            matches!(states.get(kind), Some(StateEntry::Taken { invalidated: true, .. }))
        })
    }
}

/// The UI-side state of a single room's timeline, which is only accessed/updated by the UI thread.
///
/// This struct should only include states that need to be persisted for a given room
/// across multiple `Hide`/`Show` cycles of that room's timeline within a RoomScreen.
/// If a state is more temporary and shouldn't be persisted when the timeline is hidden,
/// then it should be stored in the RoomScreen widget itself, not in this struct.
struct TimelineUiState {
    /// Info determining whether this is a main room timeline is a thread-focused timeline.
    kind: TimelineKind,

    /// The power levels of the currently logged-in user in this room.
    user_power: UserPowerLevels,

    /// Whether this room is encrypted. Once enabled it can never be disabled.
    is_encrypted: bool,

    /// The list of room members for this room.
    room_members: Option<Arc<Vec<RoomMember>>>,

    /// Whether this room's timeline has been fully paginated, which means
    /// that the oldest (first) event in the timeline is locally synced and available.
    /// When `true`, further backwards pagination requests will not be sent.
    ///
    /// This must be reset to `false` whenever the timeline is fully cleared.
    fully_paginated: bool,

    /// Whether a pagination request is currently in flight.
    is_paginating: bool,

    /// The list of items (events) in this room's timeline that our client currently knows about.
    items: Vector<Arc<TimelineItem>>,

    /// The index (in `items`) of our newest fully-sent message that nobody has read yet,
    /// which is the only message that should show a "Sent" status icon.
    index_of_last_own_sent: Option<usize>,

    /// The index (in `items`) of our earliest message that failed to send unrecoverably,
    /// which blocks every message queued after it until it's retried or cancelled.
    index_of_first_own_failed: Option<usize>,

    /// The range of items (indices in the above `items` list) whose event **contents** have been drawn
    /// since the last update and thus do not need to be re-populated on future draw events.
    ///
    /// This range is partially cleared on each background update (see below) to ensure that
    /// items modified during the update are properly redrawn. Thus, it is a conservative
    /// "cache tracker" that may not include all items that have already been drawn,
    /// but that's okay because big updates that clear out large parts of the rangeset
    /// only occur during back pagination, which is both rare and slow in and of itself.
    /// During typical usage, new events are appended to the end of the timeline,
    /// meaning that the range of already-drawn items doesn't need to be cleared.
    ///
    /// Upon a background update, only item indices greater than or equal to the
    /// `index_of_first_change` are removed from this set.
    content_drawn_since_last_update: RangeSet<usize>,

    /// Same as `content_drawn_since_last_update`, but for the event **profiles** (avatar, username).
    profile_drawn_since_last_update: RangeSet<usize>,

    /// The channel receiver for timeline updates for this room.
    ///
    /// Here we use a synchronous (non-async) channel because the receiver runs
    /// in a sync context and the sender runs in an async context,
    /// which is okay because a sender on an unbounded channel never needs to block.
    update_receiver: crate::timeline_updates::Receiver,

    /// The sender for timeline requests from a RoomScreen showing this room
    /// to the background async task that handles this room's timeline updates.
    request_sender: TimelineRequestSender,

    /// The cache of media items (images, videos, etc.) that appear in this timeline.
    ///
    /// Currently this excludes avatars, as those are shared across multiple rooms.
    media_cache: MediaCache,

    /// Cache for link preview data indexed by URL to avoid redundant network requests.
    link_preview_cache: LinkPreviewCache,
    /// MXC URIs the user explicitly clicked to load in-place during this session.
    explicitly_requested_images: HashSet<OwnedMxcUri>,
    /// Cached fetched thread-summary details, keyed by thread-root event ID.
    fetched_thread_summaries: HashMap<OwnedEventId, FetchedThreadSummary>,
    /// Set of thread roots currently being fetched to avoid duplicate in-flight requests.
    pending_thread_summary_fetches: HashSet<OwnedEventId>,

    /// The states relevant to the UI display of this timeline that are saved upon
    /// a `Hide` action and restored upon a `Show` action.
    saved_state: SavedState,

    /// The state of the message highlight animation.
    ///
    /// We need to run the animation once the scrolling, triggered by the click of of a
    /// a reply preview, ends. so we keep a small state for it.
    /// By default, it starts in Off.
    /// Once the scrolling is started, the state becomes Pending.
    /// If the animation was triggered, the state goes back to Off.
    message_highlight_animation_state: MessageHighlightAnimationState,

    /// Whether the first item(s) in the timeline became visible while an existing
    /// pagination request was already in flight.
    pending_reached_start: bool,

    /// Consecutive backwards pages that added nothing displayable (see
    /// [`MAX_BACKWARDS_PAGINATIONS_WITHOUT_PROGRESS`]). Reset on real progress, on a
    /// timeline rebuild, or when the user scrolls back to the top. We keep it across a
    /// room hide/show on purpose, so a poisoned room doesn't just re-storm on reopen —
    /// scrolling back to the top is how you retry.
    num_backwards_pagination_rounds_without_progress: usize,

    /// The last event we sent a `Read`/`ReadPrivate` receipt for (to avoid re-sending).
    last_sent_read_receipt: Option<OwnedEventId>,
    /// The last event we sent a `FullyRead` receipt for (to avoid re-sending).
    last_sent_fully_read: Option<OwnedEventId>,

    /// If `Some`, this room has been tombstoned and the details of its successor room
    /// are contained within. If `None`, the room has not been tombstoned.
    tombstone_info: Option<SuccessorRoomDetails>,

    /// Media/file attachments in this timeline that are currently being downloaded.
    pending_downloads: SmallVec<[PendingDownload; 1]>,

    /// Reply previews the user has eaxpanded that should be shown in full.
    /// Collapsed reply previews (their default state) are absent from this set.
    expanded_reply_previews: HashSet<TimelineEventItemId>,
    /// Track disclosures by event ID rather than transient timeline indices.
    expanded_system_updates: HashSet<TimelineEventItemId>,
    system_update_groups: Option<SystemUpdateGroups>,

    /// Local decision/expiry state of the agent-chat approval cards in this timeline.
    #[cfg(feature = "agent_chat")]
    agent_chat_approvals: ApprovalUiState,
    /// Fires when the earliest live agent-chat approval card expires.
    #[cfg(feature = "agent_chat")]
    agent_chat_expiry_timer: Timer,
    /// The absolute deadline (ms since epoch) that `agent_chat_expiry_timer` is armed for.
    #[cfg(feature = "agent_chat")]
    agent_chat_expiry_deadline_millis: Option<u64>,
}

impl TimelineUiState {
    fn replace_items(&mut self, items: Vector<Arc<TimelineItem>>) {
        self.items = items;
        self.system_update_groups = None;
    }

    fn refresh_system_update_groups(&mut self, cleared_through: Option<u64>) {
        if self.system_update_groups.as_ref().is_some_and(|groups| groups.cleared_through == cleared_through) {
            return;
        }
        let is_groupable = self.items.iter().map(|item| {
            item.as_event().is_some_and(|event| {
                cleared_through.is_none_or(|cutoff| u64::from(event.timestamp().0) > cutoff)
                    && is_groupable_system_update(event.content())
            })
        });
        self.system_update_groups = Some(SystemUpdateGroups::new(cleared_through, is_groupable, |start| {
            self.items[start].as_event()
                .is_some_and(|event| self.expanded_system_updates.contains(&event.identifier()))
        }));
    }

    /// Whether we've given up automatic back pagination.
    ///
    /// This happens after we've done multiple back pagination rounds without getting any new events.
    fn is_backwards_pagination_stalled(&self) -> bool {
        self.num_backwards_pagination_rounds_without_progress >= MAX_BACKWARDS_PAGINATIONS_WITHOUT_PROGRESS
    }
}

#[derive(Default, Debug)]
enum MessageHighlightAnimationState {
    Pending { item_id: usize },
    #[default]
    Off,
}

/// States that are necessary to save in order to maintain a consistent UI display for a timeline.
///
/// These are saved when navigating away from a timeline (upon `Hide`)
/// and restored when navigating back to a timeline (upon `Show`).
#[derive(Default)]
struct SavedState {
    /// The index of the first item in the timeline's PortalList that is currently visible,
    /// and the scroll offset from the top of the list's viewport to the beginning of that item.
    /// If this is `None`, then the timeline has not yet been scrolled by the user
    /// and the portal list will be set to "tail" (track) the bottom of the list.
    first_index_and_scroll: Option<(usize, f64)>,
    /// Whether the timeline was tracking the end of the list.
    was_at_end: bool,
    /// Stable reading anchor survives dropping positional SDK/UI snapshots.
    anchor: Option<OwnedEventId>,
    /// The state of all UI elements in the `RoomInputBar`.
    room_input_bar_state: RoomInputBarState,
}

/// Returns info about the item in the list of `new_items` that matches the event ID
/// of a visible item in the given `curr_items` list.
///
/// This info includes a tuple of:
/// 1. the index of the item in the current items list,
/// 2. the index of the item in the new items list,
/// 3. the positional "scroll" offset of the corresponding current item in the portal list,
/// 4. the unique event ID of the item.
fn find_new_item_matching_current_item(
    cx: &mut Cx,
    portal_list: &PortalListRef,
    starting_at_curr_idx: usize,
    curr_items: &Vector<Arc<TimelineItem>>,
    new_items: &Vector<Arc<TimelineItem>>,
) -> Option<(usize, usize, f64, OwnedEventId)> {
    let mut curr_item_focus = curr_items.focus();
    let mut idx_curr = starting_at_curr_idx;
    let mut curr_items_with_ids: Vec<(usize, OwnedEventId)> = Vec::with_capacity(
        portal_list.visible_items()
    );

    // Find all items with real event IDs that are currently visible in the portal list.
    // TODO: if this is slow, we could limit it to 3-5 events at the most.
    if curr_items_with_ids.len() <= portal_list.visible_items() {
        while let Some(curr_item) = curr_item_focus.get(idx_curr) {
            if let Some(event_id) = curr_item.as_event().and_then(|ev| ev.event_id()) {
                curr_items_with_ids.push((idx_curr, event_id.to_owned()));
            }
            if curr_items_with_ids.len() >= portal_list.visible_items() {
                break;
            }
            idx_curr += 1;
        }
    }

    // Find a new item that has the same real event ID as any of the current items.
    for (idx_new, new_item) in new_items.iter().enumerate() {
        let Some(event_id) = new_item.as_event().and_then(|ev| ev.event_id()) else {
            continue;
        };
        if let Some((idx_curr, _)) = curr_items_with_ids
            .iter()
            .find(|(_, ev_id)| ev_id == event_id)
        {
            // Not all items in the portal list are guaranteed to have a position offset,
            // some may be zeroed-out, so we need to account for that possibility by only
            // using events that have a real non-zero area
            if let Some(pos_offset) = portal_list.position_of_item(cx, *idx_curr) {
                log!("Found matching event ID {event_id} at index {idx_new} in new items list, corresponding to current item index {idx_curr} at pos offset {pos_offset}");
                return Some((*idx_curr, idx_new, pos_offset, event_id.to_owned()));
            }
        }
    }

    None
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct ItemDrawnStatus {
    /// Whether the profile info (avatar and displayable username) were drawn for this item.
    profile_drawn: bool,
    /// Whether the content of the item was drawn (e.g., the message text, image, video, sticker, etc).
    content_drawn: bool,
}

#[derive(Clone, Debug)]
struct FetchedThreadSummary {
    num_replies: Option<u32>,
    latest_reply_preview_text: Option<String>,
}
impl ItemDrawnStatus {
    /// Returns a new `ItemDrawnStatus` with both `profile_drawn` and `content_drawn` set to `true`.
    const fn both_drawn() -> Self {
        Self {
            profile_drawn: true,
            content_drawn: true,
        }
    }
}

/// Searches backwards for our newest fully-sent message that nobody has read yet,
/// and for our earliest failed send, which blocks everything queued behind it.
fn own_send_indices(
    items: &Vector<Arc<TimelineItem>>,
    is_main_timeline: bool,
) -> (Option<usize>, Option<usize>) {
    let mut first_failed = None;
    for (index, item) in items.iter().enumerate().rev() {
        let Some(event) = item.as_event() else { continue };
        // Anyone who read this has read past everything older, so we can stop here.
        // Local echoes carry no receipts, so a failed send is always found first.
        if !event.read_receipts().is_empty() { return (None, first_failed) }
        if !event.is_own() { continue }
        match event.send_state() {
            Some(EventSendState::SendingFailed { is_recoverable: false, .. }) => first_failed = Some(index),
            None | Some(EventSendState::Sent { .. }) => {
                let is_message = matches!(event.content(), TimelineItemContent::MsgLike(msg_like)
                    if matches!(msg_like.kind, MsgLikeKind::Message(_) | MsgLikeKind::Sticker(_) | MsgLikeKind::Redacted)
                        && !(is_main_timeline && msg_like.thread_root.is_some())
                );
                if is_message { return (Some(index), first_failed) }
            }
            _ => { }
        }
    }
    (None, first_failed)
}

/// Creates, populates, and adds a Message liveview widget to the given `PortalList`
/// with the given `item_id`.
///
/// The content of the returned `Message` widget is populated with data from a message
/// or sticker and its containing `EventTimelineItem`.
fn populate_message_view(
    cx: &mut Cx2d,
    list: &mut PortalList,
    item_id: usize,
    timeline_kind: &TimelineKind,
    event_tl_item: &EventTimelineItem,
    msg_like_content: &MsgLikeContent,
    prev_event: Option<&Arc<TimelineItem>>,
    media_cache: &mut MediaCache,
    link_preview_cache: &mut LinkPreviewCache,
    fetched_thread_summaries: &HashMap<OwnedEventId, FetchedThreadSummary>,
    pending_thread_summary_fetches: &mut HashSet<OwnedEventId>,
    user_power_levels: &UserPowerLevels,
    pinned_events: &[OwnedEventId],
    pending_downloads: &[PendingDownload],
    expanded_reply_previews: &HashSet<TimelineEventItemId>,
    explicitly_requested_images: &HashSet<OwnedMxcUri>,
    #[cfg(feature = "agent_chat")]
    agent_chat_approvals: &mut ApprovalUiState,
    is_newest_sent: bool,
    is_blocked_by_failed_send: bool,
    is_room_encrypted: bool,
    item_drawn_status: ItemDrawnStatus,
    room_screen_widget_uid: WidgetUid,
) -> (WidgetRef, ItemDrawnStatus) {
    let mut new_drawn_status = item_drawn_status;
    let ts_millis = event_tl_item.timestamp();

    let mut is_notice = false; // whether this message is a Notice (automated bot message)
    let mut is_server_notice = false; // whether this message is a Server Notice

    // Determine whether we can use a more compact UI view that hides the user's profile info
    // if the previous message (including stickers) was sent by the same user within 10 minutes.
    let mobile = !super::home_screen::effective_is_desktop(cx);
    // In a desktop window your own messages sit on the right, your avatar at the edge, as on
    // a phone. Each one carries the avatar, so none of them is condensed.
    let own_on_right = !mobile && event_tl_item.is_own();
    let use_compact_view = !mobile && !own_on_right && match prev_event.map(|p| p.kind()) {
        Some(TimelineItemKind::Event(prev_event_tl_item)) => match prev_event_tl_item.content() {
            TimelineItemContent::MsgLike(_msg_like_content) => {
                let prev_msg_sender = prev_event_tl_item.sender();
                prev_msg_sender == event_tl_item.sender()
                    && ts_millis.0
                        .checked_sub(prev_event_tl_item.timestamp().0)
                        .is_some_and(|d| d < uint!(600000)) // 10 mins in millis
            }
            _ => false,
        },
        _ => false,
    };

    let has_html_body: bool;

    // Sometimes we need to get the username/avatar up-front,
    // so we save that here to avoid calling the function twice.
    let mut set_username_and_get_avatar_retval = None;
    let mut has_room_mention = false;
    let mut download_info: Option<DownloadableAttachment> = None;
    let mut web_mini_app = None;
    let mut forward_bundle = None;
    #[cfg(feature = "agent_chat")]
    let mut agent_chat_message: Option<ApprovalMessage> = None;
    #[cfg(feature = "agent_chat")]
    let mut agent_presentation = AgentMessagePresentation::for_sender_in_room(event_tl_item.sender(), timeline_kind.room_id());

    let (item, used_cached_item) = match &msg_like_content.kind {
        MsgLikeKind::Message(msg) => {
            let room_mention_room_id = if msg.mentions().is_some_and(|m| m.room) {
                has_room_mention = true;
                Some(timeline_kind.room_id())
            } else {
                None
            };
            let article = event_tl_item.latest_json().and_then(|raw| {
                let value: serde_json::Value = serde_json::from_str(raw.json().get()).ok()?;
                crate::article_app::backend::ArticleContent::parse(&value["content"]).ok()
            });
            match msg.msgtype() {
                MessageType::Text(_) if article.is_some() && event_tl_item.event_id().is_some() => {
                    has_html_body = false;
                    let template = if mobile {
                        if event_tl_item.is_own() { id!(MobileOwnMiniAppMessage) } else { id!(MobileMiniAppMessage) }
                    } else if own_on_right { id!(OwnMiniAppMessage) } else { id!(MiniAppMessage) };
                    let (item, _) = list.item_with_existed(cx, item_id, template);
                    item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                    web_mini_app = Some(SharedMiniApp::published_article(
                        article.unwrap(),
                        timeline_kind.room_id().to_owned(),
                        event_tl_item.event_id().unwrap().to_owned(),
                    ));
                    new_drawn_status.content_drawn = true;
                    (item, false)
                }
                message if message.msgtype() == crate::forwarding::MSGTYPE => {
                    has_html_body = false;
                    let template = if mobile {
                        if event_tl_item.is_own() { id!(MobileOwnMiniAppMessage) } else { id!(MobileMiniAppMessage) }
                    } else if own_on_right { id!(OwnMiniAppMessage) } else { id!(MiniAppMessage) };
                    let (item, _) = list.item_with_existed(cx, item_id, template);
                    item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                    forward_bundle = ForwardBundle::from_message(message);
                    if forward_bundle.is_none() {
                        let content = item.html_or_plaintext(cx, ids!(content.message));
                        populate_text_message_content(cx, &content, message.body(), None, None, None, None, None);
                    }
                    new_drawn_status.content_drawn = true;
                    (item, false)
                }
                message if matches!(message.msgtype(), crate::mini_app::MSGTYPE | crate::article_app::MSGTYPE) => {
                    has_html_body = false;
                    let template = if mobile {
                        if event_tl_item.is_own() { id!(MobileOwnMiniAppMessage) } else { id!(MobileMiniAppMessage) }
                    } else if own_on_right { id!(OwnMiniAppMessage) } else { id!(MiniAppMessage) };
                    let (item, _) = list.item_with_existed(cx, item_id, template);
                    item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                    match SharedMiniApp::from_message(message) {
                        Ok(app) => { web_mini_app = Some(app); }
                        Err(_) => {
                            let content = item.html_or_plaintext(cx, ids!(content.message));
                            populate_text_message_content(cx, &content, crate::i18n::tr("This mini-app card is unsupported or invalid."), None, None, None, None, None);
                        }
                    }
                    new_drawn_status.content_drawn = true;
                    (item, false)
                }
                MessageType::Text(TextMessageEventContent { body, formatted, .. }) => {
                    has_html_body = formatted.as_ref().is_some_and(|f| f.format == MessageFormat::Html);
                    let template = if mobile {
                        if event_tl_item.is_own() { id!(MobileOwnMessage) } else { id!(MobileMessage) }
                    } else if own_on_right {
                        id!(OwnMessage)
                    } else if use_compact_view {
                        id!(CondensedMessage)
                    } else {
                        id!(Message)
                    };
                    let (item, existed) = list.item_with_existed(cx, item_id, template);
                    if existed && item_drawn_status.content_drawn {
                        (item, true)
                    } else {
                        let html_or_plaintext_ref =
                            item.html_or_plaintext(cx, ids!(content.message));
                        let mut link_preview_ref =
                            item.link_preview(cx, ids!(content.link_preview_view));
                        let (body, formatted) = present_message_body(
                            #[cfg(feature = "agent_chat")]
                            &mut agent_presentation,
                            body,
                            formatted.as_ref(),
                        );
                        // TODO(R4): this file is over budget; split per-msgtype drawing out of `populate_message_view`.
                        // The issue watcher's hand-off draws as its compact notice, without a link preview.
                        let issue_notice = crate::hagency::issue_watch::notice::of_event(event_tl_item).map(|n| n.view());
                        let is_issue_handoff = issue_notice.is_some();
                        let (body, formatted) = match issue_notice {
                            Some((plain, html)) => (Cow::Owned(plain), Some(Cow::Owned(html))),
                            None => (body, formatted),
                        };
                        if is_issue_handoff {
                            // Empty links clear a preview left by a reused item.
                            link_preview_ref.populate_below_message(cx, &[], media_cache, link_preview_cache, &populate_image_message_content);
                        }
                        // A memory proposal sent as text gives way to its intro too (the card shows it).
                        let (body, formatted) = match proposal_card_intro(event_tl_item, timeline_kind.room_id()) {
                            Some(intro) => (Cow::Owned(intro), None),
                            None => (body, formatted),
                        };
                        new_drawn_status.content_drawn = populate_text_message_content(
                            cx,
                            &html_or_plaintext_ref,
                            &body,
                            formatted.as_deref(),
                            room_mention_room_id,
                            (!is_issue_handoff).then_some(&mut link_preview_ref),
                            Some(&mut *media_cache),
                            Some(&mut *link_preview_cache),
                        );
                        (item, false)
                    }
                }
                // A notice message is just a message sent by an automated bot,
                // so we treat it just like a message but use a different font color.
                MessageType::Notice(NoticeMessageEventContent{body, formatted, ..}) => {
                    is_notice = true;
                    has_html_body = formatted.as_ref().is_some_and(|f| f.format == MessageFormat::Html);
                    let template = if mobile {
                        if event_tl_item.is_own() { id!(MobileOwnMessage) } else { id!(MobileMessage) }
                    } else if own_on_right {
                        id!(OwnMessage)
                    } else if use_compact_view {
                        id!(CondensedMessage)
                    } else {
                        id!(Message)
                    };
                    let (item, existed) = list.item_with_existed(cx, item_id, template);
                    if existed && item_drawn_status.content_drawn {
                        (item, true)
                    } else {
                        let html_or_plaintext_ref = item.html_or_plaintext(cx, ids!(content.message));
                        // Apply gray color to all text styles for notice messages.
                        // This covers both rendering paths in HtmlOrPlaintext: the rich
                        // `html_view.html` widget (used when the message has an HTML body)
                        // and the `plaintext_view.pt_label` (used for plain-text notices).
                        let mut html_widget = html_or_plaintext_ref.html(cx, ids!(html_view.html));
                        script_apply_eval!(cx, html_widget, {
                            font_color: mod.widgets.COLOR_MESSAGE_NOTICE_TEXT,
                            draw_block +: {
                                quote_fg_color: mod.widgets.COLOR_MESSAGE_NOTICE_TEXT,
                            }
                        });
                        let mut pt_label = html_or_plaintext_ref.label(cx, ids!(plaintext_view.pt_label));
                        script_apply_eval!(cx, pt_label, {
                            draw_text +: {
                                color: mod.widgets.COLOR_MESSAGE_NOTICE_TEXT
                            }
                        });
                        let mut link_preview_ref =
                            item.link_preview(cx, ids!(content.link_preview_view));
                        let (body, formatted) = present_message_body(
                            #[cfg(feature = "agent_chat")]
                            &mut agent_presentation,
                            body,
                            formatted.as_ref(),
                        );
                        // A memory proposal shows as a card; its notice body gives way to one intro line.
                        let memory_intro = proposal_card_intro(event_tl_item, timeline_kind.room_id());
                        let (body, formatted) = match memory_intro.as_deref() {
                            Some(intro) => (Cow::Borrowed(intro), None),
                            None => (body, formatted),
                        };
                        new_drawn_status.content_drawn = populate_text_message_content(
                            cx,
                            &html_or_plaintext_ref,
                            &body,
                            formatted.as_deref(),
                            room_mention_room_id,
                            Some(&mut link_preview_ref),
                            Some(media_cache),
                            Some(link_preview_cache),
                        );
                        (item, false)
                    }
                }
                MessageType::ServerNotice(sn) => {
                    is_server_notice = true;
                    has_html_body = false;
                    let (item, existed) = list.item_with_existed(cx, item_id, id!(Message));
                    if existed && item_drawn_status.content_drawn {
                        (item, true)
                    } else {
                        let html_or_plaintext_ref = item.html_or_plaintext(cx, ids!(content.message));
                        // Apply red color to all text styles for server notices.
                        let mut html_widget = html_or_plaintext_ref.html(cx, ids!(html_view.html));
                        script_apply_eval!(cx, html_widget, {
                            font_color: mod.widgets.COLOR_FG_DANGER_RED
                            draw_text +: { color: mod.widgets.COLOR_FG_DANGER_RED }
                            draw_block +: {
                                line_color: mod.widgets.COLOR_FG_DANGER_RED
                                quote_fg_color: mod.widgets.COLOR_FG_DANGER_RED
                            }
                        });
                        let formatted = format!(
                            "<b>Server notice:</b> {}<br><br><i>Notice type:</i>: {}{}{}",
                            utils::escape_text_and_line_breaks(&sn.body),
                            htmlize::escape_text(sn.server_notice_type.as_str()),
                            sn.limit_type.as_ref()
                                .map(|l| format!("<br><i>Limit type:</i> {}", htmlize::escape_text(l.as_str())))
                                .unwrap_or_default(),
                            sn.admin_contact.as_ref()
                                .map(|c| format!("<br><i>Admin contact:</i> {}", utils::escape_text_and_line_breaks(c)))
                                .unwrap_or_default(),
                        );
                        let mut link_preview_ref =
                            item.link_preview(cx, ids!(content.link_preview_view));
                        new_drawn_status.content_drawn = populate_text_message_content(
                            cx,
                            &html_or_plaintext_ref,
                            &sn.body,
                            Some(&FormattedBody {
                                format: MessageFormat::Html,
                                body: formatted,
                            }),
                            room_mention_room_id,
                            Some(&mut link_preview_ref),
                            Some(media_cache),
                            Some(link_preview_cache),
                        );
                        (item, false)
                    }
                }
                // An emote is just like a message but is prepended with the user's name
                // to indicate that it's an "action" that the user is performing.
                MessageType::Emote(EmoteMessageEventContent { body, formatted, .. }) => {
                    has_html_body = formatted.as_ref().is_some_and(|f| f.format == MessageFormat::Html);
                    let template = if mobile {
                        if event_tl_item.is_own() { id!(MobileOwnMessage) } else { id!(MobileMessage) }
                    } else if own_on_right {
                        id!(OwnMessage)
                    } else if use_compact_view {
                        id!(CondensedMessage)
                    } else {
                        id!(Message)
                    };
                    let (item, existed) = list.item_with_existed(cx, item_id, template);
                    if existed && item_drawn_status.content_drawn {
                        (item, true)
                    } else {
                        // Draw the profile up front here because we need the username for the emote body.
                        let (username, profile_drawn) = item.avatar(cx, ids!(profile.avatar)).set_avatar_and_get_username(
                            cx,
                            timeline_kind,
                            event_tl_item.sender(),
                            Some(event_tl_item.sender_profile()),
                            event_tl_item.event_id(),
                            true,
                        );

                        // Prepend a "* <username> " to the emote body, as suggested by the Matrix spec.
                        let (body, formatted) = if let Some(fb) = formatted.as_ref() {
                            (
                                Cow::from(&fb.body),
                                Some(FormattedBody {
                                    format: fb.format.clone(),
                                    body: format!("* {} {}", username, fb.body),
                                })
                            )
                        } else {
                            (Cow::from(format!("* {} {}", username, body)), None)
                        };
                        let html_or_plaintext_ref =
                            item.html_or_plaintext(cx, ids!(content.message));
                        let mut link_preview_ref =
                            item.link_preview(cx, ids!(content.link_preview_view));
                        let link_previews_drawn = populate_text_message_content(
                            cx,
                            &html_or_plaintext_ref,
                            &body,
                            formatted.as_ref(),
                            room_mention_room_id,
                            Some(&mut link_preview_ref),
                            Some(media_cache),
                            Some(link_preview_cache),
                        );
                        set_username_and_get_avatar_retval = Some((username, profile_drawn));
                        new_drawn_status.content_drawn = link_previews_drawn;
                        (item, false)
                    }
                }
                MessageType::Image(image) => {
                    has_html_body = image.formatted.as_ref()
                        .is_some_and(|f| f.format == MessageFormat::Html);
                    let template = if mobile {
                        if event_tl_item.is_own() { id!(MobileOwnImageMessage) } else { id!(MobileImageMessage) }
                    } else if own_on_right {
                        id!(OwnImageMessage)
                    } else if use_compact_view {
                        id!(CondensedImageMessage)
                    } else {
                        id!(ImageMessage)
                    };
                    let (item, existed) = list.item_with_existed(cx, item_id, template);
                    let was_cached = existed && item_drawn_status.content_drawn;
                    let text_or_image_ref = item.text_or_image(cx, ids!(content.message.image));
                    let fallback = if was_cached {
                        // Cached path re-reads the status the widget already has.
                        text_or_image_ref.status().is_text().then(|| DownloadableAttachment {
                            media_source: image.source.clone(),
                            filename: image.filename().to_owned(),
                            size: image.info.as_ref().and_then(|i| i.size).map(u64::from),
                            kind: DownloadKind::Image,
                        })
                    } else {
                        let (is_image_fully_drawn, fallback) = populate_timeline_image_content(
                            cx,
                            &text_or_image_ref,
                            image.info.as_deref(),
                            image.source.clone(),
                            msg.body(),
                            media_cache,
                            image.filename(),
                            image.info.as_ref().and_then(|i| i.size).map(u64::from),
                            DownloadKind::Image,
                            event_tl_item.is_own(),
                            explicitly_requested_images,
                        );
                        new_drawn_status.content_drawn = is_image_fully_drawn;
                        populate_media_caption(cx, &item, image.formatted_caption(), image.caption());
                        fallback
                    };
                    download_info = fallback;
                    (item, was_cached)
                }
                MessageType::Location(location) => {
                    has_html_body = false;
                    let template = if mobile {
                        if event_tl_item.is_own() { id!(MobileOwnMessage) } else { id!(MobileMessage) }
                    } else if own_on_right {
                        id!(OwnMessage)
                    } else if use_compact_view {
                        id!(CondensedMessage)
                    } else {
                        id!(Message)
                    };
                    let (item, existed) = list.item_with_existed(cx, item_id, template);
                    if existed && item_drawn_status.content_drawn {
                        (item, true)
                    } else {
                        let html_or_plaintext_ref =
                            item.html_or_plaintext(cx, ids!(content.message));
                        item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                        let is_location_fully_drawn = populate_location_message_content(
                            cx,
                            &html_or_plaintext_ref,
                            location,
                        );
                        new_drawn_status.content_drawn = is_location_fully_drawn;
                        (item, false)
                    }
                }
                MessageType::File(file_content) => {
                    has_html_body = file_content.formatted.as_ref().is_some_and(|f| f.format == MessageFormat::Html);
                    let file_size = file_content
                        .info
                        .as_ref()
                        .and_then(|i| i.size)
                        .map(u64::from);
                    let file_mimetype = file_content
                        .info
                        .as_ref()
                        .and_then(|info| info.mimetype.as_deref());
                    let file_kind = DownloadKind::for_file(file_content.filename(), file_mimetype);
                    if file_kind == DownloadKind::Image
                        && file_size.is_none_or(|s| s <= crate::memory_budget::IMAGE_FILE_BYTES as u64)
                    {
                        let template = if mobile {
                            if event_tl_item.is_own() { id!(MobileOwnImageMessage) } else { id!(MobileImageMessage) }
                        } else if own_on_right {
                            id!(OwnImageMessage)
                        } else if use_compact_view {
                            id!(CondensedImageMessage)
                        } else {
                            id!(ImageMessage)
                        };
                        let (item, existed) = list.item_with_existed(cx, item_id, template);
                        let was_cached = existed && item_drawn_status.content_drawn;
                        let text_or_image_ref = item.text_or_image(cx, ids!(content.message.image));
                        let fallback = if was_cached {
                            text_or_image_ref.status().is_text().then(|| DownloadableAttachment {
                                media_source: file_content.source.clone(),
                                filename: file_content.filename().to_owned(),
                                size: file_size,
                                kind: DownloadKind::Image,
                            })
                        } else {
                            let mut image_info = ImageInfo::new();
                            if let Some(info) = file_content.info.as_deref() {
                                image_info.mimetype = info.mimetype.clone();
                                image_info.size = info.size;
                                image_info.thumbnail_source = info.thumbnail_source.clone();
                                image_info.thumbnail_info = info.thumbnail_info.clone();
                            }
                            let (is_image_fully_drawn, fallback) = populate_timeline_image_content(
                                cx,
                                &text_or_image_ref,
                                Some(&image_info),
                                file_content.source.clone(),
                                msg.body(),
                                media_cache,
                                file_content.filename(),
                                file_size,
                                DownloadKind::Image,
                                event_tl_item.is_own(),
                                explicitly_requested_images,
                            );
                            new_drawn_status.content_drawn = is_image_fully_drawn;
                            populate_media_caption(
                                cx,
                                &item,
                                file_content.formatted_caption(),
                                file_content.caption(),
                            );
                            fallback
                        };
                        download_info = fallback;
                        (item, was_cached)
                    } else {
                        download_info = Some(DownloadableAttachment {
                            media_source: file_content.source.clone(),
                            filename: file_content.filename().to_owned(),
                            size: file_size,
                            kind: file_kind,
                        });
                        let template = if mobile {
                            if event_tl_item.is_own() { id!(MobileOwnMessage) } else { id!(MobileMessage) }
                        } else if own_on_right {
                            id!(OwnMessage)
                        } else if use_compact_view {
                            id!(CondensedMessage)
                        } else {
                            id!(Message)
                        };
                        let (item, existed) = list.item_with_existed(cx, item_id, template);
                        if existed && item_drawn_status.content_drawn {
                            (item, true)
                        } else {
                            let html_or_plaintext_ref =
                                item.html_or_plaintext(cx, ids!(content.message));
                            item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                            new_drawn_status.content_drawn = populate_file_message_content(
                                cx,
                                &html_or_plaintext_ref,
                                file_content,
                            );
                            (item, false)
                        }
                    }
                }
                MessageType::Audio(audio) => {
                    has_html_body = audio.formatted.as_ref().is_some_and(|f| f.format == MessageFormat::Html);
                    download_info = Some(DownloadableAttachment {
                        media_source: audio.source.clone(),
                        filename: audio.filename().to_owned(),
                        size: audio.info.as_ref().and_then(|i| i.size).map(u64::from),
                        kind: DownloadKind::Audio,
                    });
                    let template = if mobile {
                        if event_tl_item.is_own() { id!(MobileOwnMessage) } else { id!(MobileMessage) }
                    } else if own_on_right {
                        id!(OwnMessage)
                    } else if use_compact_view {
                        id!(CondensedMessage)
                    } else {
                        id!(Message)
                    };
                    let (item, existed) = list.item_with_existed(cx, item_id, template);
                    if existed && item_drawn_status.content_drawn {
                        (item, true)
                    } else {
                        let html_or_plaintext_ref =
                            item.html_or_plaintext(cx, ids!(content.message));
                        item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                        new_drawn_status.content_drawn = populate_audio_message_content(
                            cx,
                            &html_or_plaintext_ref,
                            audio,
                        );
                        (item, false)
                    }
                }
                MessageType::Video(video) => {
                    has_html_body = video.formatted.as_ref().is_some_and(|f| f.format == MessageFormat::Html);
                    download_info = Some(DownloadableAttachment {
                        media_source: video.source.clone(),
                        filename: video.filename().to_owned(),
                        size: video.info.as_ref().and_then(|i| i.size).map(u64::from),
                        kind: DownloadKind::Video,
                    });
                    let template = if mobile {
                        if event_tl_item.is_own() { id!(MobileOwnMessage) } else { id!(MobileMessage) }
                    } else if own_on_right {
                        id!(OwnMessage)
                    } else if use_compact_view {
                        id!(CondensedMessage)
                    } else {
                        id!(Message)
                    };
                    let (item, existed) = list.item_with_existed(cx, item_id, template);
                    if existed && item_drawn_status.content_drawn {
                        (item, true)
                    } else {
                        let html_or_plaintext_ref =
                            item.html_or_plaintext(cx, ids!(content.message));
                        item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                        new_drawn_status.content_drawn = populate_video_message_content(
                            cx,
                            &html_or_plaintext_ref,
                            video,
                        );
                        (item, false)
                    }
                }
                MessageType::VerificationRequest(verification) => {
                    has_html_body = verification.formatted.as_ref().is_some_and(|f| f.format == MessageFormat::Html);
                    let template = id!(Message);
                    let (item, existed) = list.item_with_existed(cx, item_id, template);
                    if existed && item_drawn_status.content_drawn {
                        (item, true)
                    } else {
                        // Use `FormattedBody` to hold our custom summary of this verification request.
                        let formatted = FormattedBody {
                            format: MessageFormat::Html,
                            body: format!(
                                "<i>Sent a <b>verification request</b> to {}.<br>(Supported methods: {})</i>",
                                verification.to,
                                verification.methods
                                    .iter()
                                    .map(|m| m.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            ),
                        };
                        let html_or_plaintext_ref =
                            item.html_or_plaintext(cx, ids!(content.message));
                        let mut link_preview_ref =
                            item.link_preview(cx, ids!(content.link_preview_view));

                        new_drawn_status.content_drawn = populate_text_message_content(
                            cx,
                            &html_or_plaintext_ref,
                            &verification.body,
                            Some(&formatted),
                            room_mention_room_id,
                            Some(&mut link_preview_ref),
                            Some(media_cache),
                            Some(link_preview_cache),
                        );
                        (item, false)
                    }
                }
                _ => {
                    has_html_body = false;
                    // Agent-chat approval messages use custom msgtypes. Their
                    // security-sensitive fields come from the original event, never
                    // from an edit, and parsing is deferred to this rare branch so
                    // ordinary messages never deserialize JSON on a draw.
                    #[cfg(feature = "agent_chat")]
                    let agent_chat_body: Option<String> = {
                        agent_chat_message = crate::agent_chat::approval_message_of(event_tl_item);
                        agent_chat_message.as_ref().map(ApprovalMessage::bubble_text)
                    };
                    #[cfg(not(feature = "agent_chat"))]
                    let agent_chat_body: Option<String> = None;
                    let template = if agent_chat_body.is_some() && use_compact_view {
                        id!(CondensedMessage)
                    } else {
                        id!(Message)
                    };
                    let (item, existed) = list.item_with_existed(cx, item_id, template);
                    if existed && item_drawn_status.content_drawn {
                        (item, true)
                    } else if let Some(agent_chat_body) = agent_chat_body {
                        let html_or_plaintext_ref = item.html_or_plaintext(cx, ids!(content.message));
                        item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                        new_drawn_status.content_drawn = populate_text_message_content(
                            cx,
                            &html_or_plaintext_ref,
                            &agent_chat_body,
                            None,
                            None,
                            None,
                            None,
                            None,
                        );
                        (item, false)
                    } else {
                        item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                        item.label(cx, ids!(content.message)).set_text(
                            cx,
                            &format!("[Unsupported {:?}]", msg_like_content.kind),
                        );
                        new_drawn_status.content_drawn = true;
                        (item, false)
                    }
                }
            }
        }
        // Handle sticker messages that are static images.
        MsgLikeKind::Sticker(sticker) => {
            has_html_body = false;
            let StickerEventContent { body, info, source, .. } = sticker.content();
            let template = if own_on_right {
                id!(OwnImageMessage)
            } else if use_compact_view {
                id!(CondensedImageMessage)
            } else {
                id!(ImageMessage)
            };
            let (item, existed) = list.item_with_existed(cx, item_id, template);
            let was_cached = existed && item_drawn_status.content_drawn;

            let text_or_image_ref = item.text_or_image(cx, ids!(content.message.image));
            let media_source: MediaSource = source.clone().into();
            let filename = if body.is_empty() { "sticker" } else { body.as_str() };
            let size = info.size.map(u64::from);
            download_info = if was_cached {
                text_or_image_ref.status().is_text().then(|| DownloadableAttachment {
                    media_source,
                    filename: filename.to_owned(),
                    size,
                    kind: DownloadKind::Image,
                })
            } else {
                let (is_image_fully_drawn, fallback) = populate_timeline_image_content(
                    cx,
                    &text_or_image_ref,
                    Some(info),
                    media_source,
                    body,
                    media_cache,
                    filename,
                    size,
                    DownloadKind::Image,
                    event_tl_item.is_own(),
                    explicitly_requested_images,
                );
                new_drawn_status.content_drawn = is_image_fully_drawn;
                populate_media_caption(cx, &item, None, None);
                fallback
            };
            (item, was_cached)
        }
        // Handle messages that have been redacted (deleted).
        MsgLikeKind::Redacted => {
            has_html_body = false;
            let template = if own_on_right {
                id!(OwnMessage)
            } else if use_compact_view {
                id!(CondensedMessage)
            } else {
                id!(Message)
            };
            let (item, existed) = list.item_with_existed(cx, item_id, template);
            if existed && item_drawn_status.content_drawn {
                (item, true)
            } else {
                let html_or_plaintext_ref = item.html_or_plaintext(cx, ids!(content.message));
                // Redacted messages have no link preview; clear any stale one from a reused row.
                item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                // Apply a smaller font size for redacted messages.
                let mut html_widget = html_or_plaintext_ref.html(cx, ids!(html_view.html));
                script_apply_eval!(cx, html_widget, {
                    font_size: mod.widgets.REDACTED_MESSAGE_FONT_SIZE
                    text_style_normal +: { font_size: mod.widgets.REDACTED_MESSAGE_FONT_SIZE }
                    text_style_italic +: { font_size: mod.widgets.REDACTED_MESSAGE_FONT_SIZE }
                    text_style_bold +: { font_size: mod.widgets.REDACTED_MESSAGE_FONT_SIZE }
                    text_style_bold_italic +: { font_size: mod.widgets.REDACTED_MESSAGE_FONT_SIZE }
                    text_style_fixed +: { font_size: mod.widgets.REDACTED_MESSAGE_FONT_SIZE }
                });
                new_drawn_status.content_drawn = populate_redacted_message_content(
                    cx,
                    &html_or_plaintext_ref,
                    event_tl_item,
                    timeline_kind.room_id(),
                );
                (item, false)
            }
        }
        other => {
            has_html_body = false;
            let (item, existed) = list.item_with_existed(cx, item_id, id!(Message));
            if existed && item_drawn_status.content_drawn {
                (item, true)
            } else {
                item.link_preview(cx, ids!(content.link_preview_view)).clear(cx);
                item.label(cx, ids!(content.message)).set_text(
                    cx,
                    &format!("[Unsupported {:?}] ", other),
                );
                new_drawn_status.content_drawn = true;
                (item, false)
            }
        }
    };

    // An agent's text reply renders in `content.agent_reply` (below), not in
    // `content.message`. Give `content.message` its final visibility once:
    // showing it here and hiding it again below changed it twice per draw, and
    // each change redrew the timeline, so an agent reply on screen redrew the
    // window every frame.
    #[cfg(feature = "agent_chat")]
    let agent_text = match &msg_like_content.kind {
        MsgLikeKind::Message(msg) => match msg.msgtype() {
            MessageType::Text(text) => Some((&text.body, text.formatted.as_ref())),
            MessageType::Notice(text) => Some((&text.body, text.formatted.as_ref())),
            _ => None,
        },
        _ => None,
    };
    // A proposal shows only its card and the intro line in `content.message`: the
    // Agent reply renderer would draw the raw proposal body again below the card.
    #[cfg(feature = "agent_chat")]
    let agent_text = agent_reply_text(agent_text, proposal_card_intro(event_tl_item, timeline_kind.room_id()).is_some());
    #[cfg(feature = "agent_chat")]
    let agent_reply = renders_as_agent_reply(
        agent_text.is_some(),
        event_tl_item.event_id().is_some(),
        agent_presentation.is_some(),
    );
    #[cfg(not(feature = "agent_chat"))]
    let agent_reply = false;
    // Alternative card renderers can source their body from another event.
    #[cfg(feature = "tsp")]
    let tsp_body_visible = web_mini_app.is_none() && forward_bundle.is_none() && !agent_reply;
    item.widget(cx, ids!(content.message)).set_visible(cx, web_mini_app.is_none() && forward_bundle.is_none() && !agent_reply);
    item.forward_card(cx, ids!(content.forward_card)).set_bundle(cx, forward_bundle);
    new_drawn_status.content_drawn &= item.mini_app_card(cx, ids!(content.mini_app_card)).set_app(
        cx, web_mini_app, timeline_kind,
        |source| media_cache.try_get_media_or_fetch(source, MediaFormat::File).0,
    );

    let timeline_event_id = event_tl_item.identifier();

    if mobile {
        let direct = cx.get_global::<RoomsListRef>().is_direct_room(timeline_kind.room_id()).unwrap_or(false);
        #[cfg(feature = "agent_chat")]
        let agent = agent_presentation.is_some() || crate::agent_access::framework_label(event_tl_item.sender()).is_some();
        #[cfg(not(feature = "agent_chat"))]
        let agent = false;
        item.view(cx, ids!(content.username_view)).set_visible(cx, !event_tl_item.is_own() && (!direct || agent));
    }

    // If we didn't use a cached item, we need to draw all other message content:
    // the reactions, the read receipts avatar row, the reply preview.
    if !used_cached_item {
        // Redacted messages must never show reactions, even if the SDK still reports some.
        let reactions = (!matches!(msg_like_content.kind, MsgLikeKind::Redacted))
            .then(|| event_tl_item.reactions());
        item.reaction_list(cx, ids!(content.reaction_list)).set_list(
            cx,
            reactions,
            timeline_kind,
            &timeline_event_id,
            item_id,
        );
        populate_read_receipts(&item, cx, timeline_kind, event_tl_item);
        let mobile_reply = item.widget(cx, ids!(mobile_reply_preview));
        let reply = if mobile_reply.is_empty() { item.widget(cx, ids!(replied_to_message)) } else { mobile_reply };
        let is_reply_fully_drawn = draw_replied_to_message(
            cx,
            &reply,
            timeline_kind,
            msg_like_content.in_reply_to.as_ref(),
            event_tl_item.event_id(),
        );
        let is_thread_summary_fully_drawn = populate_thread_root_summary(
            cx,
            &item,
            item_id,
            timeline_kind,
            msg_like_content,
            event_tl_item,
            fetched_thread_summaries,
            pending_thread_summary_fetches,
        );

        // The content is only considered to be fully drawn if the logic above marked it as such
        // *and* if the reply preview was also fully drawn
        // *and* if the thread root summary (if applicable) was also fully drawn.
        new_drawn_status.content_drawn &= is_reply_fully_drawn;
        new_drawn_status.content_drawn &= is_thread_summary_fully_drawn;
    }


    // Re-set even for cached items: the portal list recycles widgets, so
    // the same template might now be showing a totally different message.
    let message_details = MessageDetails {
        thread_root_event_id: msg_like_content.thread_root.clone().or_else(|| {
            msg_like_content.thread_summary.as_ref()
                .and_then(|_| event_tl_item.event_id().map(|id| id.to_owned()))
        }),
        timeline_event_id,
        item_id,
        related_event_id: msg_like_content.in_reply_to.as_ref().map(|r| r.event_id.clone()),
        room_screen_widget_uid,
        abilities: MessageAbilities::from_user_power_and_event(
            user_power_levels,
            event_tl_item,
            msg_like_content,
            pinned_events,
            has_html_body,
            timeline_kind.thread_root_event_id().is_some(),
        ),
        should_be_highlighted: event_tl_item.is_highlighted() || has_room_mention,
        selected_text: None,
    };
    let download_state = download_info.as_ref()
        .and_then(|info| {
            let mxc = media_source_mxc(&info.media_source);
            pending_downloads.iter()
                .find(|p| &p.mxc == mxc)
                .map(|p| p.state.display(p.kind))
        })
        .unwrap_or_default();
    let is_reply_expanded = expanded_reply_previews.contains(&message_details.timeline_event_id);
    let usage_identity = format!("{}|{}|{:?}", crate::sliding_sync::current_user_id().map(|id|id.to_string()).unwrap_or_default(), timeline_kind.room_id(), message_details.timeline_event_id);
    item.as_message().set_data(
        cx,
        message_details,
        event_tl_item,
        download_info,
        download_state,
        is_reply_expanded,
        is_newest_sent,
        is_blocked_by_failed_send,
        is_room_encrypted,
    );

    let usage = match &msg_like_content.kind {
        MsgLikeKind::Message(msg) => match msg.msgtype() {
            MessageType::Text(text) => crate::shared::agent_usage::parse_usage(event_tl_item.sender().localpart(), &text.body, text.formatted.is_some()),
            _ => None,
        },
        _ => None,
    };
    {
        use crate::shared::agent_usage::AgentUsageWidgetRefExt;
        item.agent_usage(cx,ids!(content.agent_usage)).populate(cx,usage_identity.clone(),usage.as_ref());
        // Both placements share the same event key; only the name row has a button.
        item.agent_usage(cx,ids!(content.username_view.agent_usage_toggle)).populate(cx,usage_identity,usage.as_ref());
        if !mobile && use_compact_view {
            item.view(cx,ids!(content.username_view)).set_visible(cx,usage.is_some());
            if usage.is_some() {
                let username=get_profile_display_name(event_tl_item).unwrap_or_else(||event_tl_item.sender().localpart().to_owned());
                item.label(cx,ids!(content.username)).set_text(cx,&username);
            }
        }
        if let Some(usage)=&usage && !used_cached_item {
            let content=item.html_or_plaintext(cx,ids!(content.message));
            populate_text_message_content(cx,&content,usage.answer,None,has_room_mention.then(||timeline_kind.room_id()),None,None,None);
        }
    }
    #[cfg(feature = "agent_chat")]
    if !used_cached_item {
        use crate::agent_chat::reply::AgentReplyWidgetRefExt;
        let reply = item.agent_reply(cx, ids!(content.agent_reply));
        if let (Some((body, formatted)), Some(mut presentation), Some(event_id)) =
            (agent_text, agent_presentation.clone(), event_tl_item.event_id())
        {
            let (body, formatted) = presentation.present(usage.as_ref().map_or(body.as_str(),|u|u.answer), formatted);
            let identity = format!("{}|{}|{}", crate::sliding_sync::current_user_id().map(|id| id.to_string()).unwrap_or_default(), timeline_kind.room_id(), event_id);
            let fresh = crate::agent_chat::reply::event_is_fresh(event_tl_item);
            reply.populate(cx, identity, &body, formatted.as_deref(), crate::agent_chat::reply::event_is_live(event_tl_item), fresh);
        } else {
            reply.hide(cx);
        }
    }

    // The approval card must be (re)set on every non-cached populate: a recycled
    // Message widget may have shown a card for a different message before.
    #[cfg(feature = "agent_chat")]
    if !used_cached_item {
        use crate::agent_chat::octos_card::OctosActionCardWidgetRefExt;
        item.octos_action_card(cx, ids!(content.octos_action_card)).populate(cx, timeline_kind.room_id(), event_tl_item);
        {
            use crate::agent_chat::gitfab_card::GitfabStageCardWidgetRefExt;
            item.gitfab_stage_card(cx, ids!(content.gitfab_stage_card)).populate(cx, event_tl_item);
        }
        populate_agent_chat_approval_card(
            cx,
            &item,
            event_tl_item,
            timeline_kind.room_id(),
            agent_chat_message.as_ref(),
            agent_chat_approvals,
        );
        if agent_chat_message.is_none() && !populate_shared_permission_card(cx, &item, event_tl_item, timeline_kind) {
            populate_resend_card(cx, &item, event_tl_item, timeline_kind);
        }
        populate_agent_question_card(cx, &item, event_tl_item, timeline_kind);
    }
    if !used_cached_item {
        populate_agent_run_cards(cx, &item, event_tl_item, timeline_kind);
        // TODO(R4): this file is over budget; split message-card population into its own module.
        item.memory_proposal_card(cx, ids!(content.memory_proposal_card))
            .show(cx, timeline_kind.room_id(), super::room_memory::proposal_of(event_tl_item, timeline_kind.room_id()));
        item.skill_proposal_card(cx, ids!(content.skill_proposal_card))
            .show(cx, timeline_kind.room_id(), super::room_skills::proposal_of(event_tl_item, timeline_kind.room_id()));
    }

    // If `used_cached_item` is false, we should always redraw the profile, even if profile_drawn is true.
    let skip_draw_profile =
        use_compact_view || (used_cached_item && item_drawn_status.profile_drawn);
    if skip_draw_profile {
        // log!("\t --> populate_message_view(): SKIPPING profile draw for item_id: {item_id}");
        new_drawn_status.profile_drawn = true;
    } else {
        // log!("\t --> populate_message_view(): DRAWING  profile draw for item_id: {item_id}");
        let mut username_label = item.label(cx, ids!(content.username));

        if !is_server_notice { // the normal case
            let (username, profile_drawn) = set_username_and_get_avatar_retval.unwrap_or_else(||
                item.avatar(cx, ids!(profile.avatar)).set_avatar_and_get_username(
                    cx,
                    timeline_kind,
                    event_tl_item.sender(),
                    Some(event_tl_item.sender_profile()),
                    event_tl_item.event_id(),
                    true,
                )
            );
            if is_notice {
                script_apply_eval!(cx, username_label, {
                    draw_text +: {
                        color: mod.widgets.COLOR_MESSAGE_NOTICE_TEXT
                    }
                });
            }
            username_label.set_text(cx, &username);
            #[cfg(feature = "agent_chat")]
            {
                let mut badge = item.widget(cx, ids!(content.username_view.agent_badge));
                match agent_presentation.as_ref() {
                    Some(presentation) => {
                        badge.set_visible(cx, true);
                        let mut label = item.label(cx, ids!(content.username_view.agent_badge.agent_badge_label));
                        label.set_text(cx, &presentation.badge_text());
                        // Workflow roles get the accent pair; a plain agent the neutral one.
                        // Widgets are recycled, so both branches must set both colours.
                        if presentation.role.is_some() {
                            script_apply_eval!(cx, badge, { draw_bg +: { color: (mod.widgets.RBX_ACCENT_SOFT) } });
                            script_apply_eval!(cx, label, { draw_text +: { color: (mod.widgets.RBX_ACCENT) } });
                        } else {
                            script_apply_eval!(cx, badge, { draw_bg +: { color: (mod.widgets.RBX_NEUTRAL_BG) } });
                            script_apply_eval!(cx, label, { draw_text +: { color: (mod.widgets.RBX_NEUTRAL_FG) } });
                        }
                    }
                    None => {
                        let framework = crate::agent_access::framework_label(event_tl_item.sender());
                        badge.set_visible(cx, framework.is_some());
                        if let Some(framework) = framework {
                            let mut label = item.label(cx, ids!(content.username_view.agent_badge.agent_badge_label));
                            label.set_text(cx, framework);
                            script_apply_eval!(cx, badge, {draw_bg +: {color: (mod.widgets.RBX_NEUTRAL_BG)}});
                            script_apply_eval!(cx, label, {draw_text +: {color: (mod.widgets.RBX_NEUTRAL_FG)}});
                        }
                    },
                }
            }
            new_drawn_status.profile_drawn = profile_drawn;
        }
        else {
            // Server notices are drawn with a red color avatar background and username.
            let avatar = item.avatar(cx, ids!(profile.avatar));
            let color = item
                .as_message()
                .borrow()
                .map(|m| m.appearance.role("color.status.danger.foreground"));
            avatar.show_text(cx, color, None, "⚠");
            username_label.set_text(cx, crate::i18n::tr("Server notice"));
            script_apply_eval!(cx, username_label, {
                draw_text +: {
                    color: (mod.widgets.COLOR_FG_DANGER_RED)
                }
            });
            new_drawn_status.profile_drawn = true;
        }
    }

    // If we've previously drawn the item content, skip all other steps.
    if used_cached_item && item_drawn_status.content_drawn && item_drawn_status.profile_drawn {
        return (item, new_drawn_status);
    }

    // Set the timestamp.
    if let Some(dt) = unix_time_millis_to_datetime(ts_millis) {
        item.timestamp(cx, ids!(profile.timestamp)).set_date_time(cx, dt);
    }

    // Set the "edited" indicator if this message was edited, otherwise hide it
    // (this widget may be reused for a non-edited message at the same row).
    let edited_indicator = item.edited_indicator(cx, ids!(edited_indicator));
    if msg_like_content.as_message().is_some_and(|m| m.is_edited()) {
        #[cfg(feature = "agent_chat")]
        let streaming = crate::agent_chat::reply::event_is_live(event_tl_item)
            && crate::agent_chat::reply::event_is_fresh(event_tl_item)
            && crate::agent_chat::agents::is_agent_localpart(event_tl_item.sender().localpart());
        #[cfg(not(feature = "agent_chat"))]
        let streaming = false;
        if streaming { edited_indicator.hide(cx); }
        else { edited_indicator.set_latest_edit(cx, event_tl_item); }
    } else {
        edited_indicator.hide(cx);
    }

    #[cfg(feature = "tsp")] {
        use crate::tsp::{message_signature::timeline_signature, tsp_sign_indicator::TspSignIndicatorWidgetRefExt};
        let indicator = item.tsp_sign_indicator(cx, ids!(profile.tsp_sign_indicator));
        if let Some(state) = tsp_body_visible.then(|| timeline_signature(event_tl_item, msg_like_content)).flatten() {
            indicator.show_with_state(cx, state);
        } else {
            indicator.hide(cx);
        }
    }

    (item, new_drawn_status)
}

/// Adjusts a text/notice body for display. With the `agent_chat` feature, messages
/// from agent accounts have the bridge's type marker and trailing permalink stripped
/// (see `crate::agent_chat::presentation`); everything else is passed through as-is.
#[cfg(feature = "agent_chat")]
fn present_message_body<'a>(
    presentation: &mut Option<AgentMessagePresentation>,
    body: &'a str,
    formatted: Option<&'a FormattedBody>,
) -> (Cow<'a, str>, Option<Cow<'a, FormattedBody>>) {
    match presentation {
        Some(presentation) => presentation.present(body, formatted),
        None => (Cow::Borrowed(body), formatted.map(Cow::Borrowed)),
    }
}

/// Adjusts a text/notice body for display; without the `agent_chat` feature this is the identity.
#[cfg(not(feature = "agent_chat"))]
fn present_message_body<'a>(
    body: &'a str,
    formatted: Option<&'a FormattedBody>,
) -> (Cow<'a, str>, Option<Cow<'a, FormattedBody>>) {
    (Cow::Borrowed(body), formatted.map(Cow::Borrowed))
}

/// Shows (or hides) the agent-chat approval card beneath a message, and keeps the
/// timeline's approval UI state informed of which cards still have live buttons.
#[cfg(feature = "agent_chat")]
fn populate_agent_chat_approval_card(
    cx: &mut Cx,
    item: &WidgetRef,
    event_tl_item: &EventTimelineItem,
    room_id: &RoomId,
    message: Option<&ApprovalMessage>,
    approvals: &mut ApprovalUiState,
) {
    let card = item.agent_approval_card(cx, ids!(content.agent_approval_card));
    let (Some(ApprovalMessage::Request(request)), Some(event_id)) = (message, event_tl_item.event_id()) else {
        card.set_state(cx, None);
        if event_tl_item.event_id().is_some()
            && event_tl_item.original_json()
                .and_then(|raw| raw.get_field::<serde_json::Value>("content").ok()).flatten()
                .is_some_and(|content| crate::agent_chat::approval::public_approval_notice_agent(&content).is_some())
        {
            card.show_pending(cx, room_id);
        }
        return;
    };
    let decision = crate::agent_chat::approval_runtime::decision(room_id, event_id, request, current_unix_time_millis());
    if matches!(decision, ApprovalDecisionState::Pending) {
        approvals.track_live(event_id, request.expires_at_millis);
    } else {
        approvals.untrack_live(event_id);
    }
    card.set_state(cx, Some(&ApprovalCardState::new(request, decision)));
}

/// Shows a pending shared-execution permission request on the message that
/// raised it (the thread root in the room timeline), with the same buttons
/// the owner console offers. The request itself lives on the management
/// server; this card only presents it and sends the click back through it.
/// Returns whether the message has such a request.
#[cfg(feature = "agent_chat")]
fn populate_shared_permission_card(
    cx: &mut Cx,
    item: &WidgetRef,
    event_tl_item: &EventTimelineItem,
    timeline_kind: &TimelineKind,
) -> bool {
    use crate::agent_chat::approval::{ActionStyle, ApprovalAction, ApprovalDecisionState};
    use crate::hagency::pending_approvals::{self, LocalDecision};
    let card = item.agent_approval_card(cx, ids!(content.agent_approval_card));
    let Some(event_id) = event_tl_item.event_id() else { return false };
    let in_room_timeline = matches!(timeline_kind, TimelineKind::MainRoom { .. });
    let Some(pending) = pending_approvals::for_event(timeline_kind.room_id(), event_id.as_str(), in_room_timeline) else {
        return false;
    };
    let (title, summary) = pending_approvals::describe_for_review(&pending.row);
    // The same words as the notice at the end of the timeline; the card
    // translates labels and statuses through the catalog.
    let button = |id: &str, style: ActionStyle| ApprovalAction { id: id.into(), label: pending_approvals::decision_label(id).into(), style };
    let mut actions = vec![button("approve_once", ActionStyle::Primary)];
    if pending.session_allowed() {
        actions.push(button("approve_session", ActionStyle::Secondary));
    }
    actions.push(button("deny", ActionStyle::Danger));
    let chosen = |decision: &str| actions.iter().find(|a| a.id == decision).cloned().unwrap_or_else(|| button(decision, ActionStyle::Secondary));
    let now = current_unix_time_millis();
    let decision = match &pending.local {
        LocalDecision::Sending(d) => ApprovalDecisionState::Sending(chosen(d)),
        LocalDecision::Sent(d) => ApprovalDecisionState::Confirmed(pending_approvals::sent_status(d).into()),
        LocalDecision::Failed(..) => ApprovalDecisionState::Pending,
        LocalDecision::None if pending.expires_at_ms().is_some_and(|t| t <= now) => ApprovalDecisionState::Expired,
        LocalDecision::None if pending.row["encryptedPending"] == true => ApprovalDecisionState::Confirmed("Approval becomes available after the encrypted details arrive.".into()),
        LocalDecision::None if !pending.can_decide() => ApprovalDecisionState::Confirmed(crate::i18n::format("Waiting for resource owner {owner}", &[("owner", pending.owner_mxid().to_owned())])),
        LocalDecision::None => ApprovalDecisionState::Pending,
    };
    card.set_state(cx, Some(&crate::agent_chat::approval_card::ApprovalCardState { title, summary, decision, actions,
        }),
    );
    true
}

/// Offers "Send again" on a message that ended without a turn for some of
/// the Agents it was sent to, for as long as the room's status says it can
/// be sent again: the offer of the notice at the end of the timeline, on
/// every message the status lists and not only on the newest. A message
/// that the status says its reader sent again (`sentAgain`, from any of the
/// reader's devices) says so, and is offered for none of those Agents. On
/// the reader's own message, an Agent it is not offered for, or whose run's
/// outcome is unknown, has the notice's line for it, with the review of
/// original task records or who can review them
/// (`shared_permission_notice::message_card`).
#[cfg(feature = "agent_chat")]
fn populate_resend_card(
    cx: &mut Cx,
    item: &WidgetRef,
    event_tl_item: &EventTimelineItem,
    timeline_kind: &TimelineKind,
) {
    use crate::hagency::resend_offers;
    use super::shared_permission_notice::{card_state, message_card};
    let Some(event_id) = event_tl_item.event_id() else { return };
    let room = timeline_kind.room_id();
    let offer = resend_offers::for_event(room.as_str(), event_id.as_str());
    let rows = resend_offers::shown_rows(room.as_str(), event_id.as_str());
    let Some(shown) = message_card(&rows, offer.as_ref(), event_tl_item.is_own()) else { return };
    let state = card_state(&shown, |agent| OwnedUserId::try_from(agent).ok()
        .and_then(|id| crate::profile::user_profile_cache::get_user_display_name_for_room(cx, id, Some(room), true).into_option())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| agent.to_owned()));
    item.agent_approval_card(cx, ids!(content.agent_approval_card)).set_state(cx, Some(&state));
}

/// A valid Agent run status event (`im.hagency.agent_run`); the run card
/// displays it. A message that only claims the msgtype but carries no valid
/// card is not hidden: its plain body still shows.
fn is_agent_run_status(kind: &MsgLikeKind) -> bool {
    let MsgLikeKind::Message(message) = kind else { return false };
    let msgtype = message.msgtype();
    msgtype.msgtype() == ::hagency::agent_run_controls::MSGTYPE
        && is_run_card_data(msgtype.msgtype(), &msgtype.data())
}
/// Whether a custom message's data parses as a valid run card.
fn is_run_card_data(msgtype: &str, data: &serde_json::Map<String, serde_json::Value>) -> bool {
    let mut content = serde_json::Value::Object(data.clone());
    content["msgtype"] = msgtype.into();
    ::hagency::agent_run_controls::Card::from_content(&content).is_some()
}

fn populate_agent_run_cards(
    cx: &mut Cx,
    item: &WidgetRef,
    event: &EventTimelineItem,
    kind: &TimelineKind,
) {
    use super::agent_run_card::AgentRunCardWidgetRefExt;
    // A run that the status of the reader's own message says ended shows that
    // end, also while its card says it goes on (`run_controls::shown_for_event`).
    let room = kind.room_id();
    let entries = event
        .event_id()
        .map(|id| {
            crate::hagency::run_controls::shown_for_event(
                room,
                id.as_str(),
                matches!(kind, TimelineKind::MainRoom { .. }),
                |event| crate::hagency::resend_offers::shown_rows(room.as_str(), event),
            )
        })
        .unwrap_or_default();
    for (index, path) in [
        ids!(content.agent_run_card),
        ids!(content.agent_run_card_1),
        ids!(content.agent_run_card_2),
    ]
    .into_iter()
    .enumerate()
    {
        item.agent_run_card(cx, path)
            .set_entry(cx, entries.get(index));
    }
}

/// Shows the question an Agent asked during the run this message started (the
/// thread root in the room timeline), with its answer buttons, or hides the
/// card. The card itself lives in the room as the Agent's own message; this
/// only presents it and hands answers to the app to send.
#[cfg(feature = "agent_chat")]
fn populate_agent_question_card(
    cx: &mut Cx,
    item: &WidgetRef,
    event_tl_item: &EventTimelineItem,
    timeline_kind: &TimelineKind,
) {
    use crate::agent_chat::question_card::AgentQuestionCardWidgetRefExt;
    let in_room_timeline = matches!(timeline_kind, TimelineKind::MainRoom { .. });
    let shown = event_tl_item.event_id().map(|event_id| {
        crate::hagency::pending_questions::for_event(timeline_kind.room_id(), event_id.as_str(), in_room_timeline)
    }).unwrap_or_default();
    let paths = [ids!(content.agent_question_card), ids!(content.agent_question_card_1), ids!(content.agent_question_card_2)];
    debug_assert_eq!(paths.len(), crate::hagency::pending_questions::MAX_CARDS_PER_MESSAGE);
    for (index, path) in paths.into_iter().enumerate() {
        let view = shown.get(index).map(|q| crate::hagency::pending_questions::view(q, current_unix_time_millis()));
        item.agent_question_card(cx, path).set_view(cx, view.as_ref());
    }
}

/// Draws the Html or plaintext body of the given Text or Notice message into the `message_content_widget`.
/// Also populates link previews if a link_preview_ref is provided.
///
/// Returns whether the text items were fully drawn.
pub(crate) fn populate_text_message_content(
    cx: &mut Cx,
    message_content_widget: &HtmlOrPlaintextRef,
    body: &str,
    formatted_body: Option<&FormattedBody>,
    room_mention_room_id: Option<&OwnedRoomId>,
    link_preview_ref: Option<&mut LinkPreviewRef>,
    media_cache: Option<&mut MediaCache>,
    link_preview_cache: Option<&mut LinkPreviewCache>,
) -> bool {
    /// If this is a room mention, replace `@room` text in `html` with a pill
    /// link to the room so it renders as a red room pill with the room's avatar.
    fn apply_room_mention<'a>(html: Cow<'a, str>, room_id: Option<&OwnedRoomId>) -> Cow<'a, str> {
        if let Some(room_id) = room_id {
            // Only replace @room if it's NOT already inside an <a> tag
            // (some clients pre-link @room in the formatted_body).
            if html.contains("@room") && !html.contains("\">@room</a>") {
                return Cow::Owned(html.replace(
                    "@room",
                    &format!("<a href=\"https://matrix.to/#/{room_id}\">@room</a>"),
                ));
            }
        }
        html
    }

    // The message was HTML-formatted rich text.
    let mut links = Vec::new();
    if let Some(fb) = formatted_body.as_ref()
        .and_then(|fb| (fb.format == MessageFormat::Html).then_some(fb))
    {
        let linkified_html = utils::linkify_get_urls(
            utils::trim_start_html_whitespace(&fb.body),
            true,
            Some(&mut links),
        );
        let html = apply_room_mention(linkified_html, room_mention_room_id);
        message_content_widget.show_html(cx, html);
    }
    // The message was non-HTML plaintext.
    else {
        let linkified_html = match utils::linkify_get_urls(body, false, Some(&mut links)) {
            // Without a URL the linkifier returns raw text. A room mention will
            // promote it to HTML, so first escape literal markup and line breaks.
            Cow::Borrowed(text) if room_mention_room_id.is_some() && text.contains("@room") => {
                utils::escape_text_and_line_breaks(text)
            }
            html => html,
        };
        let html = apply_room_mention(linkified_html, room_mention_room_id);
        match html {
            Cow::Owned(linkified_html) => message_content_widget.show_html(cx, &linkified_html),
            Cow::Borrowed(plaintext) => message_content_widget.show_plaintext(cx, plaintext),
        }
    };

    // Populate link previews if all required parameters are provided
    if let (Some(link_preview_ref), Some(media_cache), Some(link_preview_cache)) = 
        (link_preview_ref, media_cache, link_preview_cache)
    {
        link_preview_ref.populate_below_message(
            cx,
            &links,
            media_cache,
            link_preview_cache,
            &populate_image_message_content,
        )
    } else {
        true
    }
}


/// Populates the caption (and makes its view visible) for the given message `item`.
///
/// Prefers the formatted caption (HTML), with an optional plaintext caption as fallback.
fn populate_media_caption(
    cx: &mut Cx,
    item: &WidgetRef,
    formatted_caption: Option<&FormattedBody>,
    backup_caption: Option<&str>,
) {
    let caption_view = item.view(cx, ids!(content.message.caption_view));
    let caption_ref = item.html_or_plaintext(cx, ids!(content.message.caption_view.caption));
    let should_show = if let Some(fb) = formatted_caption
        .filter(|fb| fb.format == MessageFormat::Html && !fb.body.trim().is_empty())
    {
        caption_ref.show_html(cx, &fb.body);
        true
    } else if let Some(text) = backup_caption.filter(|c| !c.trim().is_empty()) {
        caption_ref.show_plaintext(cx, text);
        true
    } else {
        false
    };
    caption_view.set_visible(cx, should_show);
}

fn decode_blurhash_into_image(
    cx: &mut Cx,
    image_info: Option<&ImageInfo>,
    img: ImageRef,
) -> Result<(usize, usize), image_cache::ImageError> {
    let Some(image_info) = image_info else {
        return Err(image_cache::ImageError::EmptyData);
    };
    let (Some(blurhash), Some(width), Some(height)) = (
        image_info.blurhash.as_deref(),
        image_info.width,
        image_info.height,
    ) else {
        return Err(image_cache::ImageError::EmptyData);
    };
    let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) else {
        return Err(image_cache::ImageError::EmptyData);
    };
    if width == 0 || height == 0 {
        warning!("Image had an invalid aspect ratio (width or height of 0).");
        return Err(image_cache::ImageError::EmptyData);
    }
    let aspect_ratio: f32 = width as f32 / height as f32;
    // Cap the blurhash to a max size of 500 pixels in each dimension
    // because the `blurhash::decode()` function can be rather expensive.
    let (mut capped_width, mut capped_height) = (width, height);
    if capped_height > BLURHASH_IMAGE_MAX_SIZE {
        capped_height = BLURHASH_IMAGE_MAX_SIZE;
        capped_width = (capped_height as f32 * aspect_ratio).floor().max(1.0) as u32;
    }
    if capped_width > BLURHASH_IMAGE_MAX_SIZE {
        capped_width = BLURHASH_IMAGE_MAX_SIZE;
        capped_height = (capped_width as f32 / aspect_ratio).floor().max(1.0) as u32;
    }
    match blurhash::decode(blurhash, capped_width, capped_height, 1.0) {
        Ok(data) => ImageBuffer::new(&data, capped_width as usize, capped_height as usize).map(|img_buff| {
            let texture = Some(img_buff.into_new_texture(cx));
            img.set_texture(cx, texture);
            img.size_in_pixels(cx).unwrap_or_default()
        }),
        Err(e) => {
            error!("Failed to decode blurhash {e:?}");
            Err(image_cache::ImageError::EmptyData)
        }
    }
}

fn show_loaded_timeline_image(
    cx: &mut Cx,
    text_or_image_ref: &TextOrImageRef,
    click_source: MediaSource,
    cache_source: &MediaSource,
    data: &Arc<[u8]>,
    media_format: &MediaFormat,
    body: &str,
) -> bool {
    let variant = if matches!(media_format, MediaFormat::File) { "full" } else { "thumb" };
    let cache_key = format!("{}#{variant}", media_source_mxc(cache_source));
    let show_image_result = text_or_image_ref.show_image(cx, Some(click_source), |cx, img| {
        crate::memory_budget::load_thumbnail_image(
            &img,
            cx,
            std::path::Path::new(&cache_key),
            Arc::clone(data),
            crate::memory_budget::TIMELINE_THUMBNAIL_MAX_SIDE,
        )
        .map(|()| img.size_in_pixels(cx).unwrap_or_default())
    });
    if let Err(e) = show_image_result {
        let err_str = crate::i18n::format(
            "{body}\n\nFailed to display image: {e}",
            &[("body", body.to_string()), ("e", format!("{:?}", e))],
        );
        error!("{err_str}");
        text_or_image_ref.show_text(cx, &err_str);
        return false;
    }
    true
}

/// Policy-aware timeline image renderer supporting `auto_download_images`, SQLite cache-only probes,
/// clickable undownloaded cards, and in-place explicit loads.
#[allow(clippy::too_many_arguments)]
fn populate_timeline_image_content(
    cx: &mut Cx,
    text_or_image_ref: &TextOrImageRef,
    image_info_source: Option<&ImageInfo>,
    original_source: MediaSource,
    body: &str,
    media_cache: &mut MediaCache,
    filename: &str,
    size: Option<u64>,
    kind: DownloadKind,
    is_own: bool,
    explicitly_requested_images: &HashSet<OwnedMxcUri>,
) -> (bool, Option<DownloadableAttachment>) {
    let mimetype = image_info_source.and_then(|info| info.mimetype.as_deref());
    let effective_size = size.or_else(|| image_info_source.and_then(|i| i.size).map(u64::from));
    let make_fallback = || DownloadableAttachment {
        media_source: original_source.clone(),
        filename: filename.to_owned(),
        size: effective_size,
        kind,
    };

    if let Some(mime) = mimetype {
        if !utils::is_supported_raster_image_mimetype(mime) {
            text_or_image_ref.show_text(
                cx,
                format!(
                    "{}{}Unsupported type {:?}",
                    body,
                    if body.trim().is_empty() { "" } else { "\n" },
                    mime,
                ),
            );
            return (
                true,
                Some(DownloadableAttachment {
                    kind: DownloadKind::File,
                    ..make_fallback()
                }),
            );
        }
    }

    let thumbnail_source = image_info_source.and_then(|info| info.thumbnail_source.as_ref());
    // Oversized guard (> IMAGE_FILE_BYTES without a separate thumbnail): offer OS Save-As.
    if let Some(sz) = effective_size
        && sz > crate::memory_budget::IMAGE_FILE_BYTES as u64
        && thumbnail_source.is_none()
    {
        text_or_image_ref.show_text(
            cx,
            crate::i18n::format(
                "Image is too large to preview ({size})",
                &[("size", utils::format_decimal_file_size(sz))],
            ),
        );
        return (true, Some(make_fallback()));
    }

    let orig_mxc = media_source_mxc(&original_source);
    let is_local_echo = orig_mxc
        .server_name()
        .is_ok_and(|name| name == "send-queue.localhost");
    let is_explicit = explicitly_requested_images.contains(orig_mxc);
    let allow_network =
        is_own || is_local_echo || is_explicit || crate::settings::app_preferences::auto_download_images();

    let show_card = |cx: &mut Cx, is_loading: bool| {
        text_or_image_ref.show_undownloaded_card(
            cx,
            original_source.clone(),
            filename,
            effective_size,
            is_loading,
            Some(|cx: &mut Cx, img: ImageRef| decode_blurhash_into_image(cx, image_info_source, img).is_ok()),
        );
    };

    let (source_to_fetch, requested_format) =
        if is_explicit || (thumbnail_source.is_none() && matches!(original_source, MediaSource::Encrypted(_))) {
            (original_source.clone(), MediaFormat::File)
        } else if let Some(thumb_src) = thumbnail_source {
            (thumb_src.clone(), MEDIA_THUMBNAIL_FORMAT.into())
        } else {
            (original_source.clone(), MEDIA_THUMBNAIL_FORMAT.into())
        };

    // Case 1: `auto_download_images == false` for incoming unrequested image.
    // Probe RAM + SQLite cache only (zero network requests).
    if !allow_network {
        let mut cache_source = source_to_fetch.clone();
        let (mut entry, mut fmt) =
            media_cache.try_get_media_or_fetch_with_policy(&source_to_fetch, requested_format, false);
        if matches!(entry, MediaCacheEntry::NotCached) && thumbnail_source.is_some() {
            let (full_entry, full_fmt) =
                media_cache.try_get_media_or_fetch_with_policy(&original_source, MediaFormat::File, false);
            if !matches!(full_entry, MediaCacheEntry::NotCached) {
                cache_source = original_source.clone();
                entry = full_entry;
                fmt = full_fmt;
            }
        }
        return match entry {
            MediaCacheEntry::Loaded(data) => {
                let displayed = show_loaded_timeline_image(
                    cx,
                    text_or_image_ref,
                    original_source.clone(),
                    &cache_source,
                    &data,
                    &fmt,
                    body,
                );
                let fallback = (!displayed).then(|| DownloadableAttachment {
                    kind: DownloadKind::File,
                    ..make_fallback()
                });
                (true, fallback)
            }
            MediaCacheEntry::Requested => {
                show_card(cx, true);
                (false, None)
            }
            MediaCacheEntry::NotCached | MediaCacheEntry::Failed(_) => {
                show_card(cx, false);
                (true, None)
            }
        };
    }

    // Case 2: Auto-download allowed (or explicit click / own message / local echo).
    const MAX_FULL_IMAGE_SIZE: u64 = 1024 * 1024; // 1 MiB
    let over_auto_full_limit = thumbnail_source.is_none()
        && effective_size.is_some_and(|s| s > MAX_FULL_IMAGE_SIZE)
        && !is_explicit
        && !is_own
        && !is_local_echo;

    if over_auto_full_limit && matches!(original_source, MediaSource::Encrypted(_)) {
        // Encrypted images > 1 MiB without a thumbnail: probe local SQLite cache first;
        // if uncached, show the clickable card so clicking loads in-place up to 8 MiB.
        return match media_cache.try_get_media_or_fetch_with_policy(&original_source, MediaFormat::File, false) {
            (MediaCacheEntry::Loaded(data), fmt) => {
                let displayed = show_loaded_timeline_image(
                    cx,
                    text_or_image_ref,
                    original_source.clone(),
                    &original_source,
                    &data,
                    &fmt,
                    body,
                );
                let fallback = (!displayed).then(|| DownloadableAttachment {
                    kind: DownloadKind::File,
                    ..make_fallback()
                });
                (true, fallback)
            }
            (MediaCacheEntry::Requested, _) => {
                show_card(cx, true);
                (false, None)
            }
            (MediaCacheEntry::NotCached | MediaCacheEntry::Failed(_), _) => {
                show_card(cx, false);
                (true, None)
            }
        };
    }

    let (entry, media_format) =
        media_cache.try_get_media_or_fetch_with_policy(&source_to_fetch, requested_format, true);
    match entry {
        MediaCacheEntry::Loaded(data) => {
            let displayed = show_loaded_timeline_image(
                cx,
                text_or_image_ref,
                original_source.clone(),
                &source_to_fetch,
                &data,
                &media_format,
                body,
            );
            let fallback = (!displayed).then(|| DownloadableAttachment {
                kind: DownloadKind::File,
                ..make_fallback()
            });
            (true, fallback)
        }
        MediaCacheEntry::Requested => {
            if is_explicit {
                show_card(cx, true);
            } else if image_info_source.and_then(|i| i.blurhash.as_deref()).is_some() {
                let _ = text_or_image_ref.show_image(cx, Some(original_source.clone()), |cx, img| {
                    decode_blurhash_into_image(cx, image_info_source, img)
                });
            } else {
                show_card(cx, true);
            }
            (false, None)
        }
        MediaCacheEntry::NotCached => {
            show_card(cx, false);
            (true, None)
        }
        MediaCacheEntry::Failed(status_code)
            if matches!(media_format, MediaFormat::Thumbnail(_))
                && status_code != StatusCode::NOT_FOUND =>
        {
            if over_auto_full_limit {
                // Plain server thumbnail failed for a > 1 MiB image: check local cache first,
                // else render clickable card so the user can load in-place up to 8 MiB.
                return match media_cache.try_get_media_or_fetch_with_policy(
                    &original_source,
                    MediaFormat::File,
                    false,
                ) {
                    (MediaCacheEntry::Loaded(data), fmt) => {
                        let displayed = show_loaded_timeline_image(
                            cx,
                            text_or_image_ref,
                            original_source.clone(),
                            &original_source,
                            &data,
                            &fmt,
                            body,
                        );
                        let fallback = (!displayed).then(|| DownloadableAttachment {
                            kind: DownloadKind::File,
                            ..make_fallback()
                        });
                        (true, fallback)
                    }
                    (MediaCacheEntry::Requested, _) => {
                        show_card(cx, true);
                        (false, None)
                    }
                    (MediaCacheEntry::NotCached | MediaCacheEntry::Failed(_), _) => {
                        show_card(cx, false);
                        (true, None)
                    }
                };
            }
            match media_cache.try_get_media_or_fetch_with_policy(&original_source, MediaFormat::File, true) {
                (MediaCacheEntry::Loaded(data), fmt) => {
                    let displayed = show_loaded_timeline_image(
                        cx,
                        text_or_image_ref,
                        original_source.clone(),
                        &original_source,
                        &data,
                        &fmt,
                        body,
                    );
                    let fallback = (!displayed).then(|| DownloadableAttachment {
                        kind: DownloadKind::File,
                        ..make_fallback()
                    });
                    (true, fallback)
                }
                (MediaCacheEntry::Requested, _) => {
                    show_card(cx, true);
                    (false, None)
                }
                (MediaCacheEntry::NotCached, _) => {
                    show_card(cx, false);
                    (true, None)
                }
                (MediaCacheEntry::Failed(full_status), _) => {
                    if full_status == StatusCode::PAYLOAD_TOO_LARGE
                        && let Some(sz) = effective_size
                    {
                        text_or_image_ref.show_text(
                            cx,
                            crate::i18n::format(
                                "Image is too large to preview ({size})",
                                &[("size", utils::format_decimal_file_size(sz))],
                            ),
                        );
                    } else {
                        text_or_image_ref.show_text(
                            cx,
                            crate::i18n::format(
                                "{body}\n\nFailed to fetch image from {0}",
                                &[
                                    ("body", body.to_string()),
                                    ("0", format!("{:?}", media_source_mxc(&original_source))),
                                ],
                            ),
                        );
                    }
                    (true, Some(make_fallback()))
                }
            }
        }
        MediaCacheEntry::Failed(status_code) => {
            if status_code == StatusCode::PAYLOAD_TOO_LARGE
                && let Some(sz) = effective_size
            {
                text_or_image_ref.show_text(
                    cx,
                    crate::i18n::format(
                        "Image is too large to preview ({size})",
                        &[("size", utils::format_decimal_file_size(sz))],
                    ),
                );
            } else {
                text_or_image_ref.show_text(
                    cx,
                    crate::i18n::format(
                        "{body}\n\nFailed to fetch image from {0}",
                        &[
                            ("body", body.to_string()),
                            ("0", format!("{:?}", media_source_mxc(&source_to_fetch))),
                        ],
                    ),
                );
            }
            (true, Some(make_fallback()))
        }
    }
}

/// Draws an image into the given `text_or_image_ref` (used by `link_preview.rs`).
///
/// Returns whether it was fully drawn (meaning its content was fully loaded/available).
pub(super) fn populate_image_message_content(
    cx: &mut Cx,
    text_or_image_ref: &TextOrImageRef,
    image_info_source: Option<&ImageInfo>,
    original_source: MediaSource,
    body: &str,
    media_cache: &mut MediaCache,
) -> bool {
    let empty_explicit = HashSet::new();
    let (fully_drawn, _) = populate_timeline_image_content(
        cx,
        text_or_image_ref,
        image_info_source,
        original_source,
        body,
        media_cache,
        body,
        image_info_source.and_then(|i| i.size).map(u64::from),
        DownloadKind::Image,
        false,
        &empty_explicit,
    );
    fully_drawn
}


/// Draws a file message's content into the given `message_content_widget`.
///
/// Returns whether the file message content was fully drawn.
fn populate_file_message_content(
    cx: &mut Cx,
    message_content_widget: &HtmlOrPlaintextRef,
    file_content: &FileMessageEventContent,
) -> bool {
    let filename = htmlize::escape_text(file_content.filename());
    let size = file_content
        .info
        .as_ref()
        .and_then(|info| info.size)
        .map(|bytes| format!("  ({})", utils::format_decimal_file_size(bytes.into())))
        .unwrap_or_default();
    let caption = file_content.formatted_caption()
        .filter(|fb| fb.format == MessageFormat::Html)
        .map(|fb| format!("{}<br>", fb.body))
        .or_else(|| file_content.caption().map(|c| format!("{}<br>", utils::escape_text_and_line_breaks(c))))
        .unwrap_or_default();

    message_content_widget.show_html(
        cx,
        crate::i18n::format("<b>File: </b>{caption}{filename}{size}", &[("caption", (caption).to_string()), ("filename", (filename).to_string()), ("size", (size).to_string())]),
    );
    true
}

/// Draws an audio message's content into the given `message_content_widget`.
///
/// Returns whether the audio message content was fully drawn.
fn populate_audio_message_content(
    cx: &mut Cx,
    message_content_widget: &HtmlOrPlaintextRef,
    audio: &AudioMessageEventContent,
) -> bool {
    let filename = htmlize::escape_text(audio.filename());
    let (duration, mime, size) = audio
        .info
        .as_ref()
        .map(|info| (
            info.duration
                .map(|d| crate::i18n::format(",  {0} sec", &[("0", format!("{:.2}", d.as_secs_f64()))]))
                .unwrap_or_default(),
            info.mimetype
                .as_ref()
                .map(|m| format!("  {},", htmlize::escape_text(m)))
                .unwrap_or_default(),
            info.size
                .map(|bytes| format!("  ({})", utils::format_decimal_file_size(bytes.into())))
                .unwrap_or_default(),
        ))
        .unwrap_or_default();
    let caption = audio.formatted_caption()
        .filter(|fb| fb.format == MessageFormat::Html)
        .map(|fb| format!("{}<br>", fb.body))
        .or_else(|| audio.caption().map(|c| format!("{}<br>", utils::escape_text_and_line_breaks(c))))
        .unwrap_or_default();

    // Audio uses the verified file-backed Save and play action.

    message_content_widget.show_html(
        cx,
        crate::i18n::format("<b>Audio: </b>{caption}File: <i>{filename}</i>{size}{mime}{duration}<br> → <i>Use Save and play to open the system player.</i>", &[("caption", (caption).to_string()), ("filename", (filename).to_string()), ("size", (size).to_string()), ("mime", (mime).to_string()), ("duration", (duration).to_string())]),
    );
    true
}


/// Draws a video message's content into the given `message_content_widget`.
///
/// Returns whether the video message content was fully drawn.
fn populate_video_message_content(
    cx: &mut Cx,
    message_content_widget: &HtmlOrPlaintextRef,
    video: &VideoMessageEventContent,
) -> bool {
    let filename = htmlize::escape_text(video.filename());
    let (duration, mime, size, dimensions) = video
        .info
        .as_ref()
        .map(|info| (
            info.duration
                .map(|d| crate::i18n::format(",  {0} sec", &[("0", format!("{:.2}", d.as_secs_f64()))]))
                .unwrap_or_default(),
            info.mimetype
                .as_ref()
                .map(|m| format!(",  {}", htmlize::escape_text(m)))
                .unwrap_or_default(),
            info.size
                .map(|bytes| format!("  ({})", utils::format_decimal_file_size(bytes.into())))
                .unwrap_or_default(),
            info.width.and_then(|width|
                info.height.map(|height| format!(",  {width}x{height}"))
            ).unwrap_or_default(),
        ))
        .unwrap_or_default();
    let caption = video.formatted_caption()
        .filter(|fb| fb.format == MessageFormat::Html)
        .map(|fb| format!("{}<br>", fb.body))
        .or_else(|| video.caption().map(|c| format!("{}<br>", utils::escape_text_and_line_breaks(c))))
        .unwrap_or_default();

    // Video opens a user-owned verified file in the system player.

    message_content_widget.show_html(
        cx,
        crate::i18n::format("<b>Video: </b>{caption}File: <i>{filename}</i>{size}{mime}{duration}{dimensions}<br> → <i>Use Save and play to open the system player.</i>", &[("caption", (caption).to_string()), ("filename", (filename).to_string()), ("size", (size).to_string()), ("mime", (mime).to_string()), ("duration", (duration).to_string()), ("dimensions", (dimensions).to_string())]),
    );
    true
}



/// Draws the given location message's content into the `message_content_widget`.
///
/// Returns whether the location message content was fully drawn.
fn populate_location_message_content(
    cx: &mut Cx,
    message_content_widget: &HtmlOrPlaintextRef,
    location: &LocationMessageEventContent,
) -> bool {
    if let Some((lat, long)) = location.geo_uri.strip_prefix(utils::GEO_URI_SCHEME).and_then(|s| s.split_once(',')) {
        let short_lat = lat.find('.').and_then(|dot| lat.get(..dot + 7)).unwrap_or(lat);
        let short_long = long.find('.').and_then(|dot| long.get(..dot + 7)).unwrap_or(long);
        let safe_lat = htmlize::escape_attribute(lat);
        let safe_long = htmlize::escape_attribute(long);
        let safe_geo_uri = htmlize::escape_attribute(&location.geo_uri);
        let safe_short_lat = htmlize::escape_text(short_lat);
        let safe_short_long = htmlize::escape_text(short_long);
        let html_body = format!(
            "Location: <a href=\"{}\">{safe_short_lat},{safe_short_long}</a><br>\
            <ul>\
            <li><a href=\"https://www.openstreetmap.org/?mlat={safe_lat}&amp;mlon={safe_long}#map=15/{safe_lat}/{safe_long}\">Open in OpenStreetMap</a></li>\
            <li><a href=\"https://www.google.com/maps/search/?api=1&amp;query={safe_lat},{safe_long}\">Open in Google Maps</a></li>\
            <li><a href=\"https://maps.apple.com/?ll={safe_lat},{safe_long}&amp;q={safe_lat},{safe_long}\">Open in Apple Maps</a></li>\
            </ul>",
            safe_geo_uri,
        );
        message_content_widget.show_html(cx, html_body);
    } else {
        message_content_widget.show_html(
            cx,
            crate::i18n::format("<i>[Location invalid]</i> {0}", &[("0", (utils::escape_text_and_line_breaks(&location.body)).to_string())])
        );
    }

    // Currently we do not fetch location thumbnail previews, so we consider this as fully drawn.
    // In the future, when we do support this, we'll return false until the thumbnail is fetched,
    // at which point we can return true.
    true
}


/// Draws the given redacted message's content into the `message_content_widget`.
///
/// Returns whether the redacted message content was fully drawn.
fn populate_redacted_message_content(
    cx: &mut Cx,
    message_content_widget: &HtmlOrPlaintextRef,
    event_tl_item: &EventTimelineItem,
    room_id: &OwnedRoomId,
) -> bool {
    let fully_drawn: bool;
    let mut redactor_id_and_reason = None;
    if let Some(redacted_msg) = event_tl_item.latest_json() {
        if let Ok(AnySyncTimelineEvent::MessageLike(
            AnySyncMessageLikeEvent::RoomMessage(
                SyncMessageLikeEvent::Redacted(redaction)
            )
        )) = redacted_msg.deserialize() {
            if let Ok(redacted_because) = redaction.unsigned.redacted_because.deserialize() {
                let reason = match &redacted_because {
                    AnyRedactionEvent::RoomRedaction(e) => e.content.reason.clone(),
                    _ => None,
                };
                redactor_id_and_reason = Some((
                    redacted_because.sender().to_owned(),
                    reason,
                ));
            }
        }
    }

    let html = if let Some((redactor, reason)) = redactor_id_and_reason {
        if redactor == event_tl_item.sender() {
            fully_drawn = true;
            match reason {
                Some(r) => crate::i18n::format("⛔ <i>Deleted their own message. Reason: \"{0}\".</i>", &[("0", (utils::escape_text_and_line_breaks(&r)).to_string())]),
                None => String::from("⛔ <i>Deleted their own message.</i>"),
            }
        } else {
            // Try to get the displayable name of the user who redacted this message.
            let redactor_name = user_profile_cache::get_user_display_name_for_room(
                cx,
                redactor.clone(),
                Some(room_id),
                true,
            );
            fully_drawn = redactor_name.was_found();
            let redactor_name_esc = htmlize::escape_text(redactor_name.as_deref().unwrap_or(redactor.as_str()));
            match reason {
                Some(r) => crate::i18n::format("⛔ <i>{0} deleted this message. Reason: \"{1}\".</i>", &[("0", (redactor_name_esc).to_string()), ("1", (utils::escape_text_and_line_breaks(&r)).to_string())]),
                None => crate::i18n::format("⛔ <i>{0} deleted this message.</i>", &[("0", (redactor_name_esc).to_string())]),
            }
        }
    } else {
        fully_drawn = true;
        String::from("⛔ <i>Message deleted.</i>")
    };
    message_content_widget.show_html(cx, html);
    fully_drawn
}


/// Draws a ReplyPreview above a message if it was in-reply to another message.
///
/// ## Arguments
/// * `replied_to_message_view`: the destination `RepliedToMessage` view that will be populated.
/// * `timeline_kind`: the [`TimelineKind`] of the timeline that is being drawn.
/// * `in_reply_to`: if `Some`, the details that will be used to populate the `replied_to_message_view`.
///   If `None`, this function will mark it as non-visible and consider it fully drawn.
/// * `message_event_id`: the [`EventId`] of the message that is the reply itself (the response).
///   This is needed to fetch the details of the replied-to message (if not yet available).
///
/// Returns whether the in-reply-to information was available and fully drawn,
/// i.e., whether it can be considered cached and not needing to be redrawn later.
fn draw_replied_to_message(
    cx: &mut Cx2d,
    replied_to_message_view: &WidgetRef,
    timeline_kind: &TimelineKind,
    in_reply_to: Option<&InReplyToDetails>,
    message_event_id: Option<&EventId>,
) -> bool {
    let fully_drawn: bool;
    let show_reply: bool;

    if let Some(in_reply_to_details) = in_reply_to {
        show_reply = true;
        match &in_reply_to_details.event {
            TimelineDetails::Ready(replied_to_event) => {
                let (in_reply_to_username, is_avatar_fully_drawn) =
                    replied_to_message_view
                        .avatar(cx, ids!(preview_content.reply_preview_avatar))
                        .set_avatar_and_get_username(
                            cx,
                            timeline_kind,
                            &replied_to_event.sender,
                            Some(&replied_to_event.sender_profile),
                            Some(in_reply_to_details.event_id.as_ref()),
                            true,
                        );

                fully_drawn = is_avatar_fully_drawn;

                replied_to_message_view
                    .label(cx, ids!(preview_content.reply_preview_username))
                    .set_text(cx, in_reply_to_username.as_str());
                let msg_body = replied_to_message_view.html_or_plaintext(cx, ids!(reply_preview_body));
                populate_preview_of_timeline_item(
                    cx,
                    &msg_body,
                    &replied_to_event.content,
                    &replied_to_event.sender,
                    &in_reply_to_username,
                    false,
                );
            }
            TimelineDetails::Error(_e) => {
                fully_drawn = true;
                replied_to_message_view
                    .label(cx, ids!(preview_content.reply_preview_username))
                    .set_text(cx, crate::i18n::tr("[Error fetching username]"));
                replied_to_message_view
                    .avatar(cx, ids!(preview_content.reply_preview_avatar))
                    .show_text(cx, None, None, "?");
                replied_to_message_view
                    .html_or_plaintext(cx, ids!(preview_content.reply_preview_body))
                    .show_plaintext(cx, "[Error fetching replied-to event]");
            }
            td @ TimelineDetails::Pending | td @ TimelineDetails::Unavailable => {
                // We don't have the replied-to message yet, so we can't fully draw the preview.
                fully_drawn = false;
                replied_to_message_view
                    .label(cx, ids!(preview_content.reply_preview_username))
                    .set_text(cx, crate::i18n::tr("[Loading username...]"));
                replied_to_message_view
                    .avatar(cx, ids!(preview_content.reply_preview_avatar))
                    .show_text(cx, None, None, "?");
                replied_to_message_view
                    .html_or_plaintext(cx, ids!(preview_content.reply_preview_body))
                    .show_plaintext(cx, "[Loading replied-to message...]");

                // Confusingly, we need to fetch the details of the `message` (the event that is the reply),
                // not the details of the original event that this `message` is replying to.
                if matches!(td, TimelineDetails::Unavailable) {
                    if let Some(event_id) = message_event_id {
                        submit_async_request(MatrixRequest::FetchDetailsForEvent {
                            timeline_kind: timeline_kind.clone(),
                            event_id: event_id.to_owned(),
                        });
                    }
                }
            }
        }
    } else {
        // This message was not in reply to another message, so we don't need to show a reply.
        show_reply = false;
        fully_drawn = true;
    }

    replied_to_message_view.set_visible(cx, show_reply);
    // After we changed a reply preview's content, we need to clear its cached view and measured height.
    replied_to_message_view.view(cx, ids!(preview_content)).redraw_texture_cache();
    replied_to_message_view.as_collapsible_preview().reset_measured_height();
    fully_drawn
}

/// Draws a one-line thread summary at the bottom of a message if it is the root of a thread.
///
/// Returns whether the thread summary information was available and fully drawn,
/// i.e., whether it can be considered cached and not needing to be redrawn later.
fn populate_thread_root_summary(
    cx: &mut Cx2d,
    item: &WidgetRef,
    timeline_item_index: usize,
    timeline_kind: &TimelineKind,
    msg_like_content: &MsgLikeContent,
    event_tl_item: &EventTimelineItem,
    fetched_thread_summaries: &HashMap<OwnedEventId, FetchedThreadSummary>,
    pending_thread_summary_fetches: &mut HashSet<OwnedEventId>,
) -> bool {
    let thread_summary_view = item.view(cx, ids!(thread_root_summary));
    thread_summary_view.set_visible(cx, false); // hide by default
    let fully_drawn: bool;

    if matches!(timeline_kind, TimelineKind::Thread { .. }) {
        // If we're already drawing a message in a thread-focused timeline,
        // it doesn't make sense to show a redundant thread summary.
        fully_drawn = true;
        return fully_drawn;
    }

    let Some(thread_summary) = msg_like_content.thread_summary.as_ref() else {
        // consider this as fully drawn since there's no thread summary to show.
        fully_drawn = true;
        return fully_drawn;
    };

    // Here, we actually need to show the thread summary.
    thread_summary_view.set_visible(cx, true);
    let local_num_replies = thread_summary.num_replies;
    let thread_root_event_id = event_tl_item.event_id().map(|id| id.to_owned());
    let fetched_summary = thread_root_event_id
        .as_ref()
        .and_then(|root_id| fetched_thread_summaries.get(root_id));
    let replies_count = fetched_summary
        .and_then(|f| f.num_replies)
        .unwrap_or(local_num_replies);

    let latest_preview: Cow<str> = match &thread_summary.latest_event {
        TimelineDetails::Ready(embedded_event) => {
            fully_drawn = true;
            let sender_username = match &embedded_event.sender_profile {
                TimelineDetails::Ready(profile) => profile
                    .display_name
                    .as_deref()
                    .unwrap_or(embedded_event.sender.as_str()),
                _ => embedded_event.sender.as_str(),
            };
            match embedded_event.content.as_message() {
                Some(msg) => crate::thread_reply_preview::preview_of_message(msg.msgtype(), &embedded_event.sender, sender_username).into(),
                None => {
                    let preview = text_preview_of_timeline_item(&embedded_event.content, &embedded_event.sender, sender_username)
                        .format_with(sender_username, true);
                    utils::replace_linebreaks_separators(&preview, true).into_owned().into()
                }
            }
        }
        TimelineDetails::Pending | TimelineDetails::Unavailable => {
            fully_drawn = true;
            if let Some(thread_root_event_id) = thread_root_event_id.clone()
            {
                if fetched_summary.is_none()
                    && pending_thread_summary_fetches.insert(thread_root_event_id.clone())
                {
                    submit_async_request(MatrixRequest::FetchThreadSummaryDetails {
                        timeline_kind: timeline_kind.clone(),
                        thread_root_event_id,
                        timeline_item_index,
                    });
                }
            }
            match fetched_summary {
                None => "<i>Loading latest reply...</i>",
                Some(summary) => match summary.latest_reply_preview_text.as_deref() {
                    Some(preview) => preview,
                    None if summary.num_replies == Some(0) => "",
                    None => "<i>Unable to load latest reply</i>",
                },
            }.into()
        }
        TimelineDetails::Error(_) => {
            fully_drawn = true; // consider this fully drawn since there's no point retrying.
            "<i>Unable to load latest reply</i>".into()
        }
    };

    let replies_count_text = match replies_count {
        0 if fetched_summary.is_some_and(|summary| summary.num_replies.is_none()) => {
            Cow::Borrowed(crate::i18n::tr("Replies"))
        }
        1 => Cow::Borrowed(crate::i18n::tr("1 reply")),
        n => Cow::Owned(crate::i18n::format("{n} replies", &[("n", (n).to_string())]))
    };
    item.label(cx, ids!(thread_summary_count))
        .set_text(cx, &replies_count_text);
    item.html(cx, ids!(thread_summary_latest))
        .set_text(cx, &latest_preview);
    fully_drawn
}

/// Generates a rich HTML text preview of the given `timeline_item_content`
/// and populates the given `widget_out` with that content.
///
/// With `one_line`, a text or notice message shows only its first readable
/// line (the composer's "replying to" bar). Without it the whole message is
/// rendered, so a quote in the timeline keeps its Show more / Show less.
pub fn populate_preview_of_timeline_item(
    cx: &mut Cx,
    widget_out: &HtmlOrPlaintextRef,
    timeline_item_content: &TimelineItemContent,
    sender_user_id: &UserId,
    sender_username: &str,
    one_line: bool,
) {
    if let Some(m) = timeline_item_content.as_message() {
        if one_line {
            if let Some(line) = crate::thread_reply_preview::reply_quote_line(m.msgtype(), sender_user_id) {
                widget_out.show_plaintext(cx, line);
                return;
            }
        }
        match m.msgtype() {
            MessageType::Text(TextMessageEventContent { body, formatted, .. })
            | MessageType::Notice(NoticeMessageEventContent { body, formatted, .. }) => {
                let usage=crate::shared::agent_usage::parse_usage(sender_user_id.localpart(),body,formatted.is_some());
                let _ = populate_text_message_content(cx, widget_out, usage.as_ref().map_or(body.as_str(),|u|u.answer), formatted.as_ref(), None, None, None, None);
                return;
            }
            _ => { } // fall through to the general case for all timeline items below.
        }
    }
    let html = text_preview_of_timeline_item(
        timeline_item_content,
        sender_user_id,
        sender_username,
    ).format_with(sender_username, true);
    widget_out.show_html(cx, html);
}


/// A trait for abstracting over the different types of timeline events
/// that can be displayed in a `SmallStateEvent` widget.
trait SmallStateEventContent {
    /// Populates the *content* (not the profile) of the given `item` with data from
    /// the given `event_tl_item` and `self` (the specific type of event content).
    ///
    /// ## Arguments
    /// * `item`: a `SmallStateEvent` widget that has already been added to
    ///   the given `PortalList` at the given `item_id`.
    ///   This function may either modify that item or completely replace it
    ///   with a different widget if needed.
    /// * `item_drawn_status`: the old (prior) drawn status of the item.
    /// * `new_drawn_status`: the new drawn status of the item, which may have already
    ///   been updated to reflect the item's profile having been drawn right before this function.
    ///
    /// ## Return
    /// Returns a tuple of the drawn `item` and its `new_drawn_status`.
    fn populate_item_content(
        &self,
        cx: &mut Cx,
        list: &mut PortalList,
        item_id: usize,
        item: WidgetRef,
        event_tl_item: &EventTimelineItem,
        username: &str,
        item_drawn_status: ItemDrawnStatus,
        new_drawn_status: ItemDrawnStatus,
    ) -> (WidgetRef, ItemDrawnStatus);
}

// For unable to decrypt messages.
impl SmallStateEventContent for EncryptedMessage {
    fn populate_item_content(
        &self,
        cx: &mut Cx,
        _list: &mut PortalList,
        _item_id: usize,
        item: WidgetRef,
        _event_tl_item: &EventTimelineItem,
        username: &str,
        _item_drawn_status: ItemDrawnStatus,
        mut new_drawn_status: ItemDrawnStatus,
    ) -> (WidgetRef, ItemDrawnStatus) {
        item.label(cx, ids!(content)).set_text(
            cx,
            &text_preview_of_encrypted_message(self).format_with(username, false),
        );
        new_drawn_status.content_drawn = true;
        (item, new_drawn_status)
    }
}

// For other message-like content (custom message-like events).
impl SmallStateEventContent for LiveLocationState {
    fn populate_item_content(
        &self,
        cx: &mut Cx,
        _list: &mut PortalList,
        _item_id: usize,
        item: WidgetRef,
        _event_tl_item: &EventTimelineItem,
        username: &str,
        _item_drawn_status: ItemDrawnStatus,
        mut new_drawn_status: ItemDrawnStatus,
    ) -> (WidgetRef, ItemDrawnStatus) {
        item.label(cx, ids!(content)).set_text(
            cx,
            &crate::i18n::format("{username} shared a live location.", &[("username", (username).to_string())]),
        );
        new_drawn_status.content_drawn = true;
        (item, new_drawn_status)
    }
}

impl SmallStateEventContent for OtherMessageLike {
    fn populate_item_content(
        &self,
        cx: &mut Cx,
        _list: &mut PortalList,
        _item_id: usize,
        item: WidgetRef,
        _event_tl_item: &EventTimelineItem,
        username: &str,
        _item_drawn_status: ItemDrawnStatus,
        mut new_drawn_status: ItemDrawnStatus,
    ) -> (WidgetRef, ItemDrawnStatus) {
        item.label(cx, ids!(content)).set_text(
            cx,
            &text_preview_of_other_message_like(self).format_with(username, false),
        );
        new_drawn_status.content_drawn = true;
        (item, new_drawn_status)
    }
}

// TODO: once we properly display polls, we should remove this,
//       because Polls shouldn't be displayed using the SmallStateEvent widget.
impl SmallStateEventContent for PollState {
    fn populate_item_content(
        &self,
        cx: &mut Cx,
        _list: &mut PortalList,
        _item_id: usize,
        item: WidgetRef,
        _event_tl_item: &EventTimelineItem,
        _username: &str,
        _item_drawn_status: ItemDrawnStatus,
        mut new_drawn_status: ItemDrawnStatus,
    ) -> (WidgetRef, ItemDrawnStatus) {
        item.label(cx, ids!(content)).set_text(
            cx,
            &format!("{}\n{}",self.fallback_text().unwrap_or_else(|| self.results().question),crate::i18n::tr("Poll voting is not supported in this client yet. Use another Matrix client to vote.")),
        );
        new_drawn_status.content_drawn = true;
        (item, new_drawn_status)
    }
}

impl SmallStateEventContent for timeline::OtherState {
    fn populate_item_content(
        &self,
        cx: &mut Cx,
        _list: &mut PortalList,
        _item_id: usize,
        item: WidgetRef,
        _event_tl_item: &EventTimelineItem,
        username: &str,
        _item_drawn_status: ItemDrawnStatus,
        mut new_drawn_status: ItemDrawnStatus,
    ) -> (WidgetRef, ItemDrawnStatus) {
        item.label(cx, ids!(content)).set_text(
            cx,
            &text_preview_of_other_state(self, false).format_with(username, false),
        );
        new_drawn_status.content_drawn = true;
        (item, new_drawn_status)
    }
}

impl SmallStateEventContent for MemberProfileChange {
    fn populate_item_content(
        &self,
        cx: &mut Cx,
        _list: &mut PortalList,
        _item_id: usize,
        item: WidgetRef,
        _event_tl_item: &EventTimelineItem,
        username: &str,
        _item_drawn_status: ItemDrawnStatus,
        mut new_drawn_status: ItemDrawnStatus,
    ) -> (WidgetRef, ItemDrawnStatus) {
        item.label(cx, ids!(content)).set_text(
            cx,
            &text_preview_of_member_profile_change(self, username, false)
                .format_with(username, false),
        );
        new_drawn_status.content_drawn = true;
        (item, new_drawn_status)
    }
}

impl SmallStateEventContent for RoomMembershipChange {
    fn populate_item_content(
        &self,
        cx: &mut Cx,
        _list: &mut PortalList,
        _item_id: usize,
        item: WidgetRef,
        event_tl_item: &EventTimelineItem,
        username: &str,
        _item_drawn_status: ItemDrawnStatus,
        mut new_drawn_status: ItemDrawnStatus,
    ) -> (WidgetRef, ItemDrawnStatus) {
        let preview = text_preview_of_room_membership_change(self, event_tl_item.sender(), false);
        item.label(cx, ids!(content))
            .set_text(cx, &preview.format_with(username, false));

        // The invite_user_button is only used for "Knocked" membership change events.
        let membership = match self.content() {
            StateEventContentChange::Original { content, .. } => &content.membership,
            StateEventContentChange::Redacted(content) => &content.membership,
        };
        item.button(cx, ids!(invite_user_button))
            .set_visible(cx, *membership == MembershipState::Knock);

        new_drawn_status.content_drawn = true;
        (item, new_drawn_status)
    }
}

/// Creates, populates, and adds a SmallStateEvent liveview widget to the given `PortalList`
/// with the given `item_id`.
///
/// The content of the returned widget is populated with data from the
/// given room membership change and its parent `EventTimelineItem`.
fn populate_small_state_event(
    cx: &mut Cx,
    list: &mut PortalList,
    item_id: usize,
    timeline_kind: &TimelineKind,
    event_tl_item: &EventTimelineItem,
    event_content: &impl SmallStateEventContent,
    item_drawn_status: ItemDrawnStatus,
    group_header: Option<(usize, bool)>,
    can_invite: bool,
) -> (WidgetRef, ItemDrawnStatus) {
    let mut new_drawn_status = item_drawn_status;
    let template = if super::home_screen::effective_is_desktop(cx) { id!(SmallStateEvent) } else { id!(MobileStateEvent) };
    let (item, existed) = list.item_with_existed(cx, item_id, template);
    present_system_update_group(cx, &item, group_header);
    // The content of a small state event view may depend on the profile info,
    // so we can only mark the content as drawn after the profile has been fully drawn and cached.
    let skip_redrawing_profile = existed && item_drawn_status.profile_drawn;
    let skip_redrawing_content = skip_redrawing_profile && item_drawn_status.content_drawn;
    populate_read_receipts(&item, cx, timeline_kind, event_tl_item);
    if skip_redrawing_content {
        return (item, new_drawn_status);
    }

    // If the profile has been drawn, we can just quickly grab the user's display name
    // instead of having to call `set_avatar_and_get_username` again.
    let username_opt = skip_redrawing_profile
        .then(|| get_profile_display_name(event_tl_item))
        .flatten();

    let username = username_opt.unwrap_or_else(|| {
        // As a fallback, call `set_avatar_and_get_username` to get the user's display name.
        let avatar_ref = item.avatar(cx, ids!(avatar));

        let (username, profile_drawn) = avatar_ref.set_avatar_and_get_username(
            cx,
            timeline_kind,
            event_tl_item.sender(),
            Some(event_tl_item.sender_profile()),
            event_tl_item.event_id(),
            true,
        );
        // Draw the timestamp as part of the profile.
        if let Some(dt) = unix_time_millis_to_datetime(event_tl_item.timestamp()) {
            item.timestamp(cx, ids!(left_container.timestamp)).set_date_time(cx, dt);
        }
        new_drawn_status.profile_drawn = profile_drawn;
        username
    });

    // Proceed to draw the actual event content.
    let (item, status) = event_content.populate_item_content(
        cx,
        list,
        item_id,
        item,
        event_tl_item,
        &username,
        item_drawn_status,
        new_drawn_status,
    );
    if !can_invite { item.button(cx, ids!(invite_user_button)).set_visible(cx, false); }
    (item, status)
}


/// The Agent text that draws in the Agent reply renderer: none for a proposal,
/// whose card and intro line replace the raw body.
#[cfg(feature = "agent_chat")]
fn agent_reply_text<T>(agent_text: Option<T>, proposal_card: bool) -> Option<T> {
    agent_text.filter(|_| !proposal_card)
}
/// Whether an Agent's text/notice draws in the Agent reply renderer instead of
/// `content.message`.
#[cfg(feature = "agent_chat")]
fn renders_as_agent_reply(agent_text: bool, has_event_id: bool, agent_sender: bool) -> bool {
    agent_text && has_event_id && agent_sender
}
#[cfg(all(test, feature = "agent_chat"))]
mod proposal_body_tests {
    /// Regression (live 2026-11-15): in the default `agent_chat` build a memory
    /// proposal drew its card AND the raw body "Memory proposal from agt_…: …
    /// Reason: …" in the Agent reply renderer, while the intro line in
    /// `content.message` was hidden.
    #[test]
    fn a_proposal_never_reaches_the_agent_reply_body() {
        let raw = "Memory proposal from agt_01: We use metric units\nReason: said twice";
        let text = super::agent_reply_text(Some(raw), true);
        assert_eq!(text, None, "the raw proposal body is not handed to the Agent reply renderer");
        let reply = super::renders_as_agent_reply(text.is_some(), true, true);
        assert!(!reply, "so `content.message` (the intro line) stays visible");
        let ordinary = super::agent_reply_text(Some("Done."), false);
        assert!(super::renders_as_agent_reply(ordinary.is_some(), true, true), "an ordinary Agent reply still renders there");
    }
}

/// The one line that replaces a proposal's body above its card.
fn proposal_card_intro(event: &EventTimelineItem, room: &matrix_sdk::ruma::RoomId) -> Option<String> {
    super::room_memory::proposal_intro_of(event, room).or_else(|| {
        super::room_skills::proposal_of(event, room).map(|_| super::room_skills::proposal_intro(&super::room_memory::sender_name(event)))
    })
}

/// Returns the display name of the sender of the given `event_tl_item`, if available.
fn get_profile_display_name(event_tl_item: &EventTimelineItem) -> Option<String> {
    if let TimelineDetails::Ready(profile) = event_tl_item.sender_profile() {
        profile.display_name.clone()
    } else {
        None
    }
}


/// Actions related to invites within a room.
///
/// These are NOT widget actions, just regular actions.
#[derive(Debug)]
pub enum InviteAction {
    /// Show a confirmation modal for sending an invite.
    ///
    /// The content is wrapped in a `RefCell` to ensure that only one entity handles it
    /// and that that one entity can take ownership of the content object,
    /// which avoids having to clone it.
    ShowInviteConfirmationModal(RefCell<Option<ConfirmationModalContent>>),
}

/// The result of inviting a user to a room.
///
#[derive(Debug)]
pub enum InviteResultAction {
    /// A durable owned-Agent binding, rather than a plain puppet invitation.
    Agent { room_id: OwnedRoomId, user_id: OwnedUserId, epoch: u64, result: Result<bool, String> },
    /// The original request continues while the dialog remains dismissible.
    Waiting { room_id: OwnedRoomId, user_id: OwnedUserId, epoch: u64 },
    /// The invite was sent successfully.
    ///
    /// This action is posted in response to the [`MatrixRequest::InviteUser`] request.
    Sent {
        room_id: OwnedRoomId,
        user_id: OwnedUserId,
        /// Set when the room's encrypted history could not be shared with the invitee.
        history_not_shared: Option<String>,
    },
    /// The invite failed to be sent.
    ///
    /// This action is posted in response to the [`MatrixRequest::InviteUser`] request.
    Failed {
        room_id: OwnedRoomId,
        user_id: OwnedUserId,
        error: matrix_sdk::Error,
    },
}


/// Actions related to a specific message within a room timeline.
#[derive(Clone, Default, Debug)]
pub enum MessageAction {
    /// The user clicked the "react" button on a message
    /// and wants to send the given `reaction` to that message.
    React {
        details: MessageDetails,
        reaction: String,
    },
    /// The user clicked the "reply" button on a message.
    Reply(MessageDetails),
    SelectForward(MessageDetails),
    /// The user clicked the "reply in thread" button on a message, indicating
    /// they want to open (or start) that message's thread and reply within it.
    ReplyInThread(MessageDetails),
    /// The user clicked the "edit" button on a message.
    Edit(MessageDetails),
    /// The user requested to edit their latest message in this room.
    EditLatest,
    /// The user clicked the "pin" button on a message.
    Pin(MessageDetails),
    /// The user clicked the "unpin" button on a message.
    Unpin(MessageDetails),
    /// The user clicked the "copy text" button on a message.
    CopyText(MessageDetails),
    #[cfg(feature = "agent_chat")]
    ExportAnswer { details: MessageDetails, pdf: bool },
    /// Copies a snapshot captured before the context menu takes keyboard focus.
    CopySelectedText(String),
    /// The user clicked the "copy HTML" button on a message.
    CopyHtml(MessageDetails),
    /// The user clicked the "copy link" button on a message.
    CopyLink(MessageDetails),
    /// The user clicked the "view source" button on a message.
    ViewSource(MessageDetails),
    /// The user clicked the "jump to related" button on a message,
    /// indicating that they want to auto-scroll back to the related message,
    /// e.g., a replied-to message.
    JumpToRelated(MessageDetails),
    /// The user clicked the "Show more" or "Show less" button on a tall reply preview.
    ToggleReplyPreviewExpanded(TimelineEventItemId),
    /// The user clicked the thread summary on a thread-root message.
    OpenThread(OwnedEventId),
    /// The user requested to jump to a specific event in this room.
    JumpToEvent(OwnedEventId),
    /// The user clicked the "delete" button on a message.
    #[doc(alias("delete"))]
    Redact(MessageDetails),
    /// The user clicked the "retry sending" button on a message that failed to send.
    RetrySend(MessageDetails),
    /// The user clicked a decision button on an agent-chat approval card.
    #[cfg(feature = "agent_chat")]
    AgentChatApprovalDecision {
        details: MessageDetails,
        action: ApprovalAction,
    },

    /// The user clicked the "report" button on a message.
    Report(MessageDetails),

    /// The user clicked the "Download" button on a media/file message.
    DownloadAttachment(DownloadableAttachment),
    /// The user requested an in-app preview for an attachment.
    PreviewAttachment(DownloadableAttachment),
    /// The user clicked the "Share" button on a media/file message.
    ShareAttachment(DownloadableAttachment),
    /// User clicked the cancel × next to the in-progress spinner.
    CancelDownload(OwnedMxcUri),
    /// The message at the given item index in the timeline should be highlighted.
    HighlightMessage(usize),
    /// The user requested that we show a context menu with actions
    /// that can be performed on a given message.
    OpenMessageContextMenu {
        details: MessageDetails,
        own_reactions: Vec<String>,
        /// The absolute position where we should show the context menu,
        /// in which the (0,0) origin coordinate is the top left corner of the app window.
        abs_pos: DVec2,
    },
    /// The user requested opening the message action bar
    ActionBarOpen {
        /// At the given timeline item index
        item_id: usize,
        /// The message rect, so the action bar can be positioned relative to it
        message_rect: Rect,
    },
    /// The user requested closing the message action bar
    ActionBarClose,
    #[default]
    None,
}

impl ActionDefaultRef for MessageAction {
    fn default_ref() -> &'static Self {
        static DEFAULT: MessageAction = MessageAction::None;
        &DEFAULT
    }
}

/// A widget representing a single message of any kind within a room timeline.
#[derive(Script, Widget, Animator)]
pub struct Message {
    #[rust]
    appearance: ThemeSnapshot,
    #[live]
    mobile_bubble: bool,
    #[live]
    mobile_media: bool,
    #[source]
    source: ScriptObjectRef,
    #[deref]
    view: View,
    #[apply_default]
    animator: Animator,
    /// The floating hover toolbar; not part of `view`'s flow.
    #[live] hover_toolbar: WidgetRef,

    #[rust]
    details: Option<MessageDetails>,
    #[rust]
    is_own: bool,
    /// `True` while a context menu that we opened is being shown.
    #[rust] is_context_menu_open: bool,
    /// Set on file/image/audio/video messages so the download button knows
    /// what to save when the user clicks it. `None` for plain text messages,
    /// which hide the download button entirely.
    #[rust] download_info: Option<DownloadableAttachment>,
    /// Cached so `set_data` can reset_hover only on the button that just
    /// transitioned into visibility, not on every redraw.
    #[rust] download_state: DownloadDisplayState,
    /// The UID of the touch that was claimed by this message or one of its children.
    /// This is used to determine if a future long press was on this message.
    #[rust] pressed_touch_uid: Option<u64>,
    /// `True` while the mouse hovers this message and its toolbar is drawn.
    #[rust] is_toolbar_shown: bool,

    // Belowhere: cached references to child widgets, for efficiency.
    #[rust] replied_to_message_view: Option<CollapsiblePreviewRef>,
    #[rust] thread_root_summary_view: Option<ViewRef>,
    #[rust] send_status_indicator: Option<SendStatusIndicatorRef>,
}

impl ScriptHook for Message {
    fn on_after_apply(&mut self, vm: &mut ScriptVm, _: &Apply, _: &mut Scope, _: ScriptValue) {
        self.appearance = crate::theme::snapshot_for_vm(vm);
    }

    fn on_after_reload(&mut self, _vm: &mut ScriptVm) {
        // A script reload changes the Message's children; invalidate the ones we cached.
        self.replied_to_message_view = None;
        self.thread_root_summary_view = None;
        self.send_status_indicator = None;
    }
}

impl Widget for Message {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if self.animator_handle_event(cx, event).must_redraw() {
            self.redraw(cx);
        }

        if !self.animator.is_track_animating(id!(highlight))
            && self.animator_in_state(cx, ids!(highlight.on))
        {
            self.animator_play(cx, ids!(highlight.off));
        }

        // The toolbar is drawn on top of the message, so it sees pointer events first.
        let claim_before = event.pointer_claimed_area();
        self.track_toolbar_hover(cx, event, claim_before);
        if self.is_toolbar_shown {
            self.hover_toolbar.handle_event(cx, event, scope);
        }

        let Some(d) = self.details.as_ref() else { return };
        // Frame ticks still reach child animations, but do not need reply,
        // context-menu or message hit tests on every scrolling frame.
        if matches!(event, Event::NextFrame(_)) {
            self.view.handle_event(cx, event, scope);
            return;
        }
        let room_screen_widget_uid = d.room_screen_widget_uid;
        let thread_root_event_id = d.thread_root_event_id.clone();

        // A right-click or long-press anywhere on a message widget should show its context menu,
        // so we have to handle the raw events instead of relying on the hit system.
        if let Event::MouseDown(mde) = event
            && mde.button.is_secondary()
            && mde.handled.get().is_empty()
            && self.view.area().clipped_rect(cx).contains(mde.abs)
            && !self.is_within_excluded_child(cx, mde.abs, false)
        {
            mde.handled.set(self.view.area());
            let details = d.clone();
            self.animator_play(cx, ids!(bg_hover.on));
            self.open_context_menu(cx, room_screen_widget_uid, details, mde.abs);
        }
        else if let Event::LongPress(lpe) = event
            // the long press must've been claimed by us or a descendant on touch-down,
            // which also rules out presses owned by an open context menu overlay.
            && self.pressed_touch_uid == Some(lpe.uid)
        {
            let msg_rect = self.view.area().clipped_rect(cx);
            if msg_rect.contains(lpe.abs)
                && !self.is_within_excluded_child(cx, lpe.abs, true)
            {
                let details = d.clone();
                self.animator_play(cx, ids!(bg_hover.on));
                self.open_context_menu(cx, room_screen_widget_uid, details, lpe.abs);
            }
        }

        // We first handle a click on the replied-to message preview, if present,
        // because we don't want any widgets within the replied-to message to be
        // clickable or otherwise interactive.
        let reply = self.replied_to_message_view(cx);
        let reply_content_area = reply.content_area(cx);
        let reply_hit = event.hits(cx, reply_content_area);
        match reply_hit {
            Hit::FingerHoverIn(..) => {
                self.animator_play(cx, ids!(bg_hover.on));
            }
            Hit::FingerDown(_) => {
                self.animator_play(cx, ids!(bg_hover.on));
            }
            Hit::FingerUp(fe) => {
                if fe.is_over && fe.is_primary_hit() && fe.was_tap() {
                    // Tapping on a collapsed reply preview expands it.
                    // Tapping on an expanded reply preview jumps to the replied-to message.
                    let action = if reply.is_collapsed() {
                        MessageAction::ToggleReplyPreviewExpanded(
                            self.details.as_ref().unwrap().timeline_event_id.clone(), // guaranteed to be Some()
                        )
                    } else {
                        MessageAction::JumpToRelated(self.details.clone().unwrap()) // guaranteed to be Some()
                    };
                    cx.widget_action(room_screen_widget_uid, action);
                }
                // since we already captured this finger-up, the hit test on the message body itself
                // won't result in anything, so we have to un-set the hover here.
                if !self.is_context_menu_open {
                    self.animator_toggle(cx, fe.device.has_hovers() && fe.is_over, Animate::Yes, ids!(bg_hover.on), ids!(bg_hover.off));
                }
            }
            _ => { }
        }

        // Handle clicks on the thread summary shown beneath a thread-root message.
        if let Some(thread_root_event_id) = thread_root_event_id.as_ref() {
            let thread_root_summary = self.thread_root_summary_view(cx);
            let apply_hover = |cx: &mut Cx, bg_color: Vec4| {
                let mut thread_root_summary_ref = thread_root_summary.clone();
                script_apply_eval!(cx, thread_root_summary_ref, {
                    draw_bg.color: #(bg_color)
                });
            };
            let summary_hit = event.hits(cx, thread_root_summary.area());
            match summary_hit {
                Hit::FingerDown(_) => {
                    self.animator_play(cx, ids!(bg_hover.on));
                    apply_hover(cx, self.appearance.hover);
                }
                Hit::FingerHoverIn(_) => {
                    self.animator_play(cx, ids!(bg_hover.on));
                    apply_hover(cx, self.appearance.hover);
                }
                Hit::FingerHoverOut(_) => {
                    apply_hover(cx, self.appearance.field);
                }
                Hit::FingerMove(fe) if !fe.is_over => {
                    apply_hover(cx, self.appearance.field);
                }
                Hit::FingerLongPress(_) => {
                    apply_hover(cx, self.appearance.hover);
                }
                Hit::FingerUp(fe) => {
                    let still_hovered = fe.device.has_hovers() && fe.is_over;
                    apply_hover(
                        cx,
                        if still_hovered {
                            self.appearance.hover
                        } else {
                            self.appearance.field
                        },
                    );
                    // Same as the reply preview: this press never reaches the body's
                    // hit test, so settle the message highlight here too.
                    if !self.is_context_menu_open {
                        self.animator_toggle(cx, still_hovered, Animate::Yes, ids!(bg_hover.on), ids!(bg_hover.off));
                    }
                    if fe.is_over && fe.is_primary_hit() && fe.was_tap() {
                        cx.widget_action(
                            room_screen_widget_uid,
                            MessageAction::OpenThread(thread_root_event_id.clone()),
                        );
                    }
                }
                _ => { }
            }
        }

        // Next, we forward the event to the child view such that it has the chance
        // to handle it before the Message widget handles it.
        // This ensures that events like right-clicking/long-pressing a reaction button
        // or a link within a message will be treated as an action upon that child view
        // rather than an action upon the message itself.
        self.view.handle_event(cx, event, scope);

        // Finally, handle any hits on the rest of the message body itself.
        let message_view_area = self.view.area();
        let body_hit = handle_hover_hit(self, cx, event, message_view_area, claim_before, self.is_context_menu_open);
        match body_hit {
            Hit::FingerDown(_) => {
                cx.set_key_focus(message_view_area);
            }
            Hit::FingerHoverIn(..) => {
                // TODO: here, show the "action bar" buttons upon hover-in
            }
            Hit::FingerHoverOut(_fho) => {
                // TODO: here, hide the "action bar" buttons upon hover-out
            }
            _ => { }
        }

        // All of our claim sites have run by now, so a press claimed since our
        // entry snapshot came from within us; remember it for the LongPress guard.
        if let Event::TouchUpdate(tue) = event {
            for touch in &tue.touches {
                match touch.state {
                    TouchState::Start => {
                        self.pressed_touch_uid = (claim_before.is_empty()
                            && !touch.handled.get().is_empty())
                            .then_some(touch.uid);
                    }
                    TouchState::Stop if self.pressed_touch_uid == Some(touch.uid) => {
                        self.pressed_touch_uid = None;
                    }
                    _ => { }
                }
            }
        }

        // TODO: use regular animator states for the thread root summary hover too.
        if let Event::ClearHover = event && thread_root_event_id.is_some() {
            let mut summary = self.thread_root_summary_view(cx);
            script_apply_eval!(cx, summary, {
                draw_bg.color: #(self.appearance.field)
            });
        }

        if let Event::Actions(actions) = event {
            for action in actions {
                if self.is_context_menu_open && action.downcast_ref::<ContextMenuClosed>().is_some() {
                    self.is_context_menu_open = false;
                    continue;
                }

                match action.as_widget_action().widget_uid_eq(room_screen_widget_uid).cast_ref() {
                    MessageAction::HighlightMessage(id) if id == &self.details.as_ref().unwrap().item_id => { // guaranteed to be Some()
                        self.animator_play(cx, ids!(highlight.on));
                        self.redraw(cx);
                        continue;
                    }
                    _ => {}
                }
            }

            if let Some((button, rect)) = self.hover_toolbar.as_message_hover_toolbar().clicked(cx, actions) {
                self.on_toolbar_click(cx, button, rect);
            }

            #[cfg(feature = "agent_chat")]
            if let Some(action) = {
                use crate::agent_chat::reply::AgentReplyWidgetExt;
                self.view.agent_reply(cx, ids!(content.agent_reply)).clicked_action(cx, actions)
            } {
                use crate::agent_chat::reply::AnswerAction;
                let details = self.details.clone().unwrap();
                let action = match action {
                    AnswerAction::Copy => MessageAction::CopyText(details),
                    AnswerAction::Forward => MessageAction::SelectForward(details),
                    AnswerAction::Markdown => MessageAction::ExportAnswer { details, pdf: false },
                    AnswerAction::Pdf => MessageAction::ExportAnswer { details, pdf: true },
                };
                cx.widget_action(room_screen_widget_uid, action);
            }

            // Handle clicks on an agent-chat approval card's decision buttons.
            #[cfg(feature = "agent_chat")]
            if let Some(action) = self.view
                .widget(cx, ids!(content.agent_approval_card))
                .as_agent_approval_card()
                .clicked_action(cx, actions)
            {
                cx.widget_action(
                    room_screen_widget_uid,
                    MessageAction::AgentChatApprovalDecision {
                        details: self.details.clone().unwrap(), // guaranteed to be Some()
                        action,
                    },
                );
            }

            // Handle clicks on the reply preview's "show more" or "show less" buttons.
            let reply = self.replied_to_message_view(cx);
            let reply_expand_button = reply.button(cx, ids!(reply_expand_button));
            let reply_collapse_button = reply.button(cx, ids!(reply_collapse_button));
            if reply_expand_button.clicked(actions) || reply_collapse_button.clicked(actions) {
                cx.widget_action(
                    room_screen_widget_uid,
                    MessageAction::ToggleReplyPreviewExpanded(
                        self.details.as_ref().unwrap().timeline_event_id.clone(), // guaranteed to be Some()
                    ),
                );
                reply_expand_button.reset_hover(cx);
                reply_collapse_button.reset_hover(cx);
            }

            // Handle clicks on the media-related buttons (download, share, cancel) beneath media messages.
            if let Some(info) = self.download_info.as_ref() {
                if (info.kind.can_preview() || info.kind.can_play())
                    && self
                        .view
                        .button(cx, ids!(content.download_section.open_attachment_button))
                        .clicked(actions)
                {
                    cx.widget_action(
                        room_screen_widget_uid,
                        MessageAction::PreviewAttachment(info.clone()),
                    );
                }
                if self.view.button(cx, ids!(content.download_section.download_button)).clicked(actions) {
                    cx.widget_action(
                        room_screen_widget_uid,
                        MessageAction::DownloadAttachment(info.clone()),
                    );
                }
                if self.view.button(cx, ids!(content.download_section.share_button)).clicked(actions) {
                    cx.widget_action(
                        room_screen_widget_uid,
                        MessageAction::ShareAttachment(info.clone()),
                    );
                }
                if self.view.button(cx, ids!(content.download_section.downloading_view.cancel_button)).clicked(actions) {
                    cx.widget_action(
                        room_screen_widget_uid,
                        MessageAction::CancelDownload(media_source_mxc(&info.media_source).clone()),
                    );
                }
            }

            // Clicking a failed message's status indicator opens its context menu to retry or cancel it.
            let indicator = self.send_status_indicator(cx);
            if let SendStatusIndicatorAction::Clicked { abs_pos } = actions.find_widget_action(indicator.widget_uid()).cast() {
                let details = self.details.as_ref().unwrap(); // guaranteed to be Some()
                if details.abilities.intersects(MessageAbilities::CanRetrySend | MessageAbilities::CanCancelSend) {
                    let details = details.clone();
                    self.animator_play(cx, ids!(bg_hover.on));
                    self.open_context_menu(cx, room_screen_widget_uid, details, abs_pos);
                }
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let _own_guard = crate::shared::inline_image::enter_message_draw(self.is_own);
        if self.mobile_media {
            let thumb_px = cx
                .global::<crate::settings::app_preferences::AppPreferencesGlobal>()
                .0
                .thumbnail_max_height
                .to_pixels() as f64;
            let max_media_w = (thumb_px * 1.5).clamp(260.0, 680.0);
            let width = (cx.turtle().rect().size.x - 100.0).clamp(80.0, max_media_w);
            if let Some(mut content) = self.view.view(cx, ids!(body.content)).borrow_mut() {
                content.walk.width = Size::Fixed(width);
            }
        }
        if self.mobile_bubble {
            let available = cx.turtle().rect().size.x;
            let max_width = (available - 100.0).min(available * 0.72).clamp(44.0, 640.0);
            let plaintext = self.view.view(cx, ids!(content.message.plaintext_view));
            let label = self.view.label(cx, ids!(content.message.plaintext_view.pt_label));
            let text = label.text();
            let mini_app = self.view.widget(cx, ids!(content.mini_app_card)).visible()
                || self.view.widget(cx, ids!(content.forward_card)).visible();
            // A card under the text (a run, an approval, a question, usage, a download) needs
            // room of its own: a bubble shrunk to a two-letter message squeezed it into a strip.
            let card = [
                ids!(content.agent_run_card).as_slice(),
                ids!(content.agent_run_card_1).as_slice(),
                ids!(content.agent_run_card_2).as_slice(),
                ids!(content.agent_approval_card).as_slice(),
                ids!(content.agent_question_card).as_slice(),
                ids!(content.agent_question_card_1).as_slice(),
                ids!(content.agent_question_card_2).as_slice(),
                ids!(content.octos_action_card).as_slice(),
                ids!(content.memory_proposal_card).as_slice(),
                ids!(content.skill_proposal_card).as_slice(),
                ids!(content.agent_reply).as_slice(),
                ids!(content.agent_usage).as_slice(),
                ids!(content.download_section).as_slice(),
            ].into_iter().any(|path| self.view.widget(cx, path).visible());
            let natural_width = if mini_app { max_width.min(280.0) } else if card { max_width } else if plaintext.visible() {
                label.borrow().map(|label| {
                    label.draw_text.layout(cx, 0.0, 0.0, None, false, Align::default(), &text)
                        .rows.iter().map(|row| (row.width_in_lpxs * label.draw_text.font_scale) as f64)
                        .fold(0.0, f64::max).ceil() + 22.0
                }).unwrap_or(max_width)
            } else { max_width };
            let bubble_width = natural_width.clamp(44.0, max_width);
            // a quoted message and a thread's summary take the full width, not the bubble's
            let has_quote = self.view.widget(cx, ids!(mobile_reply_preview)).visible()
                || self.view.widget(cx, ids!(content.thread_root_summary)).visible();
            if let Some(mut content) = self.view.view(cx, ids!(body.content)).borrow_mut() {
                content.walk.width = Size::Fixed(if has_quote { max_width } else { bubble_width });
            }
            if let Some(mut bubble) = self.view.view(cx, ids!(body.content.bubble)).borrow_mut() {
                bubble.walk.width = Size::Fixed(bubble_width);
            }
        }
        if self.details.as_ref().is_some_and(|d| d.should_be_highlighted) {
            script_apply_eval!(cx, self, {
                draw_bg +: {
                    color: mod.widgets.RINX_MENTION,
                    mentions_bar_color: mod.widgets.RINX_ACCENT
                }
            });
        }

        let show_bg = self.view.show_bg;
        let previous_area = self.view.area();
        if show_bg && self.background_matches_page(cx) {
            self.view.show_bg = false;
        }
        let step = self.view.draw_walk(cx, scope, walk);
        self.view.show_bg = show_bg;
        // Keep focus and pointer capture when switching between a quad and a layout area.
        cx.update_area_refs(previous_area, self.view.area());
        if self.is_toolbar_shown && step.is_done() {
            let message_rect = self.view.area().rect(cx);
            self.hover_toolbar.as_message_hover_toolbar().draw_over(cx, scope, message_rect);
        }
        step
    }
}

impl Message {
    fn background_matches_page(&self, cx: &mut Cx) -> bool {
        let page = self.appearance.page;
        if page.w != 1.0 {
            return false;
        }
        // Read the applied shader, including live theme overrides and animation values.
        // Missing inputs retain NaN and leave the background enabled.
        let vars = &self.view.draw_bg.draw_vars;
        let mut color = [f32::NAN; 4];
        let mut marker = [f32::NAN; 4];
        let mut width = [f32::NAN];
        let mut hover = [f32::NAN];
        let mut highlight = [f32::NAN];
        vars.get_instance(cx, id!(color), &mut color);
        vars.get_instance(cx, id!(mentions_bar_width), &mut width);
        vars.get_instance(cx, id!(mentions_bar_color), &mut marker);
        vars.get_instance(cx, id!(hover), &mut hover);
        vars.get_instance(cx, id!(highlight), &mut highlight);
        let page = [page.x, page.y, page.z, page.w];
        color == page && (width[0] == 0.0 || marker == page) && hover[0] == 0.0 && highlight[0] == 0.0
    }

    fn replied_to_message_view(&mut self, cx: &mut Cx) -> CollapsiblePreviewRef {
        if let Some(reply) = &self.replied_to_message_view {
            return reply.clone();
        }
        let mobile_reply = self.view.widget(cx, ids!(mobile_reply_preview));
        let reply = if mobile_reply.is_empty() {
            self.view.widget(cx, ids!(replied_to_message))
        } else { mobile_reply }.as_collapsible_preview();
        self.replied_to_message_view = Some(reply.clone());
        reply
    }

    /// Whether a click/tap at `abs` is within a child widget (within this message) that has its own hit behavior.
    ///
    /// This currently includes: reactions, download/share buttons, the read receipts row.
    /// On long-presses specifically, it also excludes timestamps, edited indicators, and TSP sign indicators.
    fn is_within_excluded_child(&self, cx: &mut Cx, abs: DVec2, is_long_press: bool) -> bool {
        #[cfg(feature = "agent_chat")]
        let in_approval_card = self.view.widget(cx, ids!(content.agent_approval_card))
            .area().clipped_rect(cx).contains(abs)
            || self.view.widget(cx, ids!(content.agent_question_card)).area().clipped_rect(cx).contains(abs)
            || self.view.widget(cx, ids!(content.agent_question_card_1)).area().clipped_rect(cx).contains(abs)
            || self.view.widget(cx, ids!(content.agent_question_card_2)).area().clipped_rect(cx).contains(abs)
            || self.view.widget(cx, ids!(content.octos_action_card)).area().clipped_rect(cx).contains(abs)
            || self.view.widget(cx, ids!(content.memory_proposal_card)).area().clipped_rect(cx).contains(abs)
            || self.view.widget(cx, ids!(content.skill_proposal_card)).area().clipped_rect(cx).contains(abs);
        #[cfg(not(feature = "agent_chat"))]
        let in_approval_card = false;
        in_approval_card
            || (self.is_toolbar_shown && self.hover_toolbar.as_message_hover_toolbar().contains(cx, abs))
            || self.view.widget(cx, ids!(content.agent_run_card))
                .area()
                .clipped_rect(cx)
                .contains(abs)
            || self
                .view
                .widget(cx, ids!(content.agent_run_card_1))
                .area()
                .clipped_rect(cx)
                .contains(abs)
            || self
                .view
                .widget(cx, ids!(content.agent_run_card_2))
                .area()
                .clipped_rect(cx)
                .contains(abs)
            || self
                .view
                .widget(cx, ids!(reaction_list)).as_reaction_list().contains_button(cx, abs)
            || self.view.widget(cx, ids!(avatar_row)).area().clipped_rect(cx).contains(abs)
            || self.view.widget(cx, ids!(content.download_section)).area().clipped_rect(cx).contains(abs)
            || (is_long_press && (
                Inset::rect_contains_with_inset(
                    abs,
                    &self.view.widget(cx, ids!(send_status_indicator)).area().clipped_rect(cx),
                    &Some(send_status_indicator::HIT_MARGIN),
                )
                || self.view.widget(cx, ids!(timestamp)).area().clipped_rect(cx).contains(abs)
                || self.view.widget(cx, ids!(edited_indicator)).area().clipped_rect(cx).contains(abs)
                || self.view.widget(cx, ids!(tsp_sign_indicator)).area().clipped_rect(cx).contains(abs)
            ))
    }

    fn open_context_menu(&mut self, cx: &mut Cx, room_screen_widget_uid: WidgetUid, mut details: MessageDetails, abs_pos: DVec2) {
        let selected = if self.view.widget(cx, ids!(content.agent_reply)).visible() {
            self.view.html_or_plaintext(cx, ids!(content.agent_reply.agent_reply_body)).selected_text(cx)
        } else {
            let body = self.view.html_or_plaintext(cx, ids!(content.message));
            let caption = self.view.html_or_plaintext(cx, ids!(content.message.caption_view.caption));
            let selected = body.selected_text(cx);
            if selected.is_empty() { caption.selected_text(cx) } else { selected }
        };
        details.selected_text = (!selected.is_empty()).then_some(selected);
        self.is_context_menu_open = true;
        cx.widget_action(
            room_screen_widget_uid,
            MessageAction::OpenMessageContextMenu {
                own_reactions: self.view.widget(cx, ids!(reaction_list)).as_reaction_list().get_own_reactions(),
                details,
                abs_pos,
            },
        );
    }

    /// Shows the hover toolbar while the mouse is over this message and hides it after.
    /// Touch layouts never show it, and it stays put while our context menu is open.
    fn track_toolbar_hover(&mut self, cx: &mut Cx, event: &Event, claim_before: Area) {
        if self.mobile_bubble || self.mobile_media || self.is_context_menu_open { return; }
        let hovered = match event {
            Event::MouseMove(mm) => claim_before.is_empty()
                && self.view.area().clipped_rect(cx).contains(mm.abs),
            Event::ClearHover | Event::MouseLeave(_) => false,
            _ => return,
        };
        let abilities = self.details.as_ref().map_or(MessageAbilities::empty(), |d| d.abilities);
        self.set_toolbar_shown(cx, hovered, abilities);
    }

    fn set_toolbar_shown(&mut self, cx: &mut Cx, shown: bool, abilities: MessageAbilities) {
        if shown == self.is_toolbar_shown { return; }
        let toolbar = self.hover_toolbar.as_message_hover_toolbar();
        if shown {
            toolbar.apply_abilities(cx, abilities);
        } else {
            toolbar.clear_tooltips(cx);
        }
        self.is_toolbar_shown = shown;
        self.redraw(cx);
    }

    /// Dispatches the existing action behind a toolbar button. Menus open beneath the button.
    fn on_toolbar_click(&mut self, cx: &mut Cx, button: ToolbarButton, button_rect: Rect) {
        let Some(details) = self.details.clone() else { return };
        let room_screen_widget_uid = details.room_screen_widget_uid;
        let menu_pos = dvec2(button_rect.pos.x, button_rect.pos.y + button_rect.size.y);
        match toolbar_action(button, details, menu_pos) {
            MessageAction::OpenMessageContextMenu { details, abs_pos, .. } => {
                self.animator_play(cx, ids!(bg_hover.on));
                self.open_context_menu(cx, room_screen_widget_uid, details, abs_pos);
            }
            action => cx.widget_action(room_screen_widget_uid, action),
        }
    }

    fn thread_root_summary_view(&mut self, cx: &mut Cx) -> ViewRef {
        if let Some(view) = &self.thread_root_summary_view {
            return view.clone();
        }
        let view = self.view(cx, ids!(thread_root_summary));
        self.thread_root_summary_view = Some(view.clone());
        view
    }

    fn send_status_indicator(&mut self, cx: &mut Cx) -> SendStatusIndicatorRef {
        if let Some(indicator) = &self.send_status_indicator {
            return indicator.clone();
        }
        let indicator = self.view.send_status_indicator(cx, ids!(send_status_indicator));
        self.send_status_indicator = Some(indicator.clone());
        indicator
    }

    /// Called every time `populate_message_view` runs, including on cached
    /// items, so all states must be re-set unconditionally.
    fn set_data(
        &mut self,
        cx: &mut Cx,
        details: MessageDetails,
        event_tl_item: &EventTimelineItem,
        download_info: Option<DownloadableAttachment>,
        download_state: DownloadDisplayState,
        is_reply_expanded: bool,
        is_newest_sent: bool,
        is_blocked_by_failed_send: bool,
        is_room_encrypted: bool,
    ) {
        let prev_section_visible = self.download_info.is_some();
        let prev_state = self.download_state;

        // If the message details changed, reset any UI state that belongs to the old message.
        if self.details.as_ref().is_none_or(|d| d.timeline_event_id != details.timeline_event_id) {
            self.is_context_menu_open = false;
            self.pressed_touch_uid = None;
            self.set_toolbar_shown(cx, false, MessageAbilities::empty());
            self.view.html_or_plaintext(cx, ids!(content.message)).clear_selection(cx);
            self.view.html_or_plaintext(cx, ids!(content.message.caption_view.caption)).clear_selection(cx);
            self.view.html_or_plaintext(cx, ids!(content.agent_reply.agent_reply_body)).clear_selection(cx);
            self.animator_cut(cx, ids!(bg_hover.off));
        }

        // Abilities can change in place, e.g., when a local echo is sent.
        if self.is_toolbar_shown {
            self.hover_toolbar.as_message_hover_toolbar().apply_abilities(cx, details.abilities);
        }
        self.details = Some(details);
        self.is_own = event_tl_item.is_own();
        self.download_info = download_info;
        self.send_status_indicator(cx).set_from_event(cx, event_tl_item, is_newest_sent, is_blocked_by_failed_send, is_room_encrypted);

        // Re-apply this every time to ensure a re-used portallist item is still correctly expanded.
        self.replied_to_message_view(cx).set_expanded(is_reply_expanded);

        let section_visible = self.download_info.is_some();
        self.view.view(cx, ids!(content.download_section)).set_visible(cx, section_visible);
        if section_visible {
            self.view
                .button(cx, ids!(content.download_section.open_attachment_button))
                .set_visible(
                    cx,
                    matches!(download_state, DownloadDisplayState::Idle)
                        && self.download_info.as_ref().is_some_and(|info| {
                            info.kind.can_preview() || info.kind.can_play()
                        }),
                );
            self.view.button(cx,ids!(content.download_section.open_attachment_button)).set_text(cx,
                crate::i18n::tr(if self.download_info.as_ref().is_some_and(|info|info.kind.can_play()){"Save and play"}else{"Open"}));
            let download_button = self
                .view
                .button(cx, ids!(content.download_section.download_button));
            let share_button = self
                .view
                .button(cx, ids!(content.download_section.share_button));
            let downloading_view = self
                .view
                .view(cx, ids!(content.download_section.downloading_view));
            let cancel_button = self.view.button(
                cx,
                ids!(content.download_section.downloading_view.cancel_button),
            );
            let success_button = self
                .view
                .button(cx, ids!(content.download_section.success_button));
            let failure_button = self
                .view
                .button(cx, ids!(content.download_section.failure_button));
            let is_idle = matches!(download_state, DownloadDisplayState::Idle);
            download_button.set_visible(cx, is_idle);
            share_button.set_visible(cx, is_idle);
            downloading_view.set_visible(cx, matches!(download_state, DownloadDisplayState::InProgress));
            success_button.set_visible(cx, matches!(download_state, DownloadDisplayState::Succeeded(_)));
            failure_button.set_visible(cx, matches!(download_state, DownloadDisplayState::Failed));
            if let DownloadDisplayState::Succeeded(kind) = download_state {
                success_button.set_text(cx, match kind {
                    TransferKind::Download => crate::i18n::tr("Downloaded"),
                    TransferKind::Share => "Shared",
                    TransferKind::Preview => crate::i18n::tr("Open"),
                });
            }
            // Only reset hover for the button(s) just now becoming visible.
            let newly_visible = !prev_section_visible || prev_state != download_state;
            if newly_visible {
                match download_state {
                    DownloadDisplayState::Idle => {
                        download_button.reset_hover(cx);
                        share_button.reset_hover(cx);
                    }
                    DownloadDisplayState::InProgress => cancel_button.reset_hover(cx),
                    DownloadDisplayState::Succeeded(_) => success_button.reset_hover(cx),
                    DownloadDisplayState::Failed => failure_button.reset_hover(cx),
                }
            }
        }
        self.download_state = download_state;
    }
}

impl MessageRef {
    fn set_data(
        &self,
        cx: &mut Cx,
        details: MessageDetails,
        event_tl_item: &EventTimelineItem,
        download_info: Option<DownloadableAttachment>,
        download_state: DownloadDisplayState,
        is_reply_expanded: bool,
        is_newest_sent: bool,
        is_blocked_by_failed_send: bool,
        is_room_encrypted: bool,
    ) {
        let Some(mut inner) = self.borrow_mut() else { return };
        inner.set_data(cx, details, event_tl_item, download_info, download_state, is_reply_expanded, is_newest_sent, is_blocked_by_failed_send, is_room_encrypted);
    }
}

/// Clears all UI-related timeline states for all known rooms.
///
/// Takes `&mut Cx` (unused) to enforce that it's only called from the main UI thread.
pub fn clear_timeline_states(cx: &mut Cx) {
    crate::sliding_sync::clear_timeline_interest();
    timeline_state_store::clear_all(cx);
    input_bar_focus::clear(cx);
}

/// Invalidates the UI-side cached state for a single timeline whose backend was just closed,
/// so the next time it's shown, it'll rebuild it instead of reusing the stale cached data.
///
/// Takes `&mut Cx` (unused) to enforce that it's only called from the main UI thread.
pub fn invalidate_single_timeline_state(cx: &mut Cx, kind: &TimelineKind) {
    timeline_state_store::invalidate(cx, kind);
}

/// Invalidates the cached UI states of the given room's main timeline
/// and all of its thread timelines.
pub fn invalidate_entire_room_timeline_states(cx: &mut Cx, room_id: &RoomId) {
    timeline_state_store::invalidate_entire_room(cx, room_id);
}

/// A pending "Reply In Thread" request to focus a thread's input bar once its RoomScreen is
/// shown, stored as a `Cx` global so whichever screen ends up showing it can pick it up.
mod input_bar_focus {
    use super::*;

    /// The timeline whose RoomScreen should focus its input bar when next shown.
    #[derive(Default)]
    struct PendingInputBarFocus(Option<TimelineKind>);

    pub(super) fn clear(cx: &mut Cx) { cx.global::<PendingInputBarFocus>().0 = None; }

    /// Requests that the RoomScreen showing `kind` focus its input bar once it's shown.
    pub(super) fn request(cx: &mut Cx, kind: TimelineKind) {
        cx.global::<PendingInputBarFocus>().0 = Some(kind);
    }

    /// If a focus request is pending for `kind`, consumes it and returns `true`.
    pub(super) fn take_if_matches(cx: &mut Cx, kind: &TimelineKind) -> bool {
        let pending = cx.global::<PendingInputBarFocus>();
        if pending.0.as_ref() == Some(kind) {
            pending.0 = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
#[path = "room_screen/agent_status_tests.rs"]
mod agent_chat_status_tests;

#[cfg(test)]
#[path = "room_screen/upstream_fix_tests.rs"]
mod upstream_fix_tests;

#[cfg(all(test, feature = "agent_chat"))]
#[path = "room_screen/agent_selection_tests.rs"]
mod agent_chat_selection_tests;

#[cfg(test)]
mod desktop_information_columns_tests {
    use super::*;
    use makepad_widgets::makepad_draw::cx_draw::CxDraw;

    #[test]
    fn message_background_elision_respects_marker_animation_and_page_opacity() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut message = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
            let value = script_eval!(vm, { mod.widgets.MobileMessage {} });
            Message::script_from_value(vm, value)
        });
        assert!(message.background_matches_page(&mut cx));
        script_apply_eval!(cx, message, { draw_bg +: { mentions_bar_color: #f00 } });
        assert!(message.background_matches_page(&mut cx), "zero-width marker");
        script_apply_eval!(cx, message, { draw_bg +: { mentions_bar_width: 4.0 } });
        assert!(!message.background_matches_page(&mut cx));
        script_apply_eval!(cx, message, { draw_bg +: { mentions_bar_color: mod.widgets.RINX_PAGE } });
        assert!(message.background_matches_page(&mut cx));
        script_apply_eval!(cx, message, { draw_bg +: { hover: 0.5 } });
        assert!(!message.background_matches_page(&mut cx));
        script_apply_eval!(cx, message, { draw_bg +: { hover: 0.0 highlight: 0.5 } });
        assert!(!message.background_matches_page(&mut cx));
        script_apply_eval!(cx, message, { draw_bg +: { highlight: 0.0 } });
        message.appearance.page.w = 0.5;
        assert!(!message.background_matches_page(&mut cx));
    }

    #[cfg(feature = "onboarding-test-support")]
    #[test]
    fn agent_picker_receives_input_outside_its_sidebar() {
        use std::cell::Cell;
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let root = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
            let value = script_eval!(vm, {mod.widgets.RoomScreen {desktop_chat_header.visible: true}});
            let root = WidgetRef::script_from_value(vm, value);
            root.register_as_ui_root(vm);
            root
        });
        let mut screen = root.borrow_mut::<RoomScreen>().unwrap();
        screen.room_name_id = Some(RoomNameId::empty("!review:example.invalid".try_into().unwrap()));
        screen.chat_info_requested = true;
        draw(&mut cx, &mut screen, 1280.0);
        screen.view.mobile_chat_info(&mut cx, ids!(desktop_chat_info)).review_agent_picker(&mut cx, "ready");
        let dropdown = screen.view.view(&mut cx, ids!(desktop_chat_info_panel)).drop_down(&mut cx, ids!(my_agents));
        dropdown.set_selected_item(&mut cx, 0);
        let pass = DrawPass::new(&mut cx);pass.set_size(&mut cx, dvec2(1280.0, 900.0));
        let mut list = DrawList2d::new(&mut cx);
        let overlay = Overlay {draw_list: DrawList::new(&mut cx)};
        let mut render = |cx: &mut Cx, screen: &mut RoomScreen| {
            cx.redraw_all();
            let event = DrawEvent::default();let mut draw = CxDraw::new(cx, &event);let mut cx = Cx2d::new(&mut draw);
            cx.begin_pass(&pass, None);list.begin_always(&mut cx);overlay.begin(&mut cx);
            cx.begin_root_turtle(dvec2(1280.0,900.0), Layout::flow_overlay());
            screen.view.draw_walk_all(&mut cx, &mut Scope::empty(), Walk {
                width: Size::Fixed(1280.0), height: Size::Fixed(760.0), ..Walk::default()
            });
            overlay.end(&mut cx);cx.end_pass_sized_turtle();list.end(&mut cx);cx.end_pass(&pass);
        };
        let click = |cx: &mut Cx, screen: &mut RoomScreen, point: Vec2d| {
            for event in [
                Event::MouseDown(MouseDownEvent {abs: point, button: MouseButton::PRIMARY,
                    window_id: WindowId(0,0), modifiers: KeyModifiers::default(),
                    handled: Cell::new(Area::Empty), time: 1.0}),
                Event::MouseUp(MouseUpEvent {abs: point, button: MouseButton::PRIMARY,
                    window_id: WindowId(0,0), modifiers: KeyModifiers::default(), time: 1.1}),
            ] {
                let actions = cx.capture_actions(|cx| screen.handle_event(cx, &event, &mut Scope::empty()));
                screen.handle_event(cx, &Event::Actions(actions), &mut Scope::empty());
            }
        };
        render(&mut cx, &mut screen);
        let rect = dropdown.area().rect(&cx);
        assert!(rect.size.x > 100.0, "the real picker must be open");
        let field = rect;
        let point = rect.pos + rect.size * 0.5;
        assert!(!screen.is_over_desktop_chat_info(&mut cx, &Event::MouseDown(MouseDownEvent {
            abs: point, button: MouseButton::PRIMARY, window_id: WindowId(0,0),
            modifiers: KeyModifiers::default(), handled: Cell::new(Area::Empty), time: 1.0,
        })), "the full-window modal must extend outside the sidebar");
        click(&mut cx, &mut screen, point);
        render(&mut cx, &mut screen);
        let mut agent_item = WidgetRef::empty();
        dropdown.borrow().unwrap().children(&mut |id, item| {if id == LiveId(1) {agent_item = item;}});
        let rect = agent_item.area().rect(&cx);
        assert!(rect.size.x > 100.0, "the eligible Agent must appear in the popup");
        // The menu has four logical pixels of padding on each side.
        assert!((rect.pos.x - field.pos.x - 4.0).abs() < 1.0, "{field:?} {rect:?}");
        assert!((field.size.x - rect.size.x - 8.0).abs() < 1.0, "{field:?} {rect:?}");
        click(&mut cx, &mut screen, rect.pos + rect.size * 0.5);
        assert_eq!(dropdown.selected_item(), 1, "the timeline must not consume the Agent selection");
        // Escape dismisses the modal even when its dropdown is still open.
        // The dropdown must retire its popup and sweep lock along with it.
        dropdown.borrow_mut().unwrap().set_active(&mut cx);
        render(&mut cx, &mut screen);
        let panel = screen.view.view(&mut cx, ids!(desktop_chat_info_panel));
        let modal = panel.modal(&mut cx, ids!(agent_picker_modal));
        // Modal closes itself before emitting its tagged dismissal action.
        // Deliver that framework boundary without depending on an OS key loop.
        modal.close(&mut cx);
        let actions = cx.capture_actions(|cx| cx.widget_action(modal.widget_uid(), ModalAction::Dismissed));
        screen.handle_event(&mut cx, &Event::Actions(actions), &mut Scope::empty());
        assert!(!modal.is_open());
        let mut hidden_menu_items = 0;
        dropdown.borrow().unwrap().children(&mut |_, _| hidden_menu_items += 1);
        assert_eq!(hidden_menu_items, 0, "dismissing the picker must also retire its dropdown's input capture");
    }

    #[cfg(feature = "agent_chat")]
    #[test]
    fn agent_replies_reflow_across_the_available_chat_width_when_resized() {
        use crate::agent_chat::reply::AgentReplyWidgetRefExt;
        let body = format!("## 长回复布局\n\n{}\n\n正文应跟随聊天区域调整宽度。",
            "这是一条较长的 Agent 回答，用于检查宽屏和窄屏中的文字换行。".repeat(12));
        let rich = matrix_sdk::ruma::events::room::message::FormattedBody::markdown(&body);
        for condensed in [false, true] {
            let mut cx = Cx::new(Box::new(|_, _| {}));
            let message = cx.with_vm(|vm| {
                makepad_widgets::script_mod(vm);
                crate::app::register_widgets(vm);
                vm.bx.captured_errors = Some(Vec::new());
                let value = if condensed {script_eval!(vm, {mod.widgets.CondensedMessage {}})}
                    else {script_eval!(vm, {mod.widgets.Message {}})};
                let message = WidgetRef::script_from_value(vm, value);
                message.register_as_ui_root(vm);
                assert!(vm.take_errors().is_empty());
                message
            });
            message.widget(&mut cx, ids!(content.message)).set_visible(&mut cx, false);
            message.agent_reply(&mut cx, ids!(content.agent_reply))
                .populate(&mut cx, "width-fixture".into(), &body, rich.as_ref(), false, false);
            let mut heights = Vec::new();
            for width in [520.0, 1400.0, 520.0] {
                cx.redraw_all();
                let pass = DrawPass::new(&mut cx);
                pass.set_size(&mut cx, dvec2(width, 1600.0));
                let mut list = DrawList2d::new(&mut cx);
                let event = DrawEvent::default();
                {
                    let mut draw = CxDraw::new(&mut cx, &event);
                    let mut cx2d = Cx2d::new(&mut draw);
                    cx2d.begin_pass(&pass, None);
                    list.begin_always(&mut cx2d);
                    cx2d.begin_root_turtle(dvec2(width, 1600.0), Layout::flow_overlay());
                    message.draw_walk_all(&mut cx2d, &mut Scope::empty(), Walk {
                        width: Size::Fixed(width), height: Size::Fit {min: None, max: None}, ..Walk::default()
                    });
                    cx2d.end_pass_sized_turtle();
                    list.end(&mut cx2d);
                    cx2d.end_pass(&pass);
                }
                let content = message.widget(&mut cx, ids!(body.content)).area().rect(&cx);
                let text = message.widget(&mut cx, ids!(content.agent_reply.agent_reply_body)).area().rect(&cx);
                assert!((text.pos.x + text.size.x - content.pos.x - content.size.x).abs() < 1.0,
                    "Agent text must reach the content edge after its leading inset: {width} {text:?} {content:?}");
                assert!(text.pos.x + text.size.x <= width && text.size.y > 0.0);
                heights.push(text.size.y);
                cx.with_vm(|vm| assert!(vm.take_errors().is_empty()));
            }
            assert!(heights[1] < heights[0], "Wider text must reflow into fewer lines: {heights:?}");
            assert!((heights[0] - heights[2]).abs() < 1.0, "Narrow layout must restore after resizing: {heights:?}");
        }
    }

    #[test]
    fn delivery_rows_reach_the_timeline_edge_while_text_keeps_its_reading_width() {
        let mut right_edges = Vec::new();
        for condensed in [false, true] {
            let mut cx = Cx::new(Box::new(|_,_|{}));
            let mut message = cx.with_vm(|vm| {
                makepad_widgets::script_mod(vm);crate::app::register_widgets(vm);
                vm.bx.captured_errors = Some(Vec::new());
                let value = if condensed {script_eval!(vm, {mod.widgets.CondensedMessage {}})} else {script_eval!(vm, {mod.widgets.Message {}})};
                let message = Message::script_from_value(vm, value);
                assert!(vm.take_errors().is_empty());message
            });
            message.view.html_or_plaintext(&mut cx, ids!(message)).show_plaintext(&mut cx, "A short message");
            cx.redraw_all();let pass = DrawPass::new(&mut cx);pass.set_size(&mut cx, dvec2(1400.0,900.0));
            let mut list = DrawList2d::new(&mut cx);let event = DrawEvent::default();
            {
                let mut draw = CxDraw::new(&mut cx,&event);let mut cx2d = Cx2d::new(&mut draw);
                cx2d.begin_pass(&pass,None);list.begin_always(&mut cx2d);
                cx2d.begin_root_turtle(dvec2(1400.0,900.0),Layout::flow_overlay());
                message.view.draw_walk_all(&mut cx2d,&mut Scope::empty(),Walk {width:Size::Fixed(1400.0),height:Size::Fit {min:None,max:None},..Walk::default()});
                cx2d.end_pass_sized_turtle();list.end(&mut cx2d);cx2d.end_pass(&pass);
            }
            let footer = message.view.view(&mut cx,ids!(delivery_status)).area().rect(&cx);
            let text = message.view.widget(&mut cx,ids!(message)).area().rect(&cx);
            assert!(footer.size.x > 1200.0,"delivery row must use timeline width: {footer:?}");
            assert!(text.size.x > 0.0 && text.size.x <= 800.0,"text must keep a readable width: {text:?}");
            right_edges.push(footer.pos.x + footer.size.x);
            cx.with_vm(|vm|assert!(vm.take_errors().is_empty()));
        }
        assert!((right_edges[0]-right_edges[1]).abs()<1.0,"normal and condensed receipts share one right edge");
    }
    pub(super) fn screen() -> (Cx, RoomScreen) {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let screen = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
            vm.bx.captured_errors = Some(Vec::new());
            let value = script_eval!(vm, {mod.widgets.RoomScreen {desktop_chat_header.visible: true}});
            let screen = RoomScreen::script_from_value(vm, value);
            assert!(vm.take_errors().is_empty());
            screen
        });
        (cx, screen)
    }
    fn draw(cx: &mut Cx, screen: &mut RoomScreen, width: f64) {
        cx.redraw_all();
        screen.layout_desktop_chat_info(cx, width);
        let pass = DrawPass::new(cx); pass.set_size(cx, dvec2(1280.0, 900.0));
        let mut list = DrawList2d::new(cx);
        let overlay = Overlay {draw_list: DrawList::new(cx)};
        let event = DrawEvent::default();
        let mut draw = CxDraw::new(cx, &event); let mut cx2d = Cx2d::new(&mut draw);
        cx2d.begin_pass(&pass, None); list.begin_always(&mut cx2d); overlay.begin(&mut cx2d);
        cx2d.begin_root_turtle(dvec2(1280.0, 900.0), Layout::flow_overlay());
        screen.view.draw_walk_all(&mut cx2d, &mut Scope::with_data(&mut crate::app::AppState::default()),
            Walk {width: Size::Fixed(width), height: Size::Fixed(760.0), ..Walk::default()});
        overlay.end(&mut cx2d); cx2d.end_pass_sized_turtle(); list.end(&mut cx2d); cx2d.end_pass(&pass);
    }
    #[test]
    fn thread_header_back_button_is_only_visible_for_a_thread() {
        let (mut cx,mut screen)=screen();
        let room=matrix_sdk::ruma::room_id!("!parent:server").to_owned();
        screen.room_name_id=Some(RoomNameId::empty(room.clone()));
        screen.timeline_kind=Some(TimelineKind::Thread {room_id:room.clone(),thread_root_event_id:matrix_sdk::ruma::event_id!("$root:server").to_owned()});
        screen.update_desktop_chat_header(&mut cx);
        assert!(screen.view.navigation_bar_button(&mut cx,ids!(desktop_thread_back)).visible());
        screen.timeline_kind=Some(TimelineKind::MainRoom {room_id:room});
        screen.update_desktop_chat_header(&mut cx);
        assert!(!screen.view.navigation_bar_button(&mut cx,ids!(desktop_thread_back)).visible());
        screen.room_name_id=None;screen.update_desktop_chat_header(&mut cx);
        assert!(!screen.view.navigation_bar_button(&mut cx,ids!(desktop_thread_back)).visible());
    }
    #[test]
    fn real_desktop_room_draw_keeps_timeline_and_input_beside_information() {
        let (mut cx, mut screen) = screen();
        screen.chat_info_requested = true;
        let room_a = matrix_sdk::ruma::room_id!("!a:server").to_owned();
        let room_b = matrix_sdk::ruma::room_id!("!b:server").to_owned();
        screen.room_name_id = Some(RoomNameId::empty(room_a.clone()));
        draw(&mut cx, &mut screen, 840.0);
        assert_eq!(screen.view.mobile_chat_info(&mut cx, ids!(desktop_chat_info)).displayed_room_id(), Some(room_a));
        assert!(screen.view.mobile_chat_info(&mut cx, ids!(compact_chat_info)).displayed_room_id().is_none(), "hidden pane must not issue a second members request");
        let center = screen.view.view(&mut cx, ids!(chat_center)).area().rect(&cx);
        let info = screen.view.view(&mut cx, ids!(desktop_chat_info_panel)).area().rect(&cx);
        let input = screen.view.room_input_bar(&mut cx, ids!(room_input_bar)).area().rect(&cx);
        assert!(center.size.x >= 320.0, "{center:?}");
        assert_eq!(info.size.x, 280.0);
        assert!(center.pos.x + center.size.x <= info.pos.x + 0.1, "{center:?} {info:?}");
        assert!(input.size.x > 0.0 && input.size.y > 0.0, "{input:?}");
        assert!(input.pos.x >= center.pos.x && input.pos.x + input.size.x <= info.pos.x + 0.1);
        draw(&mut cx, &mut screen, 600.0);
        assert_eq!(screen.view.view(&mut cx, ids!(chat_center)).area().rect(&cx).size.x, 320.0);
        let picker = screen.view.modal(&mut cx, ids!(desktop_chat_info.agent_picker_modal));
        picker.open(&mut cx);
        assert!(picker.is_open());
        draw(&mut cx, &mut screen, 500.0);
        assert!(!picker.is_open(), "a hidden pane must release its picker");
        assert!(!screen.view.view(&mut cx, ids!(desktop_chat_info_panel)).visible());
        assert!(!screen.view.view(&mut cx, ids!(compact_chat_info_panel)).visible());
        let center = screen.view.view(&mut cx, ids!(chat_center)).area().rect(&cx);
        assert_eq!(center.size.x, 500.0);
        screen.room_name_id = Some(RoomNameId::empty(room_b.clone()));
        screen.chat_info_requested = true;
        draw(&mut cx, &mut screen, 500.0);
        assert_eq!(screen.view.mobile_chat_info(&mut cx, ids!(compact_chat_info)).displayed_room_id(), Some(room_b));
        assert!(screen.view.view(&mut cx, ids!(compact_chat_info_panel)).visible());
        assert_eq!(screen.view.view(&mut cx, ids!(chat_center)).area().rect(&cx).size.x, 500.0);
        screen.chat_info_requested = false;
        draw(&mut cx, &mut screen, 840.0);
        assert_eq!(screen.view.view(&mut cx, ids!(chat_center)).area().rect(&cx).size.x, 840.0);
    }
    #[test]
    fn a_room_that_can_no_longer_be_shown_closes_its_history() {
        use super::super::room_history::HistoryFilter;
        let (mut cx, mut screen) = screen();
        let room = RoomNameId::empty(matrix_sdk::ruma::room_id!("!current:server").to_owned());
        screen.room_name_id = Some(room.clone());
        draw(&mut cx, &mut screen, 840.0);
        let overlay = screen.view.view(&mut cx, ids!(history_overlay));
        screen.open_room_history(&mut cx, &room, HistoryFilter::Messages);
        assert!(overlay.visible());
        // The person was removed from the room while its history was open.
        screen.set_restore_status(&mut cx, restore::Status::Left);
        assert!(!overlay.visible());
        assert!(screen.restore.status.is_some());
    }
    #[test]
    fn the_rooms_history_opens_over_its_timeline_and_closes_only_at_its_own_panels_word() {
        use super::super::room_history::{HistoryFilter, RoomHistoryAction, RoomHistoryPanelWidgetExt};
        let (mut cx, mut screen) = screen();
        let room = RoomNameId::empty(matrix_sdk::ruma::room_id!("!current:server").to_owned());
        screen.room_name_id = Some(room.clone());
        draw(&mut cx, &mut screen, 840.0);
        let overlay = screen.view.view(&mut cx, ids!(history_overlay));
        assert!(!overlay.visible());
        let request = RoomHistoryAction::Open {room: room.clone(), filter: HistoryFilter::Media};

        // What the app hears, as from the room list's menu, is for the view that covers the window.
        let heard_by_app = cx.capture_actions(|cx| cx.action(request.clone()));
        screen.handle_desktop_chat_info(&mut cx, &Event::Actions(heard_by_app));
        assert!(!overlay.visible());
        // Nor does this screen take the word of a widget that isn't one of its information panels.
        let stranger = screen.view.navigation_bar_button(&mut cx, ids!(desktop_chat_info_button)).widget_uid();
        let from_stranger = cx.capture_actions(|cx| cx.widget_action(stranger, request.clone()));
        screen.handle_desktop_chat_info(&mut cx, &Event::Actions(from_stranger));
        assert!(!overlay.visible());

        // A request made elsewhere, as from the room list's menu, is for the screen that
        // shows the room's own timeline: not for another room's, not for a thread's.
        let elsewhere = RoomHistoryAction::OpenInRoom {room: room.clone(), filter: HistoryFilter::Messages};
        for kind in [
            None,
            Some(TimelineKind::MainRoom {room_id: matrix_sdk::ruma::room_id!("!other:server").to_owned()}),
            Some(TimelineKind::Thread {room_id: room.room_id().clone(), thread_root_event_id: matrix_sdk::ruma::event_id!("$root:server").to_owned()}),
        ] {
            screen.timeline_kind = kind;
            let asked = cx.capture_actions(|cx| cx.action(elsewhere.clone()));
            screen.handle_desktop_chat_info(&mut cx, &Event::Actions(asked));
            assert!(!overlay.visible(), "{:?}", screen.timeline_kind);
        }
        screen.timeline_kind = Some(TimelineKind::MainRoom {room_id: room.room_id().clone()});
        let asked = cx.capture_actions(|cx| cx.action(elsewhere.clone()));
        screen.handle_desktop_chat_info(&mut cx, &Event::Actions(asked));
        assert!(overlay.visible());
        screen.close_room_history(&mut cx);

        for panel in [ids!(desktop_chat_info), ids!(compact_chat_info)] {
            let info = screen.view.widget(&mut cx, panel).widget_uid();
            let asked = cx.capture_actions(|cx| cx.widget_action(info, request.clone()));
            assert_eq!(screen.room_history_request(&mut cx, &asked).map(|(room, filter)| (room.room_id().clone(), filter)), Some((room.room_id().clone(), HistoryFilter::Media)));
            screen.handle_desktop_chat_info(&mut cx, &Event::Actions(asked));
            assert!(overlay.visible());
            screen.close_room_history(&mut cx);
            assert!(!overlay.visible());
        }

        screen.open_room_history(&mut cx, &room, HistoryFilter::Messages);
        draw(&mut cx, &mut screen, 840.0);
        // The history lies over the chat, under the header that names the room.
        // (A panel draws for the account that is signed in, and a test has none: its place is the overlay's.)
        let header = screen.view.view(&mut cx, ids!(desktop_chat_header)).area().rect(&cx);
        let chat = screen.view.view(&mut cx, ids!(chat_center)).area().rect(&cx);
        let place = overlay.area().rect(&cx);
        assert!(header.size.y > 0.0 && place.pos.y >= header.pos.y + header.size.y - 1.0, "{header:?} {place:?}");
        assert!(place.size.y > 0.0 && (place.size.x - 840.0).abs() < 1.0, "{place:?}");
        assert!((place.pos.x - chat.pos.x).abs() < 1.0 && (place.size.x - chat.size.x).abs() < 1.0, "{chat:?} {place:?}");
        // The room's information opens beside the history, not under it.
        screen.chat_info_requested = true;
        draw(&mut cx, &mut screen, 840.0);
        assert!(overlay.visible());
        let information = screen.view.view(&mut cx, ids!(desktop_chat_info_panel));
        assert!(information.visible());
        let (place, information) = (overlay.area().rect(&cx), information.area().rect(&cx));
        assert!(information.size.x >= 280.0 - 1.0 && place.size.x > 0.0, "{place:?} {information:?}");
        assert!(place.pos.x + place.size.x <= information.pos.x + 1.0, "the history must leave the information in view: {place:?} {information:?}");
        screen.chat_info_requested = false;
        draw(&mut cx, &mut screen, 840.0);

        // A close that another room's panel asked for is not this one's.
        let other = cx.capture_actions(|cx| cx.action(RoomHistoryAction::Close));
        screen.handle_desktop_chat_info(&mut cx, &Event::Actions(other));
        assert!(overlay.visible());
        let panel = screen.view.room_history_panel(&mut cx, ids!(history_overlay.history_panel));
        let own = cx.capture_actions(|cx| panel.ask_to_close(cx));
        assert!(own.iter().any(|action| matches!(action.downcast_ref(), Some(RoomHistoryAction::Close))), "the view that covers the window closes on the same action");
        screen.handle_desktop_chat_info(&mut cx, &Event::Actions(own));
        assert!(!overlay.visible());
        assert!(!panel.take_close_request(), "a closed panel has nothing left to ask");

        // A screen that goes on to show another room leaves the history behind.
        screen.open_room_history(&mut cx, &room, HistoryFilter::Messages);
        assert!(overlay.visible());
        screen.hide_displayed_room(&mut cx);
        assert!(!overlay.visible());
        cx.with_vm(|vm| assert!(vm.take_errors().is_empty()));
    }
    #[test]
    fn sidebar_toggle_opens_and_closes_only_the_current_room_information_pane() {
        let (mut cx,mut screen)=screen();
        screen.room_name_id=Some(RoomNameId::empty(matrix_sdk::ruma::room_id!("!current:server").to_owned()));
        draw(&mut cx,&mut screen,500.0);
        assert!(!screen.chat_info_requested);
        assert!(screen.view.widget(&mut cx,ids!(invite_my_agent_button)).is_empty(), "Agent invitations belong in Members, not the chat header");
        let button=screen.view.navigation_bar_button(&mut cx,ids!(desktop_chat_info_button));
        assert!(button.borrow().is_some());
        let search=screen.view.navigation_bar_button(&mut cx,ids!(desktop_history_search)).area().rect(&cx);
        let media=screen.view.navigation_bar_button(&mut cx,ids!(desktop_history_media)).area().rect(&cx);
        let toggle=button.area().rect(&cx);
        assert!(search.size.x>0.0 && search.pos.x+search.size.x<=media.pos.x);
        assert!(media.size.x>0.0 && media.pos.x+media.size.x<=toggle.pos.x);
        assert!(!screen.view.view(&mut cx,ids!(desktop_chat_info.summary_details)).visible());
        assert!(!screen.view.view(&mut cx,ids!(compact_chat_info.summary_details)).visible());
        // The header's history controls open the history in this screen, not over the whole window.
        let overlay=screen.view.view(&mut cx,ids!(history_overlay));
        for id in [ids!(desktop_history_search),ids!(desktop_history_media)] {
            let history=screen.view.navigation_bar_button(&mut cx,id);
            let actions=cx.capture_actions(|cx|cx.widget_action(history.widget_uid(),crate::shared::navigation_bar_button::NavigationBarButtonAction::Clicked));
            assert!(!overlay.visible());
            let output=cx.capture_actions(|cx|screen.handle_desktop_chat_info(cx,&Event::Actions(actions)));
            assert!(overlay.visible());
            assert!(!output.iter().any(|action|action.downcast_ref::<super::super::room_history::RoomHistoryAction>().is_some()),"the app's view of the history stays closed");
            assert!(!screen.chat_info_requested,"history controls work while sidebar is closed");
            screen.close_room_history(&mut cx);
        }
        let actions=cx.capture_actions(|cx|cx.widget_action(button.widget_uid(),crate::shared::navigation_bar_button::NavigationBarButtonAction::Clicked));
        screen.handle_desktop_chat_info(&mut cx,&Event::Actions(actions));
        assert!(screen.chat_info_requested);
        assert!(screen.view.view(&mut cx,ids!(compact_chat_info_panel)).visible());
        assert!(!screen.view.view(&mut cx,ids!(desktop_chat_info_panel)).visible());
        let actions=cx.capture_actions(|cx|cx.widget_action(button.widget_uid(),crate::shared::navigation_bar_button::NavigationBarButtonAction::Clicked));
        screen.handle_desktop_chat_info(&mut cx,&Event::Actions(actions));
        assert!(!screen.chat_info_requested);
        assert!(!screen.view.view(&mut cx,ids!(compact_chat_info_panel)).visible());
    }
    #[test]
    fn room_selection_starts_collapsed_at_every_width_and_expands_only_on_request() {
        for width in [500.0, 840.0, 1280.0] {
            let (mut cx, mut screen) = screen();
            for id in ["!first:server", "!next:server"] {
                let room = RoomNameId::empty(matrix_sdk::ruma::RoomId::parse(id).unwrap());
                // Exercise real room selection, including reuse after the previous
                // room's information was opened. No Matrix session is needed.
                screen.set_displayed_room(&mut cx, &room, None);
                draw(&mut cx, &mut screen, width);
                assert!(!screen.chat_info_requested);
                assert!(!screen.view.view(&mut cx, ids!(desktop_chat_info_panel)).visible());
                assert!(!screen.view.view(&mut cx, ids!(compact_chat_info_panel)).visible());
                assert_eq!(screen.view.view(&mut cx, ids!(chat_center)).area().rect(&cx).size.x, width);

                screen.set_desktop_chat_info_visible(&mut cx, true);
                draw(&mut cx, &mut screen, width);
                assert!(screen.chat_info_requested);
                assert!(screen.view.view(&mut cx, screen.info_panel_id()).visible());
                screen.set_desktop_chat_info_visible(&mut cx, false);
                draw(&mut cx, &mut screen, width);
                assert_eq!(screen.view.view(&mut cx, ids!(chat_center)).area().rect(&cx).size.x, width);
                screen.set_desktop_chat_info_visible(&mut cx, true);
            }
        }
    }

}

#[cfg(test)]
pub(crate) mod crypto_recovery_resume_tests {
    use super::*;
    use makepad_widgets::makepad_draw::cx_draw::CxDraw;

    pub(crate) fn prepare(cx: &mut Cx, screen: &RoomScreenRef) -> crate::timeline_updates::Sender {
        let id = matrix_sdk::ruma::room_id!("!recovery-resume:example.org").to_owned();
        let (sender, update_receiver) = crate::timeline_updates::channel();
        let (request_sender, _requests) = tokio::sync::watch::channel(crate::sliding_sync::TimelineRequest {
            backwards_paginate: Vec::new(), is_timeline_open: true,
        });
        let update_sender = sender.clone();
        let mut state = TimelineUiState {
                    kind: TimelineKind::MainRoom {room_id: id.clone()},
                    // Initially, we assume the user has all power levels by default.
                    // This avoids unexpectedly hiding any UI elements that should be visible to the user.
                    // This doesn't mean that the user can actually perform all actions;
                    // the power levels will be updated from the homeserver once the room is opened.
                    user_power: UserPowerLevels::all(),
                    is_encrypted: false,
                    // Room members start as None and get populated when fetched from the server
                    room_members: None,
                    // We assume timelines being viewed for the first time haven't been fully paginated.
                    fully_paginated: false,
                    is_paginating: false,
                    items: Vector::new(),
                    index_of_last_own_sent: None,
                    index_of_first_own_failed: None,
                    content_drawn_since_last_update: RangeSet::new(),
                    profile_drawn_since_last_update: RangeSet::new(),
                    update_receiver,
                    request_sender,
                    media_cache: MediaCache::new(Some(update_sender.clone())),
                    link_preview_cache: LinkPreviewCache::new(Some(update_sender)),
                    fetched_thread_summaries: HashMap::new(),
                    pending_thread_summary_fetches: HashSet::new(),
                    saved_state: SavedState::default(),
                    message_highlight_animation_state: MessageHighlightAnimationState::default(),
                    pending_reached_start: false,
                    num_backwards_pagination_rounds_without_progress: 0,
                    last_sent_read_receipt: None,
                    last_sent_fully_read: None,
                    tombstone_info: None,
                    pending_downloads: SmallVec::new(),
                    expanded_reply_previews: HashSet::new(),
                    explicitly_requested_images: HashSet::new(),
                    expanded_system_updates: HashSet::new(),
                    system_update_groups: None,
                    #[cfg(feature = "agent_chat")]
                    agent_chat_approvals: ApprovalUiState::default(),
                    #[cfg(feature = "agent_chat")]
                    agent_chat_expiry_timer: Timer::empty(),
                    #[cfg(feature = "agent_chat")]
                    agent_chat_expiry_deadline_millis: None,
        };
        state.content_drawn_since_last_update.insert(0..3);
        state.profile_drawn_since_last_update.insert(0..3);
        let mut inner = screen.borrow_mut().unwrap();
        inner.is_loaded = true;
        inner.timeline_kind = Some(TimelineKind::MainRoom {room_id: id.clone()});
        inner.room_name_id = Some(RoomNameId::empty(id));
        inner.timeline_epoch = crate::account_session::epoch();
        timeline_state_store::mark_taken(cx, &state.kind, inner.widget_uid());
        inner.tl_state = Some(state);
        inner.redraw(cx);
        sender
    }
    pub(crate) fn assert_updated(screen: &RoomScreenRef) {
        let inner=screen.borrow().unwrap();let state=inner.tl_state.as_ref().unwrap();
        assert!(state.is_encrypted, "returning from recovery must apply queued Room state");
        assert!(!state.content_drawn_since_last_update.contains(&0), "stale encrypted rows must be repainted");
        assert!(!state.profile_drawn_since_last_update.contains(&0));
    }
    pub(crate) fn queue(sender: &crate::timeline_updates::Sender) {
        sender.send(TimelineUpdate::RoomEncrypted).unwrap();
        sender.send(TimelineUpdate::NewItems {
            new_items: Vector::new(), changed_indices: 0..3, clear_cache: true, is_append: false,
        }).unwrap();
    }
    #[test]
    fn recovery_resumed_draw_applies_queued_updates_without_signal() {
        let mut cx=Cx::new(Box::new(|_,_|{}));
        let screen=cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);crate::app::register_widgets(vm);
            vm.bx.captured_errors=Some(Vec::new());
            let value=script_eval!(vm,{mod.widgets.RoomScreen {}});
            let widget=WidgetRef::script_from_value(vm,value);assert!(vm.take_errors().is_empty());widget.as_room_screen()
        });
        let sender=prepare(&mut cx,&screen);queue(&sender);
        let pass=DrawPass::new(&mut cx);pass.set_size(&mut cx,dvec2(560.0,700.0));
        let mut list=DrawList2d::new(&mut cx);let event=DrawEvent::default();
        let mut draw=CxDraw::new(&mut cx,&event);let mut cx2d=Cx2d::new(&mut draw);
        cx2d.begin_pass(&pass,None);list.begin_always(&mut cx2d);
        cx2d.begin_root_turtle(dvec2(560.0,700.0),Layout::flow_overlay());
        screen.draw_walk_all(&mut cx2d,&mut Scope::empty(),Walk::fill());
        cx2d.end_pass_sized_turtle();list.end(&mut cx2d);cx2d.end_pass(&pass);
        drop(cx2d);drop(draw);assert_updated(&screen);
    }
}

#[path = "room_screen/system_updates.rs"]
mod system_updates;
mod restore;
pub(crate) use restore::RoomMembershipChanged;
// TODO(R4): room_screen.rs is far over budget; split the desktop chat header
// (DSL block, handle_desktop_chat_info, update_desktop_chat_header) into
// room_screen/chat_header.rs, next to call_link.rs.
#[path = "room_screen/call_link.rs"]
mod call_link;
use system_updates::{SystemUpdateGroups, is_groupable_system_update, present_system_update_group};

/// Offline layout fixture using the production disclosure presentation.
#[cfg(feature = "onboarding-test-support")]
pub fn review_system_update_group(cx: &mut Cx, item: &WidgetRef, group: Option<(usize, bool)>) {
    present_system_update_group(cx, item, group);
}

pub(crate) fn release_cached_timeline_history(kind: &TimelineKind, channel: usize) {
    timeline_state_store::release_history(kind, channel);
}

#[cfg(test)]
mod retention_ui_tests {
    use super::*;
    #[test]
    fn late_room_drop_cannot_restore_previous_accounts_timeline() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let (old, new) = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
            let value = script_eval!(vm, {mod.widgets.RoomScreen {}});
            (WidgetRef::script_from_value(vm, value).as_room_screen(),
             WidgetRef::script_from_value(vm, value).as_room_screen())
        });
        crypto_recovery_resume_tests::prepare(&mut cx, &old);
        let kind = old.borrow().unwrap().timeline_kind.clone().unwrap();
        clear_timeline_states(&mut cx);
        let retired = old.borrow_mut().unwrap().tl_state.take().unwrap();
        timeline_state_store::put_back(old.widget_uid(), retired);
        assert!(matches!(timeline_state_store::take(&mut cx, &kind, new.widget_uid()), timeline_state_store::TakeResult::Missing));
        crypto_recovery_resume_tests::prepare(&mut cx, &old);
        clear_timeline_states(&mut cx);
        crypto_recovery_resume_tests::prepare(&mut cx, &new);
        old.borrow_mut().unwrap().hide_timeline();
        assert!(timeline_state_store::owns(&kind, new.widget_uid()));
        clear_timeline_states(&mut cx);
    }

    #[test]
    fn retained_timeline_ui_preserves_draft_and_reading_anchor_after_history_eviction() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        timeline_state_store::clear_all(&mut cx);
        let screen = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm); crate::app::register_widgets(vm);
            let value = script_eval!(vm, {mod.widgets.RoomScreen {}});
            WidgetRef::script_from_value(vm, value).as_room_screen()
        });
        let sender = crypto_recovery_resume_tests::prepare(&mut cx, &screen);
        let owner = screen.widget_uid();
        let kind = screen.borrow().unwrap().tl_state.as_ref().unwrap().kind.clone();
        let input = screen.borrow().unwrap().view.text_input(&mut cx, ids!(room_input_bar.input_bar.mentionable_text_input.text_input));
        input.set_text(&mut cx, "unsent 中文 draft");
        screen.borrow_mut().unwrap().save_state();
        let timeline_state_store::TakeResult::Taken(mut parked) = timeline_state_store::take(&mut cx, &kind, owner) else {panic!("parked state missing")};
        parked.saved_state.anchor = Some("$reading-anchor".try_into().unwrap());
        parked.saved_state.was_at_end = false;
        parked.saved_state.first_index_and_scroll = Some((99, 12.0));
        timeline_state_store::put_back(owner, parked);
        release_cached_timeline_history(&kind, sender.identity());
        let timeline_state_store::TakeResult::Taken(mut parked) = timeline_state_store::take(&mut cx, &kind, owner) else {panic!("draft state missing")};
        assert!(parked.content_drawn_since_last_update.is_empty());
        assert!(parked.saved_state.first_index_and_scroll.is_none());
        assert_eq!(parked.saved_state.anchor.as_deref(), Some(ruma::event_id!("$reading-anchor")));
        input.set_text(&mut cx, "replacement");
        screen.borrow_mut().unwrap().restore_state(&mut cx, &mut parked);
        assert_eq!(input.text(), "unsent 中文 draft");
        assert_eq!(screen.borrow().unwrap().pending_history_jump.as_deref(), Some(ruma::event_id!("$reading-anchor")));
        // An eviction from an older endpoint cannot erase a newer UI's history.
        let (newer, receiver) = crate::timeline_updates::channel();
        parked.update_receiver = receiver;
        parked.content_drawn_since_last_update.insert(0..3);
        timeline_state_store::put_back(owner, parked);
        release_cached_timeline_history(&kind, sender.identity());
        let timeline_state_store::TakeResult::Taken(parked) = timeline_state_store::take(&mut cx, &kind, owner) else {panic!("new state missing")};
        assert!(parked.content_drawn_since_last_update.contains(&0));
        drop(newer);
        timeline_state_store::clear_all(&mut cx);
    }
}

#[cfg(test)]
mod auto_read_tests {
    use super::*;

    const OWN: WindowId = WindowId(0, 0);
    const OTHER: WindowId = WindowId(1, 0);

    fn view(at_end: bool) -> AutoReadView {
        AutoReadView { manual: false, blocked: false, has_visible_items: true, at_end }
    }

    /// A timeline that was opened and has already sent its opening receipt.
    fn settled() -> AutoReadState {
        let mut state = AutoReadState::default();
        state.on_shown();
        assert_eq!(state.on_drawn(view(true)), Some(AutoReadTrigger::Opened));
        state
    }

    #[test]
    fn an_opened_timeline_is_read_once_its_own_items_are_drawn() {
        let mut state = AutoReadState::default();
        state.on_shown();
        // A first open draws before the timeline's items arrive, with nothing of its own to read.
        let empty = AutoReadView { has_visible_items: false, ..view(false) };
        assert_eq!(state.on_drawn(empty), None);
        assert_eq!(state.on_drawn(empty), None);
        // The items arrive asynchronously; their first draw schedules the receipt.
        state.on_new_items();
        assert_eq!(state.on_drawn(view(false)), Some(AutoReadTrigger::Opened));
        // Only once.
        assert_eq!(state.on_drawn(view(true)), None);
    }

    #[test]
    fn new_messages_are_read_when_they_reach_the_bottom_of_a_focused_window() {
        let mut state = settled();
        state.on_new_items();
        // Still scrolling towards the new message.
        assert_eq!(state.on_drawn(view(false)), None);
        assert_eq!(state.on_drawn(view(true)), Some(AutoReadTrigger::NewItems));
        assert_eq!(state.on_drawn(view(true)), None);
    }

    #[test]
    fn an_unfocused_window_reads_nothing_until_focus_returns() {
        let mut state = settled();
        assert!(!state.on_window_event(&Event::WindowLostFocus(OWN), Some(OWN)));
        state.on_new_items();
        assert_eq!(state.on_drawn(view(true)), None);
        assert!(!state.should_flush_on_hide(view(true), false));
        // Focus elsewhere in the app is not focus on the timeline.
        assert!(!state.on_window_event(&Event::WindowGotFocus(OTHER), Some(OWN)));
        assert_eq!(state.on_drawn(view(true)), None);
        // Getting focus back asks for the draw that sends the receipt.
        assert!(state.on_window_event(&Event::WindowGotFocus(OWN), Some(OWN)));
        assert_eq!(state.on_drawn(view(true)), Some(AutoReadTrigger::NewItems));
        // Nothing waits any more, so a later focus change needs no redraw.
        assert!(!state.on_window_event(&Event::Background, Some(OWN)));
        assert!(!state.on_window_event(&Event::Foreground, Some(OWN)));
    }

    #[test]
    fn an_app_in_the_background_reads_nothing() {
        let mut state = AutoReadState::default();
        assert!(!state.on_window_event(&Event::Background, None));
        state.on_shown();
        assert_eq!(state.on_drawn(view(true)), None);
        assert!(state.on_window_event(&Event::Foreground, None));
        assert_eq!(state.on_drawn(view(true)), Some(AutoReadTrigger::Opened));
    }

    #[test]
    fn window_focus_follows_the_timelines_own_window() {
        assert!(window_focus_after(&Event::WindowGotFocus(OWN), Some(OWN), false));
        assert!(!window_focus_after(&Event::WindowGotFocus(OTHER), Some(OWN), true));
        assert!(!window_focus_after(&Event::WindowLostFocus(OWN), Some(OWN), true));
        assert!(window_focus_after(&Event::WindowLostFocus(OTHER), Some(OWN), true));
        // Before the timeline is drawn its window is unknown, so any window counts.
        assert!(window_focus_after(&Event::WindowGotFocus(OTHER), None, false));
        assert!(!window_focus_after(&Event::WindowLostFocus(OTHER), None, true));
        assert!(window_focus_after(&Event::Foreground, Some(OWN), false));
        assert!(!window_focus_after(&Event::Background, Some(OWN), true));
        assert!(window_focus_after(&Event::Signal, Some(OWN), true));
        assert!(!window_focus_after(&Event::Signal, Some(OWN), false));
        // Startup and headless tests get no focus event at all.
        assert!(AutoReadState::default().window_focused);
    }

    #[test]
    fn scrolling_up_suppresses_automatic_receipts_until_the_user_returns() {
        let mut state = settled();
        state.on_history_view();
        state.on_new_items();
        assert_eq!(state.on_drawn(view(true)), None);
        assert!(!state.may_send(view(true)));
        assert!(!state.should_flush_on_hide(view(true), true));
        state.on_user_returned();
        assert_eq!(state.on_drawn(view(true)), Some(AutoReadTrigger::NewItems));
    }

    #[test]
    fn reopening_in_earlier_messages_reads_nothing_until_the_user_returns() {
        let mut state = AutoReadState::default();
        state.on_shown();
        state.on_history_view();
        assert_eq!(state.on_drawn(view(false)), None);
        state.on_user_returned();
        assert_eq!(state.on_drawn(view(false)), Some(AutoReadTrigger::Opened));
    }

    #[test]
    fn a_jump_or_a_covering_pane_defers_automatic_receipts() {
        let mut state = AutoReadState::default();
        state.on_shown();
        let blocked = AutoReadView { blocked: true, ..view(true) };
        assert_eq!(state.on_drawn(blocked), None);
        assert!(!state.may_send(blocked));
        assert!(!state.should_flush_on_hide(blocked, true));
        assert_eq!(state.on_drawn(view(true)), Some(AutoReadTrigger::Opened));
        // A jump into history (search result, reply, read receipt) suppresses like scrolling up.
        state.on_history_view();
        state.on_new_items();
        assert_eq!(state.on_drawn(view(true)), None);
    }

    #[test]
    fn manual_marking_never_reads_automatically() {
        let manual = AutoReadView { manual: true, ..view(true) };
        let mut state = AutoReadState::default();
        state.on_shown();
        assert_eq!(state.on_drawn(manual), None);
        state.on_new_items();
        assert_eq!(state.on_drawn(manual), None);
        assert!(!state.may_send(manual));
        assert!(!state.should_flush_on_hide(manual, true));
        // The triggers seen under manual marking are gone, not merely deferred.
        assert_eq!(state.trigger, AutoReadTrigger::None);
    }

    #[test]
    fn a_fired_automatic_send_that_cannot_be_sent_is_retried_on_a_later_draw() {
        let mut state = AutoReadState::default();
        state.on_shown();
        assert_eq!(state.on_drawn(view(true)), Some(AutoReadTrigger::Opened));
        // The timer fired while a pane covered the messages.
        state.on_auto_send_deferred(AutoReadTrigger::Opened);
        assert_eq!(state.on_drawn(view(false)), Some(AutoReadTrigger::Opened));
    }

    #[test]
    fn switching_away_flushes_only_what_the_user_was_shown() {
        let mut state = AutoReadState::default();
        state.on_shown();
        // A timeline that was never drawn with its own items sends nothing, even with a timer.
        assert!(!state.should_flush_on_hide(view(true), true));
        state.on_drawn(view(true));
        // A quick switch before the timer fires, or a bottom in view, sends the receipts.
        assert!(state.should_flush_on_hide(view(true), true));
        assert!(state.should_flush_on_hide(view(true), false));
        assert!(state.should_flush_on_hide(view(false), true));
        // Earlier messages with nothing pending were already handled by scrolling.
        assert!(!state.should_flush_on_hide(view(false), false));
        // Messages that arrived after the last draw were never shown.
        state.on_new_items();
        assert!(!state.should_flush_on_hide(view(true), true));
        state.on_drawn(view(true));
        assert!(state.should_flush_on_hide(view(true), false));
        // A timeline drawn while covered wasn't seen.
        state.on_drawn(AutoReadView { blocked: true, ..view(true) });
        assert!(!state.should_flush_on_hide(view(true), true));
        state.on_drawn(view(true));
        state.on_hidden();
        assert!(!state.should_flush_on_hide(view(true), true));
    }

    fn app_viewing(room: &OwnedRoomId, tab: crate::home::navigation_tab_bar::SelectedTab) -> crate::app::AppState {
        crate::app::AppState {
            selected_room: Some(crate::app::SelectedRoom::JoinedRoom { room_name_id: RoomNameId::empty(room.clone()) }),
            selected_tab: tab,
            ..Default::default()
        }
    }

    #[test]
    fn a_room_opened_from_any_mobile_tab_is_in_view() {
        use crate::home::navigation_tab_bar::SelectedTab;
        let room = matrix_sdk::ruma::room_id!("!viewed:server").to_owned();
        let other = matrix_sdk::ruma::room_id!("!other:server").to_owned();
        let space = SelectedTab::Space { space_name_id: RoomNameId::empty(matrix_sdk::ruma::room_id!("!space:server").to_owned()) };
        // On mobile a room pushed from Contacts, Discover or Me keeps that tab selected.
        for tab in [SelectedTab::Home, SelectedTab::Contacts, SelectedTab::Discover, SelectedTab::Me, space.clone()] {
            let app = app_viewing(&room, tab.clone());
            assert!(room_in_view(&app, Some(&room), false), "{tab:?}");
            assert!(!room_in_view(&app, Some(&other), false), "{tab:?}");
            assert!(!room_in_view(&app, None, false), "{tab:?}");
        }
        // On desktop those tabs cover the chat pane; only Home and a Space show it.
        for (tab, shown) in [
            (SelectedTab::Home, true), (space, true), (SelectedTab::Contacts, false),
            (SelectedTab::Discover, false), (SelectedTab::Me, false), (SelectedTab::Settings, false),
        ] {
            assert_eq!(room_in_view(&app_viewing(&room, tab.clone()), Some(&room), true), shown, "{tab:?}");
        }
        // Nothing selected (e.g. back on the mobile rooms list) shows no room.
        assert!(!room_in_view(&crate::app::AppState::default(), Some(&room), false));
    }

    #[test]
    fn a_room_screen_follows_the_layout_when_deciding_whether_it_is_in_view() {
        use crate::home::navigation_tab_bar::SelectedTab;
        let (mut cx, mut screen) = super::desktop_information_columns_tests::screen();
        let room = matrix_sdk::ruma::room_id!("!viewed:server").to_owned();
        screen.room_name_id = Some(RoomNameId::empty(room.clone()));
        let mut app = app_viewing(&room, SelectedTab::Contacts);
        crate::home::home_screen::set_effective_is_desktop_for_test(&mut cx, Some(false));
        assert!(screen.shows_selected_room(&mut cx, &mut Scope::with_data(&mut app)));
        crate::home::home_screen::set_effective_is_desktop_for_test(&mut cx, Some(true));
        assert!(!screen.shows_selected_room(&mut cx, &mut Scope::with_data(&mut app)));
        app.selected_tab = SelectedTab::Home;
        assert!(screen.shows_selected_room(&mut cx, &mut Scope::with_data(&mut app)));
        // Before the first layout selection, the desktop rule applies.
        crate::home::home_screen::set_effective_is_desktop_for_test(&mut cx, None);
        assert!(screen.shows_selected_room(&mut cx, &mut Scope::with_data(&mut app)));
        // Without app state (embedded hosts and tests) the screen counts as in view.
        assert!(screen.shows_selected_room(&mut cx, &mut Scope::empty()));
    }

    #[test]
    fn window_focus_reaches_a_room_screen_that_shows_no_room_yet() {
        let (mut cx, mut screen) = super::desktop_information_columns_tests::screen();
        assert!(screen.read_receipt_state.auto.window_focused);
        screen.handle_event(&mut cx, &Event::WindowLostFocus(OWN), &mut Scope::empty());
        assert!(!screen.read_receipt_state.auto.window_focused);
        screen.handle_event(&mut cx, &Event::Foreground, &mut Scope::empty());
        assert!(screen.read_receipt_state.auto.window_focused);
        screen.handle_event(&mut cx, &Event::Background, &mut Scope::empty());
        assert!(!screen.read_receipt_state.auto.window_focused);
        screen.handle_event(&mut cx, &Event::WindowGotFocus(OWN), &mut Scope::empty());
        assert!(screen.read_receipt_state.auto.window_focused);
        // With no timeline, there is nothing to flush and nothing to fail.
        screen.flush_read_receipts_before_hide(&mut cx);
        assert!(!screen.read_receipt_state.has_pending_send());
    }

    #[test]
    fn pending_triggers_keep_the_less_restrictive_one() {
        use AutoReadTrigger::*;
        assert_eq!(None.merge(None), None);
        assert_eq!(None.merge(NewItems), NewItems);
        assert_eq!(NewItems.merge(None), NewItems);
        assert_eq!(NewItems.merge(Opened), Opened);
        assert_eq!(Opened.merge(NewItems), Opened);
        let mut state = AutoReadState::default();
        state.on_shown();
        state.on_new_items();
        assert_eq!(state.trigger, Opened);
    }
}

#[cfg(test)]
mod run_status_visibility_tests {
    use super::is_run_card_data;
    use ::hagency::agent_run_controls::MSGTYPE;

    /// Regression: any message claiming the run msgtype vanished from the timeline.
    #[test]
    fn only_a_valid_run_card_is_hidden() {
        let data = |card: serde_json::Value| {
            serde_json::json!({"body": "hi", MSGTYPE: card}).as_object().unwrap().clone()
        };
        assert!(!is_run_card_data(MSGTYPE, &data(serde_json::Value::Null)));
        assert!(!is_run_card_data(MSGTYPE, &data(serde_json::json!({"state": "running"}))));
        let card = serde_json::json!({"version": 1, "id": "run_fixture", "dispatchId": "dispatch", "executionId": "execution",
            "roomId": "!room:test", "eventId": "$trigger", "threadRoot": "!room:test", "requester": "@requester:test",
            "owner": "@owner:test", "runtime": "codex", "state": "running", "revision": 0});
        assert!(is_run_card_data(MSGTYPE, &data(card)));
    }
}
