// JIT PORT: relax spends more solver depth per nested future than rustc;
// the deep matrix-sdk Send checks overflow at the default 128.
#![recursion_limit = "1024"]
/// Explicit process-fixed resource authority for isolated native-host fixtures.
/// Not compiled into production/default builds; never uses the OS-owner root.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support {
    pub use hagency_store::owner_resources::OwnerResourceRegistry;
    pub fn initialize_resource_authority_at(
        root: &std::path::Path,
    ) -> Result<(), hagency_platform::legacy_writer::Error> {
        hagency_platform::legacy_writer::test_support::initialize(root)
    }
    pub fn initialize_resource_authority() -> Result<(), hagency_platform::legacy_writer::Error> {
        hagency_platform::legacy_writer::test_support::initialize_process_root().map(|_| ())
    }
}
/// The first test of every test process of this library. The tests of one
/// process run in the order of their names, and this module's name sorts
/// before every other. The first test that touches the installation's writer
/// root decides it for the whole process
/// (`hagency_platform::legacy_writer::test_support`): this one selects the
/// process's own temporary root, as the fixtures of the other tests do, so
/// that a test which only reads the root finds it whichever tests share its
/// process. `tools/parallel-tests.py --first` puts this test into every slice
/// of the program and stops when another test sorts before it.
#[cfg(test)]
mod _process_writer_root {
    #[test]
    fn is_selected_before_any_other_test() {
        hagency_platform::legacy_writer::test_support::initialize_process_root().unwrap();
    }
}
pub mod console;
/// Room memory rules (ADR 0013), shared with the desktop client's Memory list.
pub use hagency_runtime::{room_memory, room_memory_timeline, room_skills};
/// Per-user owner daemon and its private local control API (ADR 0012).
pub mod daemon;
mod documents;
/// Questions an Agent asks its room during a run, and the room's answers.
pub mod agent_questions;
pub mod agent_encryption;
pub mod agent_run_controls;
pub mod encrypted_approvals;
/// Which encrypted room messages are requests to an Agent: one rule for the
/// Agent's computer and the Desktop.
pub mod encrypted_requests;
pub mod github_access;
pub mod issue_watch;
pub mod native_owner;
mod operator_graphs;
pub mod owner_host;
/// One owner root per account per computer (ADR-192).
pub mod owner_roots;
pub mod pool_containers;
pub mod server_admission;
pub mod service;
pub mod simple_agent;
use salvo::prelude::*;

fn refusal_message(code: &str) -> &'static str {
    match code {
        "console_origin_required" => "the request must originate from this console",
        "console_access_required" => "console access is required or has expired",
        "resource_publication_scope_required" => {
            "resource publication management scope is required"
        }
        "invalid_console_request" => "the console request is invalid",
        "console_unavailable" => "the native console is unavailable",
        "console_busy" => "the console is at capacity; retry",
        _ => "the request was refused",
    }
}

fn refusal(res: &mut Response, status: StatusCode, code: &str) {
    res.status_code(status);
    res.render(Json(
        serde_json::json!({"ok":false,"code":code,"error":refusal_message(code)}),
    ));
}
