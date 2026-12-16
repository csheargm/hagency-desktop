//! One serial account-owned catalog worker shared across panels/windows in this
//! process. Never block the native event loop on GitHub or share pending
//! results between Matrix accounts; the on-disk `.lock` still excludes other
//! processes from concurrent writes.
use makepad_widgets::SignalToUI;
use rinx_miniapp_catalog::{Client, Consent, Snapshot, VerifiedBundle};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        mpsc::{self, Receiver, Sender},
    },
};

pub enum Command {
    Refresh,
    Install(Consent),
    Open(Consent),
    Remove(String),
    Record(String),
}
pub enum Outcome {
    Updated,
    Opened(VerifiedBundle),
}
pub struct Reply {
    pub job: u64,
    pub snapshot: Snapshot,
    pub result: Result<Outcome, String>,
}

enum WorkItem {
    Run {
        subscriber_id: u64,
        job: u64,
        command: Command,
    },
    CheckIdle,
}

struct SharedState {
    ready: bool,
    dead: bool,
    latest_snapshot: Snapshot,
    next_subscriber: u64,
    subscribers: HashMap<u64, Sender<Reply>>,
}

struct SharedWorker {
    send: Sender<WorkItem>,
    state: Arc<Mutex<SharedState>>,
}

// Always lock REGISTRY before any SharedWorker.state mutex to avoid deadlock.
static REGISTRY: LazyLock<Mutex<HashMap<PathBuf, Arc<SharedWorker>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn normalize_root(root: &Path) -> PathBuf {
    // Pure lexical normalization: Worker::new runs on the UI thread and must
    // never perform blocking filesystem I/O here.
    let mut out = PathBuf::new();
    for component in root.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if matches!(out.components().next_back(), Some(std::path::Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(component.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub struct Worker {
    id: u64,
    shared: Arc<SharedWorker>,
    pub receive: Receiver<Reply>,
}

impl Worker {
    pub fn new(root: PathBuf) -> Self {
        Self::connect(root, |root, platform| Client::production(root, platform))
    }

    pub(super) fn connect<F>(root: PathBuf, factory: F) -> Self
    where
        F: FnOnce(PathBuf, &str) -> Result<Client, String> + Send + 'static,
    {
        let key = normalize_root(&root);
        let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = registry.get(&key).cloned() {
            let mut state = existing.state.lock().unwrap_or_else(|e| e.into_inner());
            if !state.dead {
                let id = state.next_subscriber;
                state.next_subscriber += 1;
                let (tx, receive) = mpsc::channel();
                if state.ready {
                    let _ = tx.send(Reply {
                        job: 0,
                        snapshot: state.latest_snapshot.clone(),
                        result: Ok(Outcome::Updated),
                    });
                }
                state.subscribers.insert(id, tx);
                drop(state);
                return Self {
                    id,
                    shared: existing,
                    receive,
                };
            }
            registry.remove(&key);
        }

        let (send, commands) = mpsc::channel::<WorkItem>();
        let (tx, receive) = mpsc::channel::<Reply>();
        let mut subscribers = HashMap::new();
        subscribers.insert(1, tx);
        let state = Arc::new(Mutex::new(SharedState {
            ready: false,
            dead: false,
            latest_snapshot: Snapshot::default(),
            next_subscriber: 2,
            subscribers,
        }));
        let shared = Arc::new(SharedWorker {
            send,
            state: Arc::clone(&state),
        });
        let weak = Arc::downgrade(&shared);
        registry.insert(key.clone(), Arc::clone(&shared));
        drop(registry);

        std::thread::spawn(move || {
            let platform = std::env::consts::OS;
            let mut client = match factory(root, platform) {
                Ok(client) => client,
                Err(error) => {
                    let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
                    if registry
                        .get(&key)
                        .is_some_and(|e| weak.upgrade().is_some_and(|w| Arc::ptr_eq(e, &w)))
                    {
                        registry.remove(&key);
                    }
                    let subscribers = {
                        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                        guard.dead = true;
                        std::mem::take(&mut guard.subscribers)
                    };
                    drop(registry);
                    for tx in subscribers.into_values() {
                        let _ = tx.send(Reply {
                            job: 0,
                            snapshot: Snapshot::default(),
                            result: Err(error.clone()),
                        });
                    }
                    SignalToUI::set_ui_signal();
                    return;
                }
            };

            let initial = client.snapshot();
            let senders: Vec<Sender<Reply>> = {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                guard.ready = true;
                guard.latest_snapshot = initial.clone();
                guard.subscribers.values().cloned().collect()
            };
            for tx in senders {
                let _ = tx.send(Reply {
                    job: 0,
                    snapshot: initial.clone(),
                    result: Ok(Outcome::Updated),
                });
            }
            SignalToUI::set_ui_signal();

            while let Ok(item) = commands.recv() {
                match item {
                    WorkItem::CheckIdle => {
                        let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
                        let should_exit = {
                            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                            if guard.subscribers.is_empty() {
                                guard.dead = true;
                                true
                            } else {
                                false
                            }
                        };
                        if should_exit {
                            if registry
                                .get(&key)
                                .is_some_and(|e| weak.upgrade().is_some_and(|w| Arc::ptr_eq(e, &w)))
                            {
                                registry.remove(&key);
                            }
                            // Drop the client (and its OS file lock) before releasing REGISTRY
                            // so a subsequent connect on the same root never races `.lock`.
                            drop(client);
                            drop(registry);
                            return;
                        }
                    }
                    WorkItem::Run {
                        subscriber_id,
                        job,
                        command,
                    } => {
                        let result = match command {
                            Command::Refresh => {
                                client.refresh();
                                Ok(Outcome::Updated)
                            }
                            Command::Install(consent) => {
                                client.install(&consent).map(|_| Outcome::Updated)
                            }
                            Command::Open(consent) => client.open(&consent).map(Outcome::Opened),
                            Command::Remove(id) => client.remove(&id).map(|_| Outcome::Updated),
                            Command::Record(id) => {
                                client.record_open(&id).map(|_| Outcome::Updated)
                            }
                        };
                        let snapshot = client.snapshot();
                        let (target, others) = {
                            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                            guard.latest_snapshot = snapshot.clone();
                            let target = guard.subscribers.get(&subscriber_id).cloned();
                            let others = if result.is_ok() {
                                guard
                                    .subscribers
                                    .iter()
                                    .filter(|&(&id, _)| id != subscriber_id)
                                    .map(|(_, tx)| tx.clone())
                                    .collect()
                            } else {
                                Vec::new()
                            };
                            (target, others)
                        };
                        if let Some(tx) = target {
                            let _ = tx.send(Reply {
                                job,
                                snapshot: snapshot.clone(),
                                result,
                            });
                        }
                        for tx in others {
                            let _ = tx.send(Reply {
                                job: 0,
                                snapshot: snapshot.clone(),
                                result: Ok(Outcome::Updated),
                            });
                        }
                        SignalToUI::set_ui_signal();
                    }
                }
            }
        });

        Self {
            id: 1,
            shared,
            receive,
        }
    }

    pub fn request(&self, job: u64, command: Command) -> Result<(), String> {
        if self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).dead {
            return Err("App Hub worker stopped; reopen Mini apps".into());
        }
        self.shared
            .send
            .send(WorkItem::Run {
                subscriber_id: self.id,
                job,
                command,
            })
            .map_err(|_| "App Hub worker stopped; reopen Mini apps".into())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let empty = {
            let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            state.subscribers.remove(&self.id);
            state.subscribers.is_empty()
        };
        if empty {
            let _ = self.shared.send.send(WorkItem::CheckIdle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rinx_miniapp_catalog::{Source, hub::HubKey};
    use std::time::Duration;

    fn local_worker(root: PathBuf, source_dir: PathBuf, anchor: String) -> Worker {
        Worker::connect(root, move |root, platform| {
            Client::new(root, Source::Directory(source_dir), anchor, platform)
        })
    }

    fn recv(worker: &Worker) -> Reply {
        worker
            .receive
            .recv_timeout(Duration::from_secs(5))
            .expect("worker reply")
    }

    #[test]
    fn multiple_panels_share_one_account_worker_without_lock_collision() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("account-a");
        let source = dir.path().join("hub");
        std::fs::create_dir_all(&source).unwrap();
        let anchor = HubKey::generate().public_hex();

        let w1 = local_worker(root.clone(), source.clone(), anchor.clone());
        assert!(recv(&w1).result.is_ok());

        // Second panel/window for the same account attaches to the same worker and lock.
        let w2 = local_worker(root.clone(), source.clone(), anchor.clone());
        assert!(recv(&w2).result.is_ok());

        // Recording on w1 persists and broadcasts updated snapshot to w2.
        w1.request(1, Command::Record("rinx.article-editor".into())).unwrap();
        let r1 = recv(&w1);
        assert_eq!(r1.job, 1);
        assert!(r1.result.is_ok());
        assert_eq!(r1.snapshot.recent, ["rinx.article-editor"]);
        let r2 = recv(&w2);
        assert_eq!(r2.job, 0);
        assert!(r2.result.is_ok());
        assert_eq!(r2.snapshot.recent, ["rinx.article-editor"]);

        // Dropping both handles releases the OS file lock so another process can open it.
        drop(w1);
        drop(w2);
        let mut unlocked = false;
        for _ in 0..50 {
            if Client::new(
                root.clone(),
                Source::Directory(source.clone()),
                anchor.clone(),
                "macos",
            )
            .is_ok()
            {
                unlocked = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(unlocked, "dropping last worker must release library .lock");
    }

    #[test]
    fn external_lock_fails_cleanly_and_reconnect_recovers_after_release() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("account-locked");
        let source = dir.path().join("hub");
        std::fs::create_dir_all(&source).unwrap();
        let anchor = HubKey::generate().public_hex();

        // Simulate another Rinx process holding the library lock.
        let external = Client::new(
            root.clone(),
            Source::Directory(source.clone()),
            anchor.clone(),
            "macos",
        )
        .unwrap();

        let w1 = local_worker(root.clone(), source.clone(), anchor.clone());
        let err = recv(&w1).result.err().expect("external lock must be reported");
        assert!(err.contains("Another Rinx window is using this app library"), "{err}");
        drop(w1);

        // External process exits and releases `.lock`; reconnecting recovers cleanly.
        drop(external);
        let w2 = local_worker(root, source, anchor);
        assert!(recv(&w2).result.is_ok());
    }

    #[test]
    fn separate_accounts_never_share_worker_or_lock() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("hub");
        std::fs::create_dir_all(&source).unwrap();
        let anchor = HubKey::generate().public_hex();

        let root_a = dir.path().join("account-a");
        let root_b = dir.path().join("account-b");
        let external_a = Client::new(
            root_a.clone(),
            Source::Directory(source.clone()),
            anchor.clone(),
            "macos",
        )
        .unwrap();

        // Account A is locked externally, while account B works independently.
        let wa = local_worker(root_a, source.clone(), anchor.clone());
        let wb = local_worker(root_b, source, anchor);
        assert!(recv(&wa).result.is_err());
        assert!(recv(&wb).result.is_ok());
        drop(external_a);
    }
}
