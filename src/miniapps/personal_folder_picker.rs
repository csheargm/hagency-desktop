//! A native folder selection never returns its path to Splash.
//!
//! The picker belongs to a confirmation that expires. It does not open after the
//! deadline, it closes itself when the deadline passes (macOS), and a folder chosen
//! after the deadline is dropped, so an expired review never gains a directory.
use rinx_miniapp_core::Lease;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const EXPIRED: &str = "provider_confirmation_expired";

/// How long the picker may stay open before `deadline`, or `None` once it has passed.
fn remaining(deadline: Instant, now: Instant) -> Option<Duration> {
    deadline.checked_duration_since(now).filter(|left| !left.is_zero())
}

/// A folder is kept only while the review it is for is still open.
#[cfg_attr(
    not(any(
        target_os = "macos",
        target_os = "windows",
        all(target_os = "linux", not(target_env = "ohos"))
    )),
    allow(dead_code)
)]
fn keep_choice(path: Option<PathBuf>, deadline: Instant, now: Instant) -> Option<PathBuf> {
    path.filter(|_| remaining(deadline, now).is_some())
}

pub(super) async fn choose(
    lease: Lease,
    account: String,
    deadline: Instant,
) -> Result<Option<PathBuf>, String> {
    lease.check(&account)?;
    if remaining(deadline, Instant::now()).is_none() {
        return Err(EXPIRED.into());
    }
    #[cfg(any(
        target_os = "macos",
        target_os = "windows",
        all(target_os = "linux", not(target_env = "ohos"))
    ))]
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let select = move || {
            let result = std::panic::catch_unwind(|| {
                lease.check(&account)?;
                let Some(left) = remaining(deadline, Instant::now()) else {
                    return Err(EXPIRED.to_owned());
                };
                let path = select_directory(left)?;
                lease.check(&account)?;
                Ok(keep_choice(path, deadline, Instant::now()))
            })
            .unwrap_or_else(|_| Err("personal_directory_picker_unavailable".into()));
            let _ = tx.send(result);
        };
        #[cfg(target_os = "macos")]
        {
            use makepad_apple_sys::*;
            let select = std::sync::Mutex::new(Some(select));
            unsafe {
                let block = objc_block!(move || {
                    if let Some(select) = select.lock().unwrap().take() {
                        select();
                    }
                });
                let queue: ObjcId = msg_send![class!(NSOperationQueue), mainQueue];
                let operation: ObjcId =
                    msg_send![class!(NSBlockOperation), blockOperationWithBlock: &block];
                let () = msg_send![queue, addOperation: operation];
            }
        }
        #[cfg(not(target_os = "macos"))]
        std::thread::spawn(select);
        rx.await
            .map_err(|_| "personal_directory_picker_unavailable".to_owned())?
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "windows",
        all(target_os = "linux", not(target_env = "ohos"))
    )))]
    Err("personal_directory_picker_unavailable".into())
}

#[cfg(target_os = "macos")]
fn select_directory(left: Duration) -> Result<Option<PathBuf>, String> {
    use makepad_apple_sys::*;
    unsafe {
        let panel: ObjcId = msg_send![class!(NSOpenPanel), openPanel];
        if panel == nil {
            return Err("personal_directory_picker_unavailable".into());
        }
        let () = msg_send![panel, setCanChooseFiles: NO];
        let () = msg_send![panel, setCanChooseDirectories: YES];
        let () = msg_send![panel, setAllowsMultipleSelection: NO];
        let () = msg_send![panel, setCanCreateDirectories: YES];
        // When the confirmation expires, the panel cancels itself. The request runs in
        // the modal panel's run loop mode (and the common modes), so it fires while
        // `runModal` is waiting. It retains the panel until it fires or is withdrawn.
        let modes: ObjcId = msg_send![class!(NSMutableArray), array];
        let () = msg_send![modes, addObject: NSRunLoopCommonModes];
        let () = msg_send![modes, addObject: str_to_nsstring("NSModalPanelRunLoopMode")];
        let () = msg_send![panel, performSelector: sel!(cancel:) withObject: nil afterDelay: left.as_secs_f64() inModes: modes];
        let response: i64 = msg_send![panel, runModal];
        // Withdraw a cancel that has not fired yet, so it never reaches a later panel.
        let () = msg_send![class!(NSObject), cancelPreviousPerformRequestsWithTarget: panel selector: sel!(cancel:) object: nil];
        match response {
            0 => Ok(None),
            1 => {
                let url: ObjcId = msg_send![panel, URL];
                if url == nil {
                    return Err("personal_directory_picker_unavailable".into());
                }
                let path: ObjcId = msg_send![url, path];
                if path == nil {
                    return Err("personal_directory_picker_unavailable".into());
                }
                Ok(Some(nsstring_to_string(path).into()))
            }
            _ => Err("personal_directory_picker_unavailable".into()),
        }
    }
}
#[cfg(any(
    target_os = "windows",
    all(target_os = "linux", not(target_env = "ohos"))
))]
fn select_directory(_left: Duration) -> Result<Option<PathBuf>, String> {
    // rfd's dialog cannot be closed from outside; a late choice is dropped by `keep_choice`.
    Ok(rfd::FileDialog::new().pick_folder())
}

pub(super) const fn supported() -> bool {
    cfg!(any(
        target_os = "macos",
        target_os = "windows",
        all(target_os = "linux", not(target_env = "ohos"))
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picker_lives_only_until_the_confirmation_expires() {
        let now = Instant::now();
        let deadline = now + Duration::from_secs(30);
        assert_eq!(remaining(deadline, now), Some(Duration::from_secs(30)));
        assert_eq!(remaining(deadline, deadline), None);
        assert_eq!(remaining(deadline, deadline + Duration::from_secs(1)), None);
        let folder = Some(PathBuf::from("/tmp/workspace"));
        assert_eq!(keep_choice(folder.clone(), deadline, now), folder);
        // A folder chosen after the review expired is dropped, not applied.
        assert_eq!(keep_choice(folder, deadline, deadline + Duration::from_millis(1)), None);
        assert_eq!(keep_choice(None, deadline, now), None);
    }
}
