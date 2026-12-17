//! GitHub issue watch for desktop callers: the engine's types and selection
//! (`hagency_agent_local::issue_watch`) plus the HTTP read of a repository's
//! open issues, sent with this crate's TLS client so the desktop needs no
//! second HTTP stack. Nothing here writes to GitHub.
pub use hagency_agent_local::issue_watch::wire::{FetchError, GITHUB_API};
pub use hagency_agent_local::issue_watch::{DEFAULT_LABEL, Issue, IssueWatch, WatchMode, WatchSetting, select};
pub use hagency_agent_local::issue_watch::valid_repo;
use hagency_agent_local::issue_watch::wire::{MAX_PAGE_BYTES, USER_AGENT, append_capped, next_page, page_url, parse_issues, status_error};

/// The HTTP client `fetch_open_issues` takes.
pub type Client = reqwest::Client;

/// The open issues (and pull requests, flagged `is_pr`) of `repo`, newest
/// first, following full pages up to the engine's page cap. `api` is
/// `GITHUB_API` outside tests.
pub async fn fetch_open_issues(client: &Client, api: &str, repo: &str, token: &str) -> Result<Vec<Issue>, FetchError> {
    let mut issues = Vec::new();
    let mut page = Some(1);
    while let Some(current) = page {
        let batch = fetch_page(client, &page_url(api, repo, current)?, token).await?;
        page = next_page(current, batch.len());
        issues.extend(batch);
    }
    Ok(issues)
}

async fn fetch_page(client: &Client, url: &str, token: &str) -> Result<Vec<Issue>, FetchError> {
    let http = |e: reqwest::Error| FetchError::Http(e.to_string());
    let response = client
        .get(url)
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .map_err(http)?;
    let status = response.status();
    let body = read_capped(response).await?;
    if !status.is_success() {
        return Err(status_error(status.as_u16(), &body));
    }
    parse_issues(&body)
}

/// The response body, refused once it passes `MAX_PAGE_BYTES` (also when
/// GitHub announces a larger length up front).
async fn read_capped(mut response: reqwest::Response) -> Result<String, FetchError> {
    if response.content_length().is_some_and(|length| length > MAX_PAGE_BYTES as u64) {
        return Err(FetchError::TooLarge(MAX_PAGE_BYTES));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| FetchError::Http(e.to_string()))? {
        append_capped(&mut body, &chunk)?;
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}
