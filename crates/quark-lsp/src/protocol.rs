//! Pure JSON-RPC 2.0 / LSP 3.17 message builders and response parsers.

use lsp_types::{Diagnostic, Hover, Location, LocationLink, Position, Uri};
use serde_json::{Value, json};

/// Builds the `initialize` request payload.
#[must_use]
pub fn build_initialize_params(root_uri: &Uri, root_name: &str) -> Value {
    json!({
        "processId": std::process::id(),
        "rootUri": root_uri.as_str(),
        "workspaceFolders": [{
            "uri": root_uri.as_str(),
            "name": root_name,
        }],
        "capabilities": {
            "textDocument": {
                "synchronization": {
                    "dynamicRegistration": false,
                    "willSave": false,
                    "willSaveWaitUntil": false,
                    "didSave": true,
                },
                "publishDiagnostics": {
                    "relatedInformation": false,
                },
                "definition": {
                    "dynamicRegistration": false,
                    "linkSupport": true,
                },
                "hover": {
                    "dynamicRegistration": false,
                    "contentFormat": ["markdown", "plaintext"],
                }
            },
            "workspace": {
                "workspaceFolders": true,
            }
        }
    })
}

/// Builds a JSON-RPC request envelope.
#[must_use]
pub fn build_request(id: i64, method: &str, params: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params,
    })
}

/// Builds a JSON-RPC notification envelope.
#[must_use]
pub fn build_notification(method: &str, params: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params,
    })
}

/// Builds a `textDocument/didOpen` notification.
#[must_use]
pub fn build_did_open(uri: &Uri, language_id: &str, version: i32, text: &str) -> Value {
    build_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri.as_str(),
                "languageId": language_id,
                "version": version,
                "text": text,
            }
        }),
    )
}

/// Builds a full-content `textDocument/didChange` notification.
#[must_use]
pub fn build_did_change(uri: &Uri, version: i32, text: &str) -> Value {
    build_notification(
        "textDocument/didChange",
        json!({
            "textDocument": {
                "uri": uri.as_str(),
                "version": version,
            },
            "contentChanges": [{ "text": text }],
        }),
    )
}

/// Builds a `textDocument/didSave` notification.
#[must_use]
pub fn build_did_save(uri: &Uri, text: &str) -> Value {
    build_notification(
        "textDocument/didSave",
        json!({
            "textDocument": { "uri": uri.as_str() },
            "text": text,
        }),
    )
}

/// Builds a `textDocument/didClose` notification.
#[must_use]
pub fn build_did_close(uri: &Uri) -> Value {
    build_notification(
        "textDocument/didClose",
        json!({
            "textDocument": { "uri": uri.as_str() },
        }),
    )
}

/// Builds a `textDocument/definition` request.
#[must_use]
pub fn build_definition_request(id: i64, uri: &Uri, position: Position) -> Value {
    build_request(
        id,
        "textDocument/definition",
        json!({
            "textDocument": { "uri": uri.as_str() },
            "position": { "line": position.line, "character": position.character },
        }),
    )
}

/// Builds a `textDocument/hover` request.
#[must_use]
pub fn build_hover_request(id: i64, uri: &Uri, position: Position) -> Value {
    build_request(
        id,
        "textDocument/hover",
        json!({
            "textDocument": { "uri": uri.as_str() },
            "position": { "line": position.line, "character": position.character },
        }),
    )
}

/// Parses a `textDocument/definition` result into normalized [`LocationLink`] entries.
///
/// Supports `null`, a single `Location`, `Vec<Location>`, and `Vec<LocationLink>`.
#[must_use]
pub fn parse_definition_response(result: Value) -> Vec<LocationLink> {
    if result.is_null() {
        return Vec::new();
    }
    if let Ok(links) = serde_json::from_value::<Vec<LocationLink>>(result.clone())
        && !links.is_empty()
    {
        return links;
    }
    if let Ok(locations) = serde_json::from_value::<Vec<Location>>(result.clone()) {
        return locations.into_iter().map(location_to_link).collect();
    }
    if let Ok(location) = serde_json::from_value::<Location>(result) {
        return vec![location_to_link(location)];
    }
    Vec::new()
}

fn location_to_link(location: Location) -> LocationLink {
    LocationLink {
        origin_selection_range: None,
        target_uri: location.uri,
        target_range: location.range,
        target_selection_range: location.range,
    }
}

/// Parses a `textDocument/hover` result.
#[must_use]
pub fn parse_hover_response(result: Value) -> Option<Hover> {
    if result.is_null() {
        return None;
    }
    serde_json::from_value::<Hover>(result).ok()
}

/// Parses a `textDocument/publishDiagnostics` notification payload.
#[must_use]
pub fn parse_publish_diagnostics(params: Value) -> Option<(Uri, Vec<Diagnostic>)> {
    let uri_str = params.get("uri")?.as_str()?;
    let uri = uri_str.parse::<Uri>().ok()?;
    let diagnostics_value = params.get("diagnostics").cloned().unwrap_or(Value::Null);
    let diagnostics = serde_json::from_value::<Vec<Diagnostic>>(diagnostics_value).ok()?;
    Some((uri, diagnostics))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{parse_definition_response, parse_hover_response, parse_publish_diagnostics};

    #[test]
    fn parses_all_definition_response_shapes() {
        let range = json!({
            "start": { "line": 3, "character": 4 },
            "end": { "line": 3, "character": 10 }
        });

        let single = json!({ "uri": "file:///a.rs", "range": range });
        assert_eq!(parse_definition_response(single).len(), 1);

        let list = json!([{ "uri": "file:///b.rs", "range": range }]);
        assert_eq!(
            parse_definition_response(list)[0].target_uri.as_str(),
            "file:///b.rs"
        );

        let links = json!([{
            "targetUri": "file:///c.rs",
            "targetRange": range,
            "targetSelectionRange": range,
        }]);
        assert_eq!(
            parse_definition_response(links)[0].target_uri.as_str(),
            "file:///c.rs"
        );

        assert!(parse_definition_response(json!(null)).is_empty());
    }

    #[test]
    fn parses_hover_and_diagnostics() {
        let hover = json!({
            "contents": { "kind": "markdown", "value": "`fn foo()`" }
        });
        assert!(parse_hover_response(hover).is_some());
        assert!(parse_hover_response(json!(null)).is_none());

        let diag = json!({
            "uri": "file:///src/main.rs",
            "diagnostics": [{
                "range": {
                    "start": { "line": 1, "character": 0 },
                    "end": { "line": 1, "character": 5 }
                },
                "severity": 1,
                "message": "expected `;`"
            }]
        });
        let (uri, items) = parse_publish_diagnostics(diag).expect("diagnostics");
        assert_eq!(uri.as_str(), "file:///src/main.rs");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].message, "expected `;`");
    }
}
