//! Matrix `/_matrix/client/v3/account/whoami` credential verification for web connections.
use serde_json::Value;

pub(super) struct WhoamiOutcome {
    pub(super) state: String,
    pub(super) mxid: Option<String>,
}

pub(super) async fn whoami(
    base_url: &str,
    side: &hagency_store::SideRecord,
    credential: &hagency_store::Credential,
) -> WhoamiOutcome {
    static WHOAMI_HTTP: std::sync::LazyLock<reqwest::Result<reqwest::Client>> = std::sync::LazyLock::new(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(20))
            .build()
    });
    let Ok(client) = WHOAMI_HTTP.as_ref() else {
        return WhoamiOutcome {
            state: "unreachable".into(),
            mxid: None,
        };
    };
    let mut url = format!("{base_url}/_matrix/client/v3/account/whoami");
    let token;
    if credential.kind == "appservice" {
        let Some(as_token) = credential.as_token.as_deref() else {
            return WhoamiOutcome {
                state: "unverified".into(),
                mxid: None,
            };
        };
        let as_user = side
            .representative
            .as_ref()
            .map(|r| r.mxid.clone())
            .unwrap_or_else(|| {
                format!(
                    "@{}:{}",
                    credential.sender_localpart.as_deref().unwrap_or("hagency"),
                    side.server_name
                )
            });
        url = format!("{url}?user_id={}", urlencode(&as_user));
        token = as_token;
    } else {
        match credential.representative_token.as_deref() {
            Some(tok) => token = tok,
            None => {
                return WhoamiOutcome {
                    state: "unverified".into(),
                    mxid: None,
                };
            }
        }
    }
    let response = match client.get(&url).bearer_auth(token).send().await {
        Ok(response) => response,
        Err(_) => {
            return WhoamiOutcome {
                state: "unreachable".into(),
                mxid: None,
            };
        }
    };
    let status = response.status();
    let body: Value = match response.bytes().await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        Err(_) => Value::Null,
    };
    if !status.is_success() {
        return WhoamiOutcome {
            state: classify(status.as_u16(), body.get("errcode").and_then(Value::as_str)),
            mxid: None,
        };
    }
    match body.get("user_id").and_then(Value::as_str) {
        Some(user_id) if !user_id.trim().is_empty() => WhoamiOutcome {
            state: "accepted".into(),
            mxid: Some(user_id.trim().to_string()),
        },
        _ => WhoamiOutcome {
            state: "unreachable".into(),
            mxid: None,
        },
    }
}

fn classify(status: u16, errcode: Option<&str>) -> String {
    if status == 401 || status == 403 {
        "rejected".into()
    } else if errcode == Some("M_USER_IN_USE") {
        "blocked".into()
    } else {
        "unreachable".into()
    }
}

fn urlencode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' | b'@' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
