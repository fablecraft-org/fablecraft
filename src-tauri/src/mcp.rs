use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tauri::State;
use uuid::Uuid;

use crate::app_state::AppState;
use crate::error::{AppError, AppErrorPayload, AppResult};
use crate::session::read_open_document_sessions;
use crate::storage::manuscript::{self, PlainText};
use crate::storage::{
    CardContentRecord, DocumentRepository, DocumentSnapshot, EditableDocumentSnapshot,
};

const EMPTY_EDITOR_DOCUMENT: &str = r#"{"type":"doc","content":[{"type":"paragraph"}]}"#;
const NEW_CARD_EDITOR_DOCUMENT: &str = EMPTY_EDITOR_DOCUMENT;
const MAX_MCP_ARGUMENT_BYTES: usize = 16 * 1024;
const MAX_MCP_PAYLOAD_BYTES: usize = 128 * 1024;
const TOOL_GET_OPEN_DOCUMENTS: &str = "fablecraft_get_open_documents";
const TOOL_GET_DOCUMENT: &str = "fablecraft_get_document";
const TOOL_GET_MANUSCRIPT: &str = "fablecraft_get_manuscript";
const TOOL_EDIT_MANUSCRIPT: &str = "fablecraft_edit_manuscript";
const TOOL_GET_CARD: &str = "fablecraft_get_card";
const TOOL_GET_SUBTREE: &str = "fablecraft_get_subtree";
const TOOL_SET_CARD_TEXT: &str = "fablecraft_set_card_text";
const TOOL_CREATE_CHILD: &str = "fablecraft_create_child";
const TOOL_CREATE_SIBLING_BEFORE: &str = "fablecraft_create_sibling_before";
const TOOL_CREATE_SIBLING_AFTER: &str = "fablecraft_create_sibling_after";
const TOOL_MOVE_CARD: &str = "fablecraft_move_card";
const TOOL_WRAP_LEVEL_IN_PARENT: &str = "fablecraft_wrap_level_in_parent";
const TOOL_DELETE_CARD: &str = "fablecraft_delete_card";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolDefinition {
    pub description: String,
    pub input_example: String,
    pub is_mutation: bool,
    pub name: String,
    pub scope: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolRequest {
    pub arguments_json: Option<String>,
    pub card_id: Option<String>,
    pub scope: String,
    pub tool_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolResponse {
    pub result_json: String,
    pub scope: String,
    pub snapshot: Option<DocumentSnapshot>,
    pub summary: String,
    pub tool_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadManuscriptArgs {
    revision_id: Option<String>,
    start_char: Option<usize>,
    end_char: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditManuscriptArgs {
    base_revision_id: String,
    from: Option<usize>,
    to: Option<usize>,
    insert: Option<Vec<Value>>,
    start_char: Option<usize>,
    end_char: Option<usize>,
    replacement_text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SetCardTextArgs {
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveCardArgs {
    after_card_id: Option<String>,
    before_card_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WrapLevelArgs {
    #[serde(default, rename = "cardIds")]
    card_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
enum MovePlacement {
    After,
    Before,
}

impl MovePlacement {
    fn as_str(self) -> &'static str {
        match self {
            MovePlacement::After => "after",
            MovePlacement::Before => "before",
        }
    }
}

#[tauri::command]
pub fn list_mcp_tools() -> Vec<McpToolDefinition> {
    vec![
        McpToolDefinition {
            description: "List document paths currently advertised by running Fablecraft windows."
                .to_string(),
            input_example: "{}".to_string(),
            is_mutation: false,
            name: TOOL_GET_OPEN_DOCUMENTS.to_string(),
            scope: "document".to_string(),
        },
        McpToolDefinition {
            description: "Read document metadata, including rootCardIds (all top-level cards in order), the saved revision, and manuscript word and character counts.".to_string(),
            input_example: "{\n  \"documentPath\": \"/path/to/story.fable\"\n}".to_string(),
            is_mutation: false,
            name: TOOL_GET_DOCUMENT.to_string(),
            scope: "document".to_string(),
        },
        McpToolDefinition {
            description: "Read a manuscript character range with its revision and passage links. Omit the range for the full rich-text manuscript.".to_string(),
            input_example: r#"{"documentPath":"/path/to/story.fable","revisionId":"revision-id","startChar":0,"endChar":100}"#.to_string(),
            is_mutation: false,
            name: TOOL_GET_MANUSCRIPT.to_string(),
            scope: "document".to_string(),
        },
        McpToolDefinition {
            description: "Replace a UTF-16 character range within one manuscript text block using replacementText. Alternatively supply a ProseMirror range and rich nodes. Both forms require the base revision.".to_string(),
            input_example: r#"{"documentPath":"/path/to/story.fable","baseRevisionId":"revision-id","startChar":0,"endChar":0,"replacementText":"New prose"}"#.to_string(),
            is_mutation: true,
            name: TOOL_EDIT_MANUSCRIPT.to_string(),
            scope: "document".to_string(),
        },
        McpToolDefinition {
            description: "Read one card.".to_string(),
            input_example:
                "{\n  \"documentPath\": \"/path/to/story.fable\",\n  \"cardId\": \"card-id\"\n}"
                    .to_string(),
            is_mutation: false,
            name: TOOL_GET_CARD.to_string(),
            scope: "card".to_string(),
        },
        McpToolDefinition {
            description: "Omit cardId to list all card IDs, parent IDs, and depths in tree order. Supply cardId to read that card and its descendants with content.".to_string(),
            input_example:
                "{\n  \"documentPath\": \"/path/to/story.fable\"\n}"
                    .to_string(),
            is_mutation: false,
            name: TOOL_GET_SUBTREE.to_string(),
            scope: "subtree".to_string(),
        },
        McpToolDefinition {
            description: "Replace the selected card's content with text. Markdown heading lines like \"# Title\" become rendered card headings; other Markdown syntax remains plain text."
                .to_string(),
            input_example:
                "{\n  \"documentPath\": \"/path/to/story.fable\",\n  \"cardId\": \"card-id\",\n  \"text\": \"# Scene title\\n\\nRewrite this beat.\"\n}"
                    .to_string(),
            is_mutation: true,
            name: TOOL_SET_CARD_TEXT.to_string(),
            scope: "card".to_string(),
        },
        McpToolDefinition {
            description: "Create an empty child card beneath the selected card.".to_string(),
            input_example:
                "{\n  \"documentPath\": \"/path/to/story.fable\",\n  \"parentCardId\": \"card-id\"\n}"
                    .to_string(),
            is_mutation: true,
            name: TOOL_CREATE_CHILD.to_string(),
            scope: "card".to_string(),
        },
        McpToolDefinition {
            description: "Create an empty sibling card immediately after the selected card."
                .to_string(),
            input_example:
                "{\n  \"documentPath\": \"/path/to/story.fable\",\n  \"siblingCardId\": \"card-id\"\n}"
                    .to_string(),
            is_mutation: true,
            name: TOOL_CREATE_SIBLING_AFTER.to_string(),
            scope: "card".to_string(),
        },
        McpToolDefinition {
            description: "Create an empty sibling card immediately before the selected card."
                .to_string(),
            input_example:
                "{\n  \"documentPath\": \"/path/to/story.fable\",\n  \"siblingCardId\": \"card-id\"\n}"
                    .to_string(),
            is_mutation: true,
            name: TOOL_CREATE_SIBLING_BEFORE.to_string(),
            scope: "card".to_string(),
        },
        McpToolDefinition {
            description: "Move a card before or after another card, reparenting it when needed."
                .to_string(),
            input_example:
                "{\n  \"documentPath\": \"/path/to/story.fable\",\n  \"cardId\": \"card-to-move\",\n  \"afterCardId\": \"target-card\"\n}"
                    .to_string(),
            is_mutation: true,
            name: TOOL_MOVE_CARD.to_string(),
            scope: "card".to_string(),
        },
        McpToolDefinition {
            description: "Wrap a contiguous list of sibling cards in a new empty parent card."
                .to_string(),
            input_example:
                "{\n  \"documentPath\": \"/path/to/story.fable\",\n  \"cardIds\": [\"card-a\", \"card-b\"]\n}"
                    .to_string(),
            is_mutation: true,
            name: TOOL_WRAP_LEVEL_IN_PARENT.to_string(),
            scope: "card".to_string(),
        },
        McpToolDefinition {
            description: "Delete the selected card and its subtree.".to_string(),
            input_example:
                "{\n  \"documentPath\": \"/path/to/story.fable\",\n  \"cardId\": \"card-id\"\n}"
                    .to_string(),
            is_mutation: true,
            name: TOOL_DELETE_CARD.to_string(),
            scope: "card".to_string(),
        },
    ]
}

#[tauri::command]
pub async fn invoke_mcp_tool(
    request: McpToolRequest,
    state: State<'_, AppState>,
) -> Result<McpToolResponse, AppErrorPayload> {
    let (path, request) = match external_style_request(request.clone())? {
        Some((path, normalized_request)) => (path, normalized_request),
        None => (current_document_path(&state)?, request),
    };
    crate::commands::document_worker(move || invoke_mcp_tool_for_path(path, request)).await
}

pub fn invoke_mcp_tool_for_path(
    path: PathBuf,
    request: McpToolRequest,
) -> Result<McpToolResponse, AppErrorPayload> {
    invoke_mcp_tool_inner(path, request).map_err(AppErrorPayload::from)
}

fn invoke_mcp_tool_inner(path: PathBuf, request: McpToolRequest) -> AppResult<McpToolResponse> {
    if let Some(arguments_json) = &request.arguments_json {
        if arguments_json.len() > MAX_MCP_ARGUMENT_BYTES {
            return Err(AppError::invalid_input(
                "mcp_arguments_too_large",
                format!("MCP tool arguments must stay under {MAX_MCP_ARGUMENT_BYTES} bytes.",),
            ));
        }
    }

    if normalize_tool_name(request.tool_name.as_str()) == TOOL_GET_OPEN_DOCUMENTS {
        let response = get_open_documents(request)?;
        enforce_payload_limit(&response)?;
        return Ok(response);
    }

    let snapshot = repository_result(DocumentRepository::load(path.clone()))?;

    let mut response = match normalize_tool_name(request.tool_name.as_str()) {
        TOOL_GET_OPEN_DOCUMENTS => get_open_documents(request),
        TOOL_GET_DOCUMENT => read_document(snapshot, request),
        TOOL_GET_CARD => read_card(snapshot, request),
        TOOL_GET_MANUSCRIPT => read_manuscript(snapshot, request),
        TOOL_EDIT_MANUSCRIPT => edit_manuscript(path, snapshot, request),
        TOOL_GET_SUBTREE => read_subtree(snapshot, request),
        TOOL_SET_CARD_TEXT => mutate_card_text(path, snapshot, request),
        TOOL_CREATE_CHILD => create_child(path, snapshot, request),
        TOOL_CREATE_SIBLING_BEFORE => create_sibling_before(path, snapshot, request),
        TOOL_CREATE_SIBLING_AFTER => create_sibling_after(path, snapshot, request),
        TOOL_MOVE_CARD => move_card(path, snapshot, request),
        TOOL_WRAP_LEVEL_IN_PARENT => wrap_level(path, snapshot, request),
        TOOL_DELETE_CARD => delete_card(path, snapshot, request),
        _ => Err(AppError::invalid_input(
            "mcp_tool_missing",
            format!("Unknown MCP tool \"{}\".", request.tool_name),
        )),
    }?;

    // A write has already committed. Omit an oversized snapshot rather than
    // returning a failure that would invite the caller to repeat the write.
    if response.snapshot.is_some() && enforce_payload_limit(&response).is_err() {
        response.snapshot = None;
        if response.result_json.len() > MAX_MCP_PAYLOAD_BYTES / 3 {
            response.result_json = r#"{"committed":true}"#.to_string();
        }
    }
    enforce_payload_limit(&response)?;

    Ok(response)
}

fn normalize_tool_name(tool_name: &str) -> &str {
    match tool_name {
        "fablecraft.get_open_documents" => TOOL_GET_OPEN_DOCUMENTS,
        "fablecraft.get_document" => TOOL_GET_DOCUMENT,
        "fablecraft.get_manuscript" => TOOL_GET_MANUSCRIPT,
        "fablecraft.edit_manuscript" => TOOL_EDIT_MANUSCRIPT,
        "fablecraft.get_card" => TOOL_GET_CARD,
        "fablecraft.get_subtree" => TOOL_GET_SUBTREE,
        "fablecraft.set_card_text" => TOOL_SET_CARD_TEXT,
        "fablecraft.create_child" => TOOL_CREATE_CHILD,
        "fablecraft.create_sibling_before" => TOOL_CREATE_SIBLING_BEFORE,
        "fablecraft.create_sibling_after" => TOOL_CREATE_SIBLING_AFTER,
        "fablecraft.move_card" => TOOL_MOVE_CARD,
        "fablecraft.wrap_level_in_parent" => TOOL_WRAP_LEVEL_IN_PARENT,
        "fablecraft.delete_card" => TOOL_DELETE_CARD,
        _ => tool_name,
    }
}

fn get_open_documents(request: McpToolRequest) -> AppResult<McpToolResponse> {
    let session_file = read_open_document_sessions()?;
    let document_paths = session_file
        .open_documents
        .iter()
        .map(|session| session.document_path.clone())
        .collect::<Vec<_>>();
    let payload = json!({
        "documentPaths": document_paths,
        "openDocuments": session_file.open_documents,
        "updatedAtMs": session_file.updated_at_ms,
    });

    Ok(McpToolResponse {
        result_json: serialize_result(&payload)?,
        scope: request.scope,
        snapshot: None,
        summary: format!("Loaded {} open document path(s).", document_paths.len()),
        tool_name: request.tool_name,
    })
}

fn read_document(
    snapshot: DocumentSnapshot,
    request: McpToolRequest,
) -> AppResult<McpToolResponse> {
    let root_card_ids = sorted_cards_for_parent(&snapshot.cards, None)
        .into_iter()
        .map(|card| &card.id)
        .collect::<Vec<_>>();
    if root_card_ids.is_empty() && !snapshot.cards.is_empty() {
        return Err(AppError::storage(
            "missing_root_card",
            "The open document is missing its root card.",
            None,
        ));
    }
    let manuscript = snapshot
        .manuscript
        .as_ref()
        .map(|prose| {
            let plain = PlainText::from_manuscript(prose)?;
            Ok::<_, AppError>(json!({
                "wordCount": plain.text.split_whitespace().count(),
                "characterCount": plain.character_count,
            }))
        })
        .transpose()?;
    let payload = json!({
        "summary": snapshot.summary,
        "rootCardId": root_card_ids.first(),
        "rootCardIds": root_card_ids,
        "cardCount": snapshot.cards.len(),
        "treeDepthCounts": tree_depth_counts(&snapshot),
        "hasManuscript": snapshot.manuscript.is_some(),
        "manuscript": manuscript,
        "revisionId": snapshot.revisions.first().map(|revision| &revision.id),
    });

    Ok(McpToolResponse {
        result_json: serialize_result(&payload)?,
        scope: request.scope,
        snapshot: None,
        summary: "Loaded document metadata.".to_string(),
        tool_name: request.tool_name,
    })
}

fn read_manuscript(snapshot: DocumentSnapshot, request: McpToolRequest) -> AppResult<McpToolResponse> {
    let args: ReadManuscriptArgs = parse_arguments(request.arguments_json)?;
    let revision_id = snapshot
        .revisions
        .first()
        .map(|revision| revision.id.as_str());
    if args
        .revision_id
        .as_deref()
        .is_some_and(|expected| Some(expected) != revision_id)
    {
        return Err(AppError::conflict(
            "stale_document_revision",
            "The manuscript changed. Read the current revision before requesting another range.",
        ));
    }
    let mut response = McpToolResponse {
        result_json: String::new(),
        scope: request.scope,
        snapshot: None,
        summary: "Loaded manuscript.".to_string(),
        tool_name: request.tool_name,
    };
    match (args.start_char, args.end_char) {
        (None, None) => {
            response.result_json = serialize_result(&json!({
                "revisionId": revision_id,
                "manuscript": snapshot.manuscript,
            }))?;
        }
        (Some(start), Some(end)) if start <= end => {
            let prose = snapshot.manuscript.as_ref().ok_or_else(|| {
                AppError::not_found("manuscript_missing", "This document has no manuscript.")
            })?;
            let plain = PlainText::from_manuscript(prose)?;
            let start_byte = plain.byte_index(start)?;
            let end_byte = plain.byte_index(end)?;
            let requested = &plain.text[start_byte..end_byte];
            let first_char_bytes = requested.chars().next().map_or(0, char::len_utf8);
            let mut page_bytes = requested.len().min(MAX_MCP_PAYLOAD_BYTES / 4);
            loop {
                while !requested.is_char_boundary(page_bytes) {
                    page_bytes -= 1;
                }
                let text = &requested[..page_bytes];
                let page_end = start + text.encode_utf16().count();
                let blocks = plain.block_ranges(start, page_end);
                let passages: Vec<_> = prose
                    .passages
                    .iter()
                    .filter(|passage| {
                        let first = blocks.partition_point(|block| block.to <= passage.from);
                        blocks
                            .get(first)
                            .is_some_and(|block| block.from < passage.to)
                    })
                    .collect();
                response.result_json = serialize_result(&json!({
                    "revisionId": revision_id,
                    "manuscriptId": prose.id,
                    "startChar": start,
                    "endChar": page_end,
                    "text": text,
                    "blocks": blocks,
                    "passages": passages,
                    "nextStartChar": (page_end < end).then_some(page_end),
                }))?;
                match enforce_payload_limit(&response) {
                    Ok(()) => break,
                    Err(error) if page_bytes <= first_char_bytes => {
                        return Err(error);
                    }
                    Err(_) => {
                        page_bytes = (page_bytes / 2).max(first_char_bytes);
                    }
                }
            }
        }
        _ => {
            return Err(AppError::invalid_input(
                "mcp_invalid_arguments",
                "Supply both startChar and endChar as an ordered range.",
            ))
        }
    }
    Ok(response)
}

fn edit_manuscript(
    path: PathBuf,
    snapshot: DocumentSnapshot,
    request: McpToolRequest,
) -> AppResult<McpToolResponse> {
    let args: EditManuscriptArgs = parse_arguments(request.arguments_json)?;
    if snapshot.revisions.first().map(|rev| rev.id.as_str()) != Some(&args.base_revision_id) {
        return Err(AppError::conflict(
            "stale_document_revision",
            "Read the current manuscript revision before editing its ranges.",
        ));
    }
    let mut editable = editable_snapshot(&snapshot);
    let prose = editable.manuscript.as_mut().ok_or_else(|| {
        AppError::not_found("manuscript_missing", "This document has no manuscript.")
    })?;
    match (
        args.from,
        args.to,
        args.insert,
        args.start_char,
        args.end_char,
        args.replacement_text,
    ) {
        (Some(from), Some(to), Some(insert), None, None, None) => {
            manuscript::edit(prose, from, to, &insert)?;
        }
        (None, None, None, Some(start), Some(end), Some(replacement)) => {
            manuscript::edit_plain_text(prose, start, end, &replacement)?;
        }
        _ => {
            return Err(AppError::invalid_input(
                "mcp_invalid_arguments",
                "Supply startChar, endChar and replacementText, or from, to and insert.",
            ))
        }
    }
    let result = repository_result(DocumentRepository::save(path, editable))?;
    Ok(McpToolResponse {
        result_json: serialize_result(&json!({ "revisionId": result.revision_id }))?,
        scope: request.scope,
        snapshot: None,
        summary: "Saved manuscript edit.".to_string(),
        tool_name: request.tool_name,
    })
}

fn read_card(snapshot: DocumentSnapshot, request: McpToolRequest) -> AppResult<McpToolResponse> {
    let card = card_for_request(&snapshot, request.card_id.as_deref())?;
    let payload = card_payload(&snapshot, &card.id)?;

    Ok(McpToolResponse {
        result_json: serialize_result(&payload)?,
        scope: request.scope,
        snapshot: None,
        summary: format!("Loaded card {}.", card.id),
        tool_name: request.tool_name,
    })
}

fn read_subtree(snapshot: DocumentSnapshot, request: McpToolRequest) -> AppResult<McpToolResponse> {
    let root = request
        .card_id
        .as_deref()
        .map(|id| card_for_request(&snapshot, Some(id)))
        .transpose()?;
    let ordered_cards = subtree_cards(&snapshot, root);
    let Some(root) = root else {
        let entries = ordered_cards
            .iter()
            .map(|(card, depth)| {
                json!({
                    "card": { "id": card.id, "parentId": card.parent_id },
                    "depth": depth,
                })
            })
            .collect::<Vec<_>>();
        let payload = json!({
            "cardCount": entries.len(),
            "entries": entries,
            "rootCardId": null,
        });
        return Ok(McpToolResponse {
            result_json: serialize_result(&payload)?,
            scope: request.scope,
            snapshot: None,
            summary: format!("Loaded the document tree with {} card(s).", entries.len()),
            tool_name: request.tool_name,
        });
    };

    let entries = ordered_cards
        .iter()
        .map(|(card, depth)| {
            let payload = card_payload(&snapshot, &card.id)?;

            Ok(json!({
                "card": payload["card"].clone(),
                "content": payload["content"].clone(),
                "depth": depth,
                "notes": payload["notes"].clone(),
                "plainText": payload["plainText"].clone(),
            }))
        })
        .collect::<AppResult<Vec<_>>>()?;
    let payload = json!({
        "cardCount": entries.len(),
        "entries": entries,
        "rootCardId": root.id,
    });

    Ok(McpToolResponse {
        result_json: serialize_result(&payload)?,
        scope: request.scope,
        snapshot: None,
        summary: format!(
            "Loaded subtree rooted at {} with {} card(s).",
            root.id,
            ordered_cards.len()
        ),
        tool_name: request.tool_name,
    })
}

fn mutate_card_text(
    path: PathBuf,
    snapshot: DocumentSnapshot,
    request: McpToolRequest,
) -> AppResult<McpToolResponse> {
    let card = card_for_request(&snapshot, request.card_id.as_deref())?;
    let card_id = card.id.clone();
    let args: SetCardTextArgs = parse_arguments(request.arguments_json.clone())?;
    let next_content_json = content_json_for_plain_text(&args.text)?;
    let existing_index = snapshot
        .contents
        .iter()
        .position(|content| content.card_id == card_id);
    let mut next_contents = snapshot.contents.clone();

    match existing_index {
        Some(index) => {
            next_contents[index] = CardContentRecord {
                card_id: card_id.clone(),
                content_json: next_content_json,
            };
        }
        None => next_contents.push(CardContentRecord {
            card_id: card_id.clone(),
            content_json: next_content_json,
        }),
    }

    let next_snapshot = DocumentSnapshot {
        cards: snapshot.cards.clone(),
        contents: next_contents,
        notes: snapshot.notes.iter().cloned().map(|mut note| {
            if note.owner_id == card_id { note.anchor = None; }
            note
        }).collect(),
        manuscript: snapshot.manuscript.clone(),
        revisions: snapshot.revisions.clone(),
        summary: snapshot.summary.clone(),
    };
    let _persisted_snapshot = save_and_reload(path, next_snapshot)?;
    let result_json = serialize_result(&json!({
        "cardId": card_id,
        "status": "updated",
    }))?;

    Ok(McpToolResponse {
        result_json,
        scope: request.scope,
        snapshot: None,
        summary: format!("Updated card {}.", card_id),
        tool_name: request.tool_name,
    })
}

fn create_child(
    path: PathBuf,
    snapshot: DocumentSnapshot,
    request: McpToolRequest,
) -> AppResult<McpToolResponse> {
    let parent = card_for_request(&snapshot, request.card_id.as_deref())?;
    let parent_id = parent.id.clone();
    let next_card_id = Uuid::new_v4().to_string();
    let next_snapshot = create_child_snapshot(&snapshot, &parent_id, &next_card_id)?;
    let _persisted_snapshot = save_and_reload(path, next_snapshot)?;
    let result_json = serialize_result(&json!({
        "cardId": next_card_id,
        "parentCardId": parent_id,
        "status": "created",
    }))?;

    Ok(McpToolResponse {
        result_json,
        scope: request.scope,
        snapshot: None,
        summary: format!("Created child card {}.", next_card_id),
        tool_name: request.tool_name,
    })
}

fn create_sibling_before(
    path: PathBuf,
    snapshot: DocumentSnapshot,
    request: McpToolRequest,
) -> AppResult<McpToolResponse> {
    let sibling = card_for_request(&snapshot, request.card_id.as_deref())?;
    let sibling_id = sibling.id.clone();
    let next_card_id = Uuid::new_v4().to_string();
    let next_snapshot = create_sibling_snapshot(&snapshot, &sibling_id, &next_card_id, 0)?;
    let _persisted_snapshot = save_and_reload(path, next_snapshot)?;
    let result_json = serialize_result(&json!({
        "cardId": next_card_id,
        "siblingCardId": sibling_id,
        "status": "created",
    }))?;

    Ok(McpToolResponse {
        result_json,
        scope: request.scope,
        snapshot: None,
        summary: format!("Created sibling card {}.", next_card_id),
        tool_name: request.tool_name,
    })
}

fn create_sibling_after(
    path: PathBuf,
    snapshot: DocumentSnapshot,
    request: McpToolRequest,
) -> AppResult<McpToolResponse> {
    let sibling = card_for_request(&snapshot, request.card_id.as_deref())?;
    let sibling_id = sibling.id.clone();
    let next_card_id = Uuid::new_v4().to_string();
    let next_snapshot = create_sibling_snapshot(&snapshot, &sibling_id, &next_card_id, 1)?;
    let _persisted_snapshot = save_and_reload(path, next_snapshot)?;
    let result_json = serialize_result(&json!({
        "cardId": next_card_id,
        "siblingCardId": sibling_id,
        "status": "created",
    }))?;

    Ok(McpToolResponse {
        result_json,
        scope: request.scope,
        snapshot: None,
        summary: format!("Created sibling card {}.", next_card_id),
        tool_name: request.tool_name,
    })
}

fn move_card(
    path: PathBuf,
    snapshot: DocumentSnapshot,
    request: McpToolRequest,
) -> AppResult<McpToolResponse> {
    let card = card_for_request(&snapshot, request.card_id.as_deref())?;
    let card_id = card.id.clone();
    let args: MoveCardArgs = parse_arguments(request.arguments_json.clone())?;
    let (target_card_id, placement) = move_target(args)?;
    let next_snapshot = move_card_snapshot(&snapshot, &card_id, &target_card_id, placement)?;
    let _persisted_snapshot = save_and_reload(path, next_snapshot)?;
    let result_json = serialize_result(&json!({
        "cardId": card_id,
        "placement": placement.as_str(),
        "status": "moved",
        "targetCardId": target_card_id,
    }))?;

    Ok(McpToolResponse {
        result_json,
        scope: request.scope,
        snapshot: None,
        summary: format!(
            "Moved card {} {} {}.",
            card_id,
            placement.as_str(),
            target_card_id
        ),
        tool_name: request.tool_name,
    })
}

fn wrap_level(
    path: PathBuf,
    snapshot: DocumentSnapshot,
    request: McpToolRequest,
) -> AppResult<McpToolResponse> {
    let args: WrapLevelArgs = parse_arguments(request.arguments_json.clone())?;
    let card_ids = if args.card_ids.is_empty() {
        vec![request.card_id.clone().ok_or_else(|| {
            AppError::invalid_input(
                "mcp_card_ids_required",
                "Wrap level requires a non-empty cardIds array.",
            )
        })?]
    } else {
        args.card_ids
    };
    let next_card_id = Uuid::new_v4().to_string();
    let next_snapshot = wrap_cards_in_parent_snapshot(&snapshot, &card_ids, &next_card_id)?;
    let _persisted_snapshot = save_and_reload(path, next_snapshot)?;
    let result_json = serialize_result(&json!({
        "cardId": next_card_id,
        "wrappedCardIds": card_ids,
        "status": "created",
    }))?;

    Ok(McpToolResponse {
        result_json,
        scope: request.scope,
        snapshot: None,
        summary: format!("Wrapped the current level in parent card {}.", next_card_id),
        tool_name: request.tool_name,
    })
}

fn delete_card(
    path: PathBuf,
    snapshot: DocumentSnapshot,
    request: McpToolRequest,
) -> AppResult<McpToolResponse> {
    let card = card_for_request(&snapshot, request.card_id.as_deref())?;
    let card_id = card.id.clone();
    let next_snapshot = delete_card_subtree_snapshot(&snapshot, &card_id)?;
    let _persisted_snapshot = save_and_reload(path, next_snapshot)?;
    let result_json = serialize_result(&json!({
        "cardId": card_id,
        "status": "deleted",
    }))?;

    Ok(McpToolResponse {
        result_json,
        scope: request.scope,
        snapshot: None,
        summary: format!("Deleted card {} and its subtree.", card_id),
        tool_name: request.tool_name,
    })
}

fn parse_arguments<T: for<'de> Deserialize<'de>>(arguments_json: Option<String>) -> AppResult<T> {
    let raw_arguments = arguments_json.unwrap_or_else(|| "{}".to_string());

    serde_json::from_str(&raw_arguments).map_err(|error| {
        AppError::invalid_input(
            "mcp_invalid_arguments",
            format!("The MCP arguments could not be parsed: {error}."),
        )
    })
}

fn move_target(args: MoveCardArgs) -> AppResult<(String, MovePlacement)> {
    match (args.before_card_id, args.after_card_id) {
        (Some(before_card_id), None) if !before_card_id.trim().is_empty() => {
            Ok((before_card_id, MovePlacement::Before))
        }
        (None, Some(after_card_id)) if !after_card_id.trim().is_empty() => {
            Ok((after_card_id, MovePlacement::After))
        }
        (Some(_), Some(_)) => Err(AppError::invalid_input(
            "mcp_move_target_ambiguous",
            "Move card requires either beforeCardId or afterCardId, not both.",
        )),
        _ => Err(AppError::invalid_input(
            "mcp_move_target_required",
            "Move card requires either beforeCardId or afterCardId.",
        )),
    }
}

fn save_and_reload(path: PathBuf, snapshot: DocumentSnapshot) -> AppResult<DocumentSnapshot> {
    repository_result(DocumentRepository::save(
        path.clone(),
        editable_snapshot(&snapshot),
    ))?;
    repository_result(DocumentRepository::load(path))
}

fn editable_snapshot(snapshot: &DocumentSnapshot) -> EditableDocumentSnapshot {
    let mut editable = EditableDocumentSnapshot::from(snapshot);
    editable.notes.retain(|note| editable.cards.iter().any(|card| card.id == note.owner_id));
    if let Some(prose) = &mut editable.manuscript {
        crate::storage::manuscript::retain_targets(prose, &editable.cards);
    }
    editable
}

fn create_card_record(
    snapshot: &DocumentSnapshot,
    id: &str,
    parent_id: Option<String>,
    order_index: usize,
) -> crate::storage::CardRecord {
    crate::storage::CardRecord {
        document_id: snapshot.summary.document_id.clone(),
        id: id.to_string(),
        order_index,
        parent_id,
        card_type: "card".to_string(),
    }
}

fn create_child_snapshot(
    snapshot: &DocumentSnapshot,
    parent_id: &str,
    next_card_id: &str,
) -> AppResult<DocumentSnapshot> {
    let sibling_count = snapshot
        .cards
        .iter()
        .filter(|card| card.parent_id.as_deref() == Some(parent_id))
        .count();
    let mut next_cards = snapshot.cards.clone();
    next_cards.push(create_card_record(
        snapshot,
        next_card_id,
        Some(parent_id.to_string()),
        sibling_count,
    ));
    let mut next_contents = snapshot.contents.clone();
    next_contents.push(CardContentRecord {
        card_id: next_card_id.to_string(),
        content_json: NEW_CARD_EDITOR_DOCUMENT.to_string(),
    });

    Ok(DocumentSnapshot {
        cards: sort_cards(next_cards),
        contents: sort_contents(next_contents),
        notes: snapshot.notes.clone(),
        manuscript: snapshot.manuscript.clone(),
        revisions: snapshot.revisions.clone(),
        summary: snapshot.summary.clone(),
    })
}

fn create_sibling_snapshot(
    snapshot: &DocumentSnapshot,
    sibling_id: &str,
    next_card_id: &str,
    insertion_offset: usize,
) -> AppResult<DocumentSnapshot> {
    let sibling = snapshot
        .cards
        .iter()
        .find(|card| card.id == sibling_id)
        .ok_or_else(|| {
            AppError::not_found(
                "mcp_card_missing",
                format!("No card exists with id {}.", sibling_id),
            )
        })?;
    let parent_id = sibling.parent_id.clone();
    let mut sibling_group = snapshot
        .cards
        .iter()
        .filter(|card| card.parent_id == parent_id)
        .cloned()
        .collect::<Vec<_>>();
    sibling_group.sort_by(|left, right| {
        left.order_index
            .cmp(&right.order_index)
            .then(left.id.cmp(&right.id))
    });
    let insertion_index = sibling_group
        .iter()
        .position(|card| card.id == sibling_id)
        .ok_or_else(|| {
            AppError::not_found(
                "mcp_card_missing",
                format!("No card exists with id {}.", sibling_id),
            )
        })?
        + insertion_offset;
    sibling_group.insert(
        insertion_index,
        create_card_record(snapshot, next_card_id, parent_id.clone(), insertion_index),
    );

    for (index, card) in sibling_group.iter_mut().enumerate() {
        card.order_index = index;
    }

    let mut next_cards = snapshot
        .cards
        .iter()
        .filter(|card| card.parent_id != parent_id)
        .cloned()
        .collect::<Vec<_>>();
    next_cards.extend(sibling_group);

    let mut next_contents = snapshot.contents.clone();
    next_contents.push(CardContentRecord {
        card_id: next_card_id.to_string(),
        content_json: NEW_CARD_EDITOR_DOCUMENT.to_string(),
    });

    Ok(DocumentSnapshot {
        cards: sort_cards(next_cards),
        contents: sort_contents(next_contents),
        notes: snapshot.notes.clone(),
        manuscript: snapshot.manuscript.clone(),
        revisions: snapshot.revisions.clone(),
        summary: snapshot.summary.clone(),
    })
}

fn move_card_snapshot(
    snapshot: &DocumentSnapshot,
    card_id: &str,
    target_card_id: &str,
    placement: MovePlacement,
) -> AppResult<DocumentSnapshot> {
    if card_id == target_card_id {
        return Err(AppError::invalid_input(
            "mcp_move_target_invalid",
            "A card cannot be moved relative to itself.",
        ));
    }

    let moving_card = snapshot
        .cards
        .iter()
        .find(|card| card.id == card_id)
        .cloned()
        .ok_or_else(|| {
            AppError::not_found(
                "mcp_card_missing",
                format!("No card exists with id {}.", card_id),
            )
        })?;
    let target_card = snapshot
        .cards
        .iter()
        .find(|card| card.id == target_card_id)
        .cloned()
        .ok_or_else(|| {
            AppError::not_found(
                "mcp_card_missing",
                format!("No card exists with id {}.", target_card_id),
            )
        })?;
    let descendant_ids = collect_descendant_ids(&snapshot.cards, card_id);

    if descendant_ids.contains(target_card_id) {
        return Err(AppError::invalid_input(
            "mcp_move_target_invalid",
            "A card cannot be moved relative to one of its descendants.",
        ));
    }

    let old_parent_id = moving_card.parent_id.clone();
    let next_parent_id = target_card.parent_id.clone();
    let mut remaining_cards = snapshot
        .cards
        .iter()
        .filter(|card| card.id != card_id)
        .cloned()
        .collect::<Vec<_>>();

    reindex_cards_for_parent(&mut remaining_cards, old_parent_id.as_deref());

    let mut target_sibling_group = remaining_cards
        .iter()
        .filter(|card| card.parent_id == next_parent_id)
        .cloned()
        .collect::<Vec<_>>();
    target_sibling_group.sort_by(|left, right| {
        left.order_index
            .cmp(&right.order_index)
            .then(left.id.cmp(&right.id))
    });
    let target_index = target_sibling_group
        .iter()
        .position(|card| card.id == target_card_id)
        .ok_or_else(|| {
            AppError::not_found(
                "mcp_card_missing",
                format!("No card exists with id {}.", target_card_id),
            )
        })?;
    let insertion_index = match placement {
        MovePlacement::Before => target_index,
        MovePlacement::After => target_index + 1,
    };
    let mut next_card = moving_card;
    next_card.parent_id = next_parent_id.clone();
    next_card.order_index = insertion_index;
    target_sibling_group.insert(insertion_index, next_card);

    for (index, card) in target_sibling_group.iter_mut().enumerate() {
        card.order_index = index;
    }

    let mut next_cards = remaining_cards
        .into_iter()
        .filter(|card| card.parent_id != next_parent_id)
        .collect::<Vec<_>>();
    next_cards.extend(target_sibling_group);

    Ok(DocumentSnapshot {
        cards: sort_cards(next_cards),
        contents: snapshot.contents.clone(),
        notes: snapshot.notes.clone(),
        manuscript: snapshot.manuscript.clone(),
        revisions: snapshot.revisions.clone(),
        summary: snapshot.summary.clone(),
    })
}

fn wrap_cards_in_parent_snapshot(
    snapshot: &DocumentSnapshot,
    card_ids: &[String],
    next_parent_id: &str,
) -> AppResult<DocumentSnapshot> {
    if card_ids.is_empty() {
        return Err(AppError::invalid_input(
            "mcp_card_ids_required",
            "Wrap level requires at least one card id.",
        ));
    }
    let selected_id_set = card_ids
        .iter()
        .cloned()
        .collect::<std::collections::HashSet<_>>();

    if selected_id_set.len() != card_ids.len() {
        return Err(AppError::invalid_input(
            "mcp_card_ids_must_be_unique",
            "Wrapped card ids must be unique.",
        ));
    }

    let selected_cards = card_ids
        .iter()
        .map(|card_id| {
            snapshot
                .cards
                .iter()
                .find(|candidate| candidate.id == *card_id)
                .cloned()
                .ok_or_else(|| {
                    AppError::not_found(
                        "mcp_card_missing",
                        format!("No card exists with id {}.", card_id),
                    )
                })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let parent_id = selected_cards[0].parent_id.clone();

    if selected_cards
        .iter()
        .any(|candidate| candidate.parent_id != parent_id)
    {
        return Err(AppError::invalid_input(
            "mcp_cards_must_share_parent",
            "Wrapped cards must be in the same sibling group.",
        ));
    }

    let mut sibling_group = snapshot
        .cards
        .iter()
        .filter(|candidate| candidate.parent_id == parent_id)
        .cloned()
        .collect::<Vec<_>>();
    sibling_group.sort_by(|left, right| {
        left.order_index
            .cmp(&right.order_index)
            .then(left.id.cmp(&right.id))
    });
    let selected_indexes = sibling_group
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            if selected_id_set.contains(&candidate.id) {
                Some(index)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();

    if selected_indexes.is_empty() {
        return Err(AppError::invalid_input(
            "mcp_card_ids_required",
            "Wrap level requires at least one card id.",
        ));
    }

    let first_selected_index = *selected_indexes
        .first()
        .expect("selected indexes is not empty");
    let last_selected_index = *selected_indexes
        .last()
        .expect("selected indexes is not empty");

    if selected_indexes.len() != last_selected_index - first_selected_index + 1 {
        return Err(AppError::invalid_input(
            "mcp_cards_must_be_contiguous",
            "Wrapped cards must be contiguous siblings.",
        ));
    }

    let next_parent = create_card_record(
        snapshot,
        next_parent_id,
        parent_id.clone(),
        first_selected_index,
    );
    let wrapped_children = sibling_group[first_selected_index..=last_selected_index]
        .iter()
        .enumerate()
        .map(|(index, candidate)| {
            let mut wrapped = candidate.clone();
            wrapped.order_index = index;
            wrapped.parent_id = Some(next_parent_id.to_string());
            wrapped
        })
        .collect::<Vec<_>>();
    let next_sibling_group = sibling_group
        .into_iter()
        .filter(|candidate| !selected_id_set.contains(&candidate.id))
        .enumerate()
        .flat_map(|(index, mut candidate)| {
            if index == first_selected_index {
                candidate.order_index = index + 1;
                vec![next_parent.clone(), candidate]
            } else {
                candidate.order_index = if index < first_selected_index {
                    index
                } else {
                    index + 1
                };
                vec![candidate]
            }
        })
        .collect::<Vec<_>>();
    let next_sibling_group = if first_selected_index >= next_sibling_group.len() {
        let mut group = next_sibling_group;
        group.push(next_parent);
        group
    } else {
        next_sibling_group
    };

    let mut next_cards = snapshot
        .cards
        .iter()
        .filter(|candidate| candidate.parent_id != parent_id)
        .filter(|candidate| !selected_id_set.contains(&candidate.id))
        .cloned()
        .collect::<Vec<_>>();
    next_cards.extend(next_sibling_group);
    next_cards.extend(wrapped_children);

    let mut next_contents = snapshot.contents.clone();
    next_contents.push(CardContentRecord {
        card_id: next_parent_id.to_string(),
        content_json: NEW_CARD_EDITOR_DOCUMENT.to_string(),
    });

    Ok(DocumentSnapshot {
        cards: sort_cards(next_cards),
        contents: sort_contents(next_contents),
        notes: snapshot.notes.clone(),
        manuscript: snapshot.manuscript.clone(),
        revisions: snapshot.revisions.clone(),
        summary: snapshot.summary.clone(),
    })
}

fn delete_card_subtree_snapshot(
    snapshot: &DocumentSnapshot,
    card_id: &str,
) -> AppResult<DocumentSnapshot> {
    let removed_card = snapshot
        .cards
        .iter()
        .find(|card| card.id == card_id)
        .ok_or_else(|| {
            AppError::not_found(
                "mcp_card_missing",
                format!("No card exists with id {}.", card_id),
            )
        })?;
    let deleted_ids = collect_descendant_ids(&snapshot.cards, card_id);
    let mut next_cards = snapshot
        .cards
        .iter()
        .filter(|card| !deleted_ids.contains(&card.id))
        .cloned()
        .collect::<Vec<_>>();
    reindex_cards_for_parent(&mut next_cards, removed_card.parent_id.as_deref());
    let next_contents = snapshot
        .contents
        .iter()
        .filter(|content| !deleted_ids.contains(&content.card_id))
        .cloned()
        .collect::<Vec<_>>();

    Ok(DocumentSnapshot {
        cards: sort_cards(next_cards),
        contents: sort_contents(next_contents),
        notes: snapshot.notes.clone(),
        manuscript: snapshot.manuscript.clone(),
        revisions: snapshot.revisions.clone(),
        summary: snapshot.summary.clone(),
    })
}

fn serialize_result(value: &Value) -> AppResult<String> {
    serde_json::to_string_pretty(value).map_err(|error| {
        AppError::storage(
            "mcp_result_serialization_failed",
            "Fablecraft could not serialize the MCP result.",
            Some(error.to_string()),
        )
    })
}

fn enforce_payload_limit(response: &McpToolResponse) -> AppResult<()> {
    let encoded = serde_json::to_vec(response).map_err(|error| {
        AppError::storage(
            "mcp_response_serialization_failed",
            "Fablecraft could not serialize the MCP response payload.",
            Some(error.to_string()),
        )
    })?;

    if encoded.len() > MAX_MCP_PAYLOAD_BYTES {
        return Err(AppError::invalid_input(
            "mcp_payload_too_large",
            format!(
                "The MCP response exceeded the {} byte payload limit.",
                MAX_MCP_PAYLOAD_BYTES
            ),
        ));
    }

    Ok(())
}

fn current_document_path(state: &State<'_, AppState>) -> Result<PathBuf, AppErrorPayload> {
    state
        .current_document
        .lock()
        .expect("app state mutex should not be poisoned")
        .as_ref()
        .map(|context| context.path.clone())
        .ok_or_else(|| {
            AppError::invalid_input(
                "no_document_open",
                "Open or create a document before using MCP tools.",
            )
            .into()
        })
}

fn external_style_request(
    mut request: McpToolRequest,
) -> Result<Option<(PathBuf, McpToolRequest)>, AppErrorPayload> {
    let tool_name = normalize_tool_name(request.tool_name.as_str());

    if tool_name == TOOL_GET_OPEN_DOCUMENTS {
        request.scope = "document".to_string();
        request.card_id = None;
        request.arguments_json = Some("{}".to_string());
        return Ok(Some((PathBuf::new(), request)));
    }

    let Some(raw_arguments) = request.arguments_json.clone() else {
        return Ok(None);
    };
    let Ok(Value::Object(mut arguments)) = serde_json::from_str::<Value>(&raw_arguments) else {
        return Ok(None);
    };

    if !arguments.contains_key("documentPath") {
        return Ok(None);
    }

    let document_path = extract_required_argument_string(&mut arguments, "documentPath")?;
    let (scope, card_id) = scoped_request_fields(tool_name, &mut arguments)?;

    request.scope = scope.to_string();
    request.card_id = card_id;
    request.arguments_json = Some(Value::Object(arguments).to_string());

    Ok(Some((PathBuf::from(document_path), request)))
}

fn scoped_request_fields(
    tool_name: &str,
    arguments: &mut Map<String, Value>,
) -> Result<(&'static str, Option<String>), AppErrorPayload> {
    match tool_name {
        TOOL_GET_DOCUMENT | TOOL_GET_MANUSCRIPT | TOOL_EDIT_MANUSCRIPT => Ok(("document", None)),
        TOOL_GET_CARD | TOOL_SET_CARD_TEXT => Ok((
            "card",
            Some(extract_required_argument_string(arguments, "cardId")?),
        )),
        TOOL_GET_SUBTREE => Ok((
            "subtree",
            arguments
                .contains_key("cardId")
                .then(|| extract_required_argument_string(arguments, "cardId"))
                .transpose()?,
        )),
        TOOL_CREATE_CHILD => Ok((
            "card",
            Some(extract_required_argument_string(arguments, "parentCardId")?),
        )),
        TOOL_CREATE_SIBLING_BEFORE | TOOL_CREATE_SIBLING_AFTER => Ok((
            "card",
            Some(extract_required_argument_string(
                arguments,
                "siblingCardId",
            )?),
        )),
        TOOL_MOVE_CARD => Ok((
            "card",
            Some(extract_required_argument_string(arguments, "cardId")?),
        )),
        TOOL_WRAP_LEVEL_IN_PARENT => Ok(("card", None)),
        TOOL_DELETE_CARD => Ok((
            "card",
            Some(extract_required_argument_string(arguments, "cardId")?),
        )),
        _ => Err(AppError::invalid_input(
            "mcp_tool_missing",
            format!("Unknown MCP tool \"{}\".", tool_name),
        )
        .into()),
    }
}

fn extract_required_argument_string(
    arguments: &mut Map<String, Value>,
    key: &str,
) -> Result<String, AppErrorPayload> {
    arguments
        .remove(key)
        .and_then(|value| value.as_str().map(ToString::to_string))
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            AppError::invalid_input(
                "mcp_invalid_arguments",
                format!("Tool arguments must include a non-empty \"{key}\" string."),
            )
            .into()
        })
}

fn repository_result<T>(result: Result<T, AppErrorPayload>) -> AppResult<T> {
    result.map_err(|payload| {
        if payload.code == "stale_document_revision" {
            AppError::conflict("stale_document_revision", payload.message)
        } else if payload.code == "unsupported_document_version" {
            AppError::InvalidInput {
                code: "unsupported_document_version",
                message: payload.message,
                details: payload.details,
            }
        } else {
            AppError::storage("mcp_repository_error", payload.message, payload.details)
        }
    })
}

fn sort_cards(mut cards: Vec<crate::storage::CardRecord>) -> Vec<crate::storage::CardRecord> {
    cards.sort_by(|left, right| {
        left.parent_id
            .cmp(&right.parent_id)
            .then(left.order_index.cmp(&right.order_index))
            .then(left.id.cmp(&right.id))
    });
    cards
}

fn sort_contents(mut contents: Vec<CardContentRecord>) -> Vec<CardContentRecord> {
    contents.sort_by(|left, right| left.card_id.cmp(&right.card_id));
    contents
}

fn ordered_child_ids(snapshot: &DocumentSnapshot, parent_id: &str) -> Vec<String> {
    let mut children = snapshot
        .cards
        .iter()
        .filter(|card| card.parent_id.as_deref() == Some(parent_id))
        .collect::<Vec<_>>();

    children.sort_by(|left, right| {
        left.order_index
            .cmp(&right.order_index)
            .then(left.id.cmp(&right.id))
    });

    children
        .into_iter()
        .map(|child| child.id.clone())
        .collect::<Vec<_>>()
}

fn tree_depth_counts(snapshot: &DocumentSnapshot) -> Vec<usize> {
    let mut counts = Vec::new();
    let roots = sorted_cards_for_parent(&snapshot.cards, None);
    let mut stack = roots
        .into_iter()
        .rev()
        .map(|card| (card.id.clone(), 0_usize))
        .collect::<Vec<_>>();

    while let Some((card_id, depth)) = stack.pop() {
        if counts.len() <= depth {
            counts.resize(depth + 1, 0);
        }

        counts[depth] += 1;

        for child in sorted_cards_for_parent(&snapshot.cards, Some(card_id.as_str()))
            .into_iter()
            .rev()
        {
            stack.push((child.id.clone(), depth + 1));
        }
    }

    counts
}

fn sorted_cards_for_parent<'a>(
    cards: &'a [crate::storage::CardRecord],
    parent_id: Option<&str>,
) -> Vec<&'a crate::storage::CardRecord> {
    let mut children = cards
        .iter()
        .filter(|card| card.parent_id.as_deref() == parent_id)
        .collect::<Vec<_>>();

    children.sort_by(|left, right| {
        left.order_index
            .cmp(&right.order_index)
            .then(left.id.cmp(&right.id))
    });

    children
}

fn reindex_cards_for_parent(cards: &mut [crate::storage::CardRecord], parent_id: Option<&str>) {
    let mut sibling_indexes = cards
        .iter()
        .enumerate()
        .filter(|(_, card)| card.parent_id.as_deref() == parent_id)
        .map(|(index, card)| (index, card.order_index, card.id.clone()))
        .collect::<Vec<_>>();
    sibling_indexes.sort_by(|left, right| left.1.cmp(&right.1).then(left.2.cmp(&right.2)));

    for (next_order, (index, _, _)) in sibling_indexes.into_iter().enumerate() {
        cards[index].order_index = next_order;
    }
}

fn collect_descendant_ids(
    cards: &[crate::storage::CardRecord],
    root_card_id: &str,
) -> std::collections::HashSet<String> {
    let mut descendant_ids = std::collections::HashSet::from([root_card_id.to_string()]);
    let mut queue = vec![root_card_id.to_string()];

    while let Some(current_card_id) = queue.pop() {
        for child in cards
            .iter()
            .filter(|card| card.parent_id.as_deref() == Some(current_card_id.as_str()))
        {
            if descendant_ids.insert(child.id.clone()) {
                queue.push(child.id.clone());
            }
        }
    }

    descendant_ids
}

fn card_for_request<'a>(
    snapshot: &'a DocumentSnapshot,
    card_id: Option<&str>,
) -> AppResult<&'a crate::storage::CardRecord> {
    let next_card_id = card_id.ok_or_else(|| {
        AppError::invalid_input(
            "mcp_card_required",
            "This MCP tool requires an active card.",
        )
    })?;

    snapshot
        .cards
        .iter()
        .find(|card| card.id == next_card_id)
        .ok_or_else(|| {
            AppError::not_found(
                "mcp_card_missing",
                format!("No card exists with id {}.", next_card_id),
            )
        })
}

fn card_payload(snapshot: &DocumentSnapshot, card_id: &str) -> AppResult<Value> {
    let card = snapshot
        .cards
        .iter()
        .find(|candidate| candidate.id == card_id)
        .ok_or_else(|| {
            AppError::not_found(
                "mcp_card_missing",
                format!("No card exists with id {}.", card_id),
            )
        })?;
    let content_record = snapshot
        .contents
        .iter()
        .find(|content| content.card_id == card_id);
    let content_json = content_record
        .map(|content| content.content_json.as_str())
        .unwrap_or(EMPTY_EDITOR_DOCUMENT);
    let content_value = parse_content_json(content_json)?;
    let child_card_ids = ordered_child_ids(snapshot, card_id);

    Ok(json!({
        "card": card,
        "childCardIds": child_card_ids,
        "notes": snapshot.notes.iter().filter(|note| note.owner_id == card_id).collect::<Vec<_>>(),
        "content": content_value,
        "plainText": collect_text(&content_value).trim().to_string(),
    }))
}

fn parse_content_json(content_json: &str) -> AppResult<Value> {
    serde_json::from_str(content_json).map_err(|error| {
        AppError::storage(
            "invalid_content_json",
            "Fablecraft could not parse a card's content JSON.",
            Some(error.to_string()),
        )
    })
}

fn subtree_cards<'a>(
    snapshot: &'a DocumentSnapshot,
    root: Option<&'a crate::storage::CardRecord>,
) -> Vec<(&'a crate::storage::CardRecord, usize)> {
    let mut child_map: HashMap<Option<&str>, Vec<&crate::storage::CardRecord>> = HashMap::new();

    for card in &snapshot.cards {
        child_map
            .entry(card.parent_id.as_deref())
            .or_default()
            .push(card);
    }

    for cards in child_map.values_mut() {
        cards.sort_by(|left, right| {
            left.order_index
                .cmp(&right.order_index)
                .then(left.id.cmp(&right.id))
        });
    }

    let mut ordered_cards = Vec::new();
    let mut stack = match root {
        Some(card) => vec![(card, 0_usize)],
        None => child_map
            .get(&None)
            .into_iter()
            .flatten()
            .rev()
            .map(|&card| (card, 0))
            .collect(),
    };

    while let Some((card, depth)) = stack.pop() {
        ordered_cards.push((card, depth));

        if let Some(children) = child_map.get(&Some(card.id.as_str())) {
            stack.extend(children.iter().rev().map(|&child| (child, depth + 1)));
        }
    }

    ordered_cards
}

fn content_json_for_plain_text(text: &str) -> AppResult<String> {
    let normalized_text = text.replace("\r\n", "\n");

    if normalized_text.trim().is_empty() {
        return Ok(EMPTY_EDITOR_DOCUMENT.to_string());
    }

    let mut blocks = Vec::new();
    let mut paragraph_lines = Vec::new();

    for line in normalized_text.split('\n') {
        if line.is_empty() {
            push_paragraph_block(&mut blocks, &mut paragraph_lines);
            continue;
        }

        if let Some((level, title)) = parse_markdown_heading_line(line) {
            push_paragraph_block(&mut blocks, &mut paragraph_lines);
            blocks.push(json!({
                "attrs": { "level": level },
                "content": [{ "text": title, "type": "text" }],
                "type": "heading",
            }));
            continue;
        }

        paragraph_lines.push(line.to_string());
    }

    push_paragraph_block(&mut blocks, &mut paragraph_lines);

    serde_json::to_string(&json!({
        "content": blocks,
        "type": "doc",
    }))
    .map_err(|error| {
        AppError::storage(
            "content_serialization_failed",
            "Fablecraft could not serialize the updated card content.",
            Some(error.to_string()),
        )
    })
}

fn push_paragraph_block(blocks: &mut Vec<Value>, paragraph_lines: &mut Vec<String>) {
    if paragraph_lines.is_empty() {
        return;
    }

    let text_nodes = paragraph_lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            json!({
                "text": if index + 1 < paragraph_lines.len() {
                    format!("{line}\n")
                } else {
                    line.to_string()
                },
                "type": "text",
            })
        })
        .collect::<Vec<_>>();

    blocks.push(json!({
        "content": text_nodes,
        "type": "paragraph",
    }));
    paragraph_lines.clear();
}

fn parse_markdown_heading_line(line: &str) -> Option<(usize, String)> {
    let marker_count = line
        .chars()
        .take_while(|character| *character == '#')
        .count();

    if marker_count == 0 || marker_count > 6 {
        return None;
    }

    let title = line.get(marker_count..)?.strip_prefix(' ')?;

    if title.trim().is_empty() {
        return None;
    }

    Some((marker_count.min(3), title.to_string()))
}

fn collect_text(node: &Value) -> String {
    let node_type = node.get("type").and_then(Value::as_str).unwrap_or_default();

    match node_type {
        "doc" => node
            .get("content")
            .and_then(Value::as_array)
            .map(|children| {
                children
                    .iter()
                    .map(collect_text)
                    .collect::<Vec<_>>()
                    .join("\n\n")
            })
            .unwrap_or_default(),
        "cardLink" => node
            .get("attrs")
            .and_then(|attrs| attrs.get("label"))
            .and_then(Value::as_str)
            .unwrap_or("Missing card")
            .to_string(),
        "hardBreak" => "\n".to_string(),
        "bulletList" | "orderedList" => node
            .get("content")
            .and_then(Value::as_array)
            .map(|children| {
                children
                    .iter()
                    .map(collect_text)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default(),
        "listItem" => {
            let item_text = node
                .get("content")
                .and_then(Value::as_array)
                .map(|children| {
                    children
                        .iter()
                        .map(collect_text)
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            let lines = item_text.split('\n').map(str::trim_end).collect::<Vec<_>>();

            lines
                .iter()
                .enumerate()
                .filter_map(|(index, line)| {
                    if line.is_empty() && index + 1 == lines.len() {
                        None
                    } else if index == 0 {
                        Some(format!("- {}", line.trim_start()))
                    } else {
                        Some(format!("  {line}"))
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        _ => {
            let own_text = node
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let child_text = node
                .get("content")
                .and_then(Value::as_array)
                .map(|children| children.iter().map(collect_text).collect::<String>())
                .unwrap_or_default();

            format!("{own_text}{child_text}")
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn manuscript_edits_and_card_mutations_share_revision_and_passage_integrity() {
        let path = temp_document_path("live-manuscript");
        DocumentRepository::create(path.clone()).unwrap();
        let initial = DocumentRepository::load(path.clone()).unwrap();
        let root = initial.cards[0].id.clone();
        let mut draft = editable_snapshot(&initial);
        let passage_id = Uuid::new_v4().to_string();
        let child = create_card_record(&initial, &Uuid::new_v4().to_string(), Some(root.clone()), 0);
        let child_id = child.id.clone();
        draft.cards.push(child);
        draft.contents.push(CardContentRecord { card_id: child_id.clone(), content_json: EMPTY_EDITOR_DOCUMENT.to_string() });
        draft.manuscript = Some(crate::storage::manuscript::Manuscript {
            id: Uuid::new_v4().to_string(),
            content_json: content_json_for_plain_text("one 😀 two").unwrap(),
            passages: vec![crate::storage::manuscript::Passage {
                id: passage_id.clone(), from: 5, to: 7, target_card_ids: vec![root.clone()],
            }, crate::storage::manuscript::Passage {
                id: Uuid::new_v4().to_string(), from: 8, to: 11, target_card_ids: vec![child_id.clone()],
            }],
        });
        let local = DocumentRepository::save(path.clone(), draft).unwrap();
        let request = |tool: &str, args: Value| McpToolRequest {
            scope: "document".to_string(), card_id: None, tool_name: tool.to_string(),
            arguments_json: Some(args.to_string()),
        };
        let edit = request(TOOL_EDIT_MANUSCRIPT, json!({
            "baseRevisionId": local.revision_id, "from": 5, "to": 7,
            "insert": [{"type":"text", "text":"updated", "marks":[{"type":"bold"}]}],
        }));
        let edited = invoke_mcp_tool_inner(path.clone(), edit.clone()).unwrap();
        let payload: Value = serde_json::from_str(&edited.result_json).unwrap();
        assert_ne!(payload["revisionId"], local.revision_id);
        let stale = invoke_mcp_tool_inner(path.clone(), edit).unwrap_err();
        assert_eq!(stale.to_payload().code, "stale_document_revision");

        let mut delete = request(TOOL_DELETE_CARD, json!({}));
        delete.card_id = Some(child_id);
        invoke_mcp_tool_inner(path.clone(), delete).unwrap();
        let loaded = DocumentRepository::load(path.clone()).unwrap().manuscript.unwrap();
        assert!(loaded.content_json.contains("\"bold\""));
        assert_eq!(loaded.passages[0].id, passage_id);
        assert_eq!((loaded.passages[0].from, loaded.passages[0].to), (5, 12));
        assert_eq!(loaded.passages[0].target_card_ids, vec![root]);
        fs::remove_file(path).unwrap();
    }


    fn temp_document_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("fablecraft-mcp-{label}-{}.fable", Uuid::new_v4()))
    }

    fn request(tool_name: &str) -> McpToolRequest {
        McpToolRequest {
            arguments_json: None,
            card_id: None,
            scope: "card".to_string(),
            tool_name: tool_name.to_string(),
        }
    }

    #[test]
    fn card_link_labels_are_included_in_plain_text() {
        let content = json!({"type": "doc", "content": [{"type": "paragraph", "content": [
            {"type": "cardLink", "attrs": {"targetCardId": "fixed", "label": "B08"}}
        ]}]});
        assert_eq!(collect_text(&content), "B08");
    }

    #[test]
    fn desktop_subtree_request_without_card_id_ignores_legacy_active_card() {
        let path = temp_document_path("desktop-tree");
        DocumentRepository::create(path.clone()).unwrap();

        let (_, normalized) = external_style_request(McpToolRequest {
            arguments_json: Some(json!({"documentPath": path}).to_string()),
            card_id: Some("legacy-active-card".to_string()),
            ..request(TOOL_GET_SUBTREE)
        })
        .unwrap()
        .unwrap();
        let response = invoke_mcp_tool_inner(path.clone(), normalized).unwrap();
        let payload: Value = serde_json::from_str(&response.result_json).unwrap();
        assert_eq!(payload["cardCount"], 1);
        assert!(payload["entries"][0]["card"]["id"].is_string());
        assert!(payload["entries"][0].get("content").is_none());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn get_subtree_returns_cards_in_tree_order() {
        let path = temp_document_path("subtree");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();
        let child_a_id = Uuid::new_v4().to_string();
        let child_b_id = Uuid::new_v4().to_string();
        let grandchild_id = Uuid::new_v4().to_string();
        let next_snapshot = DocumentSnapshot {
            cards: vec![
                root_card.clone(),
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_a_id.clone(),
                    order_index: 0,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_b_id.clone(),
                    order_index: 1,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: grandchild_id.clone(),
                    order_index: 0,
                    parent_id: Some(child_a_id.clone()),
                    card_type: "card".to_string(),
                },
            ],
            contents: vec![
                CardContentRecord {
                    card_id: root_card.id.clone(),
                    content_json: content_json_for_plain_text("Root")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_a_id.clone(),
                    content_json: content_json_for_plain_text("Child A")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_b_id.clone(),
                    content_json: content_json_for_plain_text("Child B")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: grandchild_id.clone(),
                    content_json: content_json_for_plain_text("Grandchild")
                        .expect("content should serialize"),
                },
            ],
            notes: snapshot.notes.clone(),
        manuscript: snapshot.manuscript.clone(),
            revisions: snapshot.revisions.clone(),
            summary: snapshot.summary.clone(),
        };

        DocumentRepository::save(path.clone(), editable_snapshot(&next_snapshot))
            .expect("snapshot should save");

        let response = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                card_id: Some(root_card.id.clone()),
                scope: "subtree".to_string(),
                ..request(TOOL_GET_SUBTREE)
            },
        )
        .expect("subtree tool should succeed");
        let payload: Value =
            serde_json::from_str(&response.result_json).expect("payload should be valid json");
        let card_ids = payload["entries"]
            .as_array()
            .expect("entries should be an array")
            .iter()
            .map(|entry| entry["card"]["id"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();

        assert_eq!(
            card_ids,
            vec![root_card.id, child_a_id, grandchild_id, child_b_id]
        );

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn get_document_returns_tree_depth_counts() {
        let path = temp_document_path("document-depths");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();
        let child_a_id = Uuid::new_v4().to_string();
        let child_b_id = Uuid::new_v4().to_string();
        let grandchild_id = Uuid::new_v4().to_string();
        let next_snapshot = DocumentSnapshot {
            cards: vec![
                root_card.clone(),
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_a_id.clone(),
                    order_index: 0,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_b_id.clone(),
                    order_index: 1,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: grandchild_id.clone(),
                    order_index: 0,
                    parent_id: Some(child_a_id.clone()),
                    card_type: "card".to_string(),
                },
            ],
            contents: vec![
                CardContentRecord {
                    card_id: root_card.id.clone(),
                    content_json: content_json_for_plain_text("Root")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_a_id.clone(),
                    content_json: content_json_for_plain_text("Child A")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_b_id.clone(),
                    content_json: content_json_for_plain_text("Child B")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: grandchild_id,
                    content_json: content_json_for_plain_text("Grandchild")
                        .expect("content should serialize"),
                },
            ],
            ..snapshot
        };

        DocumentRepository::save(path.clone(), editable_snapshot(&next_snapshot))
            .expect("snapshot should save");

        let response = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                scope: "document".to_string(),
                ..request(TOOL_GET_DOCUMENT)
            },
        )
        .expect("document tool should succeed");
        let payload: Value =
            serde_json::from_str(&response.result_json).expect("payload should be valid json");

        assert_eq!(payload["treeDepthCounts"], json!([1, 2, 1]));

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn get_card_returns_ordered_child_ids() {
        let path = temp_document_path("card-children");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();
        let child_a_id = Uuid::new_v4().to_string();
        let child_b_id = Uuid::new_v4().to_string();
        let next_snapshot = DocumentSnapshot {
            cards: vec![
                root_card.clone(),
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_b_id.clone(),
                    order_index: 1,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_a_id.clone(),
                    order_index: 0,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
            ],
            contents: vec![
                CardContentRecord {
                    card_id: root_card.id.clone(),
                    content_json: content_json_for_plain_text("Root")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_a_id.clone(),
                    content_json: content_json_for_plain_text("Child A")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_b_id.clone(),
                    content_json: content_json_for_plain_text("Child B")
                        .expect("content should serialize"),
                },
            ],
            ..snapshot
        };

        DocumentRepository::save(path.clone(), editable_snapshot(&next_snapshot))
            .expect("snapshot should save");

        let response = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                card_id: Some(root_card.id),
                scope: "card".to_string(),
                ..request(TOOL_GET_CARD)
            },
        )
        .expect("card tool should succeed");
        let payload: Value =
            serde_json::from_str(&response.result_json).expect("payload should be valid json");

        assert_eq!(payload["childCardIds"], json!([child_a_id, child_b_id]));

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn set_card_text_persists_and_returns_a_lightweight_response() {
        let path = temp_document_path("set-card");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();

        let response = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: Some(json!({ "text": "Updated beat" }).to_string()),
                card_id: Some(root_card.id.clone()),
                scope: "card".to_string(),
                tool_name: TOOL_SET_CARD_TEXT.to_string(),
            },
        )
        .expect("mutation tool should succeed");
        let persisted_snapshot =
            DocumentRepository::load(path.clone()).expect("snapshot should reload");
        let root_content = persisted_snapshot
            .contents
            .iter()
            .find(|content| content.card_id == root_card.id)
            .expect("root content should exist");

        assert!(response.snapshot.is_none());
        assert!(root_content.content_json.contains("Updated beat"));
        assert_eq!(persisted_snapshot.revisions.len(), 1);

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn set_card_text_converts_markdown_heading_lines_to_heading_nodes() {
        let path = temp_document_path("set-card-heading");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();

        invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: Some(json!({ "text": "# Title\n\nBody line" }).to_string()),
                card_id: Some(root_card.id.clone()),
                scope: "card".to_string(),
                tool_name: TOOL_SET_CARD_TEXT.to_string(),
            },
        )
        .expect("mutation tool should succeed");

        let persisted_snapshot =
            DocumentRepository::load(path.clone()).expect("snapshot should reload");
        let root_content = persisted_snapshot
            .contents
            .iter()
            .find(|content| content.card_id == root_card.id)
            .expect("root content should exist");
        let content_json: Value =
            serde_json::from_str(&root_content.content_json).expect("content should be valid json");

        assert_eq!(content_json["content"][0]["type"], "heading");
        assert_eq!(content_json["content"][0]["attrs"]["level"], 1);
        assert_eq!(content_json["content"][0]["content"][0]["text"], "Title");
        assert_eq!(content_json["content"][1]["type"], "paragraph");
        assert_eq!(
            content_json["content"][1]["content"][0]["text"],
            "Body line"
        );

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn create_child_persists_a_new_tree_card() {
        let path = temp_document_path("create-child");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();

        let response = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: Some("{}".to_string()),
                card_id: Some(root_card.id.clone()),
                scope: "card".to_string(),
                tool_name: TOOL_CREATE_CHILD.to_string(),
            },
        )
        .expect("create child should succeed");
        let persisted_snapshot =
            DocumentRepository::load(path.clone()).expect("snapshot should reload");
        let child_count = persisted_snapshot
            .cards
            .iter()
            .filter(|card| card.parent_id.as_deref() == Some(root_card.id.as_str()))
            .count();
        let child_content_json = persisted_snapshot
            .contents
            .iter()
            .find(|content| content.card_id != root_card.id)
            .expect("child content should exist")
            .content_json
            .as_str();

        assert!(response.snapshot.is_none());
        assert_eq!(child_count, 1);
        assert_eq!(child_content_json, EMPTY_EDITOR_DOCUMENT);

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn create_sibling_before_inserts_above_the_target_card() {
        let path = temp_document_path("sibling-before");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();
        let first_child_id = Uuid::new_v4().to_string();
        let next_snapshot = create_child_snapshot(&snapshot, &root_card.id, &first_child_id)
            .expect("child should create");

        DocumentRepository::save(path.clone(), editable_snapshot(&next_snapshot))
            .expect("snapshot should save");

        let response = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                card_id: Some(first_child_id.clone()),
                scope: "card".to_string(),
                tool_name: TOOL_CREATE_SIBLING_BEFORE.to_string(),
                arguments_json: Some("{}".to_string()),
            },
        )
        .expect("sibling before should succeed");
        let payload: Value =
            serde_json::from_str(&response.result_json).expect("payload should be valid json");
        let created_id = payload["cardId"].as_str().expect("card id should exist");
        let persisted_snapshot =
            DocumentRepository::load(path.clone()).expect("snapshot should reload");
        let child_ids = ordered_child_ids(&persisted_snapshot, &root_card.id);
        let created_content_json = persisted_snapshot
            .contents
            .iter()
            .find(|content| content.card_id == created_id)
            .expect("created content should exist")
            .content_json
            .as_str();

        assert!(response.snapshot.is_none());
        assert_eq!(child_ids, vec![created_id.to_string(), first_child_id]);
        assert_eq!(created_content_json, EMPTY_EDITOR_DOCUMENT);

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn move_card_supports_before_and_after_targets() {
        let path = temp_document_path("move-before-after");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();
        let child_a_id = Uuid::new_v4().to_string();
        let child_b_id = Uuid::new_v4().to_string();
        let child_c_id = Uuid::new_v4().to_string();
        let child_d_id = Uuid::new_v4().to_string();
        let child_e_id = Uuid::new_v4().to_string();
        let next_snapshot = DocumentSnapshot {
            cards: vec![
                root_card.clone(),
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_a_id.clone(),
                    order_index: 0,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_b_id.clone(),
                    order_index: 1,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_c_id.clone(),
                    order_index: 2,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_d_id.clone(),
                    order_index: 0,
                    parent_id: Some(child_a_id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_e_id.clone(),
                    order_index: 1,
                    parent_id: Some(child_a_id.clone()),
                    card_type: "card".to_string(),
                },
            ],
            contents: vec![
                CardContentRecord {
                    card_id: root_card.id.clone(),
                    content_json: content_json_for_plain_text("Root")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_a_id.clone(),
                    content_json: content_json_for_plain_text("Child A")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_b_id.clone(),
                    content_json: content_json_for_plain_text("Child B")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_c_id.clone(),
                    content_json: content_json_for_plain_text("Child C")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_d_id.clone(),
                    content_json: content_json_for_plain_text("Child D")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_e_id.clone(),
                    content_json: content_json_for_plain_text("Child E")
                        .expect("content should serialize"),
                },
            ],
            notes: snapshot.notes.clone(),
        manuscript: snapshot.manuscript.clone(),
            revisions: snapshot.revisions.clone(),
            summary: snapshot.summary.clone(),
        };

        DocumentRepository::save(path.clone(), editable_snapshot(&next_snapshot))
            .expect("snapshot should save");

        invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: Some(json!({ "afterCardId": child_c_id }).to_string()),
                card_id: Some(child_a_id.clone()),
                scope: "card".to_string(),
                tool_name: TOOL_MOVE_CARD.to_string(),
            },
        )
        .expect("move after should succeed");
        let after_move_snapshot =
            DocumentRepository::load(path.clone()).expect("snapshot should reload");

        assert_eq!(
            ordered_child_ids(&after_move_snapshot, &root_card.id),
            vec![child_b_id.clone(), child_c_id.clone(), child_a_id.clone()]
        );

        invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: Some(json!({ "beforeCardId": child_b_id }).to_string()),
                card_id: Some(child_e_id.clone()),
                scope: "card".to_string(),
                tool_name: TOOL_MOVE_CARD.to_string(),
            },
        )
        .expect("move before should succeed");
        let before_move_snapshot =
            DocumentRepository::load(path.clone()).expect("snapshot should reload");

        assert_eq!(
            ordered_child_ids(&before_move_snapshot, &root_card.id),
            vec![
                child_e_id.clone(),
                child_b_id.clone(),
                child_c_id.clone(),
                child_a_id.clone()
            ]
        );
        assert_eq!(
            ordered_child_ids(&before_move_snapshot, &child_a_id),
            vec![child_d_id]
        );

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn move_card_rejects_ambiguous_targets() {
        let path = temp_document_path("move-ambiguous");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();

        let error = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: Some(
                    json!({
                        "afterCardId": root_card.id.clone(),
                        "beforeCardId": root_card.id.clone(),
                    })
                    .to_string(),
                ),
                card_id: Some(root_card.id),
                scope: "card".to_string(),
                tool_name: TOOL_MOVE_CARD.to_string(),
            },
        )
        .expect_err("ambiguous move should fail");

        assert_eq!(error.to_payload().code, "mcp_move_target_ambiguous");

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn wrap_level_wraps_contiguous_sibling_ids_in_a_new_parent() {
        let path = temp_document_path("wrap-list");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();
        let child_a_id = Uuid::new_v4().to_string();
        let child_b_id = Uuid::new_v4().to_string();
        let child_c_id = Uuid::new_v4().to_string();
        let next_snapshot = DocumentSnapshot {
            cards: vec![
                root_card.clone(),
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_a_id.clone(),
                    order_index: 0,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_b_id.clone(),
                    order_index: 1,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
                crate::storage::CardRecord {
                    document_id: snapshot.summary.document_id.clone(),
                    id: child_c_id.clone(),
                    order_index: 2,
                    parent_id: Some(root_card.id.clone()),
                    card_type: "card".to_string(),
                },
            ],
            contents: vec![
                CardContentRecord {
                    card_id: root_card.id.clone(),
                    content_json: content_json_for_plain_text("Root")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_a_id.clone(),
                    content_json: content_json_for_plain_text("Child A")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_b_id.clone(),
                    content_json: content_json_for_plain_text("Child B")
                        .expect("content should serialize"),
                },
                CardContentRecord {
                    card_id: child_c_id.clone(),
                    content_json: content_json_for_plain_text("Child C")
                        .expect("content should serialize"),
                },
            ],
            notes: snapshot.notes.clone(),
        manuscript: snapshot.manuscript.clone(),
            revisions: snapshot.revisions.clone(),
            summary: snapshot.summary.clone(),
        };

        DocumentRepository::save(path.clone(), editable_snapshot(&next_snapshot))
            .expect("snapshot should save");

        let response = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: Some(json!({ "cardIds": [child_a_id, child_b_id] }).to_string()),
                card_id: None,
                scope: "card".to_string(),
                tool_name: TOOL_WRAP_LEVEL_IN_PARENT.to_string(),
            },
        )
        .expect("wrap should succeed");
        let payload: Value =
            serde_json::from_str(&response.result_json).expect("payload should be valid json");
        let parent_id = payload["cardId"].as_str().expect("parent id should exist");
        let persisted_snapshot =
            DocumentRepository::load(path.clone()).expect("snapshot should reload");
        let root_children = ordered_child_ids(&persisted_snapshot, &root_card.id);
        let wrapped_children = ordered_child_ids(&persisted_snapshot, parent_id);

        assert!(response.snapshot.is_none());
        assert_eq!(root_children, vec![parent_id.to_string(), child_c_id]);
        assert_eq!(
            wrapped_children,
            vec![
                payload["wrappedCardIds"][0].as_str().unwrap().to_string(),
                payload["wrappedCardIds"][1].as_str().unwrap().to_string(),
            ]
        );
        assert_eq!(
            persisted_snapshot
                .contents
                .iter()
                .find(|content| content.card_id == parent_id)
                .expect("parent content should exist")
                .content_json,
            NEW_CARD_EDITOR_DOCUMENT
        );

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn oversized_payloads_fail_with_a_structured_error() {
        let path = temp_document_path("payload-limit");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();
        let huge_text = "a".repeat(MAX_MCP_PAYLOAD_BYTES);
        let next_snapshot = DocumentSnapshot {
            contents: vec![CardContentRecord {
                card_id: root_card.id.clone(),
                content_json: content_json_for_plain_text(&huge_text)
                    .expect("content should serialize"),
            }],
            ..snapshot
        };

        DocumentRepository::save(path.clone(), editable_snapshot(&next_snapshot))
            .expect("snapshot should save");

        let error = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                card_id: Some(root_card.id),
                scope: "card".to_string(),
                tool_name: TOOL_GET_CARD.to_string(),
                arguments_json: None,
            },
        )
        .expect_err("tool should reject oversized payloads");

        assert_eq!(error.to_payload().code, "mcp_payload_too_large");

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn unknown_tool_names_return_mcp_tool_missing() {
        let path = temp_document_path("unknown-tool");
        DocumentRepository::create(path.clone()).expect("document should create");

        let error = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: None,
                card_id: None,
                scope: "document".to_string(),
                tool_name: "fablecraft_do_the_thing".to_string(),
            },
        )
        .expect_err("unknown tool should fail");

        assert_eq!(error.to_payload().code, "mcp_tool_missing");

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn legacy_dotted_tool_names_are_normalized_to_underscored_variants() {
        let path = temp_document_path("dotted-tool");
        DocumentRepository::create(path.clone()).expect("document should create");

        let response = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: None,
                card_id: None,
                scope: "document".to_string(),
                tool_name: "fablecraft.get_document".to_string(),
            },
        )
        .expect("dotted alias should resolve to the underscore variant");

        assert_eq!(response.tool_name, "fablecraft.get_document");
        assert!(response.result_json.contains("documentId"));

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn mutation_tools_reject_arguments_with_mismatched_types() {
        let path = temp_document_path("schema-mismatch");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();

        let error = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: Some(json!({ "text": 123 }).to_string()),
                card_id: Some(root_card.id),
                scope: "card".to_string(),
                tool_name: TOOL_SET_CARD_TEXT.to_string(),
            },
        )
        .expect_err("integer payload should fail string schema");

        assert_eq!(error.to_payload().code, "mcp_invalid_arguments");

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn mutation_tools_reject_unparseable_json_arguments() {
        let path = temp_document_path("bad-json");
        DocumentRepository::create(path.clone()).expect("document should create");
        let snapshot = DocumentRepository::load(path.clone()).expect("snapshot should load");
        let root_card = snapshot
            .cards
            .iter()
            .find(|card| card.parent_id.is_none())
            .expect("root card should exist")
            .clone();

        let error = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: Some("{not json".to_string()),
                card_id: Some(root_card.id),
                scope: "card".to_string(),
                tool_name: TOOL_SET_CARD_TEXT.to_string(),
            },
        )
        .expect_err("unparseable json should fail");

        assert_eq!(error.to_payload().code, "mcp_invalid_arguments");

        fs::remove_file(path).expect("temp file should be removable");
    }

    #[test]
    fn oversized_arguments_are_rejected_before_tool_dispatch() {
        let path = temp_document_path("oversized-arguments");
        DocumentRepository::create(path.clone()).expect("document should create");

        let huge_arguments = format!(
            "{{\"text\":\"{}\"}}",
            "a".repeat(MAX_MCP_ARGUMENT_BYTES + 1),
        );

        let error = invoke_mcp_tool_inner(
            path.clone(),
            McpToolRequest {
                arguments_json: Some(huge_arguments),
                card_id: None,
                scope: "card".to_string(),
                tool_name: TOOL_SET_CARD_TEXT.to_string(),
            },
        )
        .expect_err("oversized arguments should be rejected");

        assert_eq!(error.to_payload().code, "mcp_arguments_too_large");

        fs::remove_file(path).expect("temp file should be removable");
    }
}
