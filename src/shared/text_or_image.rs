//! A `TextOrImage` view displays either a text label or an image.
//!
//! This is useful to display a loading message while waiting for an image to be fetched,
//! or to display an error message if the image fails to load, etc.

use makepad_widgets::{image_cache::ImageCacheImpl, *};
use matrix_sdk::ruma::events::room::MediaSource;
script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.TextOrImage = #(TextOrImage::register_widget(vm)) {

        width: Fit, height: Fit,
        flow: Overlay,

        text_view := SolidView {
            visible: true,
            width: Fit{max: FitBound.Abs(320.0)}, height: Fit,
            padding: 8,
            show_bg: true,
            draw_bg.color: mod.widgets.RINX_FIELD

            label := Label {
                width: Fit{max: FitBound.Abs(304.0)}, height: Fit,
                flow: Flow.Right{wrap: true},
                draw_text +: {
                    text_style: MESSAGE_TEXT_STYLE { }
                    color: (MESSAGE_TEXT_COLOR),
                }
            }
        }
        card_view := RoundedView {
            visible: false,
            width: 248, height: 64,
            flow: Overlay,
            cursor: MouseCursor.Hand,
            clip_x: true, clip_y: true,
            show_bg: true,
            draw_bg +: {
                color: (RBX_BG_SURFACE),
                border_radius: 8.0,
                border_size: 1.0,
                border_color: (RBX_STROKE_SOFT),
            }

            blurhash_bg := Image {
                visible: false,
                width: Fill, height: Fill,
                fit: ImageFit.CropToFill,
                draw_bg +: {
                    opacity: 0.28,
                    border_radius: 8.0,
                }
            }

            card_row := View {
                width: Fill, height: Fill,
                flow: Right,
                align: Align{y: 0.5},
                padding: Inset{left: 10, right: 12, top: 8, bottom: 8},
                spacing: 10,

                icon_box := RoundedView {
                    width: 36, height: 36,
                    align: Align{x: 0.5, y: 0.5},
                    show_bg: true,
                    draw_bg +: {
                        color: (RBX_BG_HOVER),
                        border_radius: 6.0,
                    }

                    card_icon := Icon {
                        icon_walk: Walk{width: 18, height: 18},
                        draw_icon +: {
                            svg: crate_resource("self://resources/icons/add_photo.svg"),
                            color: (RBX_ACCENT),
                        }
                    }

                    card_spinner := LoadingSpinner {
                        visible: false,
                        width: 18, height: 18,
                        draw_bg.color: (RBX_ACCENT),
                    }
                }

                card_labels := View {
                    width: Fill, height: Fit,
                    flow: Down,
                    spacing: 2,

                    card_title := Label {
                        width: Fill, height: Fit,
                        max_lines: 1,
                        text_overflow: Ellipsis,
                        draw_text +: {
                            color: (MESSAGE_TEXT_COLOR),
                            text_style: USERNAME_TEXT_STYLE { font_size: (11.5 * mod.widgets.RINX_TEXT_SCALE) },
                        }
                    }

                    card_subtitle := Label {
                        width: Fill, height: Fit,
                        max_lines: 1,
                        text_overflow: Ellipsis,
                        draw_text +: {
                            color: mod.widgets.RINX_MUTED,
                            text_style: REGULAR_TEXT { font_size: (10.0 * mod.widgets.RINX_TEXT_SCALE) },
                        }
                    }
                }
            }
        }
        image_view := View {
            visible: false,
            cursor: MouseCursor.Default,
            width: Fit, height: Fit,
            image := Image {
                width: Fill{max: 168.0}, height: Fit{max: FitBound.Abs(112.0)},
                fit: ImageFit.Smallest,
                downscale_to_drawn_size: true,
                draw_bg +: {
                    border_radius: 6.0,
                    border_size: 1.0,
                    border_color: (RBX_STROKE_SOFT),
                }
            }
        }
    }
}


/// A view that holds an image or text content, and can switch between the two.
///
/// This is useful for displaying alternate text when an image is not (yet) available
/// or fails to load. It can also be used to display a loading message while an image
/// is being fetched.
#[derive(Script, Widget, ScriptHook)]
pub struct TextOrImage {
    #[deref] view: View,
    #[rust] status: TextOrImageStatus,
    // #[rust(TextOrImageStatus::Text)] status: TextOrImageStatus,
    #[rust] size_in_pixels: (usize, usize),
}

impl Widget for TextOrImage {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        match &self.status {
            TextOrImageStatus::Image(mxc_uri) => {
                let image_area = self.view.image(cx, ids!(image_view.image)).area();
                match event.hits(cx, image_area) {
                    Hit::FingerDown(_) => {
                        cx.set_key_focus(image_area);
                    }
                    Hit::FingerUp(fe) if fe.is_over && fe.is_primary_hit() && fe.was_tap() => {
                        cx.widget_action(
                            self.widget_uid(),
                            TextOrImageAction::Clicked(mxc_uri.clone()),
                        );
                        cx.set_cursor(MouseCursor::Default);
                    }
                    Hit::FingerHoverIn(_) => {
                        cx.set_cursor(MouseCursor::Hand);
                    }
                    Hit::FingerHoverOut(_) => {
                        cx.set_cursor(MouseCursor::Default);
                    }
                    _ => {}
                }
            }
            TextOrImageStatus::Card { source, is_loading: false } => {
                let card_area = self.view.view(cx, ids!(card_view)).area();
                match event.hits(cx, card_area) {
                    Hit::FingerUp(fe) if fe.is_over && fe.is_primary_hit() && fe.was_tap() => {
                        cx.widget_action(
                            self.widget_uid(),
                            TextOrImageAction::LoadRequested(source.clone()),
                        );
                        cx.set_cursor(MouseCursor::Default);
                    }
                    Hit::FingerHoverIn(_) => {
                        cx.set_cursor(MouseCursor::Hand);
                    }
                    Hit::FingerHoverOut(_) => {
                        cx.set_cursor(MouseCursor::Default);
                    }
                    _ => {}
                }
            }
            TextOrImageStatus::Text | TextOrImageStatus::Card { is_loading: true, .. } => {}
        }
        self.view.handle_event(cx, event, scope);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }
}

impl TextOrImage {
    /// Sets the text content, which will be displayed on future draw operations.
    ///
    /// ## Arguments
    /// * `text`: the text that will be displayed in this `TextOrImage`, e.g.,
    ///   a message like "Loading..." or an error message.
    pub fn show_text<T: AsRef<str>>(&mut self, cx: &mut Cx, text: T) {
        crate::memory_budget::release_image(cx, &self.view.image(cx, ids!(image_view.image)));
        crate::memory_budget::release_image(cx, &self.view.image(cx, ids!(card_view.blurhash_bg)));
        self.view(cx, ids!(image_view)).set_visible(cx, false);
        self.view(cx, ids!(card_view)).set_visible(cx, false);
        self.view(cx, ids!(text_view)).set_visible(cx, true);
        self.view.label(cx, ids!(text_view.label)).set_text(cx, text.as_ref());
        self.status = TextOrImageStatus::Text;
    }

    /// Shows a compact clickable card for an undownloaded or loading image.
    pub fn show_undownloaded_card<F>(
        &mut self,
        cx: &mut Cx,
        source: MediaSource,
        filename: &str,
        size: Option<u64>,
        is_loading: bool,
        blurhash_setter: Option<F>,
    ) where
        F: FnOnce(&mut Cx, ImageRef) -> bool,
    {
        crate::memory_budget::release_image(cx, &self.view.image(cx, ids!(image_view.image)));
        self.view(cx, ids!(text_view)).set_visible(cx, false);
        self.view(cx, ids!(image_view)).set_visible(cx, false);
        self.view(cx, ids!(card_view)).set_visible(cx, true);

        let title = if filename.trim().is_empty() {
            crate::i18n::tr("Image")
        } else {
            filename
        };
        let subtitle = if is_loading {
            crate::i18n::tr("Loading image…").to_string()
        } else if let Some(sz) = size.filter(|s| *s > 0) {
            crate::i18n::format(
                "{size} • Click to load image",
                &[("size", crate::utils::format_decimal_file_size(sz))],
            )
        } else {
            crate::i18n::tr("Click to load image").to_string()
        };
        self.view
            .label(cx, ids!(card_view.card_row.card_labels.card_title))
            .set_text(cx, title);
        self.view
            .label(cx, ids!(card_view.card_row.card_labels.card_subtitle))
            .set_text(cx, &subtitle);
        self.view
            .widget(cx, ids!(card_view.card_row.icon_box.card_icon))
            .set_visible(cx, !is_loading);
        self.view
            .widget(cx, ids!(card_view.card_row.icon_box.card_spinner))
            .set_visible(cx, is_loading);

        let blurhash_img = self.view.image(cx, ids!(card_view.blurhash_bg));
        let has_blurhash = blurhash_setter.is_some_and(|f| f(cx, blurhash_img.clone()));
        if !has_blurhash {
            crate::memory_budget::release_image(cx, &blurhash_img);
        }
        blurhash_img.set_visible(cx, has_blurhash);

        self.status = TextOrImageStatus::Card { source, is_loading };
    }

    /// Sets the image content, which will be displayed on future draw operations.
    ///
    /// ## Arguments
    /// * `image_set_function`: this function will be called with an [ImageRef] argument,
    ///   which refers to the image that will be displayed within this `TextOrImage`.
    ///   This allows the caller to set the image contents in any way they want.
    ///   * If successful, the `image_set_function` should return the size of the image
    ///     in pixels as a tuple, `(width, height)`.
    ///   * If `image_set_function` returns an error, no change is made to this `TextOrImage`.
    pub fn show_image<F, E>(&mut self, cx: &mut Cx, source_url: Option<MediaSource>, image_set_function: F) -> Result<(), E>
        where F: FnOnce(&mut Cx, ImageRef) -> Result<(usize, usize), E>
    {
        let image_ref = self.view.image(cx, ids!(image_view.image));
        match image_set_function(cx, image_ref) {
            Ok(size_in_pixels) => {
                crate::memory_budget::release_image(cx, &self.view.image(cx, ids!(card_view.blurhash_bg)));
                self.status = TextOrImageStatus::Image(source_url);
                self.size_in_pixels = size_in_pixels;
                self.view(cx, ids!(image_view)).set_visible(cx, true);
                self.view(cx, ids!(card_view)).set_visible(cx, false);
                self.view(cx, ids!(text_view)).set_visible(cx, false);
                Ok(())
            }
            Err(e) => {
                self.show_text(cx, "Failed to display image.");
                Err(e)
            }
        }
    }

    /// Returns whether this `TextOrImage` is currently displaying an image or text.
    pub fn status(&self) -> TextOrImageStatus {
        self.status.clone()
    }

    /// Hides all content, leaving this widget blank.
    ///
    /// Note that a newly-created `TextOrImage` shows its (empty) text view, so call
    /// this to blank it out, or to drop a previous image when reusing the widget.
    pub fn clear(&mut self, cx: &mut Cx) {
        crate::memory_budget::release_image(cx, &self.view.image(cx, ids!(image_view.image)));
        crate::memory_budget::release_image(cx, &self.view.image(cx, ids!(card_view.blurhash_bg)));
        self.view(cx, ids!(text_view)).set_visible(cx, false);
        self.view(cx, ids!(card_view)).set_visible(cx, false);
        self.view(cx, ids!(image_view)).set_visible(cx, false);
        self.status = TextOrImageStatus::Text;
    }
}

impl TextOrImageRef {
    /// See [TextOrImage::show_text()].
    pub fn show_text<T: AsRef<str>>(&self, cx: &mut Cx, text: T) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.show_text(cx, text);
        }
    }

    /// See [TextOrImage::show_undownloaded_card()].
    pub fn show_undownloaded_card<F>(
        &self,
        cx: &mut Cx,
        source: MediaSource,
        filename: &str,
        size: Option<u64>,
        is_loading: bool,
        blurhash_setter: Option<F>,
    ) where
        F: FnOnce(&mut Cx, ImageRef) -> bool,
    {
        if let Some(mut inner) = self.borrow_mut() {
            inner.show_undownloaded_card(cx, source, filename, size, is_loading, blurhash_setter);
        }
    }

    /// See [TextOrImage::show_image()].
    pub fn show_image<F, E>(&self, cx: &mut Cx, source_url: Option<MediaSource>, image_set_function: F) -> Result<(), E>
        where F: FnOnce(&mut Cx, ImageRef) -> Result<(usize, usize), E>
    {
        if let Some(mut inner) = self.borrow_mut() {
            inner.show_image(cx, source_url, image_set_function)
        } else {
            Ok(())
        }
    }

    /// See [TextOrImage::status()].
    pub fn status(&self) -> TextOrImageStatus {
        if let Some(inner) = self.borrow() {
            inner.status()
        } else {
            TextOrImageStatus::Text
        }
    }

    /// See [TextOrImage::clear()].
    pub fn clear(&self, cx: &mut Cx) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.clear(cx);
        }
    }

    /// Returns the current image texture if the `TextOrImage` is currently displaying an image.
    ///
    /// If the `TextOrImage` is not displaying an image, this function returns `None`.
    ///
    /// Note that this function will return `None` if the `TextOrImage` widget is not yet laid out.
    pub fn get_texture(&self, cx: &mut Cx) -> Option<Texture> {
        self.borrow().and_then(|inner| {
            inner
                .view
                .image(cx, ids!(image_view.image))
                .borrow()
                .and_then(|image_inner| image_inner.get_texture(0).clone())
        })
    }
}

/// Whether a `TextOrImage` instance is currently displaying text, a card, or an image.
#[derive(Debug, Default, Clone)]
pub enum TextOrImageStatus {
    #[default]
    Text,
    /// Compact clickable card for an undownloaded or loading image.
    Card {
        source: MediaSource,
        is_loading: bool,
    },
    /// Image source URL stored in this variant to be used
    Image(Option<MediaSource>),
}
impl TextOrImageStatus {
    pub fn is_text(&self) -> bool {
        matches!(self, TextOrImageStatus::Text)
    }

    pub fn is_card(&self) -> bool {
        matches!(self, TextOrImageStatus::Card { .. })
    }

    pub fn is_image(&self) -> bool {
        matches!(self, TextOrImageStatus::Image(_))
    }
}

/// Actions emitted by the `TextOrImage` based on user interaction with it.
#[derive(Debug, Clone, Default)]
pub enum TextOrImageAction {
    /// The user has clicked the `TextOrImage`, with source URL stored in this variant.
    Clicked(Option<MediaSource>),
    /// The user clicked an undownloaded image card to load the image in-place.
    LoadRequested(MediaSource),
    #[default]
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_or_image_instantiates_without_script_errors() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let widget = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
            vm.bx.captured_errors = Some(Vec::new());
            let value = script_eval!(vm, { mod.widgets.TextOrImage {} });
            let widget = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "TextOrImage script errors: {errors:?}");
            widget.as_text_or_image()
        });
        let source = MediaSource::Plain("mxc://example.org/pic".into());
        widget.show_undownloaded_card::<fn(&mut Cx, ImageRef) -> bool>(
            &mut cx,
            source,
            "shot.png",
            Some(120_000),
            false,
            None,
        );
        assert!(widget.status().is_card());
    }
}
