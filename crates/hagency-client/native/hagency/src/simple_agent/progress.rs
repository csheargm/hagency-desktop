//! Which setup step is running or failed last, so a button can show one live
//! progress line and name the step that stopped it.
//!
//! The record belongs to one setup: each caller hands its own
//! `SetupProgress` to `create_simple_agent_tracked`, and the steps of that
//! setup write only to it (through a task-local scope), so two setups that run
//! at once never overwrite each other's step.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Every step name, in setup order; the UI names the one that failed.
pub const STEPS: [&str; 14] = [
    "projects",
    "create-space",
    "agents",
    "create-agent",
    "use-local-login",
    "models",
    "read-model",
    "save-model",
    "agent-policy",
    "save-policy",
    "start-service",
    "agent-details",
    "assign-device",
    "owner-direct",
];
const NONE: usize = usize::MAX;

/// The running and the failed step of one setup.
#[derive(Debug)]
pub struct SetupProgress {
    current: AtomicUsize,
    failed: AtomicUsize,
}
impl Default for SetupProgress {
    fn default() -> Self {
        Self {
            current: AtomicUsize::new(NONE),
            failed: AtomicUsize::new(NONE),
        }
    }
}
impl SetupProgress {
    /// The step this setup is on right now (for a live progress line), if any.
    pub fn current_step(&self) -> Option<&'static str> {
        STEPS.get(self.current.load(Ordering::Relaxed)).copied()
    }
    /// The step whose failure ended this setup, if any.
    pub fn last_failed_step(&self) -> Option<&'static str> {
        STEPS.get(self.failed.load(Ordering::Relaxed)).copied()
    }
    fn enter(&self, label: &str) {
        self.current.store(step_index(label), Ordering::Relaxed);
    }
    fn fail(&self, label: &str) {
        self.failed.store(step_index(label), Ordering::Relaxed);
    }
    /// Name the running step as the failed one unless a command already did.
    pub(super) fn fail_current(&self) {
        let _ = self.failed.compare_exchange(
            NONE,
            self.current.load(Ordering::Relaxed),
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }
}

tokio::task_local! {
    static PROGRESS: Arc<SetupProgress>;
}
/// Run one setup with `progress` as its record.
pub(super) async fn scoped<F: std::future::Future>(
    progress: Arc<SetupProgress>,
    setup: F,
) -> F::Output {
    PROGRESS.scope(progress, setup).await
}
/// Record the step that starts now; outside a tracked setup nothing is kept.
pub(super) fn entered(label: &str) {
    let _ = PROGRESS.try_with(|progress| progress.enter(label));
}
/// Record the step whose command failed.
pub(super) fn failed(label: &str) {
    let _ = PROGRESS.try_with(|progress| progress.fail(label));
}

/// One short progress line per step, for the owner watching the button.
pub fn progress_text(step: Option<&str>) -> &'static str {
    match step {
        Some("projects" | "create-space") => "Creating…",
        Some("agents" | "create-agent") => "Creating the Agent…",
        Some("use-local-login" | "models") => "Connecting your local login…",
        Some("read-model" | "save-model" | "agent-policy" | "save-policy") => "Saving its settings…",
        Some("start-service" | "agent-details" | "assign-device" | "owner-direct") => "Starting…",
        _ => "Working…",
    }
}
fn step_index(label: &str) -> usize {
    STEPS.iter().position(|s| *s == label).unwrap_or(NONE)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_lines_follow_the_steps() {
        assert_eq!(progress_text(Some("create-agent")), "Creating the Agent…");
        assert_eq!(progress_text(Some("use-local-login")), "Connecting your local login…");
        assert_eq!(progress_text(Some("start-service")), "Starting…");
        assert_eq!(progress_text(None), "Working…");
        let progress = SetupProgress::default();
        assert_eq!(progress.last_failed_step(), None);
        progress.fail("save-model");
        assert_eq!(progress.last_failed_step(), Some("save-model"));
    }
    /// Regression: a failure between commands kept the previous setup's step.
    #[test]
    fn a_failure_between_commands_blames_the_running_step() {
        let progress = SetupProgress::default();
        progress.enter("read-model");
        progress.fail_current();
        assert_eq!(progress.last_failed_step(), Some("read-model"));
        // A command that already named its own failure keeps it.
        progress.enter("save-model");
        progress.fail_current();
        assert_eq!(progress.last_failed_step(), Some("read-model"));
    }
    /// Regression: the step record was one per process, so two setups that
    /// ran at once overwrote each other's running and failed step.
    #[tokio::test]
    async fn concurrent_setups_keep_their_own_steps() {
        let (a, b) = (Arc::new(SetupProgress::default()), Arc::new(SetupProgress::default()));
        let (a_entered, b_go) = (tokio::sync::Notify::new(), tokio::sync::Notify::new());
        let first = scoped(a.clone(), async {
            entered("save-model");
            a_entered.notify_one();
            b_go.notified().await;
            failed("save-model");
        });
        let second = scoped(b.clone(), async {
            a_entered.notified().await;
            entered("start-service");
            b_go.notify_one();
        });
        tokio::join!(first, second);
        assert_eq!(a.current_step(), Some("save-model"));
        assert_eq!(a.last_failed_step(), Some("save-model"));
        assert_eq!(b.current_step(), Some("start-service"));
        assert_eq!(b.last_failed_step(), None);
        // Outside a tracked setup the steps are not recorded anywhere.
        entered("projects");
        failed("projects");
        assert_eq!(b.current_step(), Some("start-service"));
    }
}
