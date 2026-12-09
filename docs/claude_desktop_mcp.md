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

If the desktop app has opened or created a document in the current OS session, `fablecraft_get_open_documents` can discover the active path list from Fablecraft's local session file. The response may include more than one path when multiple app instances, windows, or future tabs advertise different documents. Stale session entries for missing or non-`.fable` files are ignored.

Recommended sequence inside Claude:

1. `fablecraft_get_open_documents` when the document path is not already known
2. `fablecraft_get_document`
3. `fablecraft_get_subtree` with only `documentPath` to discover the entire tree. Pass a `cardId` to read that branch's content.
4. Mutation tools such as `fablecraft_set_card_text`, `fablecraft_create_child`, or `fablecraft_delete_card`

## Current Tool Set

Read tools:

- `fablecraft_get_open_documents`
- `fablecraft_get_document`
- `fablecraft_get_manuscript`
- `fablecraft_get_card`
- `fablecraft_get_subtree`

Mutation tools:

- `fablecraft_edit_manuscript`
- `fablecraft_set_card_text`
- `fablecraft_create_child`
- `fablecraft_create_sibling_before`
- `fablecraft_create_sibling_after`
- `fablecraft_move_card`
- `fablecraft_wrap_level_in_parent`
- `fablecraft_delete_card`

Folder-context operations such as deleting a `.fable` document use the desktop confirmation flow.

`fablecraft_get_document` returns ordered top-level IDs in `rootCardIds` and the first ID in the legacy `rootCardId` field. An empty tree returns `rootCardIds: []` and `rootCardId: null`. It also returns `treeDepthCounts`, where `[1, 4, 7, 32]` means the root depth has 1 card, the next depth has 4 cards, and so on. `fablecraft_get_card` returns ordered direct `childCardIds`. Mutation tools return lightweight status payloads rather than full document snapshots.

Without `cardId`, `fablecraft_get_subtree` returns a flat list of `entries` in depth-first order with `card.id`, `card.parentId`, and `depth`. Top-level cards have depth zero and a null parent. `rootCardId` is null for this document-wide read. To retrieve rich content, plain text, and notes for a branch, call the tool again with the branch's `cardId`. Large responses remain subject to the MCP payload limit.

### Manuscript ranges

1. Call `fablecraft_get_document` for the saved `revisionId` and `manuscript.wordCount` and `manuscript.characterCount`. The `manuscript` field is null when no manuscript exists. An empty tree returns `rootCardId: null` and still exposes manuscript metadata.
2. Call `fablecraft_get_manuscript` with `documentPath`, `startChar`, `endChar`, and optionally `revisionId`. The result includes `text`, the actual `startChar` and `endChar`, `blocks` with plain-text and ProseMirror ranges, and the `passages` that intersect those blocks. If `nextStartChar` is present and non-null, use it as the next start and keep the original end and revision. Omit both offsets to get the original full rich manuscript response.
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

`fablecraft_move_card` takes `cardId` plus exactly one of `beforeCardId` or `afterCardId`. The target card determines the destination parent, so moving before or after a card can also reparent the moved card while preserving its subtree.

Layers are not exposed through MCP. Older layer-backed files are migrated into the single-plane document schema when opened.

## Notes

- The server is local stdio, intended for Claude Desktop / Claude Code style integrations.
- The server enforces payload limits and returns structured tool errors.
- The app no longer exposes AI actions in the command palette. This document is the manual integration path.
