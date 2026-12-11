//! A modal dialog for previewing and confirming file uploads.
//!
//! Also includes various helper functions to uploading/previewing attachments.

use makepad_code_editor::code_view::CodeViewWidgetExt;
use makepad_widgets::*;
use makepad_widgets::image_cache::{ImageBuffer, decode_image_from_data};
use ruma::OwnedEventId;
use std::{io::Read, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}};
use crate::{
    settings::account_settings::AccountSettingsAction,
    shared::{
        avatar_crop::{AvatarCrop, AvatarCropPreview, AvatarCropViewWidgetExt, ZOOM_BUTTON_STEP, prepare_avatar_upload},
        popup_list::{PopupKind, enqueue_popup_notification},
    },
    sliding_sync::{AccountDataAction, MatrixRequest, TimelineKind, submit_async_request},
    utils::format_decimal_file_size,
};

const TEXT_PREVIEW_MAX_BYTES: u64 = 128 * 1024;

/// File size above which the upload confirmation modal shows a warning.
pub const LARGE_ATTACHMENT_WARNING_THRESHOLD_BYTES: u64 = 10 * 1000 * 1000;

/// Unique identifier for a single file-upload attempt.
pub type FileUploadAttemptId = u64;

pub fn next_file_upload_attempt_id() -> FileUploadAttemptId {
    static NEXT_FILE_UPLOAD_ATTEMPT_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_FILE_UPLOAD_ATTEMPT_ID.fetch_add(1, Ordering::Relaxed)
}

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.PreviewTruncatedLabel = Label {
        visible: false,
        width: Fill, height: Fit,
        padding: 0
        flow: Flow.Right { wrap: true }
        margin: Inset{top: 8}
        draw_text +: {
            text_style: REGULAR_TEXT { font_size: (10 * mod.widgets.RINX_TEXT_SCALE) },
            color: (SMALL_STATE_TEXT_COLOR)
        }
        text: #(crate::i18n::tr("Preview truncated to 128 KB.")) i18n_text: "Preview truncated to 128 KB."
    }

    mod.widgets.FileUploadModal = set_type_default() do #(FileUploadModal::register_widget(vm)) {
        ..mod.widgets.RoundedView

        width: Fill { max: 560 }
        height: Fit { max: FitBound.Rel{base: Base.Full, factor: 1.0} }
        margin: 24,
        align: Align{x: 0.5, y: 0}
        flow: Down
        spacing: 12
        padding: Inset{top: 20, right: 25, bottom: 20, left: 25}

        scroll_bars: ScrollBars {
            show_scroll_x: false, show_scroll_y: true,
            scroll_bar_y: ScrollBar {drag_scrolling: true}
        }

        show_bg: true,
        draw_bg +: {
            color: (COLOR_PRIMARY)
            border_radius: 6.0
            border_size: 0.0
        }

        header := View {
            width: Fill, height: Fit,
            flow: Right,
            align: Align{y: 0.5},
            spacing: 10,

            title := Label {
                width: Fill, height: Fit,
                draw_text +: {
                    text_style: TITLE_TEXT { font_size: (16 * mod.widgets.RINX_TEXT_SCALE) },
                    color: mod.widgets.RINX_INK
                }
                text: #(crate::i18n::tr("Upload File")) i18n_text: "Upload File"
            }

            close_button := RobrixIconButton {
                width: Fit, height: Fit,
                padding: 12,
                spacing: 0
                align: Align{x: 0.5, y: 0.5}
                icon_walk: Walk{width: 18, height: 18, margin: 0}
                draw_icon.svg: (ICON_CLOSE)
                draw_icon.color: mod.widgets.RINX_MUTED
                draw_bg +: {
                    border_size: 0
                    color: #0000
                    color_hover: #00000015
                    color_down: #00000025
                }
            }
        }

        caption_view := View {
            width: Fill, height: Fit,
            flow: Down

            caption_input := RobrixTextInput {
                width: Fill,
                height: Fit { max: FitBound.Abs(96.0) },
                is_multiline: true,
                submit_on_enter: true,
                empty_text: #(crate::i18n::tr("Enter caption...")) i18n_empty_text: "Enter caption..."
                padding: 10,
                draw_text +: {
                    text_style: REGULAR_TEXT { font_size: (11 * mod.widgets.RINX_TEXT_SCALE) },
                    color: (COLOR_TEXT),
                }
            }
        }

        file_info_label := Label {
            width: Fill, height: Fit,
            padding: 0
            margin: Inset { left: 5 }
            flow: Flow.Right { wrap: true }
            draw_text +: {
                text_style: REGULAR_TEXT { font_size: (11 * mod.widgets.RINX_TEXT_SCALE) },
                color: (SMALL_STATE_TEXT_COLOR)
            }
            text: ""
        }

        large_attachment_warning_label := Label {
            visible: false,
            width: Fill, height: Fit,
            padding: 0
            margin: Inset { left: 5 }
            flow: Flow.Right { wrap: true }
            draw_text +: {
                text_style: REGULAR_TEXT { font_size: (11 * mod.widgets.RINX_TEXT_SCALE) },
                color: (COLOR_TEXT_WARNING_NOT_FOUND)
            }
            text: #(crate::i18n::tr("This file is large (over 10 MB). Are you sure you want to upload it to the homeserver?")) i18n_text: "This file is large (over 10 MB). Are you sure you want to upload it to the homeserver?"
        }

        empty_attachment_warning_label := Label {
            visible: false,
            width: Fill, height: Fit,
            padding: 0
            margin: Inset { left: 5 }
            flow: Flow.Right { wrap: true }
            draw_text +: {
                text_style: REGULAR_TEXT { font_size: (11 * mod.widgets.RINX_TEXT_SCALE) },
                color: (COLOR_TEXT_WARNING_NOT_FOUND)
            }
            text: #(crate::i18n::tr("This file is empty (0 bytes). Are you sure you want to upload it?")) i18n_text: "This file is empty (0 bytes). Are you sure you want to upload it?"
        }

        // The view showing the preview of the file being uploaded, switching between
        // multiple options: loading page, image, code, plain text, or no preview.
        preview_block := View {
            width: Fill, height: 160,
            flow: Overlay

            preview_flip := PageFlip {
                width: Fill, height: Fill,
                padding: 10
                active_page: @loading_page

                // Spinner shown while the preview loads.
                loading_page := View {
                    width: Fill, height: Fill,
                    flow: Right,
                    align: Align{x: 0.5, y: 0.5},
                    spacing: 12

                    LoadingSpinner {
                        width: 28, height: 28,
                        draw_bg +: { color: (SMALL_STATE_TEXT_COLOR) }
                    }
                    Label {
                        width: Fit, height: Fit,
                        draw_text +: {
                            text_style: REGULAR_TEXT { font_size: (13 * mod.widgets.RINX_TEXT_SCALE) },
                            color: (SMALL_STATE_TEXT_COLOR)
                        }
                        text: #(crate::i18n::tr("Loading file preview...")) i18n_text: "Loading file preview..."
                    }
                }

                // Image preview, shown for displayable image files.
                image_page := View {
                    width: Fill, height: Fill,
                    flow: Down,
                    align: Align{x: 0.5, y: 0.5},
                    image_preview := Image {
                        width: Fill,
                        height: Fit { max: FitBound.Rel{base: Base.Full, factor: 0.99} },
                        fit: ImageFit.Smallest,
                    }
                }

                // Code preview, shown with syntax highlighting.
                code_text_page := View {
                    width: Fill, height: Fill,
                    flow: Down

                    code_preview := mod.widgets.LightCodeView {
                        editor +: {
                            width: Fill, height: Fill,
                            draw_text +: { text_style +: { font_size: (11 * mod.widgets.RINX_TEXT_SCALE) } }
                        }
                        text: ""
                    }
                    code_truncated_label := mod.widgets.PreviewTruncatedLabel {}
                }

                // Plaintext preview, shown without syntax highlighting.
                plain_text_page := View {
                    width: Fill, height: Fill,
                    flow: Down

                    plain_preview := mod.widgets.PlainCodeView {
                        editor +: {
                            width: Fill, height: Fill,
                            draw_text +: { text_style +: { font_size: (11 * mod.widgets.RINX_TEXT_SCALE) } }
                        }
                        text: ""
                    }
                    plain_truncated_label := mod.widgets.PreviewTruncatedLabel {}
                }

                // The crop tool, shown for a new avatar's picture.
                avatar_crop_page := View {
                    width: Fill, height: Fill,
                    flow: Down,
                    align: Align{x: 0.5, y: 0.5},
                    spacing: 6

                    avatar_crop_view := mod.widgets.AvatarCropView {}

                    avatar_zoom_row := View {
                        width: 256, height: Fit,
                        flow: Right,
                        align: Align{y: 0.5},
                        spacing: 4

                        avatar_zoom_out_button := mod.widgets.AvatarZoomButton {
                            draw_icon +: { svg: (ICON_ZOOM_OUT) }
                        }
                        avatar_zoom_slider := mod.widgets.AvatarZoomSlider {}
                        avatar_zoom_in_button := mod.widgets.AvatarZoomButton {
                            draw_icon +: { svg: (ICON_ZOOM_IN) }
                        }
                    }

                    avatar_crop_hint := Label {
                        width: Fill, height: Fit,
                        align: Align {x: 0.5}
                        flow: Flow.Right { wrap: true }
                        draw_text +: {
                            text_style: REGULAR_TEXT { font_size: (10 * mod.widgets.RINX_TEXT_SCALE) },
                            color: (SMALL_STATE_TEXT_COLOR)
                        }
                        text: #(crate::i18n::tr("Drag the photo to move it. Scroll or use the slider to zoom.")) i18n_text: "Drag the photo to move it. Scroll or use the slider to zoom."
                    }
                }

                // Note: add other types of previews here when they're supported.

                // Fallback shown when no preview can be generated.
                no_preview_page := View {
                    width: Fill, height: Fill,
                    flow: Down,
                    align: Align{x: 0.5, y: 0.5},
                    spacing: 12

                    no_preview_icon_badge := RoundedView {
                        width: 110, height: 110, align: Align{x: 0.5, y: 0.5}, show_bg: true,
                        draw_bg +: { pixel: fn() {
                            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                            let cx = self.rect_size.x * 0.5
                            let cy = self.rect_size.y * 0.5
                            let disc = 46.0
                            sdf.circle(cx, cy, disc)
                            sdf.fill(mod.widgets.RINX_FIELD)
                            let pw = 38.0
                            let ph = 48.0
                            let px = cx - pw * 0.5
                            let py = cy - ph * 0.5
                            let fold = 13.0
                            // Full rounded page; the fold is a triangle over the top-right corner.
                            sdf.box(px, py, pw, ph, 4.0)
                            sdf.fill(mod.widgets.RINX_SURFACE)
                            sdf.move_to(px + pw - fold, py)
                            sdf.line_to(px + pw, py + fold)
                            sdf.line_to(px + pw - fold, py + fold)
                            sdf.close_path()
                            sdf.fill(mod.widgets.RINX_ACCENT)
                            let lx = px + 7.0
                            let lw = pw - 14.0
                            sdf.box(lx, py + fold + 7.0, lw * 0.6, 3.0, 1.5)
                            sdf.fill(mod.widgets.RINX_ACCENT)
                            sdf.box(lx, py + fold + 16.0, lw, 3.0, 1.5)
                            sdf.fill(mod.widgets.RINX_ACCENT)
                            sdf.box(lx, py + fold + 25.0, lw, 3.0, 1.5)
                            sdf.fill(mod.widgets.RINX_ACCENT)
                            return sdf.result
                        } }
                    }

                    Label {
                        width: Fill, height: Fit,
                        align: Align {x: 0.5}
                        flow: Flow.Right { wrap: true }
                        draw_text +: {
                            text_style: TITLE_TEXT { font_size: (15 * mod.widgets.RINX_TEXT_SCALE) },
                            color: (SMALL_STATE_TEXT_COLOR)
                        }
                        text: #(crate::i18n::tr("No preview available")) i18n_text: "No preview available"
                    }
                }
            }

            border_frame := RoundedView {
                width: Fill, height: Fill,
                show_bg: true,
                draw_bg +: {
                    color: (COLOR_TRANSPARENT)
                    border_radius: 6.0
                    border_size: 1.0,
                    border_color: (COLOR_SECONDARY_DARKER)
                }
            }
        }

        buttons := View {
            width: Fill, height: Fit,
            flow: Right,
            align: Align{x: 1.0, y: 0.5},
            spacing: 10,

            cancel_button := RobrixNeutralIconButton {
                padding: 13
                text: #(crate::i18n::tr("Cancel")) i18n_text: "Cancel"
            }

            upload_button := RobrixPositiveIconButton {
                padding: 13
                draw_icon +: { svg: (ICON_UPLOAD) }
                icon_walk: Walk{width: 16, height: Fit, margin: Inset{right: 4}}
                text: #(crate::i18n::tr("Upload")) i18n_text: "Upload"
            }
        }
    }
}

/// Metadata describing a file to be uploaded.
#[derive(Clone, Debug)]
pub struct FileUploadMetadata {
    /// The local source file. For Android content selections this is a temp
    /// copy, auto-deleted once this metadata and all its clones drop.
    pub source: robius_file_picker::LocalFile,
    /// The optional user-editable caption to send with the attachment.
    pub caption: Option<String>,
    /// The MIME type of the file.
    pub mime_type: String,
    /// A preview of the file's content, generated when the file was selected.
    pub preview: FilePreview,
    /// The file size in bytes.
    pub size: u64,
}

/// A preview of a pending upload's content.
#[derive(Clone, Debug, Default)]
pub enum FilePreview {
    /// No preview could be generated for this file.
    #[default]
    None,
    /// The preview is still being built on a background thread.
    Loading,
    /// A fully decoded image, uploaded to a GPU texture by the UI thread when shown.
    Image(ImageBuffer),
    /// A picture for a new avatar, shown in the crop tool to choose the part kept.
    AvatarCrop(AvatarCropPreview),
    /// A bounded UTF-8 text excerpt for text-like files.
    Text(TextPreview),
}

impl FilePreview {
    /// The preview a new avatar gets: an image goes to the crop tool, and
    /// anything else (which is then uploaded as it is) stays as it was.
    fn for_avatar(self) -> FilePreview {
        match self {
            FilePreview::Image(buffer) => AvatarCropPreview::new(buffer)
                .map_or(FilePreview::None, FilePreview::AvatarCrop),
            other => other,
        }
    }
}

/// A simple file preview wrapper for cheap cloning within makepad actions.
#[derive(Clone, Debug)]
pub struct PreviewPayload(Arc<Mutex<Option<FilePreview>>>);

impl PreviewPayload {
    pub fn new(preview: FilePreview) -> Self {
        Self(Arc::new(Mutex::new(Some(preview))))
    }

    pub fn take(&self) -> Option<FilePreview> {
        self.0.lock().ok().and_then(|mut guard| guard.take())
    }
}

#[derive(Clone, Debug)]
pub struct TextPreview {
    pub content: String,
    pub truncated: bool,
    pub is_code: bool,
}

impl FileUploadMetadata {
    /// The local filesystem path of the file to upload.
    pub fn path(&self) -> &std::path::Path {
        self.source.path()
    }

    /// Returns the file name portion of the local path, or a fallback for invalid paths.
    pub fn file_name(&self) -> String {
        self.path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Unknown file")
            .to_string()
    }
}

/// Metadata for a pending attachment upload.
#[derive(Clone, Debug)]
pub struct AttachmentUpload {
    /// The timeline that was active when the file picker was opened.
    pub timeline_kind: TimelineKind,
    /// The selected file and preview data.
    pub file_data: FileUploadMetadata,
    /// The event being replied to, if any.
    pub in_reply_to: Option<OwnedEventId>,
    /// Whether TSP signing was enabled when the file picker was opened.
    #[cfg(feature = "tsp")]
    pub sign_with_tsp: bool,
}

/// A file that has been picked, but is waiting for the user to confirm the upload.
#[derive(Clone, Debug)]
pub enum PendingUpload {
    /// Send the file as an attachment to a room's timeline.
    Attachment(AttachmentUpload),
    /// Upload the image and set it as our own account's avatar.
    Avatar(FileUploadMetadata),
}

impl PendingUpload {
    fn file_data(&self) -> &FileUploadMetadata {
        match self {
            Self::Attachment(upload) => &upload.file_data,
            Self::Avatar(file_data) => file_data,
        }
    }
}

/// Actions handled by the file upload modal.
#[derive(Clone, Debug, Default)]
#[allow(clippy::large_enum_variant)]
pub enum FileUploadModalAction {
    #[default]
    None,
    /// Show the file upload modal (in its initial loading state).
    Show {
        epoch: u64,
        upload: PendingUpload,
        preview_id: FileUploadAttemptId,
    },
    /// The preview has been generated in the background and is ready to be shown.
    PreviewReady {
        epoch: u64,
        preview_id: FileUploadAttemptId,
        preview: PreviewPayload,
    },
    Hide,
}

/// A modal for previewing and confirming file uploads.
#[derive(Script, Widget)]
pub struct FileUploadModal {
    #[source] source: ScriptObjectRef,
    #[deref] view: View,

    #[rust] upload: Option<PendingUpload>,

    /// The ID of the preview that is being generated by a bg thread.
    #[rust] preview_id: Option<FileUploadAttemptId>,

    /// Whether the shown preview is a text excerpt, which the file info line mentions.
    #[rust] is_text_preview: bool,
    /// The preview page being shown, so a reapply can restore it.
    #[rust] preview_page: LiveId,
    /// Whether the preview was truncated, also so a reapply can restore it.
    #[rust] preview_truncated: bool,
}

impl ScriptHook for FileUploadModal {
    fn on_after_apply(&mut self, vm: &mut ScriptVm, apply: &Apply, _scope: &mut Scope, _value: ScriptValue) {
        // A reapply (e.g., rotation on mobile) resets the splash DSL defaults,
        // so re-populate whatever upload preview content we were showing.
        if apply.is_script_reapply() {
            self.populate(vm.cx_mut());
        }
    }
}

impl Widget for FileUploadModal {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if let Event::Actions(actions) = event {
            if actions.iter().any(|a| matches!(a.downcast_ref(), Some(crate::logout::logout_confirm_modal::LogoutAction::ClearAppState { .. }))) { self.reset(cx); }
            if self.button(cx, ids!(cancel_button)).clicked(actions)
                || self.button(cx, ids!(close_button)).clicked(actions)
            {
                self.reset(cx);
                Cx::post_action(FileUploadModalAction::Hide);
            } else if actions.iter().any(|a| matches!(a.downcast_ref(), Some(ModalAction::Dismissed))) {
                self.reset(cx);
            }

            self.handle_avatar_zoom(cx, actions);

            // Handle upload button being clicked or Enter being pressed in the caption input.
            let caption_input = self.text_input(cx, ids!(caption_input));
            let returned = self.view(cx, ids!(caption_view)).visible()
                && caption_input.returned(actions).is_some();
            if self.button(cx, ids!(upload_button)).clicked(actions) || returned {
                let caption = match caption_input.text().trim() {
                    "" => None,
                    caption => Some(caption.to_string()),
                };
                if let Some(upload) = self.upload.take() {
                    // The preview is only needed by this modal, not the bg matrix task.
                    match upload {
                        PendingUpload::Attachment(mut attachment) => {
                            attachment.file_data.caption = caption;
                            attachment.file_data.preview = FilePreview::None;
                            submit_attachment_upload(attachment);
                        }
                        PendingUpload::Avatar(mut file_data) => {
                            file_data.preview = FilePreview::None;
                            match self.avatar_crop(cx) {
                                Some(crop) => submit_cropped_avatar_upload(cx, file_data, crop),
                                None => submit_avatar_upload(cx, file_data),
                            }
                        }
                    }
                    self.reset(cx);
                    Cx::post_action(FileUploadModalAction::Hide);
                }
            }
        }

        self.view.handle_event(cx, event, scope);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }
}

/// Submits a confirmed attachment upload request to the Matrix worker.
pub fn submit_attachment_upload(upload: AttachmentUpload) {
    #[cfg(feature = "tsp")]
    if upload.sign_with_tsp {
        enqueue_popup_notification(
            "TSP-signed attachment uploads are not supported yet. Disable TSP signing to upload files.",
            PopupKind::Error,
            None,
        );
        return;
    }

    let upload_id = next_file_upload_attempt_id();
    submit_async_request(MatrixRequest::SendAttachment {
        upload_id,
        upload,
    });
}

/// Submits a confirmed avatar upload request to the Matrix worker.
fn submit_avatar_upload(cx: &mut Cx, file_data: FileUploadMetadata) {
    submit_async_request(MatrixRequest::UploadAvatar { file_data });
    avatar_upload_started(cx);
}

/// Cuts the chosen square out of the picture on a thread of its own, then
/// submits the cropped avatar like [`submit_avatar_upload()`] does.
///
/// The settings screen shows the upload as started right away. A picture that
/// can't be cropped ends it there, with the reason, as a failed upload does.
fn submit_cropped_avatar_upload(cx: &mut Cx, file_data: FileUploadMetadata, crop: AvatarCrop) {
    let epoch = crate::account_session::epoch();
    avatar_upload_started(cx);
    // Started from the UI thread, so that under the JIT runner the thread
    // still reaches the app's statics and can post actions.
    let spawned = std::thread::Builder::new()
        .name("avatar-crop".into())
        .spawn(move || {
            let result = prepare_avatar_upload(file_data, crop);
            if epoch != crate::account_session::epoch() { return; }
            match result {
                Ok(file_data) => submit_async_request(MatrixRequest::UploadAvatar { file_data }),
                Err(message) => Cx::post_action(AccountDataAction::AvatarChangeFailed(message)),
            }
        });
    if let Err(e) = spawned {
        makepad_widgets::error!("Failed to start cropping the new avatar: {e}");
        cx.action(AccountDataAction::AvatarChangeFailed(crate::i18n::format(
            "Couldn't save the cropped avatar: {error}",
            &[("error", e.to_string())],
        )));
    }
}

fn avatar_upload_started(cx: &mut Cx) {
    cx.action(AccountSettingsAction::AvatarUploadStarted);
    enqueue_popup_notification(
        "Uploading your new avatar...",
        PopupKind::Info,
        Some(5.0),
    );
}

/// Generates the file info string, like `"name • size • type"`.
fn file_info_text(file_data: &FileUploadMetadata, is_text_preview: bool) -> String {
    format!("{}  •  {}  •  {}",
        file_data.file_name(),
        format_decimal_file_size(file_data.size),
        crate::utils::file_type_label(&file_data.mime_type, is_text_preview),
    )
}

impl FileUploadModal {
    /// Shows the modal content with the loading spinner at first.
    ///
    /// The real preview will be shown later once it has been generated
    /// and delivered from the background thread.
    fn set_upload(&mut self, cx: &mut Cx, upload: PendingUpload, preview_id: FileUploadAttemptId) {
        self.upload = Some(upload);
        self.preview_id = Some(preview_id);
        self.is_text_preview = false;
        // Free a picture still held from an earlier avatar, which this upload may not replace.
        self.avatar_crop_view(cx, ids!(avatar_crop_view)).clear(cx);
        self.show_preview(cx, FilePreview::Loading);
        self.populate(cx);
        // We write the caption once here to avoid overwriting a user's changed caption in `populate()`.
        let caption = self.upload.as_ref()
            .and_then(|u| u.file_data().caption.clone())
            .unwrap_or_default();
        self.text_input(cx, ids!(caption_input)).set_text(cx, &caption);

        self.button(cx, ids!(cancel_button)).reset_hover(cx);
        self.button(cx, ids!(upload_button)).reset_hover(cx);
        self.button(cx, ids!(close_button)).reset_hover(cx);
        self.redraw(cx);
    }

    /// Populates the modal content based on the pending upload: what it's for, the file's info, etc.
    fn populate(&mut self, cx: &mut Cx) {
        let Some(upload) = self.upload.as_ref() else { return };
        let is_avatar = matches!(upload, PendingUpload::Avatar(_));
        let file_data = upload.file_data();
        let info_text = file_info_text(file_data, self.is_text_preview);
        let size = file_data.size;

        let (title, upload_button_text) = if is_avatar {
            (crate::i18n::tr("Upload Avatar"), crate::i18n::tr("Set Avatar"))
        } else {
            (crate::i18n::tr("Upload File"), crate::i18n::tr("Upload"))
        };
        self.label(cx, ids!(title)).set_text(cx, title);
        self.button(cx, ids!(upload_button)).set_text(cx, upload_button_text);
        // Avatars don't have captions, so hide it.
        self.view(cx, ids!(caption_view)).set_visible(cx, !is_avatar);
        self.label(cx, ids!(file_info_label)).set_text(cx, &info_text);
        // A new avatar is uploaded as it was picked only when it can't be cropped;
        // a cropped one is a few hundred kilobytes at most, whatever the picture's size.
        let is_uploaded_as_picked = !is_avatar || self.preview_page == id!(no_preview_page);
        self.label(cx, ids!(large_attachment_warning_label))
            .set_visible(cx, is_uploaded_as_picked && size > LARGE_ATTACHMENT_WARNING_THRESHOLD_BYTES);
        self.label(cx, ids!(empty_attachment_warning_label))
            .set_visible(cx, size == 0);
        self.page_flip(cx, ids!(preview_flip)).set_active_page(cx, self.preview_page);
        self.resize_preview(cx);
        // The crop tool keeps its picture through a reapply; its slider should match it.
        if let Some(frame) = self.avatar_crop_view(cx, ids!(avatar_crop_view)).frame() {
            self.slider(cx, ids!(avatar_zoom_slider)).set_value(cx, frame.zoom_fraction());
        }
        let truncated = self.preview_truncated;
        self.label(cx, ids!(code_truncated_label))
            .set_visible(cx, truncated && self.preview_page == id!(code_text_page));
        self.label(cx, ids!(plain_truncated_label))
            .set_visible(cx, truncated && self.preview_page == id!(plain_text_page));
    }

    /// Displays the generated filed preview.
    fn set_preview(&mut self, cx: &mut Cx, preview_id: FileUploadAttemptId, preview: FilePreview) {
        if self.preview_id != Some(preview_id) {
            return;
        }
        self.is_text_preview = matches!(preview, FilePreview::Text(_));
        self.show_preview(cx, preview);
        // The file info and the warnings depend on the preview shown.
        self.populate(cx);
        self.redraw(cx);
    }

    fn show_preview(&mut self, cx: &mut Cx, preview: FilePreview) {
        self.preview_truncated = false;
        self.preview_page = match preview {
            FilePreview::Loading => id!(loading_page),
            FilePreview::Image(buffer) => {
                let texture = buffer.into_new_texture(cx);
                self.image(cx, ids!(image_preview)).set_texture(cx, Some(texture));
                id!(image_page)
            }
            FilePreview::AvatarCrop(preview) => {
                let (width, height) = preview.source_size();
                let texture = preview.into_texture(cx);
                self.avatar_crop_view(cx, ids!(avatar_crop_view)).set_image(cx, texture, width, height);
                self.slider(cx, ids!(avatar_zoom_slider)).set_value(cx, 0.0);
                id!(avatar_crop_page)
            }
            FilePreview::Text(tp) if tp.is_code => {
                self.code_view(cx, ids!(code_preview)).set_text(cx, &tp.content);
                self.label(cx, ids!(code_truncated_label)).set_visible(cx, tp.truncated);
                self.preview_truncated = tp.truncated;
                id!(code_text_page)
            }
            FilePreview::Text(tp) => {
                self.code_view(cx, ids!(plain_preview)).set_text(cx, &tp.content);
                self.label(cx, ids!(plain_truncated_label)).set_visible(cx, tp.truncated);
                self.preview_truncated = tp.truncated;
                id!(plain_text_page)
            }
            FilePreview::None => id!(no_preview_page),
        };
        self.page_flip(cx, ids!(preview_flip)).set_active_page(cx, self.preview_page);
        self.resize_preview(cx);
    }

    fn resize_preview(&self, cx: &mut Cx) {
        let height = if self.preview_page == id!(avatar_crop_page) {
            // The 256-point crop square, the zoom row and the hint under it, and the page's padding.
            360.0
        } else if [id!(image_page), id!(code_text_page), id!(plain_text_page)].contains(&self.preview_page) {
            280.0
        } else {
            160.0
        };
        let mut preview = self.view(cx, ids!(preview_block));
        script_apply_eval!(cx, preview, { height: #(height) });
    }

    /// Keeps the crop tool's zoom and its slider together, whichever of them moved.
    fn handle_avatar_zoom(&mut self, cx: &mut Cx, actions: &Actions) {
        let crop_view = self.avatar_crop_view(cx, ids!(avatar_crop_view));
        let slider = self.slider(cx, ids!(avatar_zoom_slider));
        if let Some(fraction) = slider.slided(actions) {
            crop_view.set_zoom_fraction(cx, fraction);
        }
        if let Some(fraction) = crop_view.zoomed(actions) {
            slider.set_value(cx, fraction);
        }
        let factor = if self.button(cx, ids!(avatar_zoom_out_button)).clicked(actions) {
            Some(1.0 / ZOOM_BUTTON_STEP)
        } else if self.button(cx, ids!(avatar_zoom_in_button)).clicked(actions) {
            Some(ZOOM_BUTTON_STEP)
        } else {
            None
        };
        if let Some(fraction) = factor.and_then(|factor| crop_view.zoom_by(cx, factor)) {
            slider.set_value(cx, fraction);
        }
    }

    /// How to crop the new avatar's picture, or `None` to upload it as it was picked.
    ///
    /// That's the square chosen in the crop tool, or the tool's starting square for
    /// a picture confirmed before its preview was ready. A picture with no preview
    /// (one that can't be decoded) is uploaded as it is.
    fn avatar_crop(&self, cx: &mut Cx) -> Option<AvatarCrop> {
        match self.preview_page {
            page if page == id!(avatar_crop_page) => Some(
                self.avatar_crop_view(cx, ids!(avatar_crop_view))
                    .crop_rect()
                    .map_or(AvatarCrop::Centered, AvatarCrop::Chosen),
            ),
            page if page == id!(loading_page) => Some(AvatarCrop::Centered),
            _ => None,
        }
    }

    /// Clears state and frees every preview resource (texture, text, source file).
    fn reset(&mut self, cx: &mut Cx) {
        self.upload = None;
        self.preview_id = None;
        self.is_text_preview = false;
        self.preview_truncated = false;
        self.image(cx, ids!(image_preview)).set_texture(cx, None);
        self.avatar_crop_view(cx, ids!(avatar_crop_view)).clear(cx);
        self.slider(cx, ids!(avatar_zoom_slider)).set_value(cx, 0.0);
        self.code_view(cx, ids!(code_preview)).set_text(cx, "");
        self.code_view(cx, ids!(plain_preview)).set_text(cx, "");
        // Back to the loading page so a reopen can't flash stale content.
        self.preview_page = id!(loading_page);
        self.page_flip(cx, ids!(preview_flip)).set_active_page(cx, self.preview_page);
    }
}

#[cfg(test)]
mod tests;

impl FileUploadModalRef {
    pub fn handle_file_previewer_action(&self, cx: &mut Cx, outer_modal: ModalRef, action: &FileUploadModalAction) {
        match action {
            FileUploadModalAction::Show { epoch, upload, preview_id } => {
                if *epoch != crate::account_session::epoch() { return; }
                if let Some(mut inner) = self.borrow_mut() {
                    inner.set_upload(cx, upload.clone(), *preview_id);
                }
                outer_modal.open(cx);
            }
            FileUploadModalAction::PreviewReady { epoch, preview_id, preview } => {
                if *epoch != crate::account_session::epoch() { return; }
                // Take from the payload so the decoded image isn't cloned.
                if let Some(preview) = preview.take() {
                    if let Some(mut inner) = self.borrow_mut() {
                        inner.set_preview(cx, *preview_id, preview);
                    }
                }
            }
            FileUploadModalAction::Hide => outer_modal.close(cx),
            FileUploadModalAction::None => {}
        }
    }
}


fn next_file_preview_id() -> FileUploadAttemptId {
    static NEXT_FILE_PREVIEW_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_FILE_PREVIEW_ID.fetch_add(1, Ordering::Relaxed)
}

/// Shows the upload modal for the file that the user just picked, if any.
///
/// The `into_upload` callback closure converts the picked file into a specific
/// pending upload, e.g., an avatar or file upload, and can also just reject
/// a picked file that isn't suitable for that purpose.
///
/// Note: do not run this on the main UI thread, as it may do expensive operations
///       like reading files, scanning file data for strings, and decoding images.
pub fn handle_picked_file(
    epoch: u64,
    picked_file_result: robius_file_picker::Result<Option<robius_file_picker::PickedFile>>,
    into_upload: impl FnOnce(FileUploadMetadata) -> Result<PendingUpload, String>,
) {
    if epoch != crate::account_session::epoch() { return; }
    let picked = match picked_file_result {
        Ok(Some(picked)) => picked,
        // The user dismissed the picker, so there's nothing to do.
        Ok(None) => return,
        Err(err) => {
            enqueue_popup_notification(format!("Error selecting a file: {err}"), PopupKind::Error, None);
            return;
        }
    };
    let local_file = picked
        .into_local_file()
        .map_err(|e| format!("Failed to read selected file: {e}"));
    show_local_file(epoch, local_file, into_upload);
}

/// Shows the upload modal for an image that the user pasted from the clipboard.
///
/// The image is written to a temporary PNG file, which is then handled exactly
/// like a picked file: the user confirms (or cancels) the upload in the modal,
/// and the temporary file is deleted once nothing refers to it anymore.
///
/// Note: do not run this on the main UI thread, for the same reasons as
///       [`handle_picked_file()`].
pub fn handle_pasted_image(
    epoch: u64,
    image: makepad_widgets::makepad_platform::clipboard_read::ClipboardImage,
    into_upload: impl FnOnce(FileUploadMetadata) -> Result<PendingUpload, String>,
) {
    if epoch != crate::account_session::epoch() { return; }
    let name = format!("pasted-image-{}.png", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    show_local_file(epoch, pasted_image_file(&name, &image), into_upload);
}

/// Writes a clipboard image to a temporary PNG file named `name`.
fn pasted_image_file(
    name: &str,
    image: &makepad_widgets::makepad_platform::clipboard_read::ClipboardImage,
) -> Result<robius_file_picker::LocalFile, String> {
    use makepad_widgets::makepad_platform::clipboard_read::ClipboardImage;
    let encoded;
    let png: &[u8] = match image {
        ClipboardImage::Png(png) => png,
        ClipboardImage::Rgba { width, height, rgba } => {
            let pixels = ::image::RgbaImage::from_raw(*width, *height, rgba.to_vec())
                .ok_or("The pasted image has an unexpected size.")?;
            let mut out = std::io::Cursor::new(Vec::new());
            pixels
                .write_to(&mut out, ::image::ImageFormat::Png)
                .map_err(|e| format!("Failed to encode the pasted image: {e}"))?;
            encoded = out.into_inner();
            &encoded
        }
    };
    if png.is_empty() {
        return Err("The pasted image is empty.".into());
    }
    robius_file_picker::LocalFile::from_bytes(name, Some("image/png"), png)
        .map_err(|e| format!("Failed to save the pasted image: {e}"))
}

/// Shows the upload modal for a local file, or a popup with the reason it can't be shown.
fn show_local_file(
    epoch: u64,
    local_file: Result<robius_file_picker::LocalFile, String>,
    into_upload: impl FnOnce(FileUploadMetadata) -> Result<PendingUpload, String>,
) {
    let upload_and_preview = local_file
        .and_then(load_file_metadata)
        .and_then(|(file_data, preview_source)| {
            into_upload(file_data).map(|upload| (upload, preview_source))
        });
    let (upload, preview_source) = match upload_and_preview {
        Ok(pair) => pair,
        Err(e) => {
            enqueue_popup_notification(e, PopupKind::Error, None);
            return;
        }
    };

    // Show the preview modal instantly, and then re-use this bg thread
    // to read the file and generate the preview.
    let preview_id = next_file_preview_id();
    let is_avatar = matches!(upload, PendingUpload::Avatar(_));
    if epoch != crate::account_session::epoch() { return; }
    Cx::post_action(FileUploadModalAction::Show { epoch, upload, preview_id });
    let preview = preview_source.build();
    // A new avatar's picture goes to the crop tool instead.
    let preview = if is_avatar { preview.for_avatar() } else { preview };
    if epoch != crate::account_session::epoch() { return; }
    Cx::post_action(FileUploadModalAction::PreviewReady {
        epoch,
        preview_id,
        preview: PreviewPayload::new(preview),
    });
}

pub fn handle_picker_launch_errors(result: robius_file_picker::Result<()>) {
    match result {
        Ok(()) => {}
        Err(robius_file_picker::Error::AlreadyOpen) => {
            enqueue_popup_notification(
                "A file picker is already open.",
                PopupKind::Error,
                Some(4.0),
            );
        }
        Err(err) => {
            makepad_widgets::error!("Failed to launch file picker: {err}");
            enqueue_popup_notification(
                format!("Failed to open file picker: {err}"),
                PopupKind::Error,
                None,
            );
        }
    }
}

/// Inspects the given picked file and returns upload-related metadata for it.
fn load_file_metadata(
    source: robius_file_picker::LocalFile,
) -> Result<(FileUploadMetadata, PreviewSource), String> {
    let path = source.path();
    let metadata = std::fs::metadata(path).map_err(
        |e| format!("Unable to access file: {e}")
    )?;
    if !metadata.is_file() {
        return Err("Cannot upload directories or special files".to_string());
    }
    let file_size = metadata.len();
    // We can trust a platform-provided MIME type, but not one that we guessed.
    let (mime_type, is_mime_guaranteed) = match source
        .mime_type()
        .filter(|m| !m.is_empty() && *m != "application/octet-stream")
    {
        Some(m) => (m.to_owned(), true),
        None => (mime_guess::from_path(path).first_or_octet_stream().to_string(), false),
    };

    let preview_source = PreviewSource {
        // Keep the source `LocalFile` object alive throughout the preview creation.
        source: source.clone(),
        mime_type: mime_type.clone(),
        file_size,
        is_mime_guaranteed,
    };

    let file_data = FileUploadMetadata {
        source,
        caption: None,
        mime_type,
        preview: FilePreview::Loading,
        size: file_size,
    };
    Ok((file_data, preview_source))
}

/// Info needed to create a preview of a file.
pub struct PreviewSource {
    source: robius_file_picker::LocalFile,
    mime_type: String,
    file_size: u64,
    is_mime_guaranteed: bool,
}

impl PreviewSource {
    /// Creates a preview of this file by reading it, figuring out what kind of file it is,
    /// and generating a text, code, image, or other preview.
    ///
    /// Note: do not run this on the main UI thread, as it may do expensive operations
    ///       like reading files, scanning file data for strings, and decoding images.
    pub fn build(self) -> FilePreview {
        let path = self.source.path();
        if crate::image_utils::is_displayable_image(&self.mime_type) {
            match std::fs::read(path) {
                Ok(data) => match decode_image_from_data(&data) {
                    Ok(buffer) => return FilePreview::Image(buffer),
                    Err(e) => {
                        makepad_widgets::warning!("Unable to decode image preview for {path:?}: {e:?}");
                        return FilePreview::None;
                    }
                },
                Err(e) => {
                    makepad_widgets::warning!("Unable to read image preview for {path:?}: {e}");
                    return FilePreview::None;
                }
            }
        }
        match read_text_preview(path, &self.mime_type, self.file_size, self.is_mime_guaranteed) {
            Some(text_preview) => FilePreview::Text(text_preview),
            None => FilePreview::None,
        }
    }
}

/// Reads a subset of the text file (max 128KB) and returns it as a string.
///
/// Returns `None` for non-text files, or upon any other error.
fn read_text_preview(
    path: &std::path::Path,
    mime_type: &str,
    file_size: u64,
    is_mime_guaranteed: bool,
) -> Option<TextPreview> {
    if !crate::utils::mimetype_might_be_text(mime_type, is_mime_guaranteed) {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    file.by_ref().take(TEXT_PREVIEW_MAX_BYTES).read_to_end(&mut buf).ok()?;
    let truncated = file_size > buf.len() as u64;
    let content = bytes_to_string_excerpt(&buf, truncated)?;
    if content.trim().is_empty() {
        return None;
    }
    Some(TextPreview { content, truncated, is_code: crate::utils::is_code_file(path) })
}

fn bytes_to_string_excerpt(bytes: &[u8], was_capped: bool) -> Option<String> {
    // binary files often have null bytes, and we don't want to treat those as text
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => Some(s.to_string()),
        Err(e) if was_capped && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).ok().map(ToString::to_string)
        }
        Err(_) => None,
    }
}
