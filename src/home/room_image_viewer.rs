use std::sync::{Arc, Mutex};

use makepad_widgets::*;
use matrix_sdk_ui::timeline::EventTimelineItem;
use matrix_sdk::{
    media::{MediaFormat, MediaRequestParameters},
    ruma::events::room::{message::MessageType, MediaSource},
};
use matrix_sdk::reqwest::StatusCode;

use crate::{media_cache::{error_to_media_cache_entry, MediaCacheEntry}, shared::image_viewer::ImageViewerError, sliding_sync::{submit_async_request, MatrixRequest}};

/// Fetches the full-size image for the image viewer.
///
/// The image viewer is already showing a thumbnail, so this returns nothing.
/// [`show_fetched_image_in_viewer`] will be called when the full image arrives.
pub fn fetch_full_image_for_viewer(media_source: MediaSource) {
    submit_async_request(MatrixRequest::FetchMedia {
        media_request: MediaRequestParameters {
            source: media_source,
            format: MediaFormat::File,
        },
        on_fetched: show_fetched_image_in_viewer,
        // this isn't used
        destination: Arc::new(Mutex::new(MediaCacheEntry::Requested)),
        update_sender: None,
    });
}

/// Gets the image's file name and size in bytes from an event timeline item.
pub fn get_image_name_and_filesize(event_tl_item: &EventTimelineItem) -> (String, u64) {
    if let Some(message) = event_tl_item.content().as_message() {
        match message.msgtype() {
            MessageType::Image(image_content) => {
                let name = image_content.filename().to_string();
                let size = image_content
                    .info
                    .as_ref()
                    .and_then(|info| info.size)
                    .map_or(0, u64::from);
                return (name, size);
            }
            MessageType::File(file_content) => {
                let name = file_content.filename().to_string();
                let size = file_content
                    .info
                    .as_ref()
                    .and_then(|info| info.size)
                    .map_or(0, u64::from);
                return (name, size);
            }
            _ => {}
        }
    }
    if let matrix_sdk_ui::timeline::TimelineItemContent::MsgLike(msg_like) = event_tl_item.content()
        && let matrix_sdk_ui::timeline::MsgLikeKind::Sticker(sticker) = &msg_like.kind
    {
        let content = sticker.content();
        let name = if content.body.is_empty() {
            "sticker".to_string()
        } else {
            content.body.clone()
        };
        let size = content.info.size.map_or(0, u64::from);
        return (name, size);
    }
    ("Unknown Image".to_string(), 0)
}

/// The result of the image viewer's request to fetch a full-size image.
#[derive(Clone, Debug)]
pub enum ImageViewerFetchAction {
    Loaded { source: matrix_sdk::ruma::OwnedMxcUri, scope: crate::media_cache::MediaFetchScope, data: Arc<[u8]> },
    Failed { source: matrix_sdk::ruma::OwnedMxcUri, scope: crate::media_cache::MediaFetchScope, error: ImageViewerError },
}

fn show_fetched_image_in_viewer(
    _destination: &Mutex<MediaCacheEntry>,
    request: MediaRequestParameters,
    data: matrix_sdk::Result<Vec<u8>>,
    _update_sender: Option<crate::timeline_updates::Sender>,
    scope: crate::media_cache::MediaFetchScope,
) {
    if !scope.is_current() { return; }
    let source = crate::shared::attachment_download::media_source_mxc(&request.source).clone();
    let action = match data {
        Ok(data) => {
            let data: Arc<[u8]> = data.into();
            if crate::memory_budget::admit_encoded(&data) { ImageViewerFetchAction::Loaded {source: source.clone(), scope, data} }
            else { ImageViewerFetchAction::Failed {source:source.clone(),scope,error:ImageViewerError::TooLarge} }
        },
        Err(e) => ImageViewerFetchAction::Failed {source, scope, error:
            match error_to_media_cache_entry(e, &request) {
                MediaCacheEntry::Failed(StatusCode::NOT_FOUND) => ImageViewerError::NotFound,
                MediaCacheEntry::Failed(StatusCode::INTERNAL_SERVER_ERROR) => ImageViewerError::ConnectionFailed,
                MediaCacheEntry::Failed(StatusCode::PARTIAL_CONTENT) => ImageViewerError::BadData,
                MediaCacheEntry::Failed(StatusCode::UNAUTHORIZED) => ImageViewerError::Unauthorized,
                _ => ImageViewerError::Unknown,
            }
        },
    };
    Cx::post_action(action);
}
