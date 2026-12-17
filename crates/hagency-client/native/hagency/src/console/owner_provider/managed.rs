//! Short-lived read-only probes of the owner's own Codex home, which only the
//! owner's choice to connect it selects. No login, logout, thread or turn RPCs.
use super::*;

/// SIGKILL normally reaps within milliseconds. The read-only probes report a
/// child not observed exiting in time instead of waiting on it: `TrackedChild`
/// keeps its reap custody, which the provider drain still observes.
const PROBE_STOP_TIMEOUT: Duration = Duration::from_secs(10);

// A fresh account read and two quota reads can each wait on the provider.
// Give their combined verification enough time while honoring the caller's
// credential deadline and the inner per-RPC timeout.
pub(in crate::console) const RESOURCE_IDENTITY_TIMEOUT: Duration = Duration::from_secs(45);

async fn stop_probe(process: &mut Process) -> Result<(), ProviderError> {
    match tokio::time::timeout(PROBE_STOP_TIMEOUT, process.child.kill()).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(failure(409, "provider_stop_unknown")),
    }
}

/// The model catalog of the owner's own Codex home from `paths`. Catalog
/// metadata alone never grants enrollment.
pub(in crate::console) async fn inspect_original_models(
    paths: &ProviderPaths,
    provider: &OwnerProvider,
    executable: &Path,
) -> Result<ProviderStatus, ProviderError> {
    let tasks = &provider.tasks;
    let _activity = tasks.enter().map_err(|_| failure(409, "provider_closing"))?;
    selected_reference(&paths.codex_home, paths.shared)?;
    let mut process = Process::spawn_inner(paths, executable, true, tasks).await?;
    let result = tokio::time::timeout(
        Duration::from_secs(25),
        identity::inspect_models(&mut process, paths),
    )
    .await
    .map_err(|_| failure(504, "provider_catalog_timeout"))
    .and_then(|v| v);
    // Do not return a successful snapshot without observing child cleanup.
    stop_probe(&mut process).await?;
    selected_reference(&paths.codex_home, paths.shared)?;
    result
}
/// The account and catalog of the owner's own Codex home, read from one
/// unchanged account and observed stopped before returning, for a pool made
/// from it.
#[cfg(feature = "resource-adoption")]
pub(in crate::console) async fn inspect_original_resource(
    paths: &ProviderPaths,
    provider: &OwnerProvider,
    executable: &Path,
    deadline: std::time::Instant,
    fresh_proof: bool,
) -> Result<(hagency_store::owner_resources::VerifiedProviderAccount, ProviderStatus), ProviderError> {
    let tasks = &provider.tasks;
    let _activity = tasks.enter().map_err(|_| failure(409, "provider_closing"))?;
    if deadline <= std::time::Instant::now() { return Err(failure(409, "provider_identity_unavailable")); }
    let mut process = Process::spawn_inner(paths, executable, true, tasks).await?;
    let budget = if fresh_proof {
        RESOURCE_IDENTITY_TIMEOUT
    } else {
        Duration::from_secs(25)
    };
    let remaining = deadline
        .saturating_duration_since(std::time::Instant::now())
        .min(budget);
    let result = tokio::time::timeout(
        remaining,
        identity::inspect_resource(&mut process, paths, deadline, fresh_proof),
    )
        .await.map_err(|_| failure(504, "provider_identity_timeout")).and_then(|v| v);
    stop_probe(&mut process).await?;
    if deadline <= std::time::Instant::now() { return Err(failure(409, "provider_identity_unavailable")); }
    result
}
/// The caller supplies the original authenticated profile selection and checks
/// it again after this probe. This function never discovers an ambient home.
#[cfg(any(unix, test))]
pub(in crate::console) async fn inspect_original_quota(
    paths: &ProviderPaths, provider: &OwnerProvider, executable: &Path,
    deadline: std::time::Instant,
) -> Result<(identity::ObservedQuota, hagency_store::owner_resources::VerifiedProviderAccount), ProviderError> {
    inspect_quota_inner(paths,provider,executable,deadline,
        || selected_reference(&paths.codex_home,paths.shared).map(|_|())).await
}

#[cfg(any(unix, test))]
async fn inspect_quota_inner(
    paths: &ProviderPaths, provider: &OwnerProvider, executable: &Path,
    deadline: std::time::Instant,
    check: impl Fn() -> Result<(),ProviderError>,
) -> Result<(identity::ObservedQuota, hagency_store::owner_resources::VerifiedProviderAccount), ProviderError> {
    let tasks=&provider.tasks;
    let _activity=tasks.enter().map_err(|_|failure(409,"provider_closing"))?;
    if deadline<=std::time::Instant::now() {return Err(failure(409,"provider_identity_unavailable"));}
    selected_reference(&paths.codex_home,paths.shared)?;
    let remaining=deadline.saturating_duration_since(std::time::Instant::now()).min(Duration::from_secs(25));
    let mut process=tokio::time::timeout(remaining,Process::spawn_inner(paths,executable,true,tasks))
        .await.map_err(|_|failure(504,"provider_identity_timeout"))??;
    let remaining=deadline.saturating_duration_since(std::time::Instant::now()).min(Duration::from_secs(25));
    let result=tokio::time::timeout(remaining,async {
        check()?;
        let report=identity::observe_bound_quota(&mut process,paths,deadline).await?;
        check()?;
        Ok(report)
    })
        .await.map_err(|_|failure(504,"provider_identity_timeout")).and_then(|v|v);
    stop_probe(&mut process).await?;
    selected_reference(&paths.codex_home,paths.shared)?;
    if deadline<=std::time::Instant::now() {return Err(failure(409,"provider_identity_unavailable"));}
    result
}
