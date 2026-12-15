//! Inline composer draft attachments: clipboard extraction, off-UI-thread decoding/scaling,
//! and Linux/Wayland/X11 non-PNG clipboard fallback.

use std::{
    io::Cursor,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use makepad_widgets::{
    Cx, KeyCode, KeyEvent, SignalToUI, WidgetUid,
    image_cache::decode_image_from_data,
    makepad_platform::clipboard_read::{ClipboardContent, ClipboardImage},
};

use crate::sliding_sync::TimelineKind;

/// Maximum number of images that can be staged inline in a single composer message.
pub const MAX_STAGED_ATTACHMENTS: usize = 8;

/// Maximum encoded size for a single pasted image (32 MiB).
pub const MAX_CLIPBOARD_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

/// Maximum pixel count admitted during off-thread thumbnail decoding.
const MAX_DECODED_PIXELS: usize = 64 * 1024 * 1024;

/// Maximum side length (in pixels) of a composer chip thumbnail.
const DRAFT_THUMB_MAX_SIDE: usize = 96;

/// A single image staged in the composer's inline draft attachment strip.
#[derive(Clone, Debug)]
pub struct StagedAttachment {
    pub id: u64,
    pub filename: String,
    pub mime_type: String,
    pub size: u64,
    pub width: usize,
    pub height: usize,
    pub source: robius_file_picker::LocalFile,
    pub preview_bytes: Arc<[u8]>,
    pub thumb_png: Arc<[u8]>,
}

/// Async result posted back to the UI thread after off-thread clipboard staging completes.
#[derive(Clone, Debug)]
pub enum DraftAttachmentAction {
    Staged {
        epoch: u64,
        bar_uid: WidgetUid,
        timeline_kind: TimelineKind,
        paste_id: u64,
        is_speculative: bool,
        result: Result<Vec<StagedAttachment>, String>,
    },
}

/// Extracted image payload(s) from a `ClipboardContent`.
#[derive(Clone, Debug)]
pub enum ClipboardImageSource {
    Image(ClipboardImage),
    Paths(Vec<PathBuf>),
}

fn next_staged_attachment_id() -> u64 {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Returns `Some(hal_pastes_text)` if `ke` is a composer paste keystroke.
///
/// * `Some(true)`: the platform HAL also emits `Event::TextInput { was_paste: true }` if
///   the clipboard holds text (`Ctrl+V` / `Cmd+V` / Linux `Super+V`, and `Shift+Insert` on Windows).
/// * `Some(false)`: the platform HAL does NOT emit `Event::TextInput` (`Shift+Insert` on Wayland/macOS),
///   so `RoomInputBar` will insert `content.text` itself if no image is present.
pub fn classify_paste_keystroke(ke: &KeyEvent) -> Option<bool> {
    classify_paste_keystroke_for_platform(
        ke,
        cfg!(target_vendor = "apple"),
        cfg!(target_os = "windows"),
    )
}

fn classify_paste_keystroke_for_platform(
    ke: &KeyEvent,
    is_apple: bool,
    is_windows: bool,
) -> Option<bool> {
    if ke.is_repeat || ke.modifiers.alt {
        return None;
    }
    // 1. Standard Ctrl+V (Linux/Windows) or Cmd+V (macOS), PLUS Super+V (Linux/Omarchy).
    // On macOS, Ctrl+V has `control: true, logo: false`, so we check `logo` on Apple and
    // `control || logo` on non-Apple platforms (leaving macOS Emacs Ctrl+V untouched).
    let primary_v = if is_apple {
        ke.modifiers.logo
    } else {
        ke.modifiers.control || ke.modifiers.logo
    };
    if ke.key_code == KeyCode::KeyV && primary_v {
        return Some(true);
    }
    // 2. Shift+Insert (X11 / Wayland / Omarchy terminal & Windows universal paste).
    // Win32 HAL emits `input::text::PASTE` on Shift+Insert; Wayland/macOS HAL does not.
    if ke.key_code == KeyCode::Insert
        && ke.modifiers.shift
        && !ke.modifiers.control
        && !ke.modifiers.logo
    {
        return Some(is_windows);
    }
    None
}

/// Inspects `ClipboardContent` in strict priority order without bailing out when `content.text`
/// is non-empty:
/// 1. `content.image` (`Png` or `Rgba`)
/// 2. Raster image file paths in `content.files` (`text/uri-list` / `public.file-url`)
/// 3. `file://` raster image URIs in `content.text` (only when pointing to an existing regular file)
pub fn extract_clipboard_image_sources(content: &ClipboardContent) -> Option<ClipboardImageSource> {
    if let Some(image) = content.image.clone() {
        return Some(ClipboardImageSource::Image(image));
    }

    let file_paths: Vec<PathBuf> = content
        .files
        .iter()
        .filter_map(|file| {
            let path = PathBuf::from(&file.path);
            (path.is_absolute() && is_supported_raster_path(&path)).then_some(path)
        })
        .collect();
    if !file_paths.is_empty() {
        return Some(ClipboardImageSource::Paths(file_paths));
    }

    if let Some(text) = content.text.as_deref() {
        let mut uri_paths = Vec::new();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if !line.starts_with("file://") {
                return None;
            }
            let Ok(url) = url::Url::parse(line) else {
                return None;
            };
            let Ok(path) = url.to_file_path() else {
                return None;
            };
            if path.is_absolute() && is_supported_raster_path(&path) && path.is_file() {
                uri_paths.push(path);
            } else {
                return None;
            }
        }
        if !uri_paths.is_empty() {
            return Some(ClipboardImageSource::Paths(uri_paths));
        }
    }

    None
}

fn is_supported_raster_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(crate::utils::is_supported_raster_image_extension)
}

/// Spawns a background worker thread to decode, thumbnail, and stage `source`.
/// Returns `true` if the worker thread was spawned successfully.
pub fn spawn_stage_clipboard_source(
    epoch: u64,
    bar_uid: WidgetUid,
    timeline_kind: TimelineKind,
    paste_id: u64,
    source: ClipboardImageSource,
    max_count: usize,
) -> bool {
    std::thread::Builder::new()
        .name("clipboard-image".into())
        .spawn(move || {
            let result = stage_clipboard_source(source, max_count);
            if epoch == crate::account_session::epoch() {
                Cx::post_action(DraftAttachmentAction::Staged {
                    epoch,
                    bar_uid,
                    timeline_kind,
                    paste_id,
                    is_speculative: false,
                    result,
                });
                SignalToUI::set_ui_signal();
            }
        })
        .is_ok()
}

/// Spawns a Linux-only background worker that probes `wl-paste` (Wayland) or `arboard` (X11)
/// for non-PNG clipboard image formats (`image/webp`, `image/jpeg`, `image/gif`, `image/bmp`, etc.).
/// Returns `true` if the worker thread was spawned successfully.
#[cfg(target_os = "linux")]
pub fn spawn_stage_linux_clipboard_fallback(
    epoch: u64,
    bar_uid: WidgetUid,
    timeline_kind: TimelineKind,
    paste_id: u64,
) -> bool {
    std::thread::Builder::new()
        .name("clipboard-image".into())
        .spawn(move || {
            let result = read_linux_clipboard_image();
            if epoch == crate::account_session::epoch() {
                Cx::post_action(DraftAttachmentAction::Staged {
                    epoch,
                    bar_uid,
                    timeline_kind,
                    paste_id,
                    is_speculative: true,
                    result,
                });
                SignalToUI::set_ui_signal();
            }
        })
        .is_ok()
}

#[cfg(target_os = "linux")]
fn run_wl_paste_with_timeout(
    args: &[&str],
    max_bytes: u64,
    timeout: std::time::Duration,
) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;

    let mut child = Command::new("wl-paste")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;

    let stdout = child.stdout.take();
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("wl-paste-read".into())
        .spawn(move || {
            let mut buf = Vec::new();
            let res = if let Some(stdout) = stdout {
                stdout.take(max_bytes).read_to_end(&mut buf).map(|_| buf)
            } else {
                Ok(buf)
            };
            let _ = tx.send(res);
        });

    match rx.recv_timeout(timeout) {
        Ok(Ok(bytes)) => {
            let status = child.wait()?;
            if status.success() {
                Ok(bytes)
            } else {
                Err(std::io::Error::other("wl-paste exited with non-zero status"))
            }
        }
        Ok(Err(err)) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(err)
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "wl-paste timed out",
            ))
        }
    }
}

#[cfg(target_os = "linux")]
fn read_linux_clipboard_image() -> Result<Vec<StagedAttachment>, String> {
    use std::time::Duration;

    const WL_PASTE_TIMEOUT: Duration = Duration::from_millis(1500);
    const MIME_CANDIDATES: &[(&str, &str)] = &[
        ("image/png", "png"),
        ("image/webp", "webp"),
        ("image/jpeg", "jpg"),
        ("image/jpg", "jpg"),
        ("image/gif", "gif"),
        ("image/bmp", "bmp"),
        ("image/qoi", "qoi"),
    ];

    let mut try_arboard = true;
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        match run_wl_paste_with_timeout(&["--list-types"], 64 * 1024, WL_PASTE_TIMEOUT) {
            Ok(list_bytes) => {
                // `wl-paste` actually ran on Wayland: never fall through to X11-only arboard.
                try_arboard = false;
                let offered = String::from_utf8_lossy(&list_bytes);
                let offered_types: Vec<&str> = offered.lines().map(str::trim).collect();
                for &(mime, ext) in MIME_CANDIDATES {
                    if offered_types.iter().any(|t| t.eq_ignore_ascii_case(mime)) {
                        if let Ok(bytes) = run_wl_paste_with_timeout(
                            &["--no-newline", "--type", mime],
                            MAX_CLIPBOARD_IMAGE_BYTES + 1,
                            WL_PASTE_TIMEOUT,
                        ) {
                            if bytes.len() as u64 > MAX_CLIPBOARD_IMAGE_BYTES {
                                return Err("The pasted image exceeds the 32 MiB limit.".into());
                            }
                            if !bytes.is_empty() {
                                let normalized_mime =
                                    if mime == "image/jpg" { "image/jpeg" } else { mime };
                                let filename = format!(
                                    "pasted-image-{}.{ext}",
                                    chrono::Local::now().format("%Y%m%d-%H%M%S")
                                );
                                let staged = stage_encoded_image_bytes(
                                    filename,
                                    normalized_mime.to_string(),
                                    bytes,
                                )?;
                                return Ok(vec![staged]);
                            }
                        }
                        break;
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                // `wl-paste` is not installed; allow X11/XWayland arboard fallback.
                try_arboard = true;
            }
            Err(_) => {
                // `wl-paste` ran and returned empty/non-zero or timed out; do not touch XWayland.
                try_arboard = false;
            }
        }
    }

    if !try_arboard {
        return Ok(Vec::new());
    }

    // X11 / XWayland fallback via arboard (only when WAYLAND_DISPLAY is unset or wl-paste is NotFound).
    if let Ok(mut clipboard) = arboard::Clipboard::new()
        && let Ok(img) = clipboard.get_image()
        && img.width > 0
        && img.height > 0
    {
        let width = u32::try_from(img.width).map_err(|_| "Pasted image is too wide.".to_string())?;
        let height = u32::try_from(img.height).map_err(|_| "Pasted image is too tall.".to_string())?;
        let pixels = ::image::RgbaImage::from_raw(width, height, img.bytes.into_owned())
            .ok_or_else(|| "The pasted image has an unexpected size.".to_string())?;
        let mut out = Cursor::new(Vec::new());
        pixels
            .write_to(&mut out, ::image::ImageFormat::Png)
            .map_err(|e| format!("Failed to encode the pasted image: {e}"))?;
        let filename = format!(
            "pasted-image-{}.png",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let staged = stage_encoded_image_bytes(filename, "image/png".to_string(), out.into_inner())?;
        return Ok(vec![staged]);
    }

    Ok(Vec::new())
}

fn stage_clipboard_source(
    source: ClipboardImageSource,
    max_count: usize,
) -> Result<Vec<StagedAttachment>, String> {
    let limit = max_count.min(MAX_STAGED_ATTACHMENTS);
    if limit == 0 {
        return Ok(Vec::new());
    }
    match source {
        ClipboardImageSource::Image(image) => {
            let bytes = match image {
                ClipboardImage::Png(png) => (*png).clone(),
                ClipboardImage::Rgba { width, height, rgba } => {
                    let pixels = ::image::RgbaImage::from_raw(width, height, (*rgba).clone())
                        .ok_or_else(|| "The pasted image has an unexpected size.".to_string())?;
                    let mut out = Cursor::new(Vec::new());
                    pixels
                        .write_to(&mut out, ::image::ImageFormat::Png)
                        .map_err(|e| format!("Failed to encode the pasted image: {e}"))?;
                    out.into_inner()
                }
            };
            if bytes.is_empty() {
                return Err("The pasted image is empty.".into());
            }
            if bytes.len() as u64 > MAX_CLIPBOARD_IMAGE_BYTES {
                return Err("The pasted image exceeds the 32 MiB limit.".into());
            }
            let filename = format!(
                "pasted-image-{}.png",
                chrono::Local::now().format("%Y%m%d-%H%M%S")
            );
            Ok(vec![stage_encoded_image_bytes(
                filename,
                "image/png".to_string(),
                bytes,
            )?])
        }
        ClipboardImageSource::Paths(paths) => {
            let mut staged = Vec::new();
            for path in paths.into_iter().take(limit) {
                let meta = std::fs::metadata(&path)
                    .map_err(|e| format!("Failed to read pasted image {}: {e}", path.display()))?;
                if !meta.is_file() {
                    continue;
                }
                if meta.len() == 0 || meta.len() > MAX_CLIPBOARD_IMAGE_BYTES {
                    return Err(format!(
                        "Pasted image {} is empty or exceeds the 32 MiB limit.",
                        path.file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("image")
                    ));
                }
                let bytes = std::fs::read(&path)
                    .map_err(|e| format!("Failed to read pasted image {}: {e}", path.display()))?;
                let filename = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| {
                        format!(
                            "pasted-image-{}.png",
                            chrono::Local::now().format("%Y%m%d-%H%M%S")
                        )
                    });
                let mime_type = mime_guess::from_path(&path)
                    .first_raw()
                    .filter(|m| crate::utils::is_supported_raster_image_mimetype(m))
                    .unwrap_or("image/png")
                    .to_string();
                staged.push(stage_encoded_image_bytes(filename, mime_type, bytes)?);
            }
            Ok(staged)
        }
    }
}

/// Decodes `bytes`, builds a compact 96px max-side PNG thumbnail, and writes the original
/// bytes into a temporary `LocalFile` for upload.
pub fn stage_encoded_image_bytes(
    filename: String,
    mime_type: String,
    bytes: Vec<u8>,
) -> Result<StagedAttachment, String> {
    if bytes.is_empty() {
        return Err("The pasted image is empty.".into());
    }
    if bytes.len() as u64 > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err("The pasted image exceeds the 32 MiB limit.".into());
    }

    let (width, height, rgba) = decode_to_rgba(&bytes)
        .map_err(|e| format!("Unable to decode pasted image {filename}: {e}"))?;
    if width == 0 || height == 0 || width.saturating_mul(height) > MAX_DECODED_PIXELS {
        return Err(format!("Pasted image {filename} is empty or too large."));
    }

    let thumb_png = make_thumbnail_png(width, height, &rgba, DRAFT_THUMB_MAX_SIDE)?;
    let size = bytes.len() as u64;
    let source = robius_file_picker::LocalFile::from_bytes(&filename, Some(&mime_type), &bytes)
        .map_err(|e| format!("Failed to save pasted image: {e}"))?;

    Ok(StagedAttachment {
        id: next_staged_attachment_id(),
        filename,
        mime_type,
        size,
        width,
        height,
        source,
        preview_bytes: Arc::from(bytes),
        thumb_png: Arc::from(thumb_png),
    })
}

fn decode_to_rgba(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    if let Ok(decoded) = decode_image_from_data(bytes)
        && decoded.width > 0
        && decoded.height > 0
    {
        let pixel_count = decoded.width.saturating_mul(decoded.height);
        if pixel_count <= MAX_DECODED_PIXELS && decoded.data.len() >= pixel_count {
            let mut rgba = Vec::with_capacity(pixel_count * 4);
            for &p in &decoded.data[..pixel_count] {
                rgba.extend_from_slice(&[
                    (p >> 16) as u8,
                    (p >> 8) as u8,
                    p as u8,
                    (p >> 24) as u8,
                ]);
            }
            return Ok((decoded.width, decoded.height, rgba));
        }
    }
    let dyn_img = ::image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let rgba_img = dyn_img.to_rgba8();
    let (w, h) = (rgba_img.width() as usize, rgba_img.height() as usize);
    Ok((w, h, rgba_img.into_raw()))
}

fn make_thumbnail_png(
    width: usize,
    height: usize,
    rgba: &[u8],
    max_side: usize,
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return Err("No pixels available for thumbnail.".into());
    }
    let scale = (max_side as f64 / width.max(height) as f64).min(1.0);
    let w = ((width as f64 * scale).round() as usize).max(1);
    let h = ((height as f64 * scale).round() as usize).max(1);
    let pixels = if (w, h) == (width, height) {
        rgba[..width * height * 4].to_vec()
    } else {
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            let y0 = y * height / h;
            let y1 = (((y + 1) * height).div_ceil(h)).clamp(y0 + 1, height);
            for x in 0..w {
                let x0 = x * width / w;
                let x1 = (((x + 1) * width).div_ceil(w)).clamp(x0 + 1, width);
                let mut sum = [0u32; 4];
                for sy in y0..y1 {
                    let row = &rgba[(sy * width + x0) * 4..(sy * width + x1) * 4];
                    for px in row.chunks_exact(4) {
                        for c in 0..4 {
                            sum[c] += px[c] as u32;
                        }
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                for c in 0..4 {
                    out[(y * w + x) * 4 + c] = (sum[c] / n) as u8;
                }
            }
        }
        out
    };
    let thumb_img = ::image::RgbaImage::from_raw(w as u32, h as u32, pixels)
        .ok_or_else(|| "Failed to build thumbnail buffer.".to_string())?;
    let mut out = Cursor::new(Vec::new());
    thumb_img
        .write_to(&mut out, ::image::ImageFormat::Png)
        .map_err(|e| format!("Failed to encode thumbnail PNG: {e}"))?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_widgets::{KeyModifiers, makepad_platform::clipboard_read::ClipboardFile};

    fn key_event(key_code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent {
            key_code,
            is_repeat: false,
            modifiers,
            time: 0.0,
        }
    }

    #[test]
    fn paste_shortcuts_recognize_primary_v_linux_super_v_and_shift_insert_without_alt() {
        let ctrl = KeyModifiers { control: true, ..Default::default() };
        let logo = KeyModifiers { logo: true, ..Default::default() };
        let shift = KeyModifiers { shift: true, ..Default::default() };
        let alt_ctrl = KeyModifiers { control: true, alt: true, ..Default::default() };

        // Non-Apple Linux: Ctrl+V and Super+V both trigger paste.
        assert_eq!(
            classify_paste_keystroke_for_platform(&key_event(KeyCode::KeyV, ctrl), false, false),
            Some(true)
        );
        assert_eq!(
            classify_paste_keystroke_for_platform(&key_event(KeyCode::KeyV, logo), false, false),
            Some(true)
        );

        // Apple (macOS): Cmd+V triggers paste, but Emacs Ctrl+V does NOT.
        assert_eq!(
            classify_paste_keystroke_for_platform(&key_event(KeyCode::KeyV, logo), true, false),
            Some(true)
        );
        assert_eq!(
            classify_paste_keystroke_for_platform(&key_event(KeyCode::KeyV, ctrl), true, false),
            None
        );

        // Shift+Insert: Wayland/macOS HAL does NOT emit TextInput (`Some(false)`),
        // while Win32 HAL DOES emit TextInput (`Some(true)`).
        assert_eq!(
            classify_paste_keystroke_for_platform(&key_event(KeyCode::Insert, shift), false, false),
            Some(false)
        );
        assert_eq!(
            classify_paste_keystroke_for_platform(&key_event(KeyCode::Insert, shift), true, false),
            Some(false)
        );
        assert_eq!(
            classify_paste_keystroke_for_platform(&key_event(KeyCode::Insert, shift), false, true),
            Some(true)
        );

        // Alt modifier or key repeat is ignored.
        assert_eq!(
            classify_paste_keystroke_for_platform(&key_event(KeyCode::KeyV, alt_ctrl), false, false),
            None
        );
        let mut repeat = key_event(KeyCode::KeyV, ctrl);
        repeat.is_repeat = true;
        assert_eq!(classify_paste_keystroke_for_platform(&repeat, false, false), None);
    }

    #[test]
    fn clipboard_image_takes_priority_over_accompanying_file_path_text() {
        let png_path = std::env::temp_dir().join("shot.png");
        let png_path_str = png_path.to_string_lossy().into_owned();
        let png_with_text = ClipboardContent {
            supported: true,
            text: Some(png_path_str.clone()),
            image: Some(ClipboardImage::Png(Arc::new(vec![137, 80, 78, 71]))),
            files: Vec::new(),
        };
        assert!(matches!(
            extract_clipboard_image_sources(&png_with_text),
            Some(ClipboardImageSource::Image(ClipboardImage::Png(_)))
        ));

        let webp_path = std::env::temp_dir().join("shot.webp");
        let webp_path_str = webp_path.to_string_lossy().into_owned();
        let webp_url = url::Url::from_file_path(&webp_path)
            .expect("temp dir path should convert to a file URL")
            .to_string();
        let files_with_text = ClipboardContent {
            supported: true,
            text: Some(webp_path_str.clone()),
            image: None,
            files: vec![ClipboardFile {
                url: webp_url,
                path: webp_path_str,
            }],
        };
        assert!(matches!(
            extract_clipboard_image_sources(&files_with_text),
            Some(ClipboardImageSource::Paths(ref paths))
                if paths.as_slice() == std::slice::from_ref(&webp_path)
        ));

        let pure_text = ClipboardContent {
            supported: true,
            text: Some("hello world".into()),
            image: None,
            files: Vec::new(),
        };
        assert!(extract_clipboard_image_sources(&pure_text).is_none());

        // Plain path without file:// stays text paste.
        let plain_path = ClipboardContent {
            supported: true,
            text: Some(png_path_str),
            image: None,
            files: Vec::new(),
        };
        assert!(extract_clipboard_image_sources(&plain_path).is_none());
    }

    #[test]
    fn stage_encoded_image_bytes_creates_compact_thumbnail_for_large_png() {
        let img = ::image::RgbaImage::from_pixel(320, 160, ::image::Rgba([20, 140, 220, 255]));
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, ::image::ImageFormat::Png).unwrap();

        let staged = stage_encoded_image_bytes(
            "shot.png".into(),
            "image/png".into(),
            buf.into_inner(),
        )
        .unwrap();
        assert_eq!(staged.width, 320);
        assert_eq!(staged.height, 160);
        let thumb = ::image::load_from_memory(&staged.thumb_png).unwrap();
        assert_eq!(thumb.width(), 96);
        assert_eq!(thumb.height(), 48);
        assert!(staged.source.path().is_file());
    }
}
