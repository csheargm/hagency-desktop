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

        width: Fill, height: Fit,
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
            width: Fill, height: Fit,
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
    use makepad_widgets::makepad_draw::cx_draw::CxDraw;
    use std::sync::Arc;

    fn test_cx() -> Cx {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.display_context.screen_size = dvec2(1280.0, 800.0);
        cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::app::register_widgets(vm);
        });
        cx
    }

    fn encode_png(width: u32, height: u32) -> Arc<[u8]> {
        let img = ::image::RgbaImage::from_pixel(width, height, ::image::Rgba([40, 120, 210, 255]));
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, ::image::ImageFormat::Png).unwrap();
        Arc::from(buf.into_inner())
    }

    fn draw_widget(cx: &mut Cx, widget: &mut WidgetRef, width: f64, height: f64) {
        cx.redraw_all();
        let size = dvec2(width, height);
        let pass = DrawPass::new(cx);
        pass.set_size(cx, size);
        let mut list = DrawList2d::new(cx);
        let event = DrawEvent::default();
        let mut draw = CxDraw::new(cx, &event);
        let mut cx2d = Cx2d::new(&mut draw);
        cx2d.begin_pass(&pass, None);
        list.begin_always(&mut cx2d);
        cx2d.begin_root_turtle(size, Layout::flow_down());
        widget.draw_all(&mut cx2d, &mut Scope::empty());
        cx2d.end_pass_sized_turtle();
        list.end(&mut cx2d);
        cx2d.end_pass(&pass);
    }

    fn load_test_image(
        cx: &mut Cx,
        widget: &TextOrImageRef,
        cache_key: &str,
        width: u32,
        height: u32,
    ) {
        let png = encode_png(width, height);
        let source = MediaSource::Plain(format!("mxc://example.org/{cache_key}").into());
        widget
            .show_image(cx, Some(source), |cx, img| {
                crate::utils::load_image_with_cache_key(
                    &img,
                    cx,
                    std::path::Path::new(cache_key),
                    Arc::clone(&png),
                )
                .map(|()| img.size_in_pixels(cx).unwrap_or_default())
            })
            .expect("show_image should decode and load PNG");
    }

    #[test]
    fn text_or_image_instantiates_without_script_errors() {
        let mut cx = test_cx();
        let mut root = cx.with_vm(|vm| {
            vm.bx.captured_errors = Some(Vec::new());
            let value = script_eval!(vm, { mod.widgets.TextOrImage {} });
            let widget = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "TextOrImage script errors: {errors:?}");
            widget
        });
        let widget = root.as_text_or_image();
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

        draw_widget(&mut cx, &mut root, 500.0, 300.0);
        let card_rect = root.view(&cx, ids!(card_view)).area().rect(&cx);
        println!("default card_view rect: {:?}", card_rect);
        assert!(
            (card_rect.size.x - 248.0).abs() < 0.5 && (card_rect.size.y - 64.0).abs() < 0.5,
            "expected card_view size (248, 64), got {:?}",
            card_rect
        );
    }

    #[test]
    fn text_or_image_draws_landscape_and_portrait_images_nonzero() {
        let mut cx = test_cx();
        let mut root = cx.with_vm(|vm| {
            vm.bx.captured_errors = Some(Vec::new());
            let value = script_eval!(vm, { mod.widgets.TextOrImage {} });
            let widget = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "TextOrImage script errors: {errors:?}");
            widget
        });
        let widget = root.as_text_or_image();

        // Landscape 360x220 inside 500px parent: should clamp width to ~168px, height ~102.7px.
        load_test_image(&mut cx, &widget, "test-landscape-360x220", 360, 220);
        draw_widget(&mut cx, &mut root, 500.0, 300.0);
        let landscape_rect = root.image(&cx, ids!(image_view.image)).area().rect(&cx);
        println!("left landscape 360x220 rect: {:?}", landscape_rect);
        assert!(
            landscape_rect.size.x > 40.0 && landscape_rect.size.x <= 168.5,
            "landscape width out of range: {:?}",
            landscape_rect
        );
        assert!(
            landscape_rect.size.y > 40.0 && landscape_rect.size.y <= 112.5,
            "landscape height out of range: {:?}",
            landscape_rect
        );
        assert!(
            landscape_rect.pos.x < 1.0,
            "default TextOrImage should be left-aligned: {:?}",
            landscape_rect
        );

        // Portrait 200x400 inside 500px parent: should clamp height to ~112px, width ~56px.
        load_test_image(&mut cx, &widget, "test-portrait-200x400", 200, 400);
        draw_widget(&mut cx, &mut root, 500.0, 300.0);
        let portrait_rect = root.image(&cx, ids!(image_view.image)).area().rect(&cx);
        println!("left portrait 200x400 rect: {:?}", portrait_rect);
        assert!(
            portrait_rect.size.x > 40.0 && portrait_rect.size.x <= 168.5,
            "portrait width out of range: {:?}",
            portrait_rect
        );
        assert!(
            portrait_rect.size.y > 40.0 && portrait_rect.size.y <= 112.5,
            "portrait height out of range: {:?}",
            portrait_rect
        );
        assert!(
            portrait_rect.pos.x < 1.0,
            "default TextOrImage portrait should be left-aligned: {:?}",
            portrait_rect
        );
    }

    #[test]
    fn text_or_image_right_aligned_draws_image_and_card_hugging_right_edge() {
        let mut cx = test_cx();
        let mut root = cx.with_vm(|vm| {
            vm.bx.captured_errors = Some(Vec::new());
            let value = script_eval!(vm, {
                use mod.prelude.widgets.*
                mod.widgets.TextOrImage {
                    align: Align{x: 1.0}
                    image_view +: { align: Align{x: 1.0} }
                }
            });
            let widget = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "right-aligned TextOrImage script errors: {errors:?}");
            widget
        });
        let widget = root.as_text_or_image();

        // Landscape 360x220 in 500px container -> pos.x ~= 500 - 168 = 332.
        load_test_image(&mut cx, &widget, "test-own-landscape-360x220", 360, 220);
        draw_widget(&mut cx, &mut root, 500.0, 300.0);
        let landscape_rect = root.image(&cx, ids!(image_view.image)).area().rect(&cx);
        println!("right landscape 360x220 rect: {:?}", landscape_rect);
        assert!(
            landscape_rect.size.x > 40.0 && landscape_rect.size.x <= 168.5,
            "own landscape width out of range: {:?}",
            landscape_rect
        );
        assert!(
            landscape_rect.size.y > 40.0 && landscape_rect.size.y <= 112.5,
            "own landscape height out of range: {:?}",
            landscape_rect
        );
        assert!(
            landscape_rect.pos.x > 300.0,
            "right-aligned landscape image should hug right edge (pos.x > 300): {:?}",
            landscape_rect
        );

        // Portrait 200x400 in 500px container -> pos.x ~= 500 - 56 = 444.
        load_test_image(&mut cx, &widget, "test-own-portrait-200x400", 200, 400);
        draw_widget(&mut cx, &mut root, 500.0, 300.0);
        let portrait_rect = root.image(&cx, ids!(image_view.image)).area().rect(&cx);
        println!("right portrait 200x400 rect: {:?}", portrait_rect);
        assert!(
            portrait_rect.size.x > 40.0 && portrait_rect.size.x <= 168.5,
            "own portrait width out of range: {:?}",
            portrait_rect
        );
        assert!(
            portrait_rect.size.y > 40.0 && portrait_rect.size.y <= 112.5,
            "own portrait height out of range: {:?}",
            portrait_rect
        );
        assert!(
            portrait_rect.pos.x > 300.0,
            "right-aligned portrait image should hug right edge (pos.x > 300): {:?}",
            portrait_rect
        );

        // Undownloaded card in right-aligned container -> size (248, 64), pos.x ~= 252.
        let source = MediaSource::Plain("mxc://example.org/own-card".into());
        widget.show_undownloaded_card::<fn(&mut Cx, ImageRef) -> bool>(
            &mut cx,
            source,
            "own_photo.png",
            Some(98_000),
            false,
            None,
        );
        draw_widget(&mut cx, &mut root, 500.0, 300.0);
        let card_rect = root.view(&cx, ids!(card_view)).area().rect(&cx);
        println!("right card_view rect: {:?}", card_rect);
        assert!(
            (card_rect.size.x - 248.0).abs() < 0.5 && (card_rect.size.y - 64.0).abs() < 0.5,
            "expected own card_view size (248, 64), got {:?}",
            card_rect
        );
        assert!(
            card_rect.pos.x > 240.0,
            "right-aligned card_view should hug right edge: {:?}",
            card_rect
        );
    }

    #[test]
    fn own_and_incoming_image_messages_draw_expected_rects() {
        let mut cx = test_cx();
        let (mut own_msg, mut incoming_msg, mut mobile_own_msg) = cx.with_vm(|vm| {
            vm.bx.captured_errors = Some(Vec::new());
            let own_val = script_eval!(vm, { mod.widgets.OwnImageMessage {} });
            let own = WidgetRef::script_from_value(vm, own_val);
            let inc_val = script_eval!(vm, { mod.widgets.ImageMessage {} });
            let inc = WidgetRef::script_from_value(vm, inc_val);
            let mob_val = script_eval!(vm, { mod.widgets.MobileOwnImageMessage {} });
            let mob = WidgetRef::script_from_value(vm, mob_val);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "Image message script errors: {errors:?}");
            (own, inc, mob)
        });

        let own_toi = own_msg.text_or_image(&cx, ids!(body.content.message.image));
        load_test_image(&mut cx, &own_toi, "test-own-msg-360x220", 360, 220);
        draw_widget(&mut cx, &mut own_msg, 600.0, 300.0);
        let own_rect = own_msg
            .image(&cx, ids!(body.content.message.image.image_view.image))
            .area()
            .rect(&cx);
        println!("OwnImageMessage 360x220 in 600px rect: {:?}", own_rect);
        assert!(
            own_rect.size.x > 40.0 && own_rect.size.x <= 168.5,
            "OwnImageMessage image width out of range: {:?}",
            own_rect
        );
        assert!(
            own_rect.size.y > 40.0 && own_rect.size.y <= 112.5,
            "OwnImageMessage image height out of range: {:?}",
            own_rect
        );
        assert!(
            own_rect.pos.x > 300.0,
            "OwnImageMessage image should sit on right side of 600px row: {:?}",
            own_rect
        );

        let inc_toi = incoming_msg.text_or_image(&cx, ids!(body.content.message.image));
        load_test_image(&mut cx, &inc_toi, "test-inc-msg-360x220", 360, 220);
        draw_widget(&mut cx, &mut incoming_msg, 600.0, 300.0);
        let inc_rect = incoming_msg
            .image(&cx, ids!(body.content.message.image.image_view.image))
            .area()
            .rect(&cx);
        println!("ImageMessage 360x220 in 600px rect: {:?}", inc_rect);
        assert!(
            inc_rect.size.x > 40.0 && inc_rect.size.x <= 168.5,
            "ImageMessage image width out of range: {:?}",
            inc_rect
        );
        assert!(
            inc_rect.size.y > 40.0 && inc_rect.size.y <= 112.5,
            "ImageMessage image height out of range: {:?}",
            inc_rect
        );
        assert!(
            inc_rect.pos.x < 120.0,
            "ImageMessage image should stay left-aligned near sender avatar: {:?}",
            inc_rect
        );

        let mob_toi = mobile_own_msg.text_or_image(&cx, ids!(body.content.message.image));
        load_test_image(&mut cx, &mob_toi, "test-mob-own-200x400", 200, 400);
        draw_widget(&mut cx, &mut mobile_own_msg, 500.0, 300.0);
        let mob_rect = mobile_own_msg
            .image(&cx, ids!(body.content.message.image.image_view.image))
            .area()
            .rect(&cx);
        println!("MobileOwnImageMessage 200x400 in 500px rect: {:?}", mob_rect);
        assert!(
            mob_rect.size.x > 40.0 && mob_rect.size.x <= 168.5,
            "MobileOwnImageMessage image width out of range: {:?}",
            mob_rect
        );
        assert!(
            mob_rect.size.y > 40.0 && mob_rect.size.y <= 112.5,
            "MobileOwnImageMessage image height out of range: {:?}",
            mob_rect
        );
        assert!(
            mob_rect.pos.x > 300.0,
            "MobileOwnImageMessage portrait image should sit on right side: {:?}",
            mob_rect
        );
    }
}
