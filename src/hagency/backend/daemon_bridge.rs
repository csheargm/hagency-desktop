//! Select custody from durable state (ADR-192), never socket liveness. On
//! macOS only the owner daemon executes: without its enrollment of the
//! account's registered root nothing runs, and setup is required.
use super::*;
use crate::hagency::hosting::{self, Execution};
use ::hagency::daemon::bridge::ControllerClient;
#[cfg(unix)]
use std::time::Duration;

/// Whether this computer runs an account's local Agents, and if not, why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalAgentHost {
    Here,
    /// The selected enrollment has a different identity.
    OtherAccount,
    /// Hosting is not set up for anyone here (or must be set up again).
    HostingNotSetUp,
}

impl LocalAgentHost {
    pub fn of(execution: &Execution) -> Self {
        match execution {
            Execution::InProcess | Execution::Daemon { .. } => Self::Here,
            Execution::Setup(hosting::SetupReason::OtherOwner) => Self::OtherAccount,
            Execution::Setup(_) => Self::HostingNotSetUp,
        }
    }

    /// The word the mini app receives when no local Agent runs here.
    pub fn need(self) -> Option<&'static str> {
        match self {
            Self::Here => None,
            Self::OtherAccount => Some("other_account"),
            Self::HostingNotSetUp => Some("hosting_setup"),
        }
    }
}

/// An attempt returns true when the owner was released or the account left.
#[cfg(unix)]
async fn retry_daemon_handoff<F, Fut>(mut attempt: F)
where
    F: FnMut() -> Fut + Send,
    Fut: std::future::Future<Output = Result<bool, String>> + Send,
{
    let mut warned = false;
    let result = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            match attempt().await {
                Ok(true) => return,
                Err(code) if !warned => {
                    makepad_widgets::warning!("Desktop owner handoff could not complete ({code}). Retrying.");
                    warned = true;
                }
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }).await;
    if result.is_err() && !warned {
        makepad_widgets::warning!("Desktop owner handoff did not complete within the registration window");
    }
}

impl Service {
    /// The enrollment helper calls this when native registration begins.
    /// A progress message alone grants nothing: wait for the durable
    /// assignment of this exact account before draining its Desktop owner.
    #[cfg(unix)]
    pub(in crate::hagency) fn request_current_daemon_handoff(account: &hosting::Account) {
        let service = super::CURRENT.lock().ok().and_then(|slot| {
            slot.as_ref().filter(|service| service.0.origin == account.origin && service.0.owner == account.owner).cloned()
        });
        let Some(service) = service else { return };
        crate::sliding_sync::backend_runtime().spawn(async move {
            retry_daemon_handoff(move || {
                let service = service.clone();
                async move {
                    if service.check().is_err() {
                        return Ok(true);
                    }
                    if service.daemon_home()?.is_none() {
                        return Ok(false);
                    }
                    service.remote_client().await.map(|remote| remote.is_some())
                }
            }).await;
        });
    }
    pub(super) fn execution(&self) -> Result<Execution, String> {
        hosting::execution(&self.0.locations, &self.0.origin, &self.0.owner)
    }

    /// Where this account's local Agents can run on this computer. The
    /// daemon hosts the account here or, where no daemon ships, this process
    /// does. An account that only manages from this computer has nothing
    /// here to run a local Agent.
    pub fn local_agent_host(&self) -> Result<LocalAgentHost, String> {
        Ok(LocalAgentHost::of(&self.execution()?))
    }

    pub(super) fn local_management_only(&self) -> Result<bool, String> {
        match self.execution()? {
            Execution::InProcess => Ok(false),
            Execution::Setup(_) => Ok(true),
            Execution::Daemon { .. } => Err("owner_daemon_management_required".into()),
        }
    }

    /// The daemon home when the daemon hosts this owner.
    pub(super) fn daemon_home(&self) -> Result<Option<PathBuf>, String> {
        Ok(match self.execution()? {
            Execution::Daemon { home } => Some(home),
            Execution::InProcess | Execution::Setup(_) => None,
        })
    }

    /// [`Self::daemon_home`] for an account without a current service.
    pub(super) fn daemon_home_for(origin: &str, owner: &str) -> Result<Option<PathBuf>, String> {
        let locations = hosting::Locations::system()?;
        Ok(match hosting::execution(&locations, origin, owner)? {
            Execution::Daemon { home } => Some(home),
            Execution::InProcess | Execution::Setup(_) => None,
        })
    }

    /// Stop any in-process executor before attaching to the daemon. Repeated
    /// calls retain a failed drain. `Ok(None)` means this process serves the
    /// account: it executes only where no daemon ships; on macOS an account
    /// the daemon does not host gets a management-only owner (see
    /// `native_owner`), so permission and Agent requests keep working.
    pub(super) async fn remote_client(&self) -> Result<Option<Arc<ControllerClient>>, String> {
        self.check()?;
        let home = match self.execution()? {
            Execution::Daemon { home } => home,
            _ => {
                if self
                    .0
                    .remote
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .is_some()
                {
                    self.retire();
                    return Err("native_owner_restart_required".into());
                }
                return Ok(None);
            }
        };
        self.release_local_for_daemon().await?;
        self.check()?;
        if self.daemon_home()?.as_ref() != Some(&home) {
            return Err("daemon_owner_assignment_changed".into());
        }
        let mut slot = self.0.remote.lock().unwrap_or_else(|p| p.into_inner());
        Ok(Some(
            slot.get_or_insert_with(|| {
                ControllerClient::new(
                    home,
                    self.0.owner.clone(),
                    self.0.origin.clone(),
                    self.0.epoch + 1,
                )
            })
            .clone(),
        ))
    }

    /// Drain accepted activation before taking the native lock: its task needs
    /// that lock to finish. Keep both task and owner in their slots across a
    /// cancelled waiter or failed drain. Completed selections also own the
    /// canonical registry writer, even after the native owner has suspended.
    pub(super) async fn release_local_for_daemon(&self) -> Result<(), String> {
                let mut activation = self.0.activation.lock().await;
                if matches!(*activation, super::adoption::ActivationTask::Running(_)) {
            let _ = Self::await_activation(&mut activation).await;
        }
        let mut native = self.0.native.lock().await;
        let registered = self
            .0
            .native_retirement
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let owner = native.as_ref().cloned().or(registered);
        if let Some(owner) = &owner {
            owner.retire();
        }
                {
            self.0.allocations.retire();
            self.0.allocations.drain().await;
        }
        #[cfg(feature = "shared-execution")]
        {
            self.0.shared.retire();
            self.0.shared.drain().await;
        }
        if let Some(owner) = owner {
            self.close_native_owner(&owner).await?;
            native.take();
            self.0
                .native_retirement
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take();
        }
                {
            self.0.current_initialization.lock()
                .map_err(|_| "management_unavailable")?.take();
            *activation = super::adoption::ActivationTask::Empty;
            self.0.setup_pending.store(false, std::sync::atomic::Ordering::Release);
        }
        Ok(())
    }

    /// The signed-in account (server origin and owner) this service pins.
    pub fn account(&self) -> Result<hosting::Account, String> {
        self.check()?;
        Ok(hosting::Account {
            origin: self.0.origin.clone(),
            owner: self.0.owner.clone(),
        })
    }

    pub(super) fn watch_daemon_assignment(&self) {
        let weak = Arc::downgrade(&self.0);
        crate::sliding_sync::backend_runtime().spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                let Some(inner) = weak.upgrade() else { break };
                let service = Service(inner);
                if service.check().is_err() {
                    break;
                }
                if service.daemon_home().ok().flatten().is_some() {
                    let _ = service.remote_client().await;
                }
            }
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn daemon_handoff_retries_a_failed_release_and_stops_after_success() {
        let mut attempts = 0;
        retry_daemon_handoff(|| {
            attempts += 1;
            std::future::ready(match attempts {
                1 => Ok(false),
                2 => Err("native_owner_drain_required".into()),
                3 => Ok(true),
                _ => panic!("successful handoff should end the loop"),
            })
        }).await;
        assert_eq!(attempts, 3);
    }
}
