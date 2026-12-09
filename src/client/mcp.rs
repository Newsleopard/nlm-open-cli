//! MCP (Model Context Protocol) client for composite/smart tool invocations.
//!
//! Communicates with the Newsleopard MCP server over JSON-RPC 2.0 / HTTPS.
//! Used by both `nl mcp call` (generic passthrough) and named subcommand aliases
//! (e.g. `nl edm campaign analyze`).

use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::retry::with_mcp_retry;
use super::ApiClient;
use crate::error::NlError;

/// Default MCP server base URL. The client sends JSON-RPC requests to `/mcp`.
pub const DEFAULT_MCP_URL: &str = "https://mcp.newsleopard.com";

/// MCP JSON-RPC request envelope.
#[derive(Debug, Serialize)]
struct JsonRpcRequest {
    jsonrpc: &'static str,
    id: u64,
    method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<Value>,
}

/// MCP JSON-RPC response envelope.
#[derive(Debug, Deserialize)]
struct JsonRpcResponse {
    #[allow(dead_code)]
    id: Option<u64>,
    result: Option<Value>,
    error: Option<JsonRpcError>,
}

/// JSON-RPC error object.
#[derive(Debug, Deserialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

/// Describes a single MCP tool (from `tools/list`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    pub description: Option<String>,
    #[serde(rename = "inputSchema", skip_serializing_if = "Option::is_none")]
    pub input_schema: Option<Value>,
}

/// MCP client that wraps the shared `ApiClient` and adds MCP protocol handling.
pub struct McpClient<'a> {
    client: &'a ApiClient,
    http: reqwest::Client,
    access_token: Option<String>,
    base_url: String,
    session_id: Option<String>,
    next_id: AtomicU64,
}

/// Normalizes an OAuth 2.1 Bearer access token by trimming whitespace and
/// stripping any leading `Bearer ` prefix. Returns `None` if empty.
pub fn normalize_bearer_token(token: &str) -> Option<String> {
    let trimmed = token.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let stripped = match trimmed.get(..7) {
        Some(prefix) if prefix.eq_ignore_ascii_case("bearer ") => {
            trimmed.get(7..).unwrap_or_default().trim()
        }
        _ => trimmed,
    };
    if stripped.is_empty() {
        None
    } else {
        Some(stripped.to_string())
    }
}

// RFC 6750 §5.3 requires TLS when transmitting Bearer tokens over the network;
// RFC 8252 §8.3 / MCP Streamable HTTP permit plaintext HTTP only on loopback.
fn is_loopback_http_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "http" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let raw_ip = host.trim_start_matches('[').trim_end_matches(']');
    raw_ip
        .parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

fn is_secure_mcp_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.host_str().is_none() {
        return false;
    }
    parsed.scheme() == "https" || is_loopback_http_url(url)
}

fn check_bearer_redirect_scheme(next: &reqwest::Url) -> Result<(), &'static str> {
    if next.scheme() == "https" {
        Ok(())
    } else {
        Err("refusing non-HTTPS redirect when sending OAuth 2.1 Bearer access token")
    }
}

fn build_mcp_http_client(mcp_url: &str, has_token: bool) -> reqwest::Client {
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("nl-cli/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30));

    if is_loopback_http_url(mcp_url) {
        // Loopback HTTP must connect directly without consulting HTTP_PROXY / ALL_PROXY
        // and must never follow redirects off-host.
        builder = builder
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none());
    } else if has_token {
        // Enforce HTTPS-only transport and block HTTPS-to-HTTP redirect downgrades
        // across both JSON-RPC requests and initialized notifications.
        let default_policy = reqwest::redirect::Policy::default();
        builder = builder
            .https_only(true)
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                if let Err(msg) = check_bearer_redirect_scheme(attempt.url()) {
                    attempt.error(msg)
                } else {
                    default_policy.redirect(attempt)
                }
            }));
    }

    builder.build().expect("Failed to create MCP HTTP client")
}

/// Returns `true` when `url` targets the public `mcp.newsleopard.com` host.
///
/// `https://mcp.newsleopard.com/mcp` and `/sse` require OAuth 2.1 Bearer tokens
/// and reject `x-api-key` with HTTP 401.
pub fn is_newsleopard_mcp_url(url: &str) -> bool {
    if let Ok(parsed) = reqwest::Url::parse(url) {
        if let Some(host) = parsed.host_str() {
            return host.eq_ignore_ascii_case("mcp.newsleopard.com");
        }
    }
    url.to_ascii_lowercase().contains("mcp.newsleopard.com")
}

impl<'a> McpClient<'a> {
    /// Creates a new `McpClient` authenticated with an OAuth 2.1 Bearer access token.
    pub fn new(client: &'a ApiClient, access_token: &str, base_url: &str) -> Self {
        Self::with_optional_token(client, Some(access_token), base_url)
    }

    /// Creates a new `McpClient` with an optional OAuth 2.1 Bearer access token.
    pub fn with_optional_token(
        client: &'a ApiClient,
        access_token: Option<&str>,
        base_url: &str,
    ) -> Self {
        let trimmed = base_url.trim_end_matches('/');
        let base_url = trimmed.strip_suffix("/mcp").unwrap_or(trimmed).to_string();
        let access_token = access_token.and_then(normalize_bearer_token);
        let mcp_url = format!("{base_url}/mcp");
        let http = build_mcp_http_client(&mcp_url, access_token.is_some());
        Self {
            client,
            http,
            access_token,
            base_url,
            session_id: None,
            next_id: AtomicU64::new(1),
        }
    }

    /// Returns the next JSON-RPC request ID.
    fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// MCP endpoint URL.
    fn mcp_url(&self) -> String {
        format!("{}/mcp", self.base_url)
    }

    /// Validates MCP authentication and transport security before sending any request.
    pub fn ensure_auth(&self) -> Result<(), NlError> {
        self.ensure_auth_with_hint(None)
    }

    /// Validates MCP authentication and transport security with an optional
    /// command-specific REST alternative hint.
    pub fn ensure_auth_with_hint(&self, rest_hint: Option<&str>) -> Result<(), NlError> {
        if self.access_token.is_none() && is_newsleopard_mcp_url(&self.base_url) {
            let guidance = rest_hint.unwrap_or(
                "Direct `nlm edm ...` REST commands (e.g. `nlm edm account balance`, \
                 `nlm edm contacts list-groups`, `nlm edm campaign status`, `nlm edm report list`, \
                 `nlm edm report metrics`, `nlm edm template list`) authenticate with NL_EDM_API_KEY.",
            );
            return Err(NlError::Auth(format!(
                "MCP endpoint https://mcp.newsleopard.com/mcp requires an OAuth 2.1 Bearer access \
                 token (x-api-key is rejected with HTTP 401). Set NL_MCP_ACCESS_TOKEN, pass \
                 --mcp-access-token, or run `nlm config set mcp_access_token <token>`. {guidance}"
            )));
        }

        if self.access_token.is_some() {
            let url = self.mcp_url();
            if !is_secure_mcp_url(&url) {
                return Err(NlError::Auth(format!(
                    "Refusing to send OAuth 2.1 Bearer access token over non-HTTPS MCP URL '{url}' \
                     (RFC 6750 §5.3). Configure an https:// URL via NL_MCP_URL / mcp_url \
                     (plaintext http:// is only permitted for loopback hosts: localhost, 127.0.0.1, [::1])."
                )));
            }
        }

        Ok(())
    }

    /// Performs the MCP initialize handshake to negotiate protocol version
    /// and obtain a session ID.
    ///
    /// Called lazily on the first tool invocation.
    pub async fn initialize(&mut self) -> Result<(), NlError> {
        self.ensure_auth()?;

        if self.session_id.is_some() {
            return Ok(());
        }

        let url = self.mcp_url();
        self.client.log_request("POST", &url);

        // Check dry-run.
        if let Some(err) = self.client.check_mcp_dry_run(
            "POST",
            &url,
            self.access_token.as_deref(),
            Some(&serde_json::json!({
                "jsonrpc": "2.0",
                "method": "initialize",
                "params": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": {
                        "name": "nl-cli",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            })),
        ) {
            return Err(err);
        }

        let request = JsonRpcRequest {
            jsonrpc: "2.0",
            id: self.next_id(),
            method: "initialize".to_string(),
            params: Some(serde_json::json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {
                    "name": "nl-cli",
                    "version": env!("CARGO_PKG_VERSION")
                }
            })),
        };

        let (resp, header_session_id) = self.send_raw(&request).await?;

        // Extract session ID from the Mcp-Session-Id HTTP response header (Streamable HTTP spec),
        // falling back to result.sessionId if provided in JSON.
        if let Some(sid) = header_session_id {
            self.session_id = Some(sid);
        } else if let Some(result) = &resp.result {
            if let Some(sid) = result.get("sessionId").and_then(|v| v.as_str()) {
                self.session_id = Some(sid.to_string());
            }
        }

        self.send_initialized_notification().await?;

        Ok(())
    }

    async fn send_initialized_notification(&self) -> Result<(), NlError> {
        self.ensure_auth()?;

        // Send initialized notification (no response expected, fire-and-forget).
        // JSON-RPC notifications MUST NOT include an "id" field.
        let notif = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        });
        let mut req = self
            .http
            .post(self.mcp_url())
            .header("content-type", "application/json");
        if let Some(ref token) = self.access_token {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        if let Some(ref sid) = self.session_id {
            req = req.header("mcp-session-id", sid);
        }
        // Best-effort: ignore network/response errors on the notification.
        let _ = req.json(&notif).send().await;

        Ok(())
    }

    /// Lists all available MCP tools.
    pub async fn list_tools(&mut self) -> Result<Vec<ToolInfo>, NlError> {
        if !self.client.dry_run {
            self.ensure_initialized().await?;
        }

        let result = self.rpc_call("tools/list", None).await?;

        let tools = result
            .get("tools")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let tool_infos: Vec<ToolInfo> = tools
            .into_iter()
            .map(serde_json::from_value)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| NlError::Api {
                status: 0,
                code: None,
                message: format!("Failed to parse MCP tool list: {e}"),
            })?;

        Ok(tool_infos)
    }

    /// Calls an MCP tool by name with the given arguments.
    ///
    /// This is the core method used by both `nl mcp call` and named subcommand aliases.
    pub async fn call_tool(&mut self, name: &str, args: Value) -> Result<Value, NlError> {
        if !self.client.dry_run {
            self.ensure_initialized().await?;
        }

        let params = serde_json::json!({
            "name": name,
            "arguments": args,
        });

        let result = self.rpc_call("tools/call", Some(params)).await?;

        // Check for MCP-level tool error (isError: true).
        if result
            .get("isError")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let error_text = extract_content_text(&result)
                .unwrap_or_else(|| "Unknown MCP tool error".to_string());
            return Err(NlError::Api {
                status: 0,
                code: None,
                message: error_text,
            });
        }

        // Extract content[0].text and parse as JSON, or return the raw result.
        match extract_content_text(&result) {
            Some(text) => {
                // Try to parse as JSON; if it fails, return as a string value.
                match serde_json::from_str::<Value>(&text) {
                    Ok(parsed) => Ok(parsed),
                    Err(_) => Ok(Value::String(text)),
                }
            }
            None => Ok(result),
        }
    }

    /// Ensures the MCP handshake has been performed.
    async fn ensure_initialized(&mut self) -> Result<(), NlError> {
        if self.session_id.is_none() {
            self.initialize().await?;
        }
        Ok(())
    }

    /// Sends a JSON-RPC call with retry logic for transient errors.
    async fn rpc_call(&self, method: &str, params: Option<Value>) -> Result<Value, NlError> {
        self.ensure_auth()?;

        let url = self.mcp_url();
        self.client.log_request("POST", &url);

        let request_body = JsonRpcRequest {
            jsonrpc: "2.0",
            id: self.next_id(),
            method: method.to_string(),
            params,
        };
        let body_value = serde_json::to_value(&request_body)?;

        // Check dry-run.
        if let Some(err) = self.client.check_mcp_dry_run(
            "POST",
            &url,
            self.access_token.as_deref(),
            Some(&body_value),
        ) {
            return Err(err);
        }

        let (resp, _) = self.send_raw(&request_body).await?;

        if let Some(err) = resp.error {
            // Preserve negative JSON-RPC error codes (e.g., -32601) safely as Option<i64>.
            // Clamp to None only if the code is negative (not representable as u32).
            let code = if err.code < 0 { None } else { Some(err.code) };
            return Err(NlError::Api {
                status: 0,
                code,
                message: err.message,
            });
        }

        resp.result.ok_or_else(|| NlError::Api {
            status: 0,
            code: None,
            message: "MCP response contained neither result nor error".to_string(),
        })
    }

    /// Low-level: sends a JSON-RPC request with retry, returning the parsed JSON-RPC
    /// envelope together with any `Mcp-Session-Id` HTTP response header.
    async fn send_raw(
        &self,
        request: &JsonRpcRequest,
    ) -> Result<(JsonRpcResponse, Option<String>), NlError> {
        self.ensure_auth()?;

        let url = self.mcp_url();
        let access_token = self.access_token.clone();
        let session_id = self.session_id.clone();
        let body = serde_json::to_string(request)?;
        let http = self.http.clone();

        with_mcp_retry(|| {
            let url = url.clone();
            let access_token = access_token.clone();
            let session_id = session_id.clone();
            let body = body.clone();
            let http = http.clone();
            async move {
                let mut req = http.post(&url).header("content-type", "application/json");

                if let Some(ref token) = access_token {
                    req = req.header("authorization", format!("Bearer {token}"));
                }

                if let Some(ref sid) = session_id {
                    req = req.header("mcp-session-id", sid);
                }

                let start = std::time::Instant::now();
                let response = req.body(body).send().await.map_err(|e| {
                    if e.is_redirect() || e.is_builder() {
                        NlError::Auth(format!("MCP transport security error: {e}"))
                    } else {
                        NlError::Network(e.to_string())
                    }
                })?;
                let status = response.status().as_u16();
                let resp_session_id = response
                    .headers()
                    .get("mcp-session-id")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                let elapsed = start.elapsed().as_millis();

                match status {
                    401 | 403 => {
                        let text = response.text().await.unwrap_or_default();
                        Err(NlError::Auth(format!(
                            "MCP authentication failed (HTTP {status}): {text}. \
                             Ensure NL_MCP_ACCESS_TOKEN / --mcp-access-token is a valid, \
                             non-expired OAuth 2.1 Bearer access token (`nlm` does not \
                             auto-refresh short-lived OAuth tokens, and \
                             https://mcp.newsleopard.com/mcp rejects x-api-key; \
                             `nlm edm ...` REST commands use NL_EDM_API_KEY)."
                        )))
                    }
                    429 => Err(NlError::RateLimit("MCP rate limit exceeded".to_string())),
                    s if s >= 500 => {
                        let text = response.text().await.unwrap_or_default();
                        Err(NlError::Network(format!(
                            "MCP server error (HTTP {s}): {text}"
                        )))
                    }
                    _ => {
                        let text = response
                            .text()
                            .await
                            .map_err(|e| NlError::Network(e.to_string()))?;
                        // Log after we have the body text.
                        if elapsed > 0 {
                            // Verbose logging is handled at the ApiClient level
                            tracing::debug!(
                                "[MCP {} {}ms] {}",
                                status,
                                elapsed,
                                &text[..text.len().min(200)]
                            );
                        }
                        let parsed: JsonRpcResponse =
                            serde_json::from_str(&text).map_err(|e| NlError::Api {
                                status,
                                code: None,
                                message: format!("Failed to parse MCP JSON-RPC response: {e}"),
                            })?;
                        Ok((parsed, resp_session_id))
                    }
                }
            }
        })
        .await
    }
}

/// Extracts the text from the first content block: `result.content[0].text`.
fn extract_content_text(result: &Value) -> Option<String> {
    result
        .get("content")?
        .as_array()?
        .first()?
        .get("text")?
        .as_str()
        .map(|s| s.to_string())
}

/// Parses `--arg key=value` pairs into a JSON object.
pub fn parse_kv_args(args: &[String]) -> Result<Value, NlError> {
    let mut map = serde_json::Map::new();
    for arg in args {
        let (key, value) = arg.split_once('=').ok_or_else(|| {
            NlError::Validation(format!("Invalid --arg format '{arg}'. Expected key=value"))
        })?;
        // Try to parse value as JSON (number, bool, object, array).
        // Fall back to string if it doesn't parse.
        let json_value =
            serde_json::from_str::<Value>(value).unwrap_or(Value::String(value.to_string()));
        map.insert(key.to_string(), json_value);
    }
    Ok(Value::Object(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_content_text() {
        let result = serde_json::json!({
            "content": [
                {"type": "text", "text": "{\"status\":\"ok\"}"}
            ]
        });
        assert_eq!(
            extract_content_text(&result),
            Some("{\"status\":\"ok\"}".to_string())
        );
    }

    #[test]
    fn test_extract_content_text_empty_content() {
        let result = serde_json::json!({"content": []});
        assert_eq!(extract_content_text(&result), None);
    }

    #[test]
    fn test_extract_content_text_no_content() {
        let result = serde_json::json!({"data": "something"});
        assert_eq!(extract_content_text(&result), None);
    }

    #[test]
    fn test_parse_kv_args_basic() {
        let args = vec!["sn=12345".to_string(), "days=30".to_string()];
        let result = parse_kv_args(&args).unwrap();
        // Numeric strings parse as numbers; use quotes for string values.
        assert_eq!(result["sn"], 12345);
        assert_eq!(result["days"], 30);
    }

    #[test]
    fn test_parse_kv_args_string_value() {
        let args = vec!["name=hello world".to_string()];
        let result = parse_kv_args(&args).unwrap();
        assert_eq!(result["name"], "hello world");
    }

    #[test]
    fn test_parse_kv_args_json_value() {
        let args = vec!["sns=[\"A\",\"B\"]".to_string()];
        let result = parse_kv_args(&args).unwrap();
        assert!(result["sns"].is_array());
    }

    #[test]
    fn test_parse_kv_args_bool() {
        let args = vec!["verbose=true".to_string()];
        let result = parse_kv_args(&args).unwrap();
        assert_eq!(result["verbose"], true);
    }

    #[test]
    fn test_parse_kv_args_invalid() {
        let args = vec!["no-equals-sign".to_string()];
        let result = parse_kv_args(&args);
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_kv_args_empty() {
        let args: Vec<String> = vec![];
        let result = parse_kv_args(&args).unwrap();
        assert!(result.as_object().unwrap().is_empty());
    }

    #[test]
    fn test_default_mcp_url() {
        assert_eq!(DEFAULT_MCP_URL, "https://mcp.newsleopard.com");
    }

    #[test]
    fn test_mcp_client_url_trailing_slash() {
        let client = ApiClient::new(false, 0);
        let mcp = McpClient::new(&client, "token", "https://mcp.example.com/");
        assert_eq!(mcp.mcp_url(), "https://mcp.example.com/mcp");
    }

    #[test]
    fn test_mcp_client_url_no_trailing_slash() {
        let client = ApiClient::new(false, 0);
        let mcp = McpClient::new(&client, "token", "https://mcp.example.com");
        assert_eq!(mcp.mcp_url(), "https://mcp.example.com/mcp");
    }

    #[test]
    fn test_mcp_client_url_already_has_mcp_suffix() {
        let client = ApiClient::new(false, 0);
        let mcp = McpClient::new(&client, "token", "https://mcp.newsleopard.com/mcp");
        assert_eq!(mcp.mcp_url(), "https://mcp.newsleopard.com/mcp");
    }

    #[test]
    fn test_normalize_bearer_token() {
        assert_eq!(normalize_bearer_token("eyJabc"), Some("eyJabc".to_string()));
        assert_eq!(
            normalize_bearer_token("Bearer eyJabc"),
            Some("eyJabc".to_string())
        );
        assert_eq!(
            normalize_bearer_token("  bearer   eyJabc  "),
            Some("eyJabc".to_string())
        );
        // Multibyte UTF-8 input where byte index 7 falls inside a CJK character must not panic.
        assert_eq!(
            normalize_bearer_token("你好世界"),
            Some("你好世界".to_string())
        );
        assert_eq!(
            normalize_bearer_token("Bearer 你好世界"),
            Some("你好世界".to_string())
        );
        assert_eq!(normalize_bearer_token(""), None);
        assert_eq!(normalize_bearer_token("   "), None);
        assert_eq!(normalize_bearer_token("Bearer "), None);
    }

    #[test]
    fn test_is_secure_mcp_url() {
        assert!(is_secure_mcp_url("https://mcp.newsleopard.com/mcp"));
        assert!(is_secure_mcp_url("http://127.0.0.1:8787/mcp"));
        assert!(is_secure_mcp_url("http://[::1]:8787/mcp"));
        assert!(is_secure_mcp_url("http://localhost:8787/mcp"));
        assert!(!is_secure_mcp_url("http://mcp.newsleopard.com/mcp"));
        assert!(!is_secure_mcp_url("http://example.com/mcp"));
        assert!(!is_secure_mcp_url("http://192.168.1.10:8787/mcp"));
        assert!(!is_secure_mcp_url("ftp://mcp.newsleopard.com/mcp"));
        assert!(!is_secure_mcp_url("not-a-url"));
    }

    #[tokio::test]
    async fn test_non_https_url_with_bearer_token_is_rejected_on_all_paths() {
        let client = ApiClient::new(true, 0);
        let mut mcp = McpClient::new(&client, "secret-oauth-token", "http://mcp.example.com");

        let init_err = mcp.initialize().await.unwrap_err();
        assert_eq!(init_err.exit_code(), 3);
        assert!(init_err.to_string().contains("non-HTTPS MCP URL"));

        let notif_err = mcp.send_initialized_notification().await.unwrap_err();
        assert_eq!(notif_err.exit_code(), 3);
        assert!(notif_err.to_string().contains("non-HTTPS MCP URL"));

        let call_err = mcp
            .call_tool("analyze_campaign", serde_json::json!({"campaign_sn": "C1"}))
            .await
            .unwrap_err();
        assert_eq!(call_err.exit_code(), 3);
        assert!(call_err.to_string().contains("non-HTTPS MCP URL"));
    }

    #[test]
    fn test_check_bearer_redirect_scheme_blocks_http_downgrade() {
        let https_target = reqwest::Url::parse("https://mcp.newsleopard.com/mcp").unwrap();
        assert!(check_bearer_redirect_scheme(&https_target).is_ok());

        // Same host and port (:80), downgraded scheme -> must be rejected.
        let http_downgrade = reqwest::Url::parse("http://mcp.newsleopard.com:80/mcp").unwrap();
        assert!(check_bearer_redirect_scheme(&http_downgrade).is_err());

        let loopback_downgrade = reqwest::Url::parse("http://127.0.0.1:8787/mcp").unwrap();
        assert!(check_bearer_redirect_scheme(&loopback_downgrade).is_err());
    }

    #[test]
    fn test_is_newsleopard_mcp_url() {
        assert!(is_newsleopard_mcp_url("https://mcp.newsleopard.com"));
        assert!(is_newsleopard_mcp_url("https://mcp.Newsleopard.com/mcp"));
        assert!(!is_newsleopard_mcp_url("http://127.0.0.1:8787"));
        assert!(!is_newsleopard_mcp_url(
            "https://example.com/?redirect=mcp.newsleopard.com"
        ));
    }

    #[tokio::test]
    async fn test_missing_token_on_newsleopard_mcp_fails_with_clear_auth_error() {
        let client = ApiClient::new(true, 0);
        let mut mcp = McpClient::with_optional_token(&client, None, "https://mcp.newsleopard.com");
        let err = mcp.initialize().await.unwrap_err();
        assert_eq!(err.exit_code(), 3);
        assert_eq!(err.error_type(), "auth");
        let msg = err.to_string();
        assert!(msg.contains("MCP endpoint https://mcp.newsleopard.com/mcp requires"));
        assert!(msg.contains("OAuth 2.1 Bearer access token"));
        assert!(msg.contains("NL_MCP_ACCESS_TOKEN"));
        assert!(msg.contains("NL_EDM_API_KEY"));
    }

    #[test]
    fn test_tool_info_deserialization() {
        let json = serde_json::json!({
            "name": "analyze_campaign",
            "description": "Analyze campaign performance",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "campaign_sn": {"type": "string"}
                }
            }
        });
        let info: ToolInfo = serde_json::from_value(json).unwrap();
        assert_eq!(info.name, "analyze_campaign");
        assert_eq!(info.description.unwrap(), "Analyze campaign performance");
        assert!(info.input_schema.is_some());
    }

    #[test]
    fn test_tool_info_minimal() {
        let json = serde_json::json!({"name": "test_tool"});
        let info: ToolInfo = serde_json::from_value(json).unwrap();
        assert_eq!(info.name, "test_tool");
        assert!(info.description.is_none());
        assert!(info.input_schema.is_none());
    }

    #[test]
    fn test_dry_run_check() {
        let client = ApiClient::new(true, 0);
        let mcp = McpClient::new(&client, "test-token-xy", "https://mcp.example.com");
        let dry_run = client.check_mcp_dry_run(
            "POST",
            &mcp.mcp_url(),
            Some("test-token-xy"),
            Some(&serde_json::json!({"method": "tools/call"})),
        );
        assert!(dry_run.is_some());
        match dry_run.unwrap() {
            NlError::DryRun(info) => {
                assert_eq!(info.method, "POST");
                assert!(info.url.contains("/mcp"));
                assert_eq!(info.headers["authorization"], "Bearer ****...xy");
                assert!(!info.headers.contains_key("x-api-key"));
            }
            _ => panic!("Expected DryRun"),
        }
    }
}
