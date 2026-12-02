use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::tools::{self, MountedShares};

const SUPPORTED_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

pub async fn serve_stdio(shares: &MountedShares) -> anyhow::Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(message) => answer(shares, &message).await,
            Err(_) => Some(failure(
                Value::Null,
                PARSE_ERROR,
                "message is not valid JSON",
            )),
        };
        if let Some(answer) = answer {
            let mut text = serde_json::to_string(&answer)?;
            text.push('\n');
            stdout.write_all(text.as_bytes()).await?;
            stdout.flush().await?;
        }
    }
    Ok(())
}

async fn answer(shares: &MountedShares, message: &Value) -> Option<Value> {
    let id = message.get("id").cloned()?;
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return Some(failure(id, INVALID_REQUEST, "request has no method"));
    };
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => success(id, initialize(&params)),
        "ping" => success(id, json!({})),
        "tools/list" => success(id, json!({ "tools": tools::definitions() })),
        "tools/call" => call_tool(shares, id, &params).await,
        _ => failure(id, METHOD_NOT_FOUND, "method not supported"),
    })
}

fn initialize(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let version = requested
        .filter(|version| SUPPORTED_VERSIONS.contains(version))
        .unwrap_or(SUPPORTED_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "netfiles", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "Files of Net Files shares mounted from other machines. Paths are relative to the share root and use '/'. Writes are confirmed only after the host stores them."
    })
}

async fn call_tool(shares: &MountedShares, id: Value, params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return failure(id, INVALID_PARAMS, "tools/call needs a tool name");
    };
    let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
    let (text, is_error) = match tools::call(shares, name, &arguments).await {
        Ok(text) => (text, false),
        Err(error) => (error.message().to_owned(), true),
    };
    success(
        id,
        json!({
            "content": [{ "type": "text", "text": text }],
            "isError": is_error,
        }),
    )
}

fn success(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{answer, initialize};
    use crate::mcp::tools::MountedShares;

    #[test]
    fn negotiates_a_supported_version() {
        let chosen = initialize(&json!({"protocolVersion": "2025-06-18"}));
        assert_eq!(chosen["protocolVersion"], "2025-06-18");
        let fallback = initialize(&json!({"protocolVersion": "1999-01-01"}));
        assert_eq!(fallback["protocolVersion"], "2025-11-25");
    }

    #[tokio::test]
    async fn answers_requests_but_not_notifications() {
        let shares = MountedShares(Vec::new());
        let notification = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert!(answer(&shares, &notification).await.is_none());
        let listed = answer(
            &shares,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        )
        .await
        .unwrap();
        assert!(listed["result"]["tools"].as_array().unwrap().len() >= 9);
        let unknown = answer(
            &shares,
            &json!({"jsonrpc": "2.0", "id": 2, "method": "nope"}),
        )
        .await
        .unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
        let call = json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "read_file", "arguments": {"path": "a"}}});
        let refused = answer(&shares, &call).await.unwrap();
        assert_eq!(refused["result"]["isError"], true);
    }
}
