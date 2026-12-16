//! A poll reuses the manager for its account and purpose. The async lock serializes
//! reads of that purpose. Retirement can fence the manager while a read is awaiting IO.
use super::Service;
use ::hagency::daemon::bridge::ManagementClient;
use ::hagency::native_owner::ManagementPackage;
use std::sync::{Arc, Mutex};
use tokio::sync::{Mutex as AsyncMutex, MutexGuard};

#[derive(Default)]
pub(super) struct PollSlot<T> {
    client: Mutex<Option<Arc<ManagementClient>>>,
    state: AsyncMutex<T>,
}

impl<T> PollSlot<T> {
    fn reusable(&self, remote: bool) -> Option<Arc<ManagementClient>> {
        self.client
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|client| {
                !client.is_retired()
                    && matches!(client.as_ref(), ManagementClient::Remote(_)) == remote
            })
            .cloned()
    }

    pub(super) fn retire(&self) {
        let client = self.client.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(client) = client {
            client.retire();
        }
    }

    pub(super) async fn request(&self) -> PollRequest<'_, T> {
        PollRequest {
            slot: self,
            state: self.state.lock().await,
            completed: false,
        }
    }
}

pub(super) struct PollRequest<'a, T> {
    slot: &'a PollSlot<T>,
    pub(super) state: MutexGuard<'a, T>,
    completed: bool,
}

impl<T: Default> PollRequest<'_, T> {
    pub(super) async fn manager(
        &mut self,
        service: &Service,
        package: impl FnOnce() -> ManagementPackage,
    ) -> Result<Arc<ManagementClient>, String> {
        service.verify_matrix(false).await?;
        let remote = service.daemon_home()?.is_some();
        if let Some(client) = self.slot.reusable(remote) {
            return Ok(client);
        }
        self.slot.retire();
        *self.state = T::default();
        let client = service.management(package()).await?;
        // SDK replacement takes the SDK slot before retiring poll clients.
        // Only read the atomic account fences while holding our publication lock.
        let mut slot = self.slot.client.lock().unwrap_or_else(|e| e.into_inner());
        if service.0.retired.load(std::sync::atomic::Ordering::Acquire)
            || service.0.epoch != crate::account_session::epoch()
            || service.0.client_revision != crate::sliding_sync::client_revision()
        {
            client.retire();
            return Err("matrix_account_changed".into());
        }
        if client.is_retired() {
            return Err("management_scope_changed".into());
        }
        *slot = Some(client.clone());
        Ok(client)
    }

    pub(super) fn complete(mut self, client: &ManagementClient) -> Result<(), String> {
        if client.is_retired() {
            return Err("management_scope_changed".into());
        }
        self.completed = true;
        Ok(())
    }
}

impl<T> Drop for PollRequest<'_, T> {
    fn drop(&mut self) {
        // Includes a cancelled status observer. A waiter still queued for this
        // purpose has no guard yet and cannot revoke the active poll.
        if !self.completed {
            self.slot.retire();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::hagency::native_owner::ManagementPermission;
    use crate::hagency::backend::retirement_tests::NativeFixture;

    #[tokio::test]
    async fn completed_polls_reuse_the_manager_and_cancelled_polls_retire_it() {
        let fixture = NativeFixture::new().await;
        let owner = fixture.open_detached().await.unwrap();
        let manager = ManagementClient::local(
            owner
                .management(ManagementPackage {
                    digest: "c".repeat(64),
                    instance: 1,
                    account_epoch: 1,
                    permissions: vec![ManagementPermission::ReadInbox],
                })
                .await
                .unwrap(),
        );
        let slot = PollSlot::<()>::default();
        *slot.client.lock().unwrap() = Some(manager.clone());

        slot.request().await.complete(&manager).unwrap();
        assert!(Arc::ptr_eq(&slot.reusable(false).unwrap(), &manager));
        assert!(
            slot.reusable(true).is_none(),
            "a daemon handoff needs a remote manager"
        );
        let active = slot.request().await;
        drop(active);
        assert!(manager.is_retired());
        assert!(slot.reusable(false).is_none());

        owner.shutdown().await;
        fixture.stop().await;
    }
}
