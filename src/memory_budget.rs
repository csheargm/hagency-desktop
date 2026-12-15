//! Application-owned chat working sets. These are admission limits, not RSS or
//! whole-driver VRAM limits (fonts, swapchains and driver bookkeeping are separate).
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicUsize, Ordering},
    },
};
use makepad_widgets::{
    makepad_draw::image_cache::{self, ImageCache, ImageCacheEntry, ImageError},
    image_cache::ImageCacheImpl,
    widget::WidgetWeakRef,
    *,
};

pub const ENCODED_BYTES: usize = 128 * 1024 * 1024;
pub const IMAGE_FILE_BYTES: usize = 32 * 1024 * 1024;
pub const IMAGE_PIXELS_BYTES: usize = 64 * 1024 * 1024;
pub const IMAGE_WORKING_BYTES: usize = 384 * 1024 * 1024;
pub const GPU_TEXTURE_BYTES: u64 = 512 * 1024 * 1024;

/// Maximum pixel dimension for compact timeline thumbnails decoded via `downscale_to_drawn_size`.
pub const TIMELINE_THUMBNAIL_MAX_SIDE: usize = 512;
/// Maximum pixel dimension for larger detail previews (e.g. 260pt history/moments previews).
pub const DETAIL_PREVIEW_MAX_SIDE: usize = 1024;
/// Maximum pixel dimension when `ImageViewer` downscales huge (>16 MP / 8K) static photos.
pub const VIEWER_DOWNSCALE_MAX_SIDE: usize = 4096;
/// Secondary downscale cap when `ImageViewer` opens a large static photo while working memory is busy.
const VIEWER_BUSY_DOWNSCALE_MAX_SIDE: usize = 2048;
/// Hard source pixel ceiling (64 MP) for static images that will be downscaled to a bounded texture,
/// admitting 4K/5K/8K/50MP photos while still rejecting decompression bombs.
const MAX_DOWNSCALED_SOURCE_PIXELS: usize = 64 * 1024 * 1024;

#[derive(Default)]
struct EncodedLedger(Vec<Weak<[u8]>>);
impl EncodedLedger {
    fn admit(&mut self, data: &Arc<[u8]>) -> bool {
        self.0.retain(|entry| entry.strong_count() != 0);
        let weak = Arc::downgrade(data);
        if self.0.iter().any(|entry| entry.ptr_eq(&weak)) {
            return true;
        }
        let bytes = self
            .0
            .iter()
            .filter_map(Weak::upgrade)
            .map(|v| v.len())
            .sum::<usize>();
        if data.len() > IMAGE_FILE_BYTES
            || self.0.len() >= 512
            || bytes.saturating_add(data.len()) > ENCODED_BYTES
        {
            return false;
        }
        self.0.push(weak);
        true
    }
}
static ENCODED: Mutex<EncodedLedger> = Mutex::new(EncodedLedger(Vec::new()));

/// Weak accounting follows the last Arc, including callbacks, decoders and viewers.
pub fn admit_encoded(data: &Arc<[u8]>) -> bool {
    ENCODED.lock().unwrap().admit(data)
}

static IMAGE_WORKING: AtomicUsize = AtomicUsize::new(0);
#[derive(Debug)]
pub struct ImagePermit(usize);
impl ImagePermit {
    fn reserve(bytes: usize) -> Result<Self, ImageError> {
        IMAGE_WORKING
            .try_update(Ordering::AcqRel, Ordering::Acquire, |held| {
                held.checked_add(bytes)
                    .filter(|total| *total <= IMAGE_WORKING_BYTES)
            })
            .map_err(|held| too_large(held.saturating_add(bytes), IMAGE_WORKING_BYTES))?;
        Ok(Self(bytes))
    }

    /// Reconciles this permit against the actual resident texture working cost so
    /// `IMAGE_WORKING` never drifts when `downscale_to_drawn_size` commits or upgrades a texture.
    fn reconcile(&mut self, next_bytes: usize) {
        if next_bytes > self.0 {
            IMAGE_WORKING.fetch_add(next_bytes - self.0, Ordering::AcqRel);
        } else if next_bytes < self.0 {
            IMAGE_WORKING.fetch_sub(self.0 - next_bytes, Ordering::AcqRel);
        }
        self.0 = next_bytes;
    }
}
impl Drop for ImagePermit {
    fn drop(&mut self) {
        IMAGE_WORKING.fetch_sub(self.0, Ordering::AcqRel);
    }
}

/// Admission decision for [`crate::shared::image_viewer::ImageViewer`].
///
/// When `max_side` is `Some(limit)`, the background decoder must downscale the decoded
/// static raster image so its longest side is at most `limit` pixels to stay within the
/// reserved [`ImagePermit`].
#[derive(Debug)]
pub struct ViewerDecodePlan {
    pub permit: ImagePermit,
    pub max_side: Option<usize>,
}

/// Scales `(width, height)` proportionally so `max(width, height) <= max_side`.
pub(crate) fn fit_within_max_side(width: usize, height: usize, max_side: usize) -> (usize, usize) {
    if width == 0 || height == 0 || max_side == 0 {
        return (width.max(1), height.max(1));
    }
    let longest = width.max(height);
    if longest <= max_side {
        return (width, height);
    }
    let scale = max_side as f64 / longest as f64;
    let tw = ((width as f64 * scale).round() as usize).clamp(1, max_side);
    let th = ((height as f64 * scale).round() as usize).clamp(1, max_side);
    (tw, th)
}

pub fn reserve_viewer(cx: &mut Cx, data: &[u8]) -> Result<ImagePermit, ImageError> {
    let bytes = image_cost(data, Path::new(""))?;
    if !gpu_image_fits(
        cached_texture_bytes(cx),
        IMAGE_WORKING.load(Ordering::Acquire),
        bytes,
    ) {
        return Err(too_large(bytes, IMAGE_WORKING_BYTES));
    }
    ImagePermit::reserve(bytes)
}

/// Reserves working memory for `ImageViewer`, falling back to bounded downscaling
/// (`<= 4096px`, or `<= 2048px` if working memory is busy) for huge static raster images
/// (>16 MP / 8K) instead of failing with `DataTooLarge`.
pub fn reserve_viewer_with_downscale(
    cx: &mut Cx,
    data: &[u8],
) -> Result<ViewerDecodePlan, ImageError> {
    match reserve_viewer(cx, data) {
        Ok(permit) => return Ok(ViewerDecodePlan { permit, max_side: None }),
        Err(ImageError::DataTooLarge { .. }) => {}
        Err(err) => return Err(err),
    }

    let (w, h) = static_downscale_dimensions(data, Path::new(""))?;
    let allocated = cached_texture_bytes(cx);
    for cap in [VIEWER_DOWNSCALE_MAX_SIDE, VIEWER_BUSY_DOWNSCALE_MAX_SIDE] {
        if w <= cap && h <= cap {
            continue;
        }
        let (tw, th) = fit_within_max_side(w, h, cap);
        let Some(pixels_bytes) = tw.checked_mul(th).and_then(|p| p.checked_mul(4)) else {
            continue;
        };
        if pixels_bytes > IMAGE_PIXELS_BYTES {
            continue;
        }
        let Some(working_bytes) = pixels_bytes.checked_mul(6) else {
            continue;
        };
        if !gpu_image_fits(allocated, IMAGE_WORKING.load(Ordering::Acquire), working_bytes) {
            continue;
        }
        if let Ok(permit) = ImagePermit::reserve(working_bytes) {
            return Ok(ViewerDecodePlan {
                permit,
                max_side: Some(cap),
            });
        }
    }

    Err(too_large(
        w.saturating_mul(h).saturating_mul(4),
        IMAGE_PIXELS_BYTES,
    ))
}

fn gpu_image_fits(allocated: u64, held: usize, next: usize) -> bool {
    // Include every admitted decode that may upload later. Counting resident
    // images twice is conservative and avoids overbooking before the next Draw.
    allocated.saturating_add(held.saturating_add(next) as u64 / 2) <= GPU_TEXTURE_BYTES
}

struct ImageLease {
    scope: crate::media_cache::MediaFetchScope,
    key: PathBuf,
    _permit: ImagePermit,
    owners: Vec<ImageOwner>,
    texture: Option<Texture>,
    /// Owners let go while their image still held this texture: when the lease
    /// retires, they lose the texture too instead of drawing a released one.
    let_go: Vec<WidgetWeakRef>,
}

/// At most this many let-go owners are remembered per lease.
const LET_GO_LIMIT: usize = 32;
struct ImageOwner {
    widget: WidgetWeakRef,
    bound: bool,
    bound_at_frame: Option<u64>,
    queued_at_frame: u64,
}
impl ImageOwner {
    fn new(widget: &WidgetRef, drawing_id: u64) -> Self {
        Self {
            widget: widget.downgrade(),
            bound: false,
            bound_at_frame: None,
            queued_at_frame: drawing_id,
        }
    }
}
#[derive(Default)]
pub struct ImageBudget {
    images: Vec<ImageLease>,
    pub refused: u64,
    pub evicted: u64,
}

impl ImageBudget {
    /// A widget changing to another asset releases its old claim. Weak references
    /// do not keep invisible PortalList rows alive.
    fn detach(&mut self, widget: &WidgetRef) {
        for image in &mut self.images {
            image.owners.retain(|owner| owner.widget != *widget);
        }
    }
}

fn is_lease_pending(cx: &mut Cx, key: &Path) -> bool {
    image_cache::is_decoding_image(cx, key, Some((1, 1)))
        || (cx.has_global::<ImageCache>()
            && matches!(
                cx.get_global::<ImageCache>().map.get(key),
                Some(ImageCacheEntry::Loading(..))
            ))
}

/// Retire only images with no widget readers. Pending decodes keep their charge
/// until completion, even if the requesting row has disappeared.
pub fn collect_images(cx: &mut Cx) {
    ENCODED
        .lock()
        .unwrap()
        .0
        .retain(|entry| entry.strong_count() != 0);
    if !cx.has_global::<ImageBudget>() {
        return;
    }
    let mut budget = std::mem::take(cx.get_global::<ImageBudget>());
    refresh_textures(cx, &mut budget);
    for image in &mut budget.images {
        if !image.scope.is_current() {
            image.owners.clear();
        }
        let pending = is_lease_pending(cx, &image.key);
        let texture = image.texture.as_ref();
        let let_go = &mut image.let_go;
        image.owners.retain_mut(|owner| {
            let mut holds = false;
            let keep = owner.widget.upgrade().is_some_and(|widget| {
                let image_ref = widget.as_image();
                image_ref.borrow().is_some_and(|widget| {
                    // While decoding, a live owner still has a pending request.
                    if let Some(texture) = texture {
                        let frame = *owner.bound_at_frame.get_or_insert(cx.drawing_id());
                        if widget.get_texture(0).as_ref() == Some(texture) {
                            owner.bound = true;
                            holds = true;
                            // During a draw, an area that this pass has not drawn yet
                            // reads as invalid even when it is on screen, so areas are
                            // only judged between draws.
                            cx.drawing_id() <= frame.saturating_add(1)
                                || cx.in_draw_event()
                                || owner
                                    .widget
                                    .upgrade()
                                    .is_some_and(|widget| widget.area().is_valid(cx))
                        } else {
                            !owner.bound && cx.drawing_id() <= frame.saturating_add(1)
                        }
                    } else if pending {
                        true
                    } else {
                        // `downscale_to_drawn_size: true` widgets defer queueing their
                        // decode until `draw_walk`, so keep fresh owners alive until
                        // their draw pass runs, then expire them if never drawn or failed.
                        cx.drawing_id() <= owner.queued_at_frame.saturating_add(1)
                            || cx.in_draw_event()
                    }
                })
            });
            if !keep && holds && let_go.len() < LET_GO_LIMIT {
                let_go.push(owner.widget.clone());
            }
            keep
        });
    }
    let mut index = 0;
    while index < budget.images.len() {
        let image = &budget.images[index];
        let pending = is_lease_pending(cx, &image.key);
        if pending || !image.owners.is_empty() {
            index += 1;
            continue;
        }
        let image = budget.images.swap_remove(index);
        if let Some(texture) = image.texture {
            // An image let go while it still held this texture would go on drawing it
            // after the release, as an empty picture. Take the texture back from it,
            // so that it loads the image again the next time it is shown.
            for holder in &image.let_go {
                let Some(widget) = holder.upgrade() else { continue };
                let image_ref = widget.as_image();
                let holds = image_ref
                    .borrow()
                    .is_some_and(|image| image.get_texture(0).as_ref() == Some(&texture));
                if holds {
                    image_ref.set_texture(cx, None);
                    widget.redraw(cx);
                }
            }
            texture.release(cx);
            match texture.get_format(cx) {
                TextureFormat::VecBGRAu8_32 { data, .. }
                | TextureFormat::VecMipBGRAu8_32 { data, .. } => *data = None,
                _ => {}
            }
        }
        image_cache::evict_image_from_cache(cx, &image.key);
        budget.evicted += 1;
    }
    *cx.get_global::<ImageBudget>() = budget;
}

fn refresh_textures(cx: &mut Cx, budget: &mut ImageBudget) {
    if !cx.has_global::<ImageCache>() {
        return;
    }
    for image in &mut budget.images {
        let loaded = match cx.get_global::<ImageCache>().map.get(&image.key) {
            Some(ImageCacheEntry::Loaded(texture)) => Some(texture.clone()),
            _ => None,
        };
        if let Some(texture) = loaded {
            if image.texture.as_ref() != Some(&texture) {
                if let Some((w, h)) = texture.get_format(cx).vec_width_height()
                    && w > 0
                    && h > 0
                {
                    let actual_working = w
                        .saturating_mul(h)
                        .saturating_mul(4)
                        .saturating_mul(6);
                    image._permit.reconcile(actual_working);
                }
                image.texture = Some(texture);
            }
        }
    }
}

pub fn release_image(cx: &mut Cx, image: &ImageRef) {
    if cx.has_global::<ImageBudget>() {
        cx.get_global::<ImageBudget>().detach(image);
    }
    image.set_texture(cx, None);
}

pub fn image_budget_bytes(cx: &mut Cx) -> usize {
    let _ = cx;
    IMAGE_WORKING.load(Ordering::Acquire)
}

/// Keep a viewer's clone pinned when it takes over a thumbnail texture.
pub fn pin_texture(cx: &mut Cx, image: &ImageRef, texture: &Texture) {
    if !cx.has_global::<ImageBudget>() {
        return;
    }
    let mut budget = std::mem::take(cx.get_global::<ImageBudget>());
    // Completion can reach the widget before the periodic collector sees it.
    // Discover the decoded texture before registering the viewer's ownership.
    refresh_textures(cx, &mut budget);
    let index = budget
        .images
        .iter()
        .position(|entry| entry.texture.as_ref() == Some(texture));
    let drawing_id = cx.drawing_id();
    budget.detach(image);
    if let Some(index) = index {
        budget.images[index]
            .owners
            .push(ImageOwner::new(image, drawing_id));
    }
    *cx.get_global::<ImageBudget>() = budget;
}

pub fn load_image(
    img: &ImageRef,
    cx: &mut Cx,
    key: &Path,
    data: Arc<[u8]>,
) -> Result<(), ImageError> {
    load_image_with_cost(img, cx, key, data, image_cost)
}

/// Loads an image into a widget whose `Image` downscales to its drawn thumbnail size
/// (`downscale_to_drawn_size: true`), bounding its working-set admission to `max_side`
/// for static raster images so large 4K/5K/8K photos never fail with `DataTooLarge`.
pub fn load_thumbnail_image(
    img: &ImageRef,
    cx: &mut Cx,
    key: &Path,
    data: Arc<[u8]>,
    max_side: usize,
) -> Result<(), ImageError> {
    load_image_with_cost(img, cx, key, data, |bytes, path| {
        thumbnail_image_cost(bytes, path, max_side)
    })
}

fn load_image_with_cost<F>(
    img: &ImageRef,
    cx: &mut Cx,
    key: &Path,
    data: Arc<[u8]>,
    cost_fn: F,
) -> Result<(), ImageError>
where
    F: Fn(&[u8], &Path) -> Result<usize, ImageError>,
{
    if !cx.has_global::<ImageBudget>() {
        cx.set_global(ImageBudget::default());
    }
    collect_images(cx);
    let scope = crate::media_cache::MediaFetchScope::capture();
    if !scope.is_current() { return Err(ImageError::UnsupportedFormat); }
    let scoped_key = scope.cache_key(key);
    let key = scoped_key.as_path();
    restart_missed_decode(cx, img, key);
    // Register a reader before collecting: an already decoded image can be
    // handed to a new widget in this very draw.
    let existing = cx
        .get_global::<ImageBudget>()
        .images
        .iter()
        .position(|entry| entry.key == key);
    if let Some(index) = existing {
        let cached =
            cx.has_global::<ImageCache>() && cx.get_global::<ImageCache>().map.contains_key(key);
        if !cached {
            // Failed/externally evicted keys may decode again. Recheck their
            // headers so a changed response cannot reuse a smaller old lease.
            let next = cost_fn(&data, key)?;
            let reserved = cx.get_global::<ImageBudget>().images[index]._permit.0;
            if next > reserved {
                return Err(too_large(next, reserved));
            }
        }
        let drawing_id = cx.drawing_id();
        let budget = cx.get_global::<ImageBudget>();
        budget.detach(img);
        budget.images[index]
            .owners
            .push(ImageOwner::new(img, drawing_id));
        return img.load_image_from_data_async(cx, key, data);
    }
    let bytes = cost_fn(&data, key)?;
    if !admit_encoded(&data) {
        return Err(too_large(data.len(), ENCODED_BYTES));
    }
    cx.get_global::<ImageBudget>().detach(img);
    collect_images(cx);
    let held = image_budget_bytes(cx);
    // Reserve decoder/composition output and upload/retirement headroom.
    if held.saturating_add(bytes) > IMAGE_WORKING_BYTES
        || !gpu_image_fits(cached_texture_bytes(cx), held, bytes)
        || cx.get_global::<ImageBudget>().images.len() >= 256
    {
        cx.get_global::<ImageBudget>().refused += 1;
        return Err(too_large(held.saturating_add(bytes), IMAGE_WORKING_BYTES));
    }
    let drawing_id = cx.drawing_id();
    let budget = cx.get_global::<ImageBudget>();
    budget.detach(img);
    budget.images.push(ImageLease {
        scope,
        key: key.into(),
        _permit: ImagePermit::reserve(bytes)?,
        owners: vec![ImageOwner::new(img, drawing_id)],
        texture: None,
        let_go: Vec::new(),
    });
    let result = img.load_image_from_data_async(cx, key, data);
    if result.is_err() {
        release_image(cx, img);
        collect_images(cx);
    }
    result
}

/// An image waiting for a decode never hears that it finished if its view was
/// hidden at the time (hidden views pass no actions on), and loading the same
/// image again would keep it waiting. Start it over, so the load binds the
/// decoded texture, or decodes again if the cache has let it go.
fn restart_missed_decode(cx: &mut Cx, img: &ImageRef, key: &Path) {
    if !img.has_content() && !image_cache::is_decoding_image(cx, key, Some((1, 1))) {
        img.set_texture(cx, None);
    }
}

fn too_large(bytes: usize, limit: usize) -> ImageError {
    ImageError::DataTooLarge { bytes, limit }
}

/// Check animation atlas padding too: the renderer packs even a tiny animation
/// into a full-width atlas. Header parsing allocates no pixel buffers.
pub fn image_cost(data: &[u8], key: &Path) -> Result<usize, ImageError> {
    if data.len() > IMAGE_FILE_BYTES {
        return Err(too_large(data.len(), IMAGE_FILE_BYTES));
    }
    // SVG has unbounded path/filter expansion; chat previews require a raster
    // thumbnail. The original attachment remains downloadable.
    if image_cache::looks_like_svg(data) {
        return Err(ImageError::UnsupportedFormat);
    }
    if data.starts_with(&[0, 0, 1, 0]) {
        validate_ico(data)?;
    }
    let (w, h) = image_cache::image_size_by_data(data, key)?;
    let frames = animation_frames(data).ok_or(ImageError::UnsupportedFormat)?;
    let animated_png =
        data.starts_with(b"\x89PNG\r\n\x1a\n") && png_animation_frames(data)?.is_some();
    let pixels = if frames > 1 || animated_png {
        let columns = (Cx::max_texture_width() / w.max(1)).max(1);
        columns
            .checked_mul(w)
            .and_then(|width| width.checked_mul(frames.div_ceil(columns)))
            .and_then(|pixels| pixels.checked_mul(h))
    } else {
        w.checked_mul(h)
    };
    let bytes = pixels
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| too_large(usize::MAX, IMAGE_PIXELS_BYTES))?;
    if bytes > IMAGE_PIXELS_BYTES {
        return Err(too_large(bytes, IMAGE_PIXELS_BYTES));
    }
    // Include decoder scratch/composition, final pixels and mips. This is an
    // admission estimate, not a claim about allocator/driver RSS accounting.
    bytes
        .checked_mul(6)
        .ok_or_else(|| too_large(usize::MAX, IMAGE_WORKING_BYTES))
}

/// Validates a static raster image header for bounded downscaling, returning its
/// `(width, height)` if it is a static raster image within [`IMAGE_FILE_BYTES`] and
/// [`MAX_DOWNSCALED_SOURCE_PIXELS`]. Animated images and >64 MP bombs are rejected.
fn static_downscale_dimensions(data: &[u8], key: &Path) -> Result<(usize, usize), ImageError> {
    if data.len() > IMAGE_FILE_BYTES {
        return Err(too_large(data.len(), IMAGE_FILE_BYTES));
    }
    if image_cache::looks_like_svg(data) {
        return Err(ImageError::UnsupportedFormat);
    }
    if data.starts_with(&[0, 0, 1, 0]) {
        validate_ico(data)?;
    }
    let (w, h) = image_cache::image_size_by_data(data, key)?;
    let frames = animation_frames(data).ok_or(ImageError::UnsupportedFormat)?;
    let animated_png =
        data.starts_with(b"\x89PNG\r\n\x1a\n") && png_animation_frames(data)?.is_some();
    if frames > 1 || animated_png {
        return Err(too_large(
            w.saturating_mul(h).saturating_mul(4),
            IMAGE_PIXELS_BYTES,
        ));
    }
    let pixels = w
        .checked_mul(h)
        .ok_or_else(|| too_large(usize::MAX, MAX_DOWNSCALED_SOURCE_PIXELS * 4))?;
    if pixels > MAX_DOWNSCALED_SOURCE_PIXELS {
        return Err(too_large(
            pixels.saturating_mul(4),
            MAX_DOWNSCALED_SOURCE_PIXELS * 4,
        ));
    }
    Ok((w, h))
}

/// Admission cost for a thumbnail image whose widget downscales static rasters to `max_side`.
/// Animated images and images already `<= max_side` use [`image_cost`] directly.
pub fn thumbnail_image_cost(data: &[u8], key: &Path, max_side: usize) -> Result<usize, ImageError> {
    if data.len() > IMAGE_FILE_BYTES {
        return Err(too_large(data.len(), IMAGE_FILE_BYTES));
    }
    if image_cache::looks_like_svg(data) {
        return Err(ImageError::UnsupportedFormat);
    }
    if data.starts_with(&[0, 0, 1, 0]) {
        validate_ico(data)?;
    }
    let (w, h) = image_cache::image_size_by_data(data, key)?;
    let frames = animation_frames(data).ok_or(ImageError::UnsupportedFormat)?;
    let animated_png =
        data.starts_with(b"\x89PNG\r\n\x1a\n") && png_animation_frames(data)?.is_some();
    if frames > 1 || animated_png || (w <= max_side && h <= max_side) {
        return image_cost(data, key);
    }
    let pixels = w
        .checked_mul(h)
        .ok_or_else(|| too_large(usize::MAX, MAX_DOWNSCALED_SOURCE_PIXELS * 4))?;
    if pixels > MAX_DOWNSCALED_SOURCE_PIXELS {
        return Err(too_large(
            pixels.saturating_mul(4),
            MAX_DOWNSCALED_SOURCE_PIXELS * 4,
        ));
    }
    let (tw, th) = fit_within_max_side(w, h, max_side);
    let bytes = tw
        .checked_mul(th)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| too_large(usize::MAX, IMAGE_PIXELS_BYTES))?;
    bytes
        .checked_mul(6)
        .ok_or_else(|| too_large(usize::MAX, IMAGE_WORKING_BYTES))
}

fn validate_ico(data: &[u8]) -> Result<(), ImageError> {
    let invalid = || ImageError::UnsupportedFormat;
    let count =
        u16::from_le_bytes(data.get(4..6).ok_or_else(invalid)?.try_into().unwrap()) as usize;
    if count == 0 || count > 256 {
        return Err(invalid());
    }
    for index in 0..count {
        let entry = data
            .get(6 + index * 16..6 + (index + 1) * 16)
            .ok_or_else(invalid)?;
        let width = if entry[0] == 0 { 256 } else { entry[0] as u32 };
        let height = if entry[1] == 0 { 256 } else { entry[1] as u32 };
        let length = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        let payload = data
            .get(offset..offset.checked_add(length).ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        if payload.starts_with(b"\x89PNG\r\n\x1a\n") {
            let dimensions = payload.get(16..24).ok_or_else(invalid)?;
            if u32::from_be_bytes(dimensions[..4].try_into().unwrap()) != width
                || u32::from_be_bytes(dimensions[4..].try_into().unwrap()) != height
                || png_animation_frames(payload)?.is_some()
            {
                return Err(invalid());
            }
        } else {
            // The renderer rewrites the DIB height, but uses its stored width.
            let stored_width =
                u32::from_le_bytes(payload.get(4..8).ok_or_else(invalid)?.try_into().unwrap());
            if stored_width != width {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

fn animation_frames(data: &[u8]) -> Option<usize> {
    if data.starts_with(b"GIF8") {
        let packed = *data.get(10)?;
        let mut pos = 13
            + if packed & 0x80 != 0 {
                3 * (1usize << ((packed & 7) + 1))
            } else {
                0
            };
        let mut frames = 0usize;
        let mut blocks = 0usize;
        while pos < data.len() {
            match *data.get(pos)? {
                0x3b => return (frames > 0).then_some(frames),
                0x21 => {
                    pos += 2;
                }
                0x2c => {
                    frames += 1;
                    let word = |offset| -> Option<usize> {
                        Some(
                            u16::from_le_bytes(data.get(offset..offset + 2)?.try_into().ok()?)
                                as usize,
                        )
                    };
                    let (canvas_w, canvas_h) = (word(6)?, word(8)?);
                    let (left, top, width, height) = (
                        word(pos + 1)?,
                        word(pos + 3)?,
                        word(pos + 5)?,
                        word(pos + 7)?,
                    );
                    if width == 0
                        || height == 0
                        || left.checked_add(width)? > canvas_w
                        || top.checked_add(height)? > canvas_h
                    {
                        return None;
                    }
                    let packed = *data.get(pos + 9)?;
                    pos += 10
                        + if packed & 0x80 != 0 {
                            3 * (1usize << ((packed & 7) + 1))
                        } else {
                            0
                        };
                    pos += 1; // LZW minimum code size
                }
                _ => return None,
            }
            loop {
                blocks += 1;
                if blocks > 65536 {
                    return None;
                }
                let length = *data.get(pos)? as usize;
                pos = pos.checked_add(length + 1)?;
                if pos > data.len() {
                    return None;
                }
                if length == 0 {
                    break;
                }
            }
            if frames > 4096 {
                return None;
            }
        }
        return None;
    }
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return png_animation_frames(data)
            .ok()
            .map(|count| count.unwrap_or(1));
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        let mut pos = 12usize;
        let mut frames = 0;
        let mut canvas = None;
        let mut chunks = 0usize;
        let word24 = |offset: usize| -> Option<usize> {
            let bytes = data.get(offset..offset + 3)?;
            Some(bytes[0] as usize | ((bytes[1] as usize) << 8) | ((bytes[2] as usize) << 16))
        };
        while pos + 8 <= data.len() {
            chunks += 1;
            if chunks > 4096 {
                return None;
            }
            let length = u32::from_le_bytes(data.get(pos + 4..pos + 8)?.try_into().ok()?) as usize;
            if data.get(pos..pos + 4)? == b"VP8X" {
                if length != 10 || canvas.is_some() {
                    return None;
                }
                canvas = Some((word24(pos + 12)? + 1, word24(pos + 15)? + 1));
            }
            if data.get(pos..pos + 4)? == b"ANMF" {
                if length < 16 {
                    return None;
                }
                let (width, height) = canvas?;
                if (word24(pos + 8)? * 2).checked_add(word24(pos + 14)? + 1)? > width
                    || (word24(pos + 11)? * 2).checked_add(word24(pos + 17)? + 1)? > height
                {
                    return None;
                }
                frames += 1;
            }
            pos = pos.checked_add(length.checked_add(8 + (length & 1))?)?;
            if pos > data.len() || frames > 4096 {
                return None;
            }
        }
        return Some(frames.max(1));
    }
    Some(1)
}

fn png_animation_frames(data: &[u8]) -> Result<Option<usize>, ImageError> {
    let mut pos = 8usize;
    let mut frames = None;
    let mut canvas = None;
    let mut controls = 0usize;
    let mut chunks = 0usize;
    while pos + 12 <= data.len() {
        chunks += 1;
        if chunks > 4096 {
            return Err(ImageError::UnsupportedFormat);
        }
        let length = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        let end = pos
            .checked_add(length)
            .and_then(|end| end.checked_add(12))
            .ok_or(ImageError::UnsupportedFormat)?;
        if end > data.len() {
            return Err(ImageError::UnsupportedFormat);
        }
        let kind = &data[pos + 4..pos + 8];
        if kind == b"IHDR" {
            if length != 13 || canvas.is_some() {
                return Err(ImageError::UnsupportedFormat);
            }
            canvas = Some((
                u32::from_be_bytes(data[pos + 8..pos + 12].try_into().unwrap()),
                u32::from_be_bytes(data[pos + 12..pos + 16].try_into().unwrap()),
            ));
        }
        if kind == b"acTL" {
            if frames.is_some() {
                return Err(ImageError::UnsupportedFormat);
            }
            if length != 8 {
                return Err(ImageError::UnsupportedFormat);
            }
            let count = u32::from_be_bytes(data[pos + 8..pos + 12].try_into().unwrap()) as usize;
            if count == 0 || count > 4096 {
                return Err(ImageError::UnsupportedFormat);
            }
            frames = Some(count);
        }
        if kind == b"fcTL" {
            if length != 26 {
                return Err(ImageError::UnsupportedFormat);
            }
            controls += 1;
            let word = |offset| u32::from_be_bytes(data[offset..offset + 4].try_into().unwrap());
            let (width, height, left, top) = (
                word(pos + 12),
                word(pos + 16),
                word(pos + 20),
                word(pos + 24),
            );
            let (canvas_w, canvas_h) = canvas.ok_or(ImageError::UnsupportedFormat)?;
            if width == 0
                || height == 0
                || left.checked_add(width).is_none_or(|end| end > canvas_w)
                || top.checked_add(height).is_none_or(|end| end > canvas_h)
                || frames.is_none_or(|frames| controls > frames)
            {
                return Err(ImageError::UnsupportedFormat);
            }
        }
        pos = end;
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn icon_directory_cannot_hide_a_larger_png_payload() {
        let mut icon = vec![0, 0, 1, 0, 1, 0, 1, 1, 0, 0, 1, 0, 32, 0];
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(4096u32.to_be_bytes());
        png.extend(4096u32.to_be_bytes());
        icon.extend((png.len() as u32).to_le_bytes());
        icon.extend(22u32.to_le_bytes());
        icon.extend(png);
        assert!(image_cost(&icon, Path::new("icon.ico")).is_err());
    }
    #[test]
    fn gpu_admission_includes_pending_uploads() {
        assert!(gpu_image_fits(
            GPU_TEXTURE_BYTES - 12 * 1024 * 1024,
            12 * 1024 * 1024,
            12 * 1024 * 1024
        ));
        assert!(!gpu_image_fits(
            GPU_TEXTURE_BYTES - 12 * 1024 * 1024,
            24 * 1024 * 1024,
            12 * 1024 * 1024
        ));
    }
    #[test]
    fn pending_decode_keeps_its_budget_until_completion_even_without_readers() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.set_global(ImageCache::new());
        let key = PathBuf::from("pending.png");
        cx.get_global::<ImageCache>()
            .map
            .insert(key.clone(), ImageCacheEntry::Loading(16, 16));
        cx.set_global(ImageBudget {
            images: vec![ImageLease {
                scope: crate::media_cache::MediaFetchScope::capture(),
                key: key.clone(),
                _permit: ImagePermit::reserve(3072).unwrap(),
                owners: vec![],
                texture: None,
                let_go: Vec::new(),
            }],
            ..Default::default()
        });
        collect_images(&mut cx);
        assert_eq!(cx.get_global::<ImageBudget>().images.len(), 1);
        cx.get_global::<ImageCache>().map.remove(&key);
        collect_images(&mut cx);
        assert!(cx.get_global::<ImageBudget>().images.is_empty());
    }
    #[test]
    fn viewer_pins_just_completed_thumbnail_before_periodic_collection() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let image = cx.with_vm(|vm| {
            makepad_widgets::theme_mod(vm);
            makepad_widgets::widgets_mod(vm);
            let value = script_eval!(vm, {mod.widgets.Image {}});
            WidgetRef::new_with_inner(Box::new(Image::script_from_value(vm, value))).as_image()
        });
        let key = PathBuf::from("just-completed.png");
        let texture = Texture::new_with_format(
            &mut cx,
            TextureFormat::VecBGRAu8_32 {
                width: 1,
                height: 1,
                data: Some(vec![0xff112233]),
                updated: TextureUpdated::Full,
            },
        );
        let mut cache = ImageCache::new();
        cache
            .map
            .insert(key.clone(), ImageCacheEntry::Loaded(texture.clone()));
        cx.set_global(cache);
        cx.set_global(ImageBudget {
            images: vec![ImageLease {
                scope: crate::media_cache::MediaFetchScope::capture(),
                key: key.clone(),
                _permit: ImagePermit::reserve(24).unwrap(),
                owners: vec![],
                texture: None,
                let_go: Vec::new(),
            }],
            ..Default::default()
        });
        image.set_texture(&mut cx, Some(texture.clone()));
        pin_texture(&mut cx, &image, &texture);
        collect_images(&mut cx);
        assert_eq!(
            cx.get_global::<ImageBudget>().images.len(),
            1,
            "visible viewer keeps the thumbnail charged"
        );
        assert!(cx.get_global::<ImageCache>().map.contains_key(&key));
        release_image(&mut cx, &image);
        collect_images(&mut cx);
        assert!(cx.get_global::<ImageBudget>().images.is_empty());
        assert!(!cx.get_global::<ImageCache>().map.contains_key(&key));
    }

    #[test]
    fn an_image_let_go_with_its_texture_loses_the_texture_when_it_is_released() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let image = cx.with_vm(|vm| {
            makepad_widgets::theme_mod(vm);
            makepad_widgets::widgets_mod(vm);
            let value = script_eval!(vm, {mod.widgets.Image {}});
            WidgetRef::new_with_inner(Box::new(Image::script_from_value(vm, value))).as_image()
        });
        let key = PathBuf::from("let-go.png");
        let texture = Texture::new_with_format(
            &mut cx,
            TextureFormat::VecBGRAu8_32 {
                width: 1,
                height: 1,
                data: Some(vec![0xff112233]),
                updated: TextureUpdated::Full,
            },
        );
        let mut cache = ImageCache::new();
        cache
            .map
            .insert(key.clone(), ImageCacheEntry::Loaded(texture.clone()));
        cx.set_global(cache);
        cx.set_global(ImageBudget {
            images: vec![ImageLease {
                scope: crate::media_cache::MediaFetchScope::capture(),
                key: key.clone(),
                _permit: ImagePermit::reserve(24).unwrap(),
                owners: vec![ImageOwner::new(&image, cx.drawing_id())],
                texture: None,
                let_go: Vec::new(),
            }],
            ..Default::default()
        });
        image.set_texture(&mut cx, Some(texture.clone()));
        collect_images(&mut cx);
        assert_eq!(cx.get_global::<ImageBudget>().images.len(), 1, "a fresh owner keeps its image");
        // Two drawings later the image has never been drawn, so its area is not valid:
        // the budget lets it go and retires the texture.
        cx.begin_draw_context();
        cx.begin_draw_context();
        collect_images(&mut cx);
        assert!(cx.get_global::<ImageBudget>().images.is_empty());
        assert!(!cx.get_global::<ImageCache>().map.contains_key(&key));
        assert!(
            !image.has_content(),
            "an image must not keep a texture whose memory was released"
        );
    }

    #[test]
    fn encoded_budget_counts_live_clones_and_deduplicates() {
        let mut ledger = EncodedLedger::default();
        let data: Arc<[u8]> = vec![0; IMAGE_FILE_BYTES].into();
        assert!(ledger.admit(&data));
        assert!(ledger.admit(&data.clone()));
        let mut held = vec![data];
        for _ in 1..(ENCODED_BYTES / IMAGE_FILE_BYTES) {
            let next = vec![0; IMAGE_FILE_BYTES].into();
            assert!(ledger.admit(&next));
            held.push(next);
        }
        assert!(!ledger.admit(&Arc::from([1u8])));
        held.pop();
        assert!(ledger.admit(&Arc::from([1u8])));
        assert!(!ledger.admit(&vec![0; IMAGE_FILE_BYTES + 1].into()));
    }
    #[test]
    fn animation_headers_do_not_undercharge_or_scan_compressed_payload_as_frames() {
        let gif = b"GIF89a\x01\0\x01\0\0\0\0\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x2c\x2c\0\x3b";
        assert_eq!(animation_frames(gif), Some(1));
        assert_eq!(animation_frames(&gif[..gif.len() - 2]), None);
        let mut huge_frame = gif.to_vec();
        huge_frame[18..20].copy_from_slice(&65535u16.to_le_bytes());
        assert_eq!(
            animation_frames(&huge_frame),
            None,
            "small logical canvas cannot hide a huge decoded subframe"
        );
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x08acTL\0\0\x10\0\0\0\0\0\0\0\0\0".to_vec();
        assert_eq!(animation_frames(&png), Some(4096));
        png[18] = 0x20;
        assert_eq!(animation_frames(&png), None);
    }

    fn png_crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    fn synthetic_png_header(width: u32, height: u32) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::with_capacity(17);
        ihdr.extend_from_slice(b"IHDR");
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(&ihdr);
        out.extend_from_slice(&png_crc32(&ihdr).to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(b"IEND");
        out.extend_from_slice(&png_crc32(b"IEND").to_be_bytes());
        out
    }

    #[test]
    fn image_cost_admits_4k_and_rejects_8k_decompression_bomb() {
        let hidpi = synthetic_png_header(2416, 1986);
        assert_eq!(
            image_cost(&hidpi, Path::new("jade-horse.png")).unwrap(),
            2416 * 1986 * 4 * 6
        );

        let uhd_4k = synthetic_png_header(3840, 2160);
        assert_eq!(
            image_cost(&uhd_4k, Path::new("4k.png")).unwrap(),
            3840 * 2160 * 4 * 6
        );

        let uhd_5k = synthetic_png_header(5120, 2880);
        assert_eq!(
            image_cost(&uhd_5k, Path::new("5k.png")).unwrap(),
            5120 * 2880 * 4 * 6
        );

        let bomb_8k = synthetic_png_header(8192, 4320);
        assert!(matches!(
            image_cost(&bomb_8k, Path::new("8k.png")),
            Err(ImageError::DataTooLarge { bytes, limit })
                if bytes == 8192 * 4320 * 4 && limit == IMAGE_PIXELS_BYTES
        ));
    }

    #[test]
    fn thumbnail_cost_bounds_large_static_rasters_and_rejects_huge_bombs() {
        let uhd_4k = synthetic_png_header(3840, 2160);
        let cost_4k = thumbnail_image_cost(&uhd_4k, Path::new("4k.png"), TIMELINE_THUMBNAIL_MAX_SIDE).unwrap();
        assert_eq!(cost_4k, 512 * 288 * 4 * 6);

        let uhd_8k = synthetic_png_header(7680, 4320);
        let cost_8k = thumbnail_image_cost(&uhd_8k, Path::new("8k.png"), TIMELINE_THUMBNAIL_MAX_SIDE).unwrap();
        assert_eq!(cost_8k, 512 * 288 * 4 * 6);

        let huge_bomb = synthetic_png_header(16384, 16384);
        assert!(matches!(
            thumbnail_image_cost(&huge_bomb, Path::new("bomb.png"), TIMELINE_THUMBNAIL_MAX_SIDE),
            Err(ImageError::DataTooLarge { .. })
        ));
    }

    #[test]
    fn viewer_downscale_plan_keeps_4k_native_and_downscales_8k_to_4096() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let uhd_4k = synthetic_png_header(3840, 2160);
        let plan_4k = reserve_viewer_with_downscale(&mut cx, &uhd_4k).unwrap();
        assert_eq!(plan_4k.max_side, None);
        drop(plan_4k);

        let uhd_8k = synthetic_png_header(7680, 4320);
        let plan_8k = reserve_viewer_with_downscale(&mut cx, &uhd_8k).unwrap();
        assert_eq!(plan_8k.max_side, Some(VIEWER_DOWNSCALE_MAX_SIDE));
        drop(plan_8k);

        let huge_bomb = synthetic_png_header(16384, 16384);
        assert!(matches!(
            reserve_viewer_with_downscale(&mut cx, &huge_bomb),
            Err(ImageError::DataTooLarge { .. })
        ));
    }

    fn fast_solid_png(width: u32, height: u32) -> Arc<[u8]> {
        use ::image::ImageEncoder;
        let pixels = vec![0x44u8; (width as usize) * (height as usize) * 4];
        let mut out = Vec::new();
        let encoder = ::image::codecs::png::PngEncoder::new_with_quality(
            &mut out,
            ::image::codecs::png::CompressionType::Default,
            ::image::codecs::png::FilterType::NoFilter,
        );
        encoder
            .write_image(&pixels, width, height, ::image::ExtendedColorType::Rgba8)
            .unwrap();
        Arc::from(out)
    }

    #[test]
    fn downscale_to_drawn_size_leases_survive_sibling_loads_before_draw_and_expire_if_undrawn() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let (img1, img2) = cx.with_vm(|vm| {
            makepad_widgets::theme_mod(vm);
            makepad_widgets::widgets_mod(vm);
            let v1 = script_eval!(vm, { mod.widgets.Image { downscale_to_drawn_size: true } });
            let v2 = script_eval!(vm, { mod.widgets.Image { downscale_to_drawn_size: true } });
            (
                WidgetRef::new_with_inner(Box::new(Image::script_from_value(vm, v1))).as_image(),
                WidgetRef::new_with_inner(Box::new(Image::script_from_value(vm, v2))).as_image(),
            )
        });
        let before = image_budget_bytes(&mut cx);
        let png_a: Arc<[u8]> = Arc::from(synthetic_png_header(1200, 800));
        let png_b: Arc<[u8]> = Arc::from(synthetic_png_header(1600, 900));

        load_thumbnail_image(&img1, &mut cx, Path::new("deferred-a.png"), png_a, TIMELINE_THUMBNAIL_MAX_SIDE)
            .unwrap();
        load_thumbnail_image(&img2, &mut cx, Path::new("deferred-b.png"), png_b, TIMELINE_THUMBNAIL_MAX_SIDE)
            .unwrap();

        assert_eq!(
            cx.get_global::<ImageBudget>().images.len(),
            2,
            "loading a second downscale_to_drawn_size widget must not evict the first before draw"
        );
        assert!(image_budget_bytes(&mut cx) > before);

        // If neither widget is ever drawn, both leases expire cleanly after two draw frames.
        cx.begin_draw_context();
        cx.begin_draw_context();
        collect_images(&mut cx);
        assert!(
            cx.get_global::<ImageBudget>().images.is_empty(),
            "undrawn deferred leases must expire cleanly"
        );
    }

    #[test]
    fn refresh_textures_reconciles_permit_when_cached_texture_is_upgraded() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let image = cx.with_vm(|vm| {
            makepad_widgets::theme_mod(vm);
            makepad_widgets::widgets_mod(vm);
            let value = script_eval!(vm, { mod.widgets.Image {} });
            WidgetRef::new_with_inner(Box::new(Image::script_from_value(vm, value))).as_image()
        });
        let key = PathBuf::from("reconcile-upgrade.png");
        let small = Texture::new_with_format(
            &mut cx,
            TextureFormat::VecBGRAu8_32 {
                width: 10,
                height: 10,
                data: Some(vec![0xff112233; 100]),
                updated: TextureUpdated::Full,
            },
        );
        let large = Texture::new_with_format(
            &mut cx,
            TextureFormat::VecBGRAu8_32 {
                width: 40,
                height: 20,
                data: Some(vec![0xff112233; 800]),
                updated: TextureUpdated::Full,
            },
        );
        let mut cache = ImageCache::new();
        cache
            .map
            .insert(key.clone(), ImageCacheEntry::Loaded(small.clone()));
        cx.set_global(cache);
        let initial_bytes = 50 * 50 * 4 * 6;
        cx.set_global(ImageBudget {
            images: vec![ImageLease {
                scope: crate::media_cache::MediaFetchScope::capture(),
                key: key.clone(),
                _permit: ImagePermit::reserve(initial_bytes).unwrap(),
                owners: vec![ImageOwner::new(&image, cx.drawing_id())],
                texture: None,
                let_go: Vec::new(),
            }],
            ..Default::default()
        });
        image.set_texture(&mut cx, Some(small));
        collect_images(&mut cx);
        assert_eq!(
            cx.get_global::<ImageBudget>().images[0]._permit.0,
            10 * 10 * 4 * 6
        );

        // Simulate downscale_to_drawn_size replacing the cached texture with a bigger one.
        cx.get_global::<ImageCache>()
            .map
            .insert(key.clone(), ImageCacheEntry::Loaded(large.clone()));
        image.set_texture(&mut cx, Some(large));
        collect_images(&mut cx);
        assert_eq!(
            cx.get_global::<ImageBudget>().images[0]._permit.0,
            40 * 20 * 4 * 6
        );

        release_image(&mut cx, &image);
        collect_images(&mut cx);
        assert!(cx.get_global::<ImageBudget>().images.is_empty());
    }

    #[test]
    fn load_thumbnail_image_admits_and_draws_hidpi_and_8k_pngs_without_data_too_large() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.set_global(ImageCache::new());
        let (img_hidpi, img_8k) = cx.with_vm(|vm| {
            makepad_widgets::theme_mod(vm);
            makepad_widgets::widgets_mod(vm);
            let v1 = script_eval!(vm, {
                mod.widgets.Image {
                    width: 168.0,
                    height: 112.0,
                    fit: mod.widgets.ImageFit.Smallest,
                    downscale_to_drawn_size: true,
                }
            });
            let v2 = script_eval!(vm, {
                mod.widgets.Image {
                    width: 168.0,
                    height: 112.0,
                    fit: mod.widgets.ImageFit.Smallest,
                    downscale_to_drawn_size: true,
                }
            });
            (
                WidgetRef::new_with_inner(Box::new(Image::script_from_value(vm, v1))).as_image(),
                WidgetRef::new_with_inner(Box::new(Image::script_from_value(vm, v2))).as_image(),
            )
        });

        let hidpi_png = fast_solid_png(2416, 1986);
        let uhd_8k_png = fast_solid_png(7680, 4320);

        load_thumbnail_image(
            &img_hidpi,
            &mut cx,
            Path::new("jade-horse-2416x1986.png"),
            hidpi_png,
            TIMELINE_THUMBNAIL_MAX_SIDE,
        )
        .expect("2416x1986 HiDPI PNG must load as thumbnail without DataTooLarge");
        load_thumbnail_image(
            &img_8k,
            &mut cx,
            Path::new("photo-8k-7680x4320.png"),
            uhd_8k_png,
            TIMELINE_THUMBNAIL_MAX_SIDE,
        )
        .expect("8K 7680x4320 PNG must load as thumbnail without DataTooLarge");

        assert_eq!(cx.get_global::<ImageBudget>().images.len(), 2);

        // Draw both widgets in a headless pass with a real DrawPass/DrawList2d so
        // `downscale_to_drawn_size` gets a non-zero rect and triggers
        // `load_image_from_data_async_at_size`.
        cx.redraw_all();
        let size = dvec2(500.0, 300.0);
        let pass = DrawPass::new(&mut cx);
        pass.set_size(&mut cx, size);
        let mut list = DrawList2d::new(&mut cx);
        let event = DrawEvent::default();
        let mut draw = makepad_widgets::makepad_draw::cx_draw::CxDraw::new(&mut cx, &event);
        let mut draw_cx = Cx2d::new(&mut draw);
        draw_cx.begin_pass(&pass, None);
        list.begin_always(&mut draw_cx);
        draw_cx.begin_root_turtle(size, Layout::flow_down());
        let mut scope = Scope::empty();
        let _ = img_hidpi.draw_walk(&mut draw_cx, &mut scope, Walk::fixed(168.0, 112.0));
        let _ = img_8k.draw_walk(&mut draw_cx, &mut scope, Walk::fixed(168.0, 112.0));
        draw_cx.end_pass_sized_turtle();
        list.end(&mut draw_cx);
        draw_cx.end_pass(&pass);
        drop(draw_cx);
        drop(draw);

        assert_eq!(
            cx.get_global::<ImageBudget>().images.len(),
            2,
            "both leases remain tracked after draw"
        );
        release_image(&mut cx, &img_hidpi);
        release_image(&mut cx, &img_8k);
        cx.begin_draw_context();
        cx.begin_draw_context();
        collect_images(&mut cx);
    }
}

fn cached_texture_bytes(cx: &mut Cx) -> u64 {
    if !cx.has_global::<ImageCache>() {
        return 0;
    }
    let textures: Vec<_> = cx
        .get_global::<ImageCache>()
        .map
        .values()
        .filter_map(|entry| match entry {
            ImageCacheEntry::Loaded(texture) => Some(texture.clone()),
            _ => None,
        })
        .collect();
    textures
        .into_iter()
        .map(|texture| {
            let (width, height) = texture
                .get_format(cx)
                .vec_width_height()
                .unwrap_or_default();
            ImageCache::texture_bytes(width, height) as u64
        })
        .sum()
}

/// Explicit hide/reuse detaches currently instantiated rows; stale pooled rows
/// also lose their lease after their draw area expires in the frame collector.
pub fn release_tree(cx: &mut Cx, root: &WidgetRef) {
    let mut children = Vec::new();
    root.children(&mut |_, child| children.push(child));
    let image = root.as_image();
    if image.borrow().is_some() {
        release_image(cx, &image);
    }
    for child in children {
        release_tree(cx, &child);
    }
}

/// Complete original decoder jobs even if their requesting view no longer exists.
/// Retired account results release their buffers instead of entering the cache.
pub fn process_completed_decodes(cx: &mut Cx, actions: &Actions) {
    for action in actions {
        if let Some(image_cache::AsyncImageLoad { image_path, result }) = action.downcast_ref() {
            if let Some(result) = result.borrow_mut().take() {
                let retired = cx.has_global::<ImageBudget>()
                    && cx
                        .get_global::<ImageBudget>()
                        .images
                        .iter()
                        .any(|image| &image.key == image_path && !image.scope.is_current());
                let result = if retired {
                    drop(result);
                    Err(ImageError::UnsupportedFormat)
                } else {
                    result
                };
                image_cache::process_async_image_load(cx, image_path, result);
            }
        }
    }
}

#[cfg(test)]
mod completion_tests {
    use super::*;
    use std::cell::RefCell;
    #[test]
    fn orphaned_decode_completes_and_retired_plaintext_never_enters_another_account_cache() {
        for retired in [false, true] {
            let mut cx = Cx::new(Box::new(|_, _| {}));
            let key = PathBuf::from("orphan.png");
            let mut cache = ImageCache::new();
            cache
                .map
                .insert(key.clone(), ImageCacheEntry::Loading(1, 1));
            cx.set_global(cache);
            cx.set_global(ImageBudget {
                images: vec![ImageLease {
                    scope: if retired {
                        crate::media_cache::MediaFetchScope::stale_for_test()
                    } else {
                        crate::media_cache::MediaFetchScope::capture()
                    },
                    key: key.clone(),
                    _permit: ImagePermit::reserve(24).unwrap(),
                    owners: vec![],
                    texture: None,
                    let_go: Vec::new(),
                }],
                ..Default::default()
            });
            let actions: ActionsBuf = vec![Box::new(image_cache::AsyncImageLoad {
                image_path: key.clone(),
                result: RefCell::new(Some(Ok(image_cache::ImageBuffer::new(
                    &[0, 0, 0, 255],
                    1,
                    1,
                )
                .unwrap()))),
            })];
            process_completed_decodes(&mut cx, &actions);
            assert_eq!(
                matches!(
                    cx.get_global::<ImageCache>().map.get(&key),
                    Some(ImageCacheEntry::Loaded(_))
                ),
                !retired
            );
            collect_images(&mut cx);
            assert!(cx.get_global::<ImageBudget>().images.is_empty());
        }
    }
    #[test]
    fn cancelling_viewer_observation_keeps_the_actual_pool_decoder_charged_until_it_finishes() {
        let cx = Cx::new(Box::new(|_, _| {}));
        let permit = ImagePermit::reserve(3072).unwrap();
        let (began, started) = std::sync::mpsc::sync_channel(1);
        let (release, wait) = std::sync::mpsc::sync_channel(1);
        let (done, finished) = std::sync::mpsc::sync_channel(1);
        let (result, observer) = std::sync::mpsc::sync_channel(1);
        let task = cx
            .task_pool()
            .submit(
                makepad_widgets::makepad_platform::thread::Class::Visible,
                move || {
                    began.send(()).unwrap();
                    wait.recv().unwrap();
                    let _ = result.send(permit);
                    done.send(()).unwrap();
                },
            )
            .unwrap();
        task.detach();
        started
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        drop(observer);
        assert!(IMAGE_WORKING.load(Ordering::Acquire) >= 3072);
        assert!(ImagePermit::reserve(IMAGE_WORKING_BYTES).is_err());
        release.send(()).unwrap();
        finished
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
    }
}
