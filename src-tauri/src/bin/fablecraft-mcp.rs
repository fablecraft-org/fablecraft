use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use fablecraft_lib::mcp::{invoke_mcp_tool_for_path, McpToolRequest};
use serde_json::{json, Map, Value};

const TOOL_GET_DOCUMENT: &str = "fablecraft_get_document";
const TOOL_GET_MANUSCRIPT: &str = "fablecraft_get_manuscript";
const TOOL_EDIT_MANUSCRIPT: &str = "fablecraft_edit_manuscript";
const TOOL_GET_CARD: &str = "fablecraft_get_card";
const TOOL_GET_TREE: &str = "fablecraft_get_tree";
const TOOL_SET_CARD_TEXT: &str = "fablecraft_set_card_text";
const TOOL_CREATE_CARD: &str = "fablecraft_create_card";
const TOOL_DELETE_CARD: &str = "fablecraft_delete_card";
const TOOL_GET_OPEN_DOCUMENTS: &str = "fablecraft_get_open_documents";
const TOOL_MOVE_CARD: &str = "fablecraft_move_card";

fn main() {
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                let _ = writeln!(io::stderr(), "Failed to read MCP input: {error}");
                break;
            }
        };

        if line.trim().is_empty() {
            continue;
        }

        let input: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                let response = jsonrpc_error(
                    Value::Null,
                    -32700,
                    format!("Invalid JSON-RPC payload: {error}"),
                );
                let _ = writeln!(stdout, "{response}");
                let _ = stdout.flush();
                continue;
            }
        };

        let responses = handle_message(input);

        if responses.is_null() {
            continue;
        }

        let _ = writeln!(stdout, "{responses}");
        let _ = stdout.flush();
    }
}

fn handle_message(input: Value) -> Value {
    if let Some(messages) = input.as_array() {
        let responses = messages
            .iter()
            .filter_map(|message| handle_request(message.clone()))
            .collect::<Vec<_>>();

        return if responses.is_empty() {
            Value::Null
        } else {
            Value::Array(responses)
        };
    }

    handle_request(input).unwrap_or(Value::Null)
}

fn handle_request(input: Value) -> Option<Value> {
    let id = input.get("id").cloned().unwrap_or(Value::Null);
    let method = input.get("method").and_then(Value::as_str)?;
    let params = input.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "notifications/initialized" => None,
        "initialize" => Some(jsonrpc_result(
            id,
            json!({
                "capabilities": {
                    "tools": {
                        "listChanged": false
                    }
                },
                "protocolVersion": params
                    .get("protocolVersion")
                    .cloned()
                    .unwrap_or_else(|| Value::String("2024-11-05".to_string())),
                "serverInfo": {
                    "name": "fablecraft-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        )),
        "ping" => Some(jsonrpc_result(id, json!({}))),
        "tools/list" => Some(jsonrpc_result(id, json!({ "tools": tool_definitions() }))),
        "tools/call" => Some(handle_tool_call(id, params)),
        _ => Some(jsonrpc_error(
            id,
            -32601,
            format!("Method \"{method}\" is not supported by fablecraft-mcp."),
        )),
    }
}

fn handle_tool_call(id: Value, params: Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return jsonrpc_error(id, -32602, "Tool calls require a tool name.".to_string());
    };
    let Some(arguments) = params.get("arguments").and_then(Value::as_object) else {
        return jsonrpc_error(
            id,
            -32602,
            "Tool calls require an arguments object.".to_string(),
        );
    };

    let mut arguments = arguments.clone();
    let document_path = if name == TOOL_GET_OPEN_DOCUMENTS {
        PathBuf::new()
    } else {
        match extract_required_string(&mut arguments, "documentPath") {
            Ok(path) => PathBuf::from(path),
            Err(error) => return jsonrpc_error(id, -32602, error),
        }
    };
    let (scope, card_id) = match scoped_request_fields(name, &mut arguments) {
        Ok(values) => values,
        Err(error) => return jsonrpc_error(id, -32602, error),
    };

    let request = McpToolRequest {
        arguments_json: Some(Value::Object(arguments).to_string()),
        card_id,
        scope: scope.to_string(),
        tool_name: name.to_string(),
    };

    match invoke_mcp_tool_for_path(document_path, request) {
        Ok(response) => {
            let structured_content = serde_json::from_str::<Value>(&response.result_json)
                .unwrap_or_else(|_| json!({ "raw": response.result_json }));

            jsonrpc_result(
                id,
                json!({
                    "content": [
                        {
                            "type": "text",
                            "text": format!("{}\n\n{}", response.summary, response.result_json)
                        }
                    ],
                    "structuredContent": structured_content
                }),
            )
        }
        Err(mut error) => {
            if error.code == "unsupported_document_version" {
                error.message = format!("Fablecraft connector {} cannot open this file. {} Reconnect the client to load the connector bundled with the installed Fablecraft app. If the file still needs a newer version, check for a Fablecraft app update.", env!("CARGO_PKG_VERSION"), error.details.as_deref().unwrap_or(&error.message));
            }
            jsonrpc_result(
                id,
                json!({
                    "content": [
                        {
                            "type": "text",
                            "text": error.message
                        }
                    ],
                    "isError": true,
                    "structuredContent": {
                        "code": error.code,
                        "details": error.details,
                        "message": error.message
                    }
                }),
            )
        }
    }
}

fn scoped_request_fields(
    name: &str,
    arguments: &mut Map<String, Value>,
) -> Result<(&'static str, Option<String>), String> {
    match name {
        TOOL_GET_OPEN_DOCUMENTS
        | TOOL_GET_DOCUMENT
        | TOOL_GET_MANUSCRIPT
        | TOOL_EDIT_MANUSCRIPT => Ok(("document", None)),
        TOOL_GET_CARD | TOOL_SET_CARD_TEXT => {
            Ok(("card", Some(extract_required_string(arguments, "cardId")?)))
        }
        TOOL_GET_TREE => Ok((
            "subtree",
            arguments
                .contains_key("cardId")
                .then(|| extract_required_string(arguments, "cardId"))
                .transpose()?,
        )),
        TOOL_CREATE_CARD => Ok(("card", None)),
        TOOL_MOVE_CARD => Ok(("card", Some(extract_required_string(arguments, "cardId")?))),
        TOOL_DELETE_CARD => Ok(("card", Some(extract_required_string(arguments, "cardId")?))),
        _ => Err(format!("Tool \"{name}\" is not registered.")),
    }
}

fn extract_required_string(
    arguments: &mut Map<String, Value>,
    key: &str,
) -> Result<String, String> {
    arguments
        .remove(key)
        .and_then(|value| value.as_str().map(ToString::to_string))
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("Tool arguments must include a non-empty \"{key}\" string."))
}

fn tool_definitions() -> Vec<Value> {
    vec![
        tool(
            TOOL_GET_OPEN_DOCUMENTS,
            "List document paths currently advertised by running Fablecraft windows.",
            object_schema(&[], &[]),
        ),
        tool(
            TOOL_GET_DOCUMENT,
            "Read document metadata and a lightweight map of every card ID, parent ID, and depth in tree order.",
            object_schema(
                &[(
                    "documentPath",
                    path_schema("Absolute path to a .fable document."),
                )],
                &["documentPath"],
            ),
        ),
        tool(
            TOOL_GET_MANUSCRIPT,
            "Read the manuscript in plainText or richJson format. Plain text supports UTF-16 ranges and pagination. Rich JSON reads the full manuscript.",
            object_schema(
                &[
                    ("documentPath", path_schema("Absolute path to a .fable document.")),
                    ("format", read_format_schema()),
                    ("revisionId", string_schema("Optional revision from get_document or a previous read.")),
                    ("startChar", offset_schema("Inclusive plain-text offset. Defaults to zero.")),
                    ("endChar", offset_schema("Exclusive plain-text offset. Defaults to the manuscript length.")),
                ],
                &["documentPath", "format"],
            ),
        ),
        tool(
            TOOL_EDIT_MANUSCRIPT,
            "Edit one text block using the same half-open UTF-16 character range as get_manuscript, or supply ProseMirror positions and rich nodes. Both forms require the base revision and preserve mapped links.",
            edit_manuscript_schema(),
        ),
        tool(
            TOOL_GET_CARD,
            "Read one card and its notes in plainText or richJson format.",
            object_schema(
                &[
                    ("documentPath", path_schema("Absolute path to a .fable document.")),
                    ("cardId", string_schema("Card ID to read.")),
                    ("format", read_format_schema()),
                ],
                &["documentPath", "cardId", "format"],
            ),
        ),
        tool(
            TOOL_GET_TREE,
            "Read a page of cards and notes in plainText or richJson format. Omit cardId for the whole tree and pass nextCursor back to continue in the same scope and format.",
            object_schema(
                &[
                    ("documentPath", path_schema("Absolute path to a .fable document.")),
                    ("cardId", string_schema("Optional starting card ID. Omit to read the whole tree.")),
                    ("format", read_format_schema()),
                    ("pageSize", json!({"type": "integer", "minimum": 1, "maximum": 100, "default": 50})),
                    ("cursor", json!({"type": "object", "description": "The unmodified nextCursor object from the previous page."})),
                ],
                &["documentPath", "format"],
            ),
        ),
        tool(
            TOOL_SET_CARD_TEXT,
            "Replace the selected card's content with text. Markdown heading lines like \"# Title\" become rendered card headings; other Markdown syntax remains plain text.",
            object_schema(
                &[
                    (
                        "documentPath",
                        path_schema("Absolute path to a .fable document."),
                    ),
                    ("cardId", string_schema("Card id to update.")),
                    (
                        "text",
                        string_schema(
                            "Card content. Use heading lines such as \"# Title\" or \"## Section\" for rendered headings; ordinary lines become paragraph text.",
                        ),
                    ),
                ],
                &["documentPath", "cardId", "text"],
            ),
        ),
        tool(
            TOOL_CREATE_CARD,
            "Create a root, child, or sibling card with optional initial text. Child appends under referenceCardId. Before and after place beside referenceCardId. Root appends at the top level and takes no referenceCardId.",
            object_schema(
                &[
                    ("documentPath", path_schema("Absolute path to a .fable document.")),
                    ("placement", json!({"type": "string", "enum": ["root", "child", "before", "after"]})),
                    ("referenceCardId", string_schema("Parent for child placement or sibling for before and after placement.")),
                    ("text", json!({"type": "string", "description": "Optional initial text. Markdown heading lines become card headings."})),
                ],
                &["documentPath", "placement"],
            ),
        ),
        tool(
            TOOL_MOVE_CARD,
            "Move a card and its descendants. Supply exactly one of beforeCardId, afterCardId, or parentCardId. A parent target appends the card as its last child.",
            object_schema(
                &[
                    (
                        "documentPath",
                        path_schema("Absolute path to a .fable document."),
                    ),
                    ("cardId", string_schema("Card id to move.")),
                    (
                        "beforeCardId",
                        json!({
                            "type": "string",
                            "description": "Reference card to move immediately before."
                        }),
                    ),
                    (
                        "afterCardId",
                        json!({
                            "type": "string",
                            "description": "Reference card to move immediately after."
                        }),
                    ),
                    ("parentCardId", string_schema("Destination parent. The card becomes its last child.")),
                ],
                &["documentPath", "cardId"],
            ),
        ),
        tool(
            TOOL_DELETE_CARD,
            "Delete a card and its descendants. Deleting the last root leaves an empty card tree.",
            object_schema(
                &[
                    (
                        "documentPath",
                        path_schema("Absolute path to a .fable document."),
                    ),
                    ("cardId", string_schema("Card id to delete.")),
                ],
                &["documentPath", "cardId"],
            ),
        ),
    ]
}

fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema
    })
}

fn edit_manuscript_schema() -> Value {
    let mut schema = object_schema(
        &[
            (
                "documentPath",
                path_schema("Absolute path to a .fable document."),
            ),
            (
                "baseRevisionId",
                string_schema("Revision ID from a manuscript read."),
            ),
            ("startChar", offset_schema("Inclusive plain-text offset.")),
            ("endChar", offset_schema("Exclusive plain-text offset.")),
            (
                "replacementText",
                string_schema("Plain text without line breaks. An empty string deletes."),
            ),
            ("from", offset_schema("Inclusive ProseMirror position.")),
            ("to", offset_schema("Exclusive ProseMirror position.")),
            (
                "insert",
                json!({
                    "type": "array", "items": { "type": "object" },
                    "description": "Closed rich-text JSON nodes to insert. An empty array deletes."
                }),
            ),
        ],
        &["documentPath", "baseRevisionId"],
    );
    schema["oneOf"] = json!([
        { "required": ["startChar", "endChar", "replacementText"] },
        { "required": ["from", "to", "insert"] }
    ]);
    schema
}

fn read_format_schema() -> Value {
    json!({ "type": "string", "enum": ["plainText", "richJson"] })
}

fn offset_schema(description: &str) -> Value {
    json!({ "type": "integer", "minimum": 0, "description": description })
}

fn object_schema(properties: &[(&str, Value)], required: &[&str]) -> Value {
    let mut props = Map::new();

    for (name, schema) in properties {
        props.insert((*name).to_string(), schema.clone());
    }

    json!({
        "type": "object",
        "properties": props,
        "required": required
    })
}

fn string_schema(description: &str) -> Value {
    json!({
        "type": "string",
        "description": description
    })
}

fn path_schema(description: &str) -> Value {
    json!({
        "type": "string",
        "description": description,
        "pattern": ".*\\.fable$"
    })
}

fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i64, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::Value;
    use uuid::Uuid;

    use super::*;
    use fablecraft_lib::mcp::invoke_mcp_tool_for_path;
    use fablecraft_lib::storage::{DocumentRepository, EditableDocumentSnapshot};

    fn temp_document_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("fablecraft-stdio-{label}-{}.fable", Uuid::new_v4()))
    }

    #[test]
    fn future_document_reports_the_connector_version_and_reconnect_action() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("future.fable");
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .pragma_update(None, "user_version", 10000)
            .unwrap();
        drop(connection);
        let response = handle_request(json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": TOOL_GET_DOCUMENT, "arguments": {"documentPath": path}}
        }))
        .unwrap();
        let result = &response["result"];
        assert_eq!(
            result["structuredContent"]["code"],
            "unsupported_document_version"
        );
        let message = result["content"][0]["text"].as_str().unwrap();
        for detail in [env!("CARGO_PKG_VERSION"), "10000", "Reconnect"] {
            assert!(message.contains(detail));
        }
    }

    #[test]
    fn tools_list_exposes_document_path_schemas() {
        let response = handle_request(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
            "params": {}
        }))
        .expect("tools/list should respond");

        let tools = response["result"]["tools"]
            .as_array()
            .expect("tools should be an array");

        assert!(tools.iter().any(|tool| tool["name"] == TOOL_GET_DOCUMENT));
        assert!(tools.iter().all(|tool| {
            tool["name"]
                .as_str()
                .map(|name| {
                    name.chars().all(|character| {
                        character.is_ascii_alphanumeric() || character == '_' || character == '-'
                    })
                })
                .unwrap_or(false)
        }));
        let get_document = tools
            .iter()
            .find(|tool| tool["name"] == TOOL_GET_DOCUMENT)
            .expect("get document tool should exist");
        let get_tree = tools
            .iter()
            .find(|tool| tool["name"] == TOOL_GET_TREE)
            .expect("get tree tool should exist");
        assert!(tools.iter().all(|tool| {
            tool["name"] != "fablecraft_get_subtree"
                && tool["name"] != "fablecraft_wrap_level_in_parent"
        }));
        let set_card_text = tools
            .iter()
            .find(|tool| tool["name"] == TOOL_SET_CARD_TEXT)
            .expect("set card text tool should exist");

        assert_eq!(
            get_document["inputSchema"]["properties"]["documentPath"]["pattern"],
            ".*\\.fable$"
        );
        assert_eq!(
            get_tree["inputSchema"]["required"],
            json!(["documentPath", "format"])
        );
        assert!(set_card_text["description"]
            .as_str()
            .expect("description should be a string")
            .contains("Markdown heading lines"));
    }

    #[test]
    fn tools_call_returns_structured_content() {
        let path = temp_document_path("call");
        let summary = invoke_mcp_tool_for_path(
            path.clone(),
            McpToolRequest {
                arguments_json: None,
                card_id: None,
                scope: "document".to_string(),
                tool_name: TOOL_GET_DOCUMENT.to_string(),
            },
        );

        assert!(summary.is_err());

        fablecraft_lib::storage::DocumentRepository::create(path.clone())
            .expect("document should create");
        let response = handle_request(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": TOOL_GET_DOCUMENT,
                "arguments": {
                    "documentPath": path.to_string_lossy().to_string()
                }
            }
        }))
        .expect("tools/call should respond");
        let structured = response["result"]["structuredContent"]
            .as_object()
            .expect("structured content should be an object");

        assert_eq!(structured["cardCount"], Value::from(1));
        assert_eq!(structured["tree"][0]["parentId"], Value::Null);
        assert!(structured["tree"][0]["cardId"].is_string());
        assert_eq!(structured["tree"][0]["depth"], 0);
        assert!(structured.get("rootCardIds").is_none());
        assert!(structured.get("rootCardId").is_none());
        assert!(response["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Loaded document metadata."));

        fs::remove_file(path).expect("temp file should be removable");
    }

    fn call_tool(path: &PathBuf, name: &str, mut arguments: Value) -> Value {
        arguments["documentPath"] = json!(path);
        handle_request(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }))
        .unwrap()["result"]["structuredContent"]
            .clone()
    }

    #[test]
    fn document_maps_every_card_and_tree_reads_use_the_same_fields_at_any_scope() {
        let path = temp_document_path("document-roots");
        DocumentRepository::create(path.clone()).unwrap();
        let initial = call_tool(&path, TOOL_GET_DOCUMENT, json!({}));
        let middle = initial["tree"][0]["cardId"].as_str().unwrap();
        let last = call_tool(
            &path,
            TOOL_CREATE_CARD,
            json!({"placement": "after", "referenceCardId": middle}),
        );
        let first = call_tool(
            &path,
            TOOL_CREATE_CARD,
            json!({"placement": "before", "referenceCardId": middle}),
        );
        let child = call_tool(
            &path,
            TOOL_CREATE_CARD,
            json!({"placement": "child", "referenceCardId": last["cardId"]}),
        );
        let grandchild = call_tool(
            &path,
            TOOL_CREATE_CARD,
            json!({"placement": "child", "referenceCardId": child["cardId"]}),
        );
        assert_eq!(
            call_tool(
                &path,
                TOOL_SET_CARD_TEXT,
                json!({"cardId": grandchild["cardId"], "text": "Grandchild text"}),
            )["status"],
            "updated"
        );
        let mut editable =
            EditableDocumentSnapshot::from(&DocumentRepository::load(path.clone()).unwrap());
        let note_id = Uuid::new_v4().to_string();
        let note_content = json!({
            "type": "doc",
            "content": [{"type": "paragraph", "content": [
                {"type": "text", "marks": [{"type": "bold"}], "text": "Note text"}
            ]}]
        });
        editable.notes.push(serde_json::from_value(json!({
            "id": note_id,
            "ownerId": grandchild["cardId"],
            "contentJson": note_content.to_string(),
            "anchor": null,
        })).unwrap());
        DocumentRepository::save(path.clone(), editable).unwrap();

        let metadata = call_tool(&path, TOOL_GET_DOCUMENT, json!({}));
        assert_eq!(
            metadata["tree"],
            json!([
                {"cardId": first["cardId"], "parentId": null, "depth": 0},
                {"cardId": middle, "parentId": null, "depth": 0},
                {"cardId": last["cardId"], "parentId": null, "depth": 0},
                {"cardId": child["cardId"], "parentId": last["cardId"], "depth": 1},
                {"cardId": grandchild["cardId"], "parentId": child["cardId"], "depth": 2},
            ])
        );
        assert_eq!(metadata["treeDepthCounts"], json!([3, 1, 1]));

        let tree = call_tool(&path, TOOL_GET_TREE, json!({"format": "plainText"}));
        assert_eq!(tree["rootCardId"], Value::Null);
        assert_eq!(tree["cardCount"], 5);
        let entries = tree["entries"].as_array().unwrap();
        let map = metadata["tree"].as_array().unwrap();
        assert_eq!(entries.len(), map.len());
        for (entry, node) in entries.iter().zip(map) {
            let mut card = call_tool(
                &path, TOOL_GET_CARD, json!({"cardId": node["cardId"], "format": "plainText"}),
            );
            assert!(card.get("content").is_none());
            if node["cardId"] == grandchild["cardId"] {
                let rich = call_tool(
                    &path, TOOL_GET_CARD, json!({"cardId": node["cardId"], "format": "richJson"}),
                );
                assert!(rich.get("plainText").is_none());
                assert_eq!(rich["content"]["type"], "doc");
                let rich_note: Value = serde_json::from_str(rich["notes"][0]["contentJson"].as_str().unwrap()).unwrap();
                assert_eq!(rich_note, note_content);
                assert_eq!(card["notes"], json!([{
                    "id": note_id,
                    "ownerId": node["cardId"],
                    "anchor": null,
                    "plainText": "Note text",
                }]));
            }
            card["depth"] = node["depth"].clone();
            assert_eq!(entry, &card);
        }
        assert_eq!(entries[4]["plainText"], "Grandchild text");
        assert_eq!(entries[2]["childCardIds"], json!([child["cardId"]]));
        let branch = call_tool(&path, TOOL_GET_TREE, json!({"format": "plainText", "cardId": child["cardId"]}));
        assert_eq!(branch["rootCardId"], child["cardId"]);
        assert_eq!(branch["cardCount"], 2);
        let mut expected = entries[3..].to_vec();
        expected[0]["depth"] = json!(0);
        expected[1]["depth"] = json!(1);
        assert_eq!(branch["entries"], json!(expected));
        for invalid_id in [Value::Null, json!("  "), json!(123)] {
            let response = handle_request(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": TOOL_GET_TREE,
                    "arguments": {"documentPath": path, "cardId": invalid_id, "format": "plainText"}
                }
            }))
            .unwrap();
            assert_eq!(response["error"]["code"], -32602);
        }
        assert_eq!(
            call_tool(&path, TOOL_GET_TREE, json!({"format": "plainText", "cardId": "missing"}))["code"],
            "mcp_card_missing"
        );

        fs::remove_file(path).unwrap();
    }

    #[test]
    fn move_card_can_make_an_existing_root_the_parent_of_the_tree() {
        let path = temp_document_path("move-under-parent");
        DocumentRepository::create(path.clone()).unwrap();
        let initial = DocumentRepository::load(path.clone()).unwrap();
        let root = initial.cards[0].id.as_str();
        let parent = call_tool(&path, TOOL_CREATE_CARD, json!({"placement": "root"}));
        let parent_id = parent["cardId"].as_str().unwrap();
        let last = call_tool(&path, TOOL_CREATE_CARD, json!({"placement": "root"}));
        let last_id = last["cardId"].as_str().unwrap();
        let child = call_tool(&path, TOOL_CREATE_CARD, json!({
            "placement": "child", "referenceCardId": root
        }));
        let child_id = child["cardId"].as_str().unwrap();

        assert_eq!(call_tool(&path, TOOL_MOVE_CARD, json!({
            "cardId": root, "parentCardId": parent_id
        })), json!({
            "cardId": root, "targetCardId": parent_id, "placement": "child", "status": "moved"
        }));
        assert_eq!(call_tool(&path, TOOL_MOVE_CARD, json!({
            "cardId": last_id, "parentCardId": parent_id
        }))["status"], "moved");

        let metadata = call_tool(&path, TOOL_GET_DOCUMENT, json!({}));
        assert_eq!(metadata["tree"], json!([
            {"cardId": parent_id, "parentId": null, "depth": 0},
            {"cardId": root, "parentId": parent_id, "depth": 1},
            {"cardId": child_id, "parentId": root, "depth": 2},
            {"cardId": last_id, "parentId": parent_id, "depth": 1},
        ]));
        for (args, code) in [
            (json!({"cardId": parent_id, "parentCardId": child_id}), "mcp_move_target_invalid"),
            (json!({"cardId": parent_id, "parentCardId": parent_id}), "mcp_move_target_invalid"),
            (json!({"cardId": root, "parentCardId": parent_id, "afterCardId": last_id}), "mcp_move_target_ambiguous"),
            (json!({"cardId": root, "parentCardId": "missing"}), "mcp_card_missing"),
        ] {
            assert_eq!(call_tool(&path, TOOL_MOVE_CARD, args)["code"], code);
        }
        assert_eq!(call_tool(&path, TOOL_GET_DOCUMENT, json!({}))["revisionId"], metadata["revisionId"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn tree_pages_fit_the_payload_limit_and_pin_scope_format_and_revision() {
        let path = temp_document_path("tree-pages");
        DocumentRepository::create(path.clone()).unwrap();
        let initial = DocumentRepository::load(path.clone()).unwrap();
        let mut editable = EditableDocumentSnapshot::from(&initial);
        let root = initial.cards[0].id.clone();
        let text = "a".repeat(45 * 1024);
        let rich_text = json!({
            "type": "doc", "content": [{"type": "paragraph", "content": [
                {"type": "text", "text": text}
            ]}]
        });
        for index in 0..4 {
            let mut card = initial.cards[0].clone();
            card.id = Uuid::new_v4().to_string();
            card.parent_id = Some(root.clone());
            card.order_index = index;
            editable.contents.push(fablecraft_lib::storage::CardContentRecord {
                card_id: card.id.clone(),
                content_json: rich_text.to_string(),
            });
            editable.cards.push(card);
        }
        let ids = editable.cards.iter().map(|card| card.id.clone()).collect::<Vec<_>>();
        let revision = DocumentRepository::save(path.clone(), editable).unwrap().revision_id;

        let first = call_tool(&path, TOOL_GET_TREE, json!({"format": "plainText", "cardId": root}));
        let cursor = &first["nextCursor"];
        assert!(cursor.is_object());
        assert_eq!(first["cardCount"], 5);
        assert_eq!(first["revisionId"], revision);
        for args in [
            json!({"format": "richJson", "cardId": root, "cursor": cursor}),
            json!({"format": "plainText", "cursor": cursor}),
            json!({"format": "plainText", "cardId": root, "pageSize": 0}),
        ] {
            assert_eq!(call_tool(&path, TOOL_GET_TREE, args)["code"], "mcp_invalid_arguments");
        }
        let mut page = first.clone();
        let mut seen = Vec::new();
        loop {
            let entries = page["entries"].as_array().unwrap();
            assert!(!entries.is_empty());
            for entry in entries {
                seen.push(entry["card"]["id"].as_str().unwrap().to_string());
            }
            if page["nextCursor"].is_null() {
                break;
            }
            page = call_tool(&path, TOOL_GET_TREE, json!({
                "format": "plainText", "cardId": root, "cursor": page["nextCursor"]
            }));
        }
        assert_eq!(seen, ids);
        let rich_page = call_tool(&path, TOOL_GET_TREE, json!({
            "format": "richJson", "cardId": ids[1], "pageSize": 1
        }));
        assert_eq!(rich_page["entries"][0]["content"], rich_text);
        assert!(rich_page["entries"][0].get("plainText").is_none());
        assert!(rich_page["nextCursor"].is_null());

        call_tool(&path, TOOL_SET_CARD_TEXT, json!({"cardId": root, "text": "Updated"}));
        assert_eq!(call_tool(&path, TOOL_GET_TREE, json!({
            "format": "plainText", "cardId": root, "cursor": cursor
        }))["code"], "stale_document_revision");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn manuscript_character_ranges_share_editor_coordinates_and_check_revisions() {
        let path = temp_document_path("manuscript-range");
        DocumentRepository::create(path.clone()).unwrap();
        let initial = DocumentRepository::load(path.clone()).unwrap();
        let root = &initial.cards[0].id;
        let mut editable = EditableDocumentSnapshot::from(&initial);
        assert_eq!(
            call_tool(&path, TOOL_GET_DOCUMENT, json!({}))["manuscript"],
            Value::Null
        );

        let prose = json!({"type": "doc", "content": [
            {"type": "heading", "attrs": {"level": 1}, "content": [
                {"type": "text", "text": "A ", "marks": [{"type": "bold"}]},
                {"type": "text", "text": "😀"},
                {"type": "hardBreak"},
                {"type": "text", "text": "B"}
            ]},
            {"type": "horizontalRule"},
            {"type": "bulletList", "content": [{"type": "listItem", "content": [
                {"type": "paragraph", "content": [{"type": "text", "text": "Tail"}]}
            ]}]}
        ]});
        let passage_id = Uuid::new_v4();
        editable.manuscript = Some(
            serde_json::from_value(json!({
                "id": Uuid::new_v4(),
                "contentJson": prose.to_string(),
                "passages": [{"id": passage_id, "from": 3, "to": 5, "targetCardIds": [root]}]
            }))
            .unwrap(),
        );
        let revision = DocumentRepository::save(path.clone(), editable)
            .unwrap()
            .revision_id;
        let metadata = call_tool(&path, TOOL_GET_DOCUMENT, json!({}));
        assert_eq!(
            metadata["manuscript"],
            json!({"wordCount": 4, "characterCount": 11})
        );
        assert_eq!(metadata["revisionId"], revision);
        let full_text = call_tool(&path, TOOL_GET_MANUSCRIPT, json!({"format": "plainText"}));
        assert_eq!(full_text["text"], "A 😀\nB\nTail");
        assert_eq!(full_text["nextStartChar"], Value::Null);
        assert_eq!(
            call_tool(&path, TOOL_GET_MANUSCRIPT, json!({"format": "richJson", "startChar": 0}))["code"],
            "mcp_invalid_arguments"
        );

        let read = call_tool(
            &path,
            TOOL_GET_MANUSCRIPT,
            json!({
                "format": "plainText",
                "revisionId": revision, "startChar": 2, "endChar": 9
            }),
        );
        assert_eq!(read["text"], "😀\nB\nTa");
        assert_eq!(read["nextStartChar"], Value::Null);
        assert_eq!(
            read["blocks"],
            json!([
                {"startChar": 2, "endChar": 6, "from": 3, "to": 7},
                {"startChar": 7, "endChar": 9, "from": 12, "to": 14}
            ])
        );
        assert_eq!(read["passages"][0]["id"], json!(passage_id));

        for (start, end, replacement) in [(3, 4, "split"), (5, 8, "join"), (2, 4, "new\nline")] {
            let invalid = call_tool(
                &path,
                TOOL_EDIT_MANUSCRIPT,
                json!({
                    "baseRevisionId": revision, "startChar": start, "endChar": end, "replacementText": replacement
                }),
            );
            assert_eq!(invalid["code"], "invalid_manuscript");
        }
        let edit = json!({"baseRevisionId": revision, "startChar": 2, "endChar": 4, "replacementText": "long"});
        let updated = call_tool(&path, TOOL_EDIT_MANUSCRIPT, edit.clone());
        assert_ne!(updated["revisionId"], revision);
        assert_eq!(
            call_tool(&path, TOOL_EDIT_MANUSCRIPT, edit)["code"],
            "stale_document_revision"
        );
        assert_eq!(
            call_tool(
                &path,
                TOOL_GET_MANUSCRIPT,
                json!({
                "format": "plainText",
                    "revisionId": revision, "startChar": 0, "endChar": 1
                })
            )["code"],
            "stale_document_revision"
        );

        let full = call_tool(&path, TOOL_GET_MANUSCRIPT, json!({"format": "richJson"}));
        let manuscript = &full["manuscript"];
        let content: Value =
            serde_json::from_str(manuscript["contentJson"].as_str().unwrap()).unwrap();
        assert_eq!(
            content["content"][0]["content"][0]["marks"],
            json!([{"type":"bold"}])
        );
        assert_eq!(content["content"][0]["content"][1]["text"], "long");
        assert_eq!(
            manuscript["passages"][0],
            json!({
                "id": passage_id, "from": 3, "to": 7, "targetCardIds": [root]
            })
        );
        let inserted = call_tool(
            &path,
            TOOL_EDIT_MANUSCRIPT,
            json!({
                "baseRevisionId": updated["revisionId"], "startChar": 13, "endChar": 13, "replacementText": "!"
            }),
        );
        let deleted = call_tool(
            &path,
            TOOL_EDIT_MANUSCRIPT,
            json!({
                "baseRevisionId": inserted["revisionId"], "startChar": 9, "endChar": 13, "replacementText": ""
            }),
        );
        assert_eq!(
            call_tool(
                &path,
                TOOL_GET_MANUSCRIPT,
                json!({
                "format": "plainText",
                    "revisionId": deleted["revisionId"], "startChar": 9, "endChar": 10
                })
            )["text"],
            "!"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn manuscript_remains_accessible_after_deleting_the_last_root() {
        let path = temp_document_path("manuscript-without-cards");
        DocumentRepository::create(path.clone()).unwrap();
        let initial = DocumentRepository::load(path.clone()).unwrap();
        let mut editable = EditableDocumentSnapshot::from(&initial);
        let content = json!({
            "type": "doc",
            "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Draft"}]}]
        });
        editable.manuscript = Some(
            serde_json::from_value(json!({
                "id": Uuid::new_v4(), "contentJson": content.to_string(), "passages": []
            }))
            .unwrap(),
        );
        DocumentRepository::save(path.clone(), editable).unwrap();

        let child = call_tool(&path, TOOL_CREATE_CARD, json!({
            "placement": "child", "referenceCardId": initial.cards[0].id
        }));
        assert_eq!(child["status"], "created");
        let deleted = call_tool(
            &path,
            TOOL_DELETE_CARD,
            json!({"cardId": initial.cards[0].id}),
        );
        assert_eq!(deleted["status"], "deleted");

        let metadata = call_tool(&path, TOOL_GET_DOCUMENT, json!({}));
        assert_eq!(metadata["cardCount"], 0);
        assert_eq!(metadata["tree"], json!([]));
        assert_eq!(metadata["treeDepthCounts"], json!([]));
        assert_eq!(
            call_tool(&path, TOOL_GET_TREE, json!({"format": "plainText"})),
            json!({"rootCardId": null, "cardCount": 0, "entries": [], "revisionId": metadata["revisionId"], "nextCursor": null})
        );
        assert_eq!(
            metadata["manuscript"],
            json!({"wordCount": 1, "characterCount": 5})
        );
        let edited = call_tool(
            &path,
            TOOL_EDIT_MANUSCRIPT,
            json!({
                "baseRevisionId": metadata["revisionId"],
                "startChar": 0, "endChar": 5, "replacementText": "Prose"
            }),
        );
        assert_ne!(edited["revisionId"], metadata["revisionId"]);
        let read = call_tool(
            &path,
            TOOL_GET_MANUSCRIPT,
            json!({"format": "plainText", "revisionId": edited["revisionId"], "startChar": 0, "endChar": 5}),
        );
        assert_eq!(read["text"], "Prose");
        assert!(DocumentRepository::load(path.clone())
            .unwrap()
            .cards
            .is_empty());
        let created = call_tool(&path, TOOL_CREATE_CARD, json!({
            "placement": "root", "text": "# New root"
        }));
        assert_eq!(created["status"], "created");
        assert_eq!(created["parentCardId"], Value::Null);
        let card = call_tool(&path, TOOL_GET_CARD, json!({
            "cardId": created["cardId"], "format": "richJson"
        }));
        assert_eq!(card["content"]["content"][0]["type"], "heading");
        let metadata = call_tool(&path, TOOL_GET_DOCUMENT, json!({}));
        assert_eq!(metadata["revisionId"], created["revisionId"]);
        assert_eq!(metadata["manuscript"]["wordCount"], 1);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn manuscript_pages_reassemble_text_that_exceeds_the_payload_limit() {
        let path = temp_document_path("manuscript-pages");
        DocumentRepository::create(path.clone()).unwrap();
        let mut editable =
            EditableDocumentSnapshot::from(&DocumentRepository::load(path.clone()).unwrap());
        let paragraph = "😀 \"".repeat(120);
        let paragraphs = vec![paragraph; 300];
        let prose = json!({
            "type": "doc",
            "content": paragraphs.iter().map(|text| json!({
                "type": "paragraph", "content": [{"type": "text", "text": text}]
            })).collect::<Vec<_>>()
        });
        editable.manuscript = Some(
            serde_json::from_value(json!({
                "id": Uuid::new_v4(), "contentJson": prose.to_string(), "passages": []
            }))
            .unwrap(),
        );
        DocumentRepository::save(path.clone(), editable).unwrap();
        let metadata = call_tool(&path, TOOL_GET_DOCUMENT, json!({}));
        let end = metadata["manuscript"]["characterCount"].as_u64().unwrap();
        assert_eq!(
            call_tool(&path, TOOL_GET_MANUSCRIPT, json!({"format": "richJson"}))["code"],
            "mcp_payload_too_large"
        );

        let mut start = 0;
        let mut reassembled = String::new();
        loop {
            let page = call_tool(
                &path,
                TOOL_GET_MANUSCRIPT,
                json!({
                "format": "plainText",
                    "revisionId": metadata["revisionId"], "startChar": start, "endChar": end
                }),
            );
            let text = page["text"].as_str().unwrap();
            let actual_end = start + text.encode_utf16().count() as u64;
            assert_eq!(page["startChar"], start);
            assert_eq!(page["endChar"], actual_end);
            assert!(actual_end > start && actual_end <= end);
            reassembled.push_str(text);
            if actual_end == end {
                assert_eq!(page["nextStartChar"], Value::Null);
                break;
            }
            start = page["nextStartChar"].as_u64().unwrap();
            assert_eq!(start, actual_end);
        }
        assert_eq!(reassembled, paragraphs.join("\n"));
        fs::remove_file(path).unwrap();
    }
}
