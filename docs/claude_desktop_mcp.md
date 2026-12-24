# Claude Desktop MCP

Fablecraft includes a Claude-compatible local MCP server binary:

- `fablecraft-mcp`

For development, build it from the repo root:

```bash
npm run mcp:build
```

This creates the binary at:

- `src-tauri/target/release/fablecraft-mcp`

## Registering With Claude Desktop

In the installed Mac app, choose **Tools → Enable Claude Desktop**. Fablecraft registers the connector inside its own app bundle, so subsequent app updates also update the registered connector. Restart Claude Desktop to load it. The app repairs registrations that used the earlier development build path on launch.

Add an entry like this to `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "fablecraft": {
      "command": "/Applications/Fablecraft.app/Contents/MacOS/fablecraft-mcp",
      "args": [],
      "env": {}
    }
  }
}
```

On macOS, the config file is typically:

- `~/Library/Application Support/Claude/claude_desktop_config.json`

If the file does not exist yet, create it.

After saving the config:

1. Restart Claude Desktop.
2. Open a new chat.
3. Use the tools / connectors picker to confirm the `fablecraft` server is available.

## Tool Workflow

The Claude MCP server operates on explicit `.fable` paths. Tool calls should pass `documentPath` as an absolute path, for example:

- `/Users/callum/Documents/story.fable`

If the desktop app has opened or created a document in the current OS session, `fablecraft_get_open_documents` can discover the active path list from Fablecraft's local session file. `documentPaths` lists each path once, most recently advertised first. `openDocuments` includes the individual process records, so two live instances can advertise the same path. Discovery ignores missing or non-`.fable` files and confirmed-dead processes. Document tools read the supplied path directly.

Recommended sequence inside Claude:

1. `fablecraft_get_open_documents` when the document path is not already known
2. `fablecraft_get_document` for metadata and the complete map of card IDs
3. `fablecraft_get_tree` with `documentPath` and `format: "plainText"` to read the tree in pages. Pass a `cardId` to read that branch.
4. Mutation tools such as `fablecraft_set_card_text`, `fablecraft_create_card`, or `fablecraft_delete_card`

## Current Tool Set

Read tools:

- `fablecraft_get_open_documents`
- `fablecraft_get_document`
- `fablecraft_get_manuscript`
- `fablecraft_get_card`
- `fablecraft_get_tree`

Mutation tools:

- `fablecraft_edit_manuscript`
- `fablecraft_set_card_text`
- `fablecraft_create_card`
- `fablecraft_move_card`
- `fablecraft_delete_card`

Folder-context operations such as deleting a `.fable` document use the desktop confirmation flow.

`fablecraft_get_document` returns a `tree` array with `cardId`, `parentId`, and `depth` for every card in depth-first order. Top-level cards have depth zero and a null parent. An empty document tree returns `tree: []`. The response also includes `treeDepthCounts`. For example, `[1, 4, 7, 32]` describes the card counts from the top level outward. `fablecraft_get_card` includes ordered direct `childCardIds`. Mutation tools return lightweight status payloads.

`fablecraft_get_tree`, `fablecraft_get_card`, and `fablecraft_get_manuscript` require `format`. Choose `plainText` for readable prose or `richJson` for editor content and formatting. For cards, the selected format applies to their notes as well. Card and note IDs and attachment metadata accompany either representation.

### Tree pages

Call `fablecraft_get_tree` with `documentPath`, `format`, and optionally `cardId` and `pageSize`. The first page starts at the top level when `cardId` is omitted, or at the supplied card and its descendants. Each page contains depth-first `entries`, the total `cardCount` for the requested tree, the saved `revisionId`, and `nextCursor`. Depth is relative to the read. `rootCardId` is null for a document-wide read.

Supply the returned `nextCursor` as `cursor` with the same `documentPath`, `cardId` scope, and `format` to continue. A null cursor indicates the last page. `pageSize` defaults to 50 cards and accepts 1–100. The server may return a smaller page to fit the 128 KiB response limit. A single oversized card entry returns `mcp_payload_too_large`. If the document changes between pages, start again after a `stale_document_revision` error.

### Create and delete cards

Call `fablecraft_create_card` with `documentPath` and a `placement` of `root`, `child`, `before`, or `after`. Root placement appends a top-level card and takes no reference. Child placement appends to the children of `referenceCardId`. Before and after place the new card beside `referenceCardId`. You can supply optional initial `text`, including Markdown heading lines. One save writes the new card and its text, and the response includes `cardId`, `parentCardId`, and `revisionId`.

`fablecraft_delete_card` deletes a card and its descendants, including when it is the last top-level card. The manuscript remains available. Use root placement to create a new card in an empty tree.

### Manuscript ranges

1. Call `fablecraft_get_document` for the saved `revisionId` and `manuscript.wordCount` and `manuscript.characterCount`. The `manuscript` field is null when no manuscript exists. An empty tree returns `tree: []` and still exposes manuscript metadata.
2. Call `fablecraft_get_manuscript` with `documentPath`, `format: "plainText"`, and optionally `startChar`, `endChar`, and `revisionId`. Missing offsets default to the beginning and end of the manuscript. The result includes `text`, the actual range, `blocks` with plain-text and ProseMirror ranges, and the intersecting `passages`. Use a non-null `nextStartChar` to continue with the same end and revision. Choose `format: "richJson"` without offsets to read the full rich manuscript, subject to the 128 KiB response limit.
3. Call `fablecraft_edit_manuscript` with `documentPath`, `baseRevisionId` from the read, `startChar`, `endChar`, and `replacementText`. Equal endpoints insert and an empty replacement deletes a non-empty range. The plain-text edit must fit one text block, and replacement text cannot contain line breaks. The successful response gives the new `revisionId`. Read again after a stale revision error before recalculating an edit.

Offsets are zero-based UTF-16 code units, with an inclusive start and an exclusive end. Each line break and separator between text blocks counts as one unit. Formatting, list markers, and horizontal rules contribute no characters. Word count is the number of whitespace-separated runs in the same plain text.

For structured edits, pass `baseRevisionId`, ProseMirror positions `from` and `to`, and an `insert` array of rich-text nodes. An empty array deletes that range.

### Card Text And Headings

`fablecraft_set_card_text` accepts a `text` string. Fablecraft stores card content as TipTap JSON, not raw Markdown, so heading markers are converted at write time:

```json
{
  "documentPath": "/Users/callum/Documents/story.fable",
  "cardId": "card-id",
  "text": "# Title\n\nBody text"
}
```

The first line is persisted as a rendered level-one heading node, and `Body text` is persisted as paragraph text. `## Section` and `### Beat` become rendered level-two and level-three headings. Deeper Markdown heading markers are capped to Fablecraft's supported heading levels.

Other Markdown syntax sent through `fablecraft_set_card_text` is not interpreted by the MCP server yet; it is stored as ordinary paragraph text.

`fablecraft_move_card` takes `documentPath`, `cardId`, and exactly one of `beforeCardId`, `afterCardId`, or `parentCardId`. Before and after place the card beside the reference card. `parentCardId` appends it as the destination parent's last child, including when that parent has no children. The moved card keeps its descendants. A parent move returns `placement: "child"` and the parent as `targetCardId`.

To make an existing card the sole root, move it beside an existing top-level card if it is currently nested. Then move every other top-level card under it in tree order. For a new sole root, use `fablecraft_create_card` with root placement first, then move the other roots under it.

Layers are not exposed through MCP. Older layer-backed files are migrated into the single-plane document schema when opened.

## Notes

- The server is local stdio, intended for Claude Desktop / Claude Code style integrations.
- The server enforces payload limits and returns structured tool errors.
- The app no longer exposes AI actions in the command palette. This document is the manual integration path.
