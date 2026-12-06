//! The server's record of a message sent again (ADR 0016, rule 6). A new
//! message sent again names the one it was sent for in its content, which
//! only the devices of its sender that read it can use. Once its send has
//! returned its event ID, the client also tells the server: the server keeps
//! one record for a message and an Agent, and lists the message as sent
//! again (`sentAgain`) on its sender's rows, on every device. The name in
//! the content stays as it was; a server without the record keeps to it.

use crate::hagency::permission_failure::{PermissionFailure, Recovery};
use serde_json::Value;
use std::collections::VecDeque;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

/// A new message sent again: the message it was sent for, and the Agents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub room: String,
    pub original: String,
    pub copy: String,
    pub agents: Vec<String>,
}

/// What an answer of the server means for a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Recorded, now or by an earlier try.
    Recorded,
    /// A server without the record, or an owner's service from before it:
    /// the name in the new message is all there is, as before.
    Unknown,
    /// Refused as malformed: a fault of this client's, logged.
    Refused,
    /// No answer, or one that a later try can change: tried again.
    Later,
    /// Something a try cannot change while the app runs, as a sign-in that
    /// ended. A restart tells the server again (`copy_sent`).
    Dropped,
}

/// What `result`, the answer to a link, means for it.
fn answer(result: &Result<Value, PermissionFailure>) -> Answer {
    let Err(error) = result else {
        return Answer::Recorded;
    };
    // An owner's service that cannot read the command refuses it so.
    if error.code == "invalid_management_arguments" {
        return Answer::Unknown;
    }
    match (error.status, error.recovery()) {
        (Some(404 | 405 | 501), _) => Answer::Unknown,
        (Some(400), _) => Answer::Refused,
        (_, Recovery::Transient | Recovery::Service) => Answer::Later,
        _ => Answer::Dropped,
    }
}

/// How long a link waits after its `tries`-th try got no answer: 5 seconds,
/// doubled for each further try, at most 5 minutes.
fn pause(tries: u32) -> Duration {
    Duration::from_secs(
        5u64.saturating_mul(1 << tries.saturating_sub(1).min(6))
            .min(300),
    )
}

/// Tells the server of `link` through `post`, again after `pause` for as
/// long as the answer is `Later`. Returns the answer that settles it.
async fn tell<F, Fut>(link: &Link, post: F, pause: impl Fn(u32) -> Duration) -> Answer
where
    F: Fn(Link) -> Fut,
    Fut: Future<Output = Result<Value, PermissionFailure>>,
{
    let mut tries = 0;
    loop {
        let answer = answer(&post(link.clone()).await);
        if answer != Answer::Later {
            return answer;
        }
        tries += 1;
        tokio::time::sleep(pause(tries)).await;
    }
}

/// How many new messages the record keeps; past that, the oldest goes.
const KEPT: usize = 1024;

/// The links this client has told the server of, or tells it of now.
#[derive(Default)]
struct Links {
    /// Each by its room and new message.
    told: VecDeque<(String, String)>,
    /// The account session (`account_session::epoch`) in which the server
    /// was found to keep no such record.
    unknown_in: Option<u64>,
}

impl Links {
    const fn new() -> Self {
        Self {
            told: VecDeque::new(),
            unknown_in: None,
        }
    }

    /// Whether to tell the server of `link` now, in the account session
    /// `epoch`: not when it is told of, or was, while the app runs, nor when
    /// the server keeps no such record.
    fn begin(&mut self, link: &Link, epoch: u64) -> bool {
        if self.unknown_in == Some(epoch)
            || self
                .told
                .iter()
                .any(|(room, copy)| *room == link.room && *copy == link.copy)
        {
            return false;
        }
        if self.told.len() >= KEPT {
            self.told.pop_front();
        }
        self.told.push_back((link.room.clone(), link.copy.clone()));
        true
    }

    /// A link whose telling stopped before an answer settled it, as when the
    /// account session closed: the next read of its new message tells it.
    fn forget(&mut self, link: &Link) {
        self.told
            .retain(|(room, copy)| !(*room == link.room && *copy == link.copy));
    }
}

static LINKS: Mutex<Links> = Mutex::new(Links::new());

fn links() -> std::sync::MutexGuard<'static, Links> {
    LINKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Clears account-scoped sent-again link state on account switch or logout.
pub(crate) fn clear() {
    let mut state = links();
    state.told.clear();
    state.unknown_in = None;
}

/// The user's message `original` of `room` was sent again to `agents` as
/// `copy`, which the server returned: from the send queue as its send
/// returns, or from a timeline that reads it, also after a restart. Tells
/// the server once while the app runs; a restart tells it again, which
/// changes nothing it keeps. A new message that names no Agents, as one
/// from before they were named, is not told of.
pub fn copy_sent<'a>(
    room: &str,
    original: &str,
    copy: &str,
    agents: impl IntoIterator<Item = &'a str>,
) {
    let link = Link {
        room: room.to_owned(),
        original: original.to_owned(),
        copy: copy.to_owned(),
        agents: agents.into_iter().map(str::to_owned).collect(),
    };
    if link.agents.is_empty() || !links().begin(&link, crate::account_session::epoch()) {
        return;
    }
    start(link);
}

#[cfg(not(test))]
fn start(link: Link) {
    /// Forgets its link unless the telling settled it.
    struct Unsettled(Option<Link>);
    impl Drop for Unsettled {
        fn drop(&mut self) {
            if let Some(link) = self.0.take() {
                links().forget(&link);
            }
        }
    }
    let epoch = crate::account_session::epoch();
    let _telling = crate::account_session::spawn(async move {
        let mut unsettled = Unsettled(Some(link.clone()));
        match tell(&link, post, pause).await {
            Answer::Unknown => {
                links().unknown_in = Some(epoch);
            }
            Answer::Refused => {
                makepad_widgets::error!(
                    "BUG: the server refused the link of a message sent again in {}.",
                    link.room
                );
            }
            Answer::Recorded | Answer::Dropped | Answer::Later => {}
        }
        unsettled.0 = None;
    });
}

#[cfg(not(test))]
async fn post(link: Link) -> Result<Value, PermissionFailure> {
    let service =
        crate::hagency::backend::Service::for_current().map_err(PermissionFailure::from)?;
    tokio::time::timeout(
        Duration::from_secs(30),
        service.record_sent_again(link.room, link.original, link.copy, link.agents),
    )
    .await
    .unwrap_or_else(|_| Err(PermissionFailure::from("permission_query_timeout")))
}

/// The links started while the tests run. Each test keeps to rooms of its own.
#[cfg(test)]
static STARTED: Mutex<Vec<Link>> = Mutex::new(Vec::new());

#[cfg(test)]
fn start(link: Link) {
    STARTED.lock().unwrap().push(link);
}

/// The links started for `room`.
#[cfg(test)]
pub(crate) fn test_started(room: &str) -> Vec<Link> {
    STARTED
        .lock()
        .unwrap()
        .iter()
        .filter(|link| link.room == room)
        .cloned()
        .collect()
}

/// As if the app started again, for `room`: nothing of it was told.
#[cfg(test)]
pub(crate) fn test_restart(room: &str) {
    links().told.retain(|(told, _)| told != room);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn link(copy: &str) -> Link {
        Link {
            room: "!room:x".into(),
            original: "$first".into(),
            copy: copy.into(),
            agents: vec!["@first:x".into()],
        }
    }

    fn failure(status: u16, code: &str) -> Result<Value, PermissionFailure> {
        Err(PermissionFailure {
            status: Some(status),
            code: code.into(),
        })
    }

    /// The server as its contract has it: one record for a message and an
    /// Agent, which keeps the first new message's ID.
    #[derive(Default)]
    struct Server(Mutex<HashMap<(String, String, String), String>>);

    impl Server {
        fn record(&self, link: &Link) -> Result<Value, PermissionFailure> {
            let mut kept = self.0.lock().unwrap();
            for agent in &link.agents {
                kept.entry((link.room.clone(), link.original.clone(), agent.clone()))
                    .or_insert_with(|| link.copy.clone());
            }
            Ok(json!({"recorded": link.agents, "observedAtMs": 1}))
        }
    }

    #[tokio::test]
    async fn a_link_is_told_once_and_kept_as_one_record_across_a_restart() {
        let server = Server::default();
        let posts = AtomicUsize::new(0);
        // The first try gets no answer, the second is recorded.
        let post = |link: Link| {
            let tries = posts.fetch_add(1, Ordering::SeqCst);
            let answer = if tries == 0 {
                failure(503, "server_unavailable")
            } else {
                server.record(&link)
            };
            async move { answer }
        };
        let mut links = Links::default();
        assert!(links.begin(&link("$copy"), 1));
        assert_eq!(
            tell(&link("$copy"), post, |_| Duration::ZERO).await,
            Answer::Recorded
        );
        assert_eq!(posts.load(Ordering::SeqCst), 2);
        // Read again, from the timeline after the send queue: not told again.
        assert!(!links.begin(&link("$copy"), 1));
        // After a restart the record is empty, and the timeline that reads it
        // tells the server again: it keeps the one record it has.
        let mut restarted = Links::default();
        assert!(restarted.begin(&link("$copy"), 2));
        assert_eq!(
            tell(
                &link("$copy"),
                |link: Link| {
                    let answer = server.record(&link);
                    async move { answer }
                },
                |_| Duration::ZERO
            )
            .await,
            Answer::Recorded
        );
        let key = (
            "!room:x".to_owned(),
            "$first".to_owned(),
            "@first:x".to_owned(),
        );
        assert_eq!(server.0.lock().unwrap().len(), 1);
        assert_eq!(server.0.lock().unwrap()[&key], "$copy");
        // Another new message for the same message is told of on its own;
        // the server keeps the first.
        assert!(restarted.begin(&link("$second_copy"), 2));
        assert_eq!(
            server.record(&link("$second_copy")).unwrap()["recorded"],
            json!(["@first:x"])
        );
        assert_eq!(server.0.lock().unwrap()[&key], "$copy");
        // A telling cut off before its answer is told again at the next read.
        restarted.forget(&link("$second_copy"));
        assert!(restarted.begin(&link("$second_copy"), 2));
    }

    #[tokio::test]
    async fn a_server_without_the_record_is_asked_once_and_the_name_alone_is_kept() {
        let posts = AtomicUsize::new(0);
        let post = |_: Link| {
            posts.fetch_add(1, Ordering::SeqCst);
            async { failure(404, "not_found") }
        };
        assert_eq!(
            tell(&link("$copy"), post, |_| Duration::ZERO).await,
            Answer::Unknown
        );
        assert_eq!(posts.load(Ordering::SeqCst), 1);
        // No other link is told of in that account session; another asks again.
        let mut links = Links::default();
        links.unknown_in = Some(1);
        assert!(!links.begin(&link("$other_copy"), 1));
        assert!(links.begin(&link("$other_copy"), 2));
        // An owner's service from before the command refuses to read it.
        assert_eq!(
            answer(&failure(400, "invalid_management_arguments")),
            Answer::Unknown
        );
        // The server refused what this client sent: a fault, not tried again.
        for code in [
            "invalid_room",
            "invalid_event",
            "invalid_agents",
            "invalid_management_payload",
        ] {
            assert_eq!(answer(&failure(400, code)), Answer::Refused, "{code}");
        }
        // No answer, or one a later try can change: tried again.
        assert_eq!(
            answer(&Err(PermissionFailure::from("permission_query_timeout"))),
            Answer::Later
        );
        assert_eq!(answer(&failure(503, "server_unavailable")), Answer::Later);
        assert_eq!(
            answer(&failure(409, "management_scope_changed")),
            Answer::Later
        );
        assert_eq!(
            answer(&Err(PermissionFailure::from("owner_daemon_unavailable"))),
            Answer::Later
        );
        // A sign-in that ended, or no access: not while the app runs.
        assert_eq!(answer(&failure(401, "sign_in_required")), Answer::Dropped);
        assert_eq!(
            answer(&failure(403, "management_permission_required")),
            Answer::Dropped
        );
        assert_eq!(
            answer(&Ok(json!({"recorded": [], "observedAtMs": 1}))),
            Answer::Recorded
        );
        // The pause grows to five minutes.
        assert_eq!(
            [1, 2, 3, 7, 40].map(pause),
            [5, 10, 20, 300, 300].map(Duration::from_secs)
        );
    }
}
