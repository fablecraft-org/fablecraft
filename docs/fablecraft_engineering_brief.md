# Fablecraft — Engineering Brief

## 1. Purpose

This document defines the **technical architecture, stack, implementation plan, and acceptance tests** required to build the Fablecraft MVP.

The Product Specification is the source of truth for behavior.
This brief translates it into **buildable engineering instructions**.

---

## 2. Core Technical Decisions

### Desktop
- Tauri (Rust + WebView)

### Frontend
- React + TypeScript
- Vite
- browser builds render the public website
- Tauri builds render the desktop editor
- Tauri bundle metadata registers `.fable` as a Fablecraft document type; macOS open-file events are buffered in Rust and forwarded to the frontend open-document flow
- `npm run tutorial:sync` regenerates the website tutorial snapshot from `src/site/tutorial.fable`
- Tauri updater calls live behind a desktop-only frontend service

### State
- Zustand

### Editor
- Tiptap (ProseMirror)

### Styling
- Tailwind
- Centralized UI tokens (spacing, colors, animation)
- light mode uses a shared soft pink-white paper and dark-ink palette across the website and desktop app
- desktop app icons live in `src-tauri/icons`, are generated from `branding/generated-icons/fablecraft-app-icon-rounded.png`, and must be listed in `src-tauri/tauri.conf.json` under `bundle.icon`; website favicon and web app manifest icons live in `public`
- `.fable` file association metadata lives in `src-tauri/tauri.conf.json` under `bundle.fileAssociations` and must stay aligned with the single-file SQLite document format
- dark mode uses neutral charcoal surfaces and cool gray contrast rather than warm brown tokens
- shadows stay restrained so borders and spacing do most of the visual work
- desktop cards and panels use only slight corner rounding and rely on shadow hierarchy instead of visible borders

### Storage
- SQLite
- `.fable` = single SQLite file
- Rust: `rusqlite`

### Validation
- Zod

### Testing
- Vitest (unit)
- Optional: Playwright (e2e)

### Website Deployment
- static frontend deployment should work cleanly on Vercel
- the macOS release download must be derived from environment-configured GitHub metadata (`siteContent`) so the website can point at `releases/latest/download/...` without browser-side API calls
- optional future feedback endpoints can reuse the same environment-driven pattern when site forms return
- the website must still render gracefully when those hosted endpoints are not configured

### Desktop Updates
- `@tauri-apps/plugin-updater` checks the signed GitHub `latest.json` manifest configured in `src-tauri/tauri.conf.json`
- `@tauri-apps/plugin-process` / `tauri-plugin-process` provides relaunch after installation
- `src/storage/appUpdater.ts` wraps update check, download progress, install, and relaunch behavior
- background startup checks are quiet unless an update exists; manual checks surface success and error notices

---

## 3. Architecture Layers

### Storage Layer
- SQLite schema
- open/create `.fable`
- list the active document's containing folder and arbitrary browsed folders while exposing only child folders and `.fable` files to the frontend
- create the next available `Untitled.fable`, `Untitled 2.fable`, etc. in a selected folder through the same document repository used by normal document creation
- rename `.fable` documents with filesystem validation, collision checks, app-state updates for the active document, and recent-path replacement in the frontend
- move selected `.fable` documents to system Trash with filesystem validation after frontend confirmation
- autosave

### Domain Layer
- tree operations
- single-plane content operations
- card clipboard payload serialization, validation, subtree removal, and paste remapping
- undo logic

### UI State
- active card
- mode

### Editor Layer
- Tiptap integration
- markdown-style rich-text shortcuts
- split + double-enter behavior

### Layout Layer
- sideways tree
- centering logic
- bounded stage-style workspace
- folder and `.fable` document context cards render as non-persisted stage nodes that use the same selected-node centering and column movement model as writing cards; selected explorer nodes keep same-level folder/FABLE siblings visible in their vertical column, folder and FABLE explorer cards use half-width explorer metrics, and FABLE labels hide the `.fable` extension
- full-tree rendering with overflow-hidden clipping
- transient Cmd/Ctrl zoom shortcut overview state that uses a separate structural tree layout with compact title-only card shells, fixed scaling, and connector lines
- fixed viewport with no scrollbars
- macOS title bar uses overlay chrome with a top drag region; native app/window theme and desktop document shell backgrounds sync to the active light/dark app background
- border-only mode indication

### MCP Layer
- tool endpoints
- error handling

### Website Layer
- runtime split between browser and Tauri
- public landing page (hero, live tutorial demo, footer) and marketing content
- `src/site/tutorial.fable` is the editable source document for the website demo; `src/site/tutorialSnapshot.ts` is generated from it and consumed by `DemoApp`
- hero download link when `VITE_FABLECRAFT_GITHUB_OWNER`, `VITE_FABLECRAFT_GITHUB_REPO`, and `VITE_FABLECRAFT_DOWNLOAD_MAC_ASSET_NAME` are configured; `siteContent` retains Windows/Linux env slots for future multi-platform or off-page distribution
- future authenticated surface for sync and AI connector management
- sparse editorial layout with generous whitespace and minimal copy
- hero-led composition with a very light header and line-based section dividers where sections exist

### Update Layer
- desktop-only updater service in `src/storage/appUpdater.ts`
- startup check is scheduled after the desktop shell mounts and guarded against React StrictMode double invocation
- manual check actions are exposed through the native Fablecraft menu and command palette
- install flow force-saves the current document, downloads and installs the signed update, then relaunches the app

---

## 4. Data Model

### cards
- id
- document_id
- parent_id
- order_index
- type

### card_content
- card_id
- content_json

Passage anchors:
- `passageAnchor` rich-text marks carry a `childCardId` in the source card's `content_json`. No new table or schema migration is required. The target must be an existing direct child, independent of `orderIndex`; ordinary child cards and descendant counts need no new card type.
- `CardEditor` adds a custom TipTap mark and transient ProseMirror decorations for active passages. Selection-aware Tab+Right serialize a marked editor transaction without dispatching it; `DocumentWorkspace` appends the child and replaces source content together through `updateSnapshot`, giving one editing-history entry. Existing anchors open their child; partially overlapping or multiple anchors are rejected.
- `CardContentPreview` renders persistent, keyboard-activatable anchors with click propagation stopped before card selection. Preview anchors turn yellow when their child is active. Opening/creating an anchor records the selected child in horizontal navigation memory and reuses normal editor focus and spatial centering.
- `passageAnchors.ts` normalizes references during full/editable snapshot normalization, removing invalid targets while preserving unrelated rich formatting. This covers deletion, reparenting, empty-child abandonment, document conversion, history, and hydration. Structural clipboard paste remaps ids after allocating the entire subtree; content-only and editor HTML/text paste remove anchors. Splitting anchored content uses rich editor fragments so retained passages keep marks; associations in a new sibling are dropped if the referenced children remain with the original parent.
- Rust `storage/passage_anchors.rs` applies the same direct-child validation on load and before saving content/revisions, including MCP writes. Reordering preserves marks, deletion/reparenting strips stale references, and plain-text MCP replacement leaves former targets as ordinary children. Existing `.fable` files remain readable without migration; Markdown/HTML export omits the interactive marks.
- Highlight colors are centralized theme tokens; normal grey highlights use inherited text color, while active yellow highlights use a dark ink token in both themes. Active state is transient and never persisted into rich-text JSON.
- Native Card > Create Child from Passage has no keyboard accelerator and emits `create-anchored-child` through the existing native/frontend action bridge. The active editor invokes the same selection-aware command as keyboard input; outside editing mode it has no effect.
- Anchor creation checks each selected text node's parent mark allowance and existing mark exclusions. Code-formatted selections are rejected with a notice instead of creating an unanchored child or altering code formatting.
- Acceptance checks: create after existing children; preserve source formatting and text; open the exact id after reorder; grey/yellow states in editor and preview; no-selection behavior and removal of Cmd/Ctrl+Alt+M creation; prevent overlapping anchors; atomic undo/redo; delete/reparent cleanup; subtree clipboard remapping; reopen/autosave and MCP-safe persistence.

### revisions
- id
- snapshot
- created_at_ms

### revision_index
- sequence
- id
- created_at_ms

### revision_maintenance
- singleton
- timezone
- completed_at_ms

---

## 5. UI Tokens (Critical)

All UI values must be centralized:

```ts
spacing: 24px
cardHeight: 84px
cardWidth: 468px default, 640px wide setting
contentSize: tokenized
contentLineHeight: tokenized
animation: ~140ms ease-in-out
```

---

## 6. Implementation Plan

### Phase 1 — Setup
- scaffold app
- SQLite schema
- startup screen

### Phase 2 — Tree
- create/move/delete cards
- autosave

### Phase 3 — Navigation
- keyboard navigation
- edit mode
- undo
- navigation-mode card cut/copy/paste
- root-level left navigation enters document/folder context; folder context supports folder/file traversal without invoking card edit or structure operations

### Phase 4 — Layout
- centered card
- sideways tree

### Phase 5 — Simplification
- remove layers from the desktop UX and document model
- treat the document as a single visible content plane
- migrate older layer-backed files into single-plane card content

### Phase 6 — Command + Search
- command palette
- search
- native File / Edit desktop menu wired into the same app actions
- native menu actions are handled by one stable frontend listener; document-open dialogs must ignore duplicate invocations while a picker is already pending
- settings modal via command palette
- settings uses row-based inline controls rather than native select controls
- theme options are simplified to Light and Dark
- default reading scale stays slightly compact to preserve card density
- card shells use an additional 10px of internal content padding while preserving active vs inactive parity
- keyboard access remains intact: Up/Down move between setting rows, Left/Right change the current row
- while settings is open, workspace keyboard navigation is suspended so keys do not move cards in the background
- search scoped to the document
- Cmd/Ctrl+K toggles the centered palette
- Cmd/Ctrl+F opens centered search

### Phase 7 — Import/Export
- markdown import/export
- startup import creates a new `.fable` document and seeds the root card from Markdown
- export writes Markdown or HTML for the currently selected level
- export save dialogs default to the document name
- Finder/open-with launches for `.fable` files enter the same save-before-open and recent-document path as explicit app opens

### Phase 7.5 — Folder Context
- add Tauri commands for listing a Fable-aware directory view and creating an untitled `.fable` in a selected directory
- add a Tauri command for renaming `.fable` documents; it appends `.fable` automatically, rejects empty names, path separators, non-`.fable` paths, and existing target files
- add a Tauri command for deleting `.fable` documents; it rejects folders, non-`.fable` paths, and missing files, and is only called after a frontend confirmation dialog
- render explorer nodes with `FOLDER` / `FABLE` labels only while an explorer selection is active; entering the writing tree hides the entire explorer layer without discarding its remembered location
- `ExplorerCard` buttons use `tabIndex={-1}`; directory navigation prevents the default Tab/Shift+Tab action so DOM focus cannot drift away from the explorer selection. Rename and overlay guards run first, preserving their keyboard behavior.
- render writing cards, empty-child targets, and overview connectors only for a writing-card selection. Selecting the current document or an open-file preview must not show writing content alongside directory entries; Right restores the last writing layout and active pane, with the Tree centered on its selection
- The canonical A01 shell renders the current snapshot’s name, with the document prop as fallback and without the `.fable` extension, as a floating Heading 1. The wrapped title follows the shell’s pan, zoom, and text inset. Absolute positioning keeps it outside card measurement. A resize observer measures the heading to reserve room above an active A01 and extend the stage’s pan range. The 20 px title gap comes from the shared UI token. The heading has no focus target, text selection, or pointer hit area. The empty Tree shows it above its first draft card.
- when a folder node is selected, hide the document card tree, keep its parent folder visible to the left when available, and show only child folders plus `.fable` files in the adjacent column
- selected folder nodes load their parent directory through `listFableDirectory` and render its visible entries around the active folder in the same column; cancel stale parent-listing results when folder/selection changes, exclude locally deleted paths, and support same-level Up/Down and click navigation while keeping child entries to the right
- when a child folder entry is selected, load that folder as a preview directory and render its folders plus `.fable` files in the next column to the right
- preview directory entries must be selectable navigation targets so Right moves one explorer level at a time before entering the real document card tree
- opening a visible `.fable` file uses the existing document open flow. `create_untitled_document_in_directory` creates the SQLite file through `DocumentRepository::create` without updating `AppState.current_document` or recording an open-document session; only opening the new file changes the active document. Renaming the active document updates app state, the frontend snapshot summary path, and recent document storage
- directory creation resolves the target from the selected folder or the containing folder of a selected file/child-folder entry (including `preview-entry.parentPath`), reads the listing before creation, inserts/sorts the returned file locally, selects it, and starts inline rename with the generated name selected. A ref prevents duplicate in-flight creation. The app creation callback only announces creation and leaves the current summary, snapshot, interaction mode, and recent history unchanged
- Enter commits a supplied name without opening the file; Escape or a whitespace-only name on a newly created file retains its generated name. Existing-file rename validation still rejects empty names. Right from the resulting explorer selection uses the normal save-before-open path

### Phase 8 — MCP
- server scaffold
- read tools
- local Tauri-backed tool registry exposed through invoke commands
- Claude-compatible local stdio MCP binary: `fablecraft-mcp`
- A macOS bundle resolves its sibling MCP executable and checks existing Codex TOML and Claude Desktop JSON entries independently on startup. A legacy `src-tauri/target/{release,debug}/fablecraft-mcp` command migrates to the bundle. Registration and repair preserve client options and use an atomic file replacement. A matching command requires no write. The release workflow checks the MCP initialization version against the app version inside the updater archive.
- Cargo `default-run` remains `fablecraft` so `npm run tauri dev` launches the desktop app binary instead of the MCP binary
- read tools: `fablecraft_get_open_documents`, `fablecraft_get_document`, `fablecraft_get_card`, `fablecraft_get_tree`
- mutation tools: `fablecraft_set_card_text`, `fablecraft_create_card`, `fablecraft_move_card`, `fablecraft_delete_card`
- desktop open/create-and-open writes a small process-keyed session file in the OS temp directory so external MCP clients can discover active `.fable` document paths without talking to the running Tauri process. Registry reads discard confirmed-dead PIDs and keep records when the OS denies process inspection. The next registry write drops filtered records from disk.
- local developer MCP invocation accepts the same `documentPath` and id-bearing argument payloads as the external stdio server; legacy active-card request fields remain supported only as a compatibility fallback
- MCP mutation responses are lightweight status payloads and do not include a full persisted `DocumentSnapshot`
- `get_document` returns `treeDepthCounts` and a lightweight `tree` array of `{cardId, parentId, depth}` for every card. Desktop and stdio use the same metadata. `get_tree` shares the depth-first traversal, with siblings ordered by `orderIndex`, then ID. `get_card` returns ordered direct `childCardIds`.
- structured payload limits on tool args and responses
- the workspace polls a lightweight document clock before loading a full `.fable` snapshot, and commits external changes when there are no unsaved local edits
- MCP remains available as an external integration surface rather than an in-app command palette action
- macOS Finder double-click/Open With on a `.fable` file opens that document in the desktop app, including cold-start delivery before the frontend listener attaches

### Phase 9 — Website
- add a browser-only companion website inside the same frontend repo
- detect runtime at startup so browser builds render the website and Tauri builds keep the editor
- implement a minimal sophisticated landing page for `https://fablecraft.xyz`
- include hero, a scroll-first live demo seeded from `src/site/tutorial.fable` via the generated `src/site/tutorialSnapshot.ts`, and footer; the hero download control uses `siteDownloads` and builds the macOS URL from GitHub release env metadata when present, otherwise a muted non-link label
- keep release metadata environment-configurable for Vercel deployment (`siteContent` retains Windows/Linux env URLs for future hero or off-site use)
- keep browser layouts scrollable without breaking the desktop app's fixed-height workspace shell
- add a GitHub Actions release workflow that runs on `v*` tags, builds an arm64 macOS `.dmg`, signs/notarizes the app with Developer ID credentials, emits Tauri updater artifacts with the committed updater public key, renames the public DMG to `Fablecraft-macos-arm64.dmg`, and uploads the macOS release assets plus `latest.json` to the GitHub Release
- add in-app update checks that use the Tauri updater manifest, prompt before installing, force-save before install, and relaunch through the process plugin

---

## 7. Acceptance Tests (Core)

### Navigation
- arrows navigate correctly
- up/down move within the packed spatial column
- left/right change depth only; Left records the child being left in `interactionStore.rememberedChildIds`, and Right uses the validated remembered direct child or the first child. Explorer navigation uses the same transient map with `folder:<path>` keys for last selected folder/file entries and `document:<path>` keys for last selected root cards. Folder and preview child columns align the remembered visible entry with their parent; invalid or deleted paths fall back to the first visible entry. Left/Right round trips work across document/root, folder/file, nested previews, and parent folder boundaries. Successful vertical card or explorer navigation clears the memory; switching documents also clears it. This is transient interaction state, excluded from snapshots, autosave, and undo history. Deleted or reparented remembered targets fall back to the first child.
- Left from a root card selects the current `.fable` document context card, and Left again selects its containing folder.
- Folder context shows only child folders and `.fable` files; non-`.fable` files are hidden.
- The shared Rust directory-listing helper excludes dot-prefixed child directories before returning entries, applying the same visibility rule to folder context and nested previews; dots elsewhere in folder names remain visible.
- Up/Down in folder context moves through visible folder entries, Right enters folders or opens `.fable` files, and Enter renames selected `.fable` files.
- Tab+Right, Tab+Up, or Tab+Down anywhere in directory navigation creates the next available untitled `.fable` file inside the selected folder or beside the selected child entry, starts inline naming, and opens only after a subsequent Right.
- Delete or Backspace on a selected FABLE document card opens a confirmation dialog asking `Move "[file name]" and all its contents to Trash?` before moving the entire `.fable` file to the system Trash. It can be restored using the operating system until Trash is emptied; a Trash failure leaves the document open and never falls back to permanent deletion.
- the delete confirmation dialog omits warning/footer helper copy, centers rounded-pill Cancel and Move to Trash actions, lets arrow keys move the highlighted selection between actions, and activates the highlighted action with Enter
- confirming deletion of the currently open `.fable` file closes the active document and returns to startup
- shuffle, merge, indent, outdent, and text-entry commands do not mutate folder or `.fable` document context cards; directory file creation, FABLE document renaming, and confirmed FABLE deletion are the supported file mutations in folder context.
- typing any printable character enters edit mode and forwards that character into the editor
- Tab+ArrowUp / Down / Right / Left create siblings, last children, and wrapped parents in both navigation and editing modes
- Shift+Up / Down moves within the packed column, can reorder root cards, and may reparent a card when crossing into a neighboring parent group
- Shift+Right indents the active card under the sibling above as its last child, including root cards (`parentId = null`). `indentCardUnderPreviousSibling` only guards missing cards and the absence of a previous sibling; it preserves descendants and content, reindexes both sibling groups, and uses the existing navigation undo/redo path.
- Option+Up / Down merges the active card with the sibling above or below while preserving the active card id
- Cmd/Ctrl+C in navigation mode copies the active writing card's content and fixed source identity without a history entry. Navigation paste copies content; editor paste inserts a same-document reference.
- Cmd/Ctrl+X in navigation mode serializes the active writing card plus descendants, removes that subtree immediately, and records one navigation history entry
- cutting the final remaining root card clears the root and removes descendants instead of deleting the final card
- Cmd/Ctrl+V in navigation mode pastes only valid Fablecraft card clipboard payloads, replacing an empty leaf writing card in place or creating a new sibling directly below an occupied or structural writing card
- copied payloads preserve the source card's rich editor JSON instead of falling back to plain-text clipboard insertion
- pasted subtrees map the payload root onto the in-place or newly created target card, recreate descendants with fresh ids, and set all pasted card `documentId` values to the active document
- card clipboard payloads can be pasted across `.fable` documents, with undo/redo remaining local to each document's history
- card clipboard commands do not mutate folder or `.fable` explorer context cards. The workspace capture-phase paste handler also accepts cut-subtree Fablecraft payloads in editing mode when the current store snapshot confirms the active card is an empty leaf. It prevents default insertion and stops propagation to the text editor, reuses structural paste and records one undoable change in the current mode’s history, preserves editing mode, and places the caret at the end of the pasted root. Ordinary text paste retains normal editor clipboard behavior; copied-card paste inserts an inline reference even in occupied editors.
- no invalid moves
- empty cards cannot spawn new cards
- newly created cards use a single empty paragraph: `NEW_CARD_EDITOR_DOCUMENT_JSON` aliases `EMPTY_EDITOR_DOCUMENT_JSON` for frontend sibling/child/parent creation, and the Rust repository and MCP creation tools use the same paragraph structure; heading formatting is applied through Markdown input rules rather than card generation

### Editing
- enter/escape behavior correct
- backspace deletes empty non-root cards
- Backspace from a trailing empty block trims that block immediately so the active card can remeasure smaller
- ArrowDown at the end of a card moves into the card below in edit mode at the start of that card
- ArrowUp at the start of a card moves into the card above in edit mode at the end of that card
- Plain ArrowLeft at the first collapsed text position invokes parent navigation in edit mode and places the caret at the end of the parent. The root boundary uses the directory transition.
- ArrowRight at the end of a card moves into the first child in edit mode at the start of that card
- Editing-mode Tab+Arrow dispatches creation callbacks directly, without first invoking navigation callbacks. Up/Down create siblings, Left wraps the current level in a new parent, and Right appends a child (or creates/opens a passage anchor when text is selected). Existing neighbors never intercept creation. `canCreateStructure` still prevents creation from empty cards without navigating; new cards retain editing focus. Tab-held state survives editor remounts.
- Enter in an empty Markdown heading converts it to a paragraph and does not create a sibling
- Enter in a non-empty heading inserts a regular paragraph below the heading without creating a sibling or converting the heading itself
- Option+Up / Down in edit mode merges with the sibling above or below without leaving edit mode
- markdown shortcuts render correctly, including visible list and heading styling
- Cards, notes and Manuscript share the non-inclusive Tiptap WebLink mark. A single HTTP(S) paste at the caret inserts linked URL text. For a selection, apply the mark to the original formatted prose. The plugin arms only an empty paragraph paste, clearing on edits or selection changes. Plain Enter before note completion or regular Enter handling adds a preview UUID to the mark and splits the paragraph in one transaction. Preserve the URL as actual text for passage offsets, search, history and export. Editor mark views and React previews open validated destinations through `open_web_link` on desktop or a new tab in the demo.
- Only explicit conversion calls `fetch_preview_resource` on desktop. Use bounded HTTP(S) requests with validated redirects, no browser cookies, a 5-second timeout per hop, a 512 KiB HTML head target and a 2 MB raster image limit. Parse metadata in an inert template, render as text, and downsample thumbnails to 256 × 192. Cache up to 60 panels locally by ID. Rendering a saved link never initiates a request. On failure or cache miss keep the clickable URL. Verify Enter timing, ordinary link paste, continuation outside the mark, preview reopen, metadata parsing and image failure.
- preview mode preserves heading and list structure after a card is deselected
- double-enter creates a sibling below and trims the trailing empty paragraph from the source card
- Enter on an internal empty top-level paragraph, or at the start of the lower block immediately after an empty paragraph (the third Enter when dividing existing text), splits the live ProseMirror document around the blank paragraph; pass both rich JSON sections through `onCreateBelow`, replace the source and new sibling in one navigation history change, and focus the new sibling at its start in editing mode. Do not flatten the sections to plain text or leave the lower section in the source card.
- card exit paths trim trailing empty paragraphs and trailing hard breaks from the source card
- split works

### Navigation boundary shortcuts

- `navigationBoundaryCardId` resolves first/last siblings by projected parent and `orderIndex`, or the root ancestor of the current appearance. Navigation-mode Cmd/Ctrl+Up/Down/Left consumes the browser gesture, resets shared pan when the target changes, and selects through the existing appearance path. Root jumps remember every parent-child step; vertical jumps clear child memory only on a changed selection. At a boundary, selection and memory stay intact. Cmd/Ctrl+Right is unassigned for card navigation.
- Handle boundary shortcuts before Tab/reference structural actions. Editing-mode Cmd/Ctrl+Arrow continues through the editor’s native text navigation without tree mutation. Remove native Card menu CmdOrCtrl+Arrow and CmdOrCtrl+Alt+M accelerators and the editor’s passage-M handler; card creation remains Tab+Arrow or an explicit menu action.
- Directory navigation tracks Tab for Right/Up/Down document creation and uses Cmd/Ctrl+Up/Down for the current set’s endpoints. Command-modified Right does not create or open a file. Modified Tab/Arrow must not leak into card creation.
- Verify first/last sibling jumps across uneven branches and roots, root jumps from reference paths, return-path memory, boundary no-ops, edit-mode modifier arrows, directory creation/endpoints, and native accelerator removal.

### Layout
- normal writing cards use responsive columns and viewport-aware vertical placement; overview keeps its existing centered graph
- active-card/document recentering temporarily suppresses wheel panning so trackpad momentum cannot immediately push an arrow-selected card off center
- On selection changes in navigation mode, animate cards present in both layouts from their previous positions with a tokenized 150 ms translation. Use the appearance ID to carry motion across the preview/editor swap, and use the in-flight position when navigation interrupts a slide. In Wide Lens, apply the same offset to the connector layer. Pointer panning and editor layout updates still apply directly. Skip motion when the system requests reduced motion.
- workspace stage fills the available window instead of clipping to an internal max width
- workspace background matches the card surface rather than using a separate tint
- on macOS, the native title bar overlays the app content and matches the active light/dark background instead of showing a separate strip
- the desktop shell exposes a fixed, full-width top drag region using Tauri's drag-region marker and an explicit `startDragging` fallback. When the manuscript pane is visible, the region uses the tokenized 32px window title strip and the manuscript scrollport starts below it. The pane subtracts that height from its top padding to preserve the initial prose position. Otherwise the drag region uses the 128px window drag token
- no helper text outside cards
- cards do not resize on selection alone
- preview cards retain measured height instead of collapsing back to the minimum, and they remeasure when content changes
- measured card height uses the full rendered card surface so edit mode does not change wrapping or sibling spacing
- The active shell's `minHeight` uses only `uiMetrics.cardHeight`, never the cached or estimated `card.height`. Cached/estimated heights position the spatial layout; the unconstrained full shell supplies actual measurements through `ResizeObserver` as content grows or shrinks. Feeding the cached height back into the measured shell's minimum creates a non-shrinking sizing loop and traps overestimates or pre-split heights as empty space.
- the active card keeps the same renderer footprint between navigation and editing
- When Enter or a card click begins Tree editing, request end placement from CardEditor. Clicks within an active editor preserve normal text selection.
- oversized active cards start at the 48px usable top inset in navigation and editing. Entering editing does not pin the bottom; `CardEditor` delegates ProseMirror selection scrolling to the workspace, which pans the shared frame minimally to reveal the selection head. Resize/font changes recheck caret visibility. Default edit focus preserves the existing selection; explicit cross-card start/end placements remain supported.
- increased internal card padding still preserves the same active vs inactive footprint
- focused and unfocused cards keep the same footprint
- Unselected cards at all Tree writing sizes render without visible outlines or shadows
- navigation focus uses the same elevated shadow as the selected editing card
- dark theme card shadows are disabled; card visibility comes from lighter card-surface tokens, with an even lighter editing surface
- card number labels use a theme token with a lighter dark-mode value
- Tree writing sizes filter `isNeighborhood` and ancestor context to the responsive visible depth range, adding grandchildren in four-column layouts. Other branches remain in the full layout and keyboard navigation model. Wide Lens renders the whole projected tree. Visible rich preview cards keep full text contrast without shadow treatment.
- immediate parent aligns with the active card
- `repackColumnAroundAnchor` recalculates top-aligned child targets from current parent positions for cards outside the anchor's sibling group, clamping upward before the anchor and downward after it to preserve spacing and tree order; the immediate child/empty-slot pass also recomputes these targets instead of reusing displaced intermediate centers
- `stageLayout` retains the full tree navigation layout and remembered-child map. `writingLayout.ts` refines normal visible placement without changing keyboard destinations: center a child group by its full measured height when no valid memory exists; otherwise anchor the remembered child on the parent centerline. Clamp group/remembered-card top to the usable viewport top. Remembered siblings may overflow above; unremembered groups overflow below. Grandchild groups preserve order and pack outward around the preferred return branch to avoid overlap.
- non-active first children in the active child column prefer their own parent's visible top-aligned child slot and are displaced only far enough to avoid the active child group or reserved empty child slot, with later siblings stacked directly below them
- the active child-group anchor must preserve the top-to-bottom order of neighboring sibling subtrees in that column
- when the active card has no children, the child column still reserves a centered empty slot with the active card's measured footprint before sibling child groups above and below are packed
- the workspace renders that reserved slot as an invisible click target rather than a visible placeholder, and may use it to create the first child when card creation is allowed
- no nested scroll
- no scrollbars
- wheel / trackpad panning moves the normal writing stage. Centered columns retain their responsive depth filter. With Trackpad Pan enabled, the pan bounds include ancestors and direct children beyond that filter. Horizontal panning mounts those additional cards when they intersect the viewport, preserving their spatial coordinates and the active selection.
- Wide Lens renders every card as a compact first-line title with up to two visible lines, starts with the active card centered, and uses the fixed overview scale defined in `DocumentWorkspace`. `TreeCardButton` title-only shells use theme-specific `--fc-shadow-overview-card` / `--fc-shadow-overview-card-active` tokens instead of outlines. Both use the writing-card 0/12px/28px shadow geometry, with selected alpha increased (light: .08 → .18; dark: .24 → .48); selection changes darkness without changing the layout footprint. All Tree writing sizes share the rich-card shadow behavior. Title-only identity rows omit descendant counts while retaining card numbers and reference indicators.
- overview uses `overviewTreeLayout` rather than normal `stageLayout`; cards have fixed dimensions, columns follow tree depth, parent/child columns have extra horizontal space, and parent-to-child Bezier connector paths render behind the cards
- overview connector strokes use warm gray theme tokens, with the selected card's descendant subtree edges and ancestor-path edges using the darker active connector token
- overview always uses the same fixed scale no matter which card opened it; card navigation inside overview must not recalculate scale, and wheel / trackpad gestures pan the overview graph without changing focus
- overview centers child groups around their parent where possible and caps adjacent child sibling center gaps at 200px
- wheel / trackpad gestures pan the normal stage or overview graph depending on the current mode; they must not enter or exit overview
- `DocumentWorkspace` holds transient Tree and Manuscript zoom state, both reset to Normal on document change. Tree steps through `wide-lens | compact | normal | large`. Manuscript steps through `compact | normal | large`. Keyboard and native Window zoom actions route by the workspace interaction store’s active pane and clamp at the endpoints. Direct Tree actions are `view-wide-lens`, `view-compact`, `view-normal`, and `view-large`. Enter in Wide Lens selects Normal. Tree zoom preserves the selection and child memory and resets shared pan. Transitions between writing sizes preserve editing. Entering or leaving Wide Lens clears pending editor input and returns to navigation mode.
- `writingZoomTokens` centralizes font and line-height ratios, Tree width and column overrides, and maximum Manuscript prose widths. Tree writing sizes share `writingViewport` and the same stage layout. Compact uses 272px minimum, 352px cap, and 616 / 912 / 1208px breakpoints. Large uses one column capped at 880px. Width caps center the complete group of columns within the pane.
- Apply Tree typography at the stage and Manuscript typography at the prose editor through pane-specific CSS variables. Tree scale participates in height estimates, cached measurement invalidation, and caret reveal. Clear stale dimensions and remeasure the active card in layout effects before paint. Manuscript typography changes trigger passage-bar measurement without remounting the editor.
- exiting overview after selecting a different card must remeasure the newly active full-size card before relying on its height for sibling spacing
- normal rich-card layout must use content-based height estimates for cards whose DOM measurements are not available yet, so long cards are never packed using the minimum card height after returning from overview
- card height measurement must use transform-independent layout dimensions (`offsetHeight` / `scrollHeight`), not transformed bounding boxes, because overview scale transitions can otherwise cache undersized heights and collapse normal spacing

### Responsive writing acceptance

- `writingLayoutTokens` centralizes 360px minimum card width, 24px outer margins/gaps, 48px vertical inset, and a maximum of four columns. `writingViewport` derives equal widths and the active-column offset from the actual stage width. Breakpoints are 792 / 1176 / 1560 logical pixels. The active column uses index 0 in one column and index 1 in three or four columns. In two columns it starts at index 0 by default and index 1 when entering a group at an appearance with a parent and no children. At index 1 the visible depths are the parent and active levels. `DocumentWorkspace` retains this choice for the document and parent appearance while selection stays in the same sibling group in a two-column writing layout. Available levels retain their allotted width.
- `DocumentWorkspace` observes stage dimensions with `ResizeObserver` and a window-resize fallback. Its local `--fc-card-width` controls writing shells/previews/empty-child targets; measurements are invalidated on width and typography changes. Directory metrics remain fixed at the existing 468px base (234px explorer cards); overview dimensions do not change.
- Filter visible writing columns by depth while retaining full layout cards for navigation. The fourth column includes the active children’s children. Panning applies one shared offset after structured layout; card selection resets it, while entering editing alone does not. Cards and child groups keep their start within the usable top edge unless an earlier sibling of a remembered anchor must overflow above, or the user pans/reveals a selection.
- Native window config sets `minWidth: 408`, `minHeight: 320`. Browser embeds may be narrower and still use one column.
- Verify all four direct Tree view actions, keyboard and native zoom in both directions, endpoint clamping, independence in Both, editor selection retention, Tree navigation and resizing, long-card editing at different sizes, Normal layout restoration, and Wide Lens shadow/badge rendering.
- Verify breakpoint boundaries, equal widths/constant gaps, long active cards in both modes, uneven child-group centering and overflow, remembered late/tall children, grandchild non-overlap, free pan/reselection, caret reveal and resizing, five-row settings keyboard wrap, and legacy preference migration. Directory and overview behavior remain covered by existing checks.
- At two columns, verify that navigating right to a leaf keeps it in the right column with its siblings and shows its parent on the left. Moving vertically onto a sibling with children keeps the group on the right. Entering the group at a card with children places the group on the left, where it stays when selection moves to a leaf. Navigating left restores the parent as the active card in the left column, with its children on the right.

### Single-plane model
- the desktop editor exposes no layer UI or layer model
- content search and editing work against one visible document plane
- older layer-backed SQLite files are migrated by the v2 schema migration into one content row per card

### Storage
- autosave works
- Cmd/Ctrl+S force-flushes dirty changes through the same snapshot persistence path
- opening or creating another document force-flushes dirty changes before the current document path changes
- frontend saves target the snapshot's explicit document path so delayed saves cannot drift to a newly opened document
- revision bodies store editable snapshots without summary or prior revisions. Current snapshots carry recent revision metadata. History fetches a selected editable body individually and computes comparisons on the repository worker.
- persistence validation allows an empty tree, requires a root in a nonempty tree, and enforces contiguous sibling order per parent including the root group
- reopen restores state
- import/export file reads and writes succeed through Tauri commands

### Import / Export
- startup and command palette imports create a new `.fable` document from a Markdown file
- export writes Markdown and HTML for the currently selected level

### Notices
- transient notices auto-dismiss
- notices render in the top-right corner as compact square-edged cards using inverse theme tokens
- dark theme notice surfaces match the selected-card surface token
- repeated external reload polling must not keep a notice alive when the document contents are unchanged
- document clock metadata churn alone must not trigger an external reload notice
- revision-only save churn must not trigger an external reload notice

### Command + Search
- Cmd/Ctrl+K opens a centered command palette
- desktop builds expose native Fablecraft / File / Edit / Card / Tools / Window / Help menus
- native File includes Open Recent after Open Document
- native File groups import and export together
- native Undo / Redo target the active editor in editing mode and the navigation history stack in navigation mode
- native Card actions reuse the same structural operations as keyboard shortcuts
- native Tools includes Enable Codex and Enable Claude Desktop alongside palette and search
- native Fablecraft menu includes Check for Updates
- native Window includes Reload, Zoom In, Zoom Out, direct Wide Lens / Compact / Normal / Large choices, Minimize, and Toggle Full Screen
- the palette shows at most five filtered results and stays input-focused until dismissed
- the palette input opts out of spellcheck, autocorrect, autocomplete, and autocapitalization so WebKit text-assistance popovers do not cover command results
- Show Command List, Settings, Enable Codex, and Enable Claude Desktop are the leading default commands
- the command palette exposes Open Recent; the action opens a focused overlay backed by the same capped five-path local history as startup
- the command palette exposes Check for Updates
- the command palette exposes Wide Lens, Compact, Normal, and Large as direct Tree view choices. Shared frontend menu action types carry those choices to the workspace. The Window menu offers zoom steps. Help lists the Tree choices and active-pane zoom shortcuts.
- the help sheet lists both Show Command List and Show Shortcuts
- the help sheet includes the merge shortcuts and merge command labels
- the command palette exposes Merge with Above and Merge Below when the active card has sibling targets
- The command palette exposes New Document From Tree when an actual card is selected in the Tree pane. It shares the New Document save-dialog flow and builds the destination snapshot from the selected subtree, clearing the selected card's parent and preserving descendant parent IDs and sibling order. It saves the destination by explicit path before saving the source with the subtree removed, then opens the destination.
- If a save fails after the destination file has been created, the command restores the source as the active document and leaves the destination file on disk.
- integration setup commands show a tick when the local config already contains the Fablecraft MCP entry
- Cmd/Ctrl+F opens centered search over the document
- settings include Theme, Font, Text Size, Line Height, and Trackpad Pan. Preference normalization ignores legacy card-width and neighbor-visibility values.
- settings overlays stay within the viewport and scroll internally when content is tall
- settings update token-backed UI immediately and persist locally
- Beta notice dismissal is stored by `src/storage/betaNotice.ts` under the app-wide localStorage key `fablecraft:beta-notice-dismissed`, independently of documents and UI preferences. `App` reads it in the initial state initializer to avoid flashing the bar on subsequent windows or restarts; clicking × persists dismissal before hiding the bar.

### Desktop Updates
- startup update checks prompt only when a signed update is available
- manual Check for Updates reports available, up-to-date, and failure states
- Install and Restart force-saves the current document before downloading and installing
- updater download progress appears in the in-app update prompt when content length is available
- app relaunches after a successful update install
- browser builds never invoke updater or process plugin behavior

### MCP
- `get_open_documents` returns unique `documentPaths` and per-process `openDocuments`, both ordered by most recently advertised first. It filters records for missing or non-`.fable` files and confirmed-dead PIDs. Subsequent tool calls resolve `documentPath` directly through the repository, independent of discovery PIDs.
- `get_document` returns structured JSON for the active document plane, including `treeDepthCounts` and the complete tree of IDs. Verify single-root, multi-root, and empty trees through stdio.
- `get_card` returns structured JSON for the active document plane, with ordered direct `childCardIds` and a required `format`. `plainText` projects card and note prose. `richJson` returns card `content` and notes with their persisted rich `contentJson`.
- `get_tree` requires `documentPath` for stdio and accepts an optional `cardId` in both stdio and desktop argument payloads. It uses the same required `format` as `get_card` and adds relative depth per entry. Pages include total `cardCount`, `rootCardId`, `revisionId`, and `nextCursor`. The cursor binds the next offset to document ID, saved revision, branch, and format. Pages default to 50 entries (allowed range 1–100) and shrink to meet the MCP payload limit. An oversized single entry yields a structured error. Verify complete traversal, stable order, stale revisions, mismatched scope and format, and both invocation paths.
- `set_card_text` persists through the repository, converts Markdown heading lines into TipTap heading nodes, and returns a lightweight status result
- the Claude-compatible stdio binary accepts explicit `.fable` paths so Claude Desktop can call it directly
- local integration enablement searches both bundled app locations and nearby `target/release` / `src-tauri/target/release` development binaries
- structural tree mutation is exposed through create card, move card, and delete card tools
- `create_card` appends a root or a child, or inserts before or after a sibling using `referenceCardId`. Initial text and placement are committed in the same revision-checked save. Deletion of any root removes its descendants and can leave an empty tree. Test root creation and removal alongside an existing manuscript.
- `move_card` accepts exactly one of `beforeCardId`, `afterCardId`, or `parentCardId`. A parent target appends as the last child and reports `placement: "child"`. A relative target determines the destination sibling group. Moving keeps the subtree and rejects self, descendant, or missing targets before writing. Verify moves into an empty parent and appending under an existing parent, including making an existing root the sole root.
- external `.fable` changes should appear in the open app without a manual reopen when the document is not dirty
- MCP mutations remain a single undo step in the app state
- oversized MCP payloads return structured errors instead of partial responses

### Website
- browser builds render the public landing page instead of the desktop startup chooser
- the hero presents `The Writers Tool for Structured Thought`
- the first section after the hero shows the live demo workspace seeded from `src/site/tutorial.fable`, and no further main sections appear before the footer
- the website uses a minimal editorial layout distinct from the desktop editor UI
- the website and desktop app share the same soft pink-white paper and dark-ink visual language
- the Tauri startup window background must match the light paper surface so the transparent title bar does not flash white
- when `VITE_FABLECRAFT_GITHUB_OWNER`, `VITE_FABLECRAFT_GITHUB_REPO`, and `VITE_FABLECRAFT_DOWNLOAD_MAC_ASSET_NAME` are set, the hero primary action is a working download link to `https://github.com/<owner>/<repo>/releases/latest/download/<asset>` with a compact `BETA` label; when unset, the same label renders disabled (muted)
- the website hero uses `min-height: min(85vh, 860px)`, and the live demo shell uses `height: 85vh`
- the canonical public macOS asset is `Fablecraft-macos-arm64.dmg`, uploaded by the tagged GitHub release workflow
- Tauri updater artifacts are generated with `bundle.createUpdaterArtifacts = true`; the current tagged release workflow publishes the notarized macOS DMG, the `.app.tar.gz` updater archive, its signature, and a macOS-only `latest.json` manifest
- the desktop app checks the same signed updater manifest shortly after startup and through manual Check for Updates actions
- `.env.example` documents the required website env vars for Vercel or other static hosting
- maintainers publish a new website-backed macOS download by pushing a `v*` tag that matches the desktop version and letting the GitHub Actions workflow attach the renamed DMG asset to the release
- Synchronize release versions across `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, and `src-tauri/tauri.conf.json`. The tag-driven GitHub workflow signs and publishes the macOS bundle and updater manifest. See the [0.6.0 release notes](releases/v0.6.0.md).
- CI's macOS check and the Apple Silicon release job run on GitHub's `macos-15` runner. The retired `macos-14` label must not be used: scheduled retirement brownouts prevent jobs from starting, including the signing/notarization release job.
- website runtime detection must not invoke desktop updater behavior in browser builds

---

## 8. Constraints

- no sidebar
- no card titles
- no plugins
- no collaboration

---

## 9. Definition of Done

- create/open document
- full keyboard navigation
- edit cards
- layout stable
- command palette works
- search works
- import/export works
- browser build ships the public website (hero, screenshot, footer) with a working hero download link when the GitHub macOS release env metadata is set

---

## 10. Notes for AI

- do not invent features
- prefer simple solutions
- leave TODOs if unclear
- keep UI adjustable via tokens
- prefer env-configurable URLs over hard-coded deployment assumptions for website infrastructure
Card numbering:
- Card numbering is derived at runtime from document structure, not stored in SQLite.
- The current implementation assigns labels by depth and visual order using a depth letter plus two-digit sequence, for example `A01`, `B01`, `B02`.
- `CardIdentity` renders the top-right structural label with a small rounded outline badge immediately to its left; parent identifiers are no longer rendered. `buildDescendantCountMap` computes total descendants for every card in linear time over the full snapshot tree, excluding the card itself and including hidden descendants. Counts are derived at runtime and update with tree edits, undo/redo, and snapshot hydration; leaves hide the badge. Active, preview, and overview writing cards share this identity component and the existing theme-aware label color; title-only overview cards omit the descendant badge. Badge geometry, spacing, placement, and overview title clearance use centralized UI tokens.
- Search results must display the derived card label alongside matched content.
Settings presentation:
- Settings rows should expose row-level keyboard focus visually with a leading chevron-style cue.
- Render the chevron glyph only for the active row, retaining its fixed-width slot on inactive rows; do not fade chevrons with opacity transitions, which can leave multiple selection cues visible during navigation.
- Setting options may use stylized capsule controls, but keyboard behavior remains row-based: up/down moves between rows and left/right changes the current value.
- `SettingsDialog` tracks the active row separately from transient DOM focus and restores focus after preference writes so theme token updates do not drop chevrons or keyboard navigation.
- Native window appearance sync should restore window and webview focus while Settings is open because macOS/Tauri theme updates can make the webview stop receiving keyboard events until the window is clicked.
- The macOS title bar style is constant `overlay` chrome and must be applied only once per app process, effectively on app restart; do not call `setTitleBarStyle` during live theme switching because it causes native focus loss.
- Native window appearance diagnostics can isolate focus loss by setting localStorage key `fablecraft.native-window-appearance-diagnostic` to `no-native`, `set-app-theme`, `set-background-color`, `set-window-theme`, `set-title-bar-style`, or `all`; diagnostic mode intentionally skips focus restoration and logs `[theme-focus]` entries.
- Shared titled overlays should render a soft full-width rule beneath the title inside `OverlayShell`.
- `HelpSheet` should use the same surface and shadow treatment as Settings/Search overlays so support panels read as one coherent family.
- Help support surfaces should include a `getting-started` mode reachable from the native Help menu, command palette, and the startup surface.
- The startup and booting panels should visually mirror the website hero wordmark treatment instead of using a separate desktop-only title style.
- Startup, the command palette, and the native File menu should read recent-document history to populate an `Open Recent` path into a dedicated recent-files surface; bootstrap should no longer auto-open any document.
- Recent-document history should store up to five deduplicated paths in recency order while preserving the legacy single-path key as a compatibility fallback.
- Recent history is validated through the read-only `existing_document_paths` Tauri command using filesystem metadata before startup display and every startup/menu/palette Open Recent action. `src/storage/recentDocuments.ts` prunes confirmed missing paths and directories from both history keys, preserves concurrent history edits, and never opens SQLite or changes the active document. Check failures hide unverified entries and show an error without pruning saved history.
- `StartupPanel` should use `Structured Thought, Locally Crafted.` as its sole tagline, rendered below the horizontal rule in a lighter uppercase style with `Locally Crafted.` on a second line, and implement stable row-based keyboard focus so up/down arrows move between rows, `Escape` returns from the recent-files submenu, and the row chevron stays tied to the current selection state.
Tree editing:
- Empty-card backspace in the editor must distinguish between leaf deletion and wrapper removal.
- If the active empty card has children, the workspace should unwrap that card and restore focus to the originating child when known, otherwise the first child.
- Document history should maintain both editing and navigation stacks in the shared store so undo/redo can be dispatched consistently from keyboard shortcuts and native menu actions in either mode.
- New-document entry points should switch the app into editing mode immediately after opening the created document.
- The editor placeholder string is `Your story starts here` for the first root card only; later root cards and non-root cards should render without editing placeholder copy.
- Empty non-first cards should render a muted italic `empty card` placeholder in navigation and preview surfaces after editing is abandoned with no content. This placeholder must not be persisted into card content and must disappear when editing resumes and the user types.
- Escape and in-editor card-to-card arrow navigation delete an abandoned empty leaf before changing focus, including the last card in a document. Escape from Tree editing focuses the Tree stage in navigation mode. If the Tree is empty, Enter returns to its first-card editor.
- `interactionStore.previousCardIds` tracks distinct previous active writing-card ids in recency order; selecting the same card is a no-op. The workspace clears this transient history on document changes; it is excluded from snapshots, autosave, and undo history.
- Normal deletion and Backspace/Escape empty-leaf abandonment prefer the most recently visited surviving card, skipping missing cards and the deleted subtree. With no surviving visit, empty-leaf abandonment prefers the parent and normal deletion uses its existing spatial fallback. Explicit arrow navigation continues to use its requested destination. Creating and then deleting a card returns to its source card, including sibling creation above or below.
- Deletion can leave an empty tree. The live Tree pane uses a draft root with the standard editor and first-card placeholder. The draft stays out of the snapshot until the first content edit, which adds the root and its prose in one undoable update. History previews render saved cards.

### Document Trash cleanup

- Trash failures include the document path and system error in `AppErrorPayload.details`, also logged to stderr with `[document_trash_failed]`. `DocumentWorkspace` displays those details with preserved line breaks and wrapped, scrollable overflow; failed deletion keeps the document and state intact. `document_trash.rs` calls macOS `NSFileManager` directly through `objc2-foundation` to retain NSError domain, code, and userInfo (including underlying errors) that the `trash` crate's Display conversion discards. Other platforms use the `trash` crate.
- The native Trash helper moves documents to the OS Trash; the command clears matching backend document state and queued open requests after success, and removes persisted open-session references.
- Every successful deletion removes the recent-document entry. Deleting the active document also clears its snapshot, undo/redo histories, save status, and selected card before returning to startup. Other open documents remain untouched.
- Directory rendering filters successfully trashed paths so delayed listings cannot bring them back. Autosave ignores results after its effect is cancelled. Existing-document SQLite connections omit CREATE to prevent a racing operation from recreating a deleted file.
- On macOS where full Xcode is awaiting license acceptance, verification can use the installed Command Line Tools without changing global configuration: `DEVELOPER_DIR=/Library/Developer/CommandLineTools cargo test --manifest-path src-tauri/Cargo.toml`.
- macOS first uses `NSFileManager.trashItemAtURL`. On failure, `document_trash.rs` logs `[document_trash_fallback]` and retries via the `trash` crate's explicit `DeleteMethod::Finder`. This can require macOS Automation consent, including for the launching terminal during development. Success from either method permits state cleanup; if both fail, the error retains both diagnostics and no state cleanup occurs. Neither path uses permanent deletion. Recovery remains possible by moving the file out of Trash.
- The opt-in native smoke test `cargo test --manifest-path src-tauri/Cargo.toml native_trash_moves_disposable_file -- --ignored` creates a uniquely named disposable `.fable` in the temporary directory and moves it to the real system Trash. Normal tests skip this OS-integrating check.
- `src-tauri/Info.plist` supplies the Finder Automation usage description; `src-tauri/Entitlements.plist`, referenced by `bundle.macOS.entitlements`, enables Apple Events consent for hardened macOS bundles. These declarations support the Trash fallback and do not grant consent automatically.


### Inline card references

- `cardLinks.ts` resolves padded/unpadded structural monikers and maps reference ids during structural clipboard paste. `cardNumbers.ts` derives display labels from the current tree; labels are never reference identity.
- `CardLinkNode` is an atomic inline TipTap node persisted in existing rich-content JSON as `{ type: "cardLink", attrs: { targetCardId, label } }`. No SQLite migration or new parent/child relationship is introduced. Snapshot normalization refreshes the label fallback while preserving missing target ids for undo restoration.
- `CardEditor` converts a valid standalone `#B8`/`#B08` token on unmodified Space in prose, inserting the chip and trailing space in a single editor transaction. No completion UI is involved. Fixed ids and current labels are passed through ref-backed extension callbacks so input/paste/click handlers see current data without rebuilding the editor.
- The workspace lets same-document copied-card paste reach the editor, rejects copied-card links to other documents or missing targets, and retains existing structural cut paste. The node extension consumes both custom MIME and encoded plain-text clipboard payloads and replaces the current selection with a chip.
- Editor node views and `CardContentPreview` display current labels, disable missing targets, and support click and keyboard activation. The workspace opens references in navigation mode through existing active-card centering. Geometry, spacing, typography and colors use centralized UI tokens.
- Chip-only content is nonempty in domain and editor checks. Rich split paths retain references. Snapshot/history persistence keeps the fixed id; subtree clipboard mapping remaps internal references, preserves same-document external references, and turns cross-document external references into text. Text extraction, search, Markdown/HTML export and MCP plain-text extraction retain the label fallback.
- Acceptance: both typed forms plus Space; unknown labels and code remain literal; custom-MIME and encoded-text card paste into empty/occupied editors; caret and selection replacement; exact-id navigation after reorder/reparent; missing-target disablement and undo restoration; link deletion without target deletion; subtree remapping; snapshot round trip and existing history undo/redo.
- `HelpSheet` lists typed-reference and mode-dependent copy/paste shortcuts.
- Cross-document linking, hover previews, and suggestions are intentionally outside this feature; derived reference children follow the section below.


### Reference-child traversal

- `src/domain/document/references.ts` derives a transient `CardRecord` layout tree from the owned snapshot plus deduplicated inline target ids. It never writes synthetic cards into snapshots, SQLite, history, descendant counts, MCP or exports. First-mention order determines alias order above owned children; links to canonical ancestors are excluded.
- `AppearanceStep` records fixed `cardId` plus whether each edge is an alias. Canonical appearances keep their normal id; reference appearances use a path-derived synthetic identity. Separate appearance ids distinguish an owned child from an alias targeting that same child, and distinguish repeated visits to one fixed id in a cycle.
- `referenceTree` projects the whole canonical tree plus reference entries. It expands noncanonical branches only along the selected path and through its next child level. This avoids exponential materialization of dense graphs while allowing arbitrarily deep traversal subject to the two-occurrences-per-fixed-id rule. A third occurrence is omitted, not rendered as another card. Missing targets remain terminal appearances.
- `interactionStore.referencePath` is session-only. `setActiveAppearance` selects a path while retaining the fixed `activeCardId` for existing app actions; explicit `setActiveCardId` clears a reference path even when the fixed id stays the same. Workspace reconciliation returns an invalid path to its nearest surviving prefix and resets path state on a document change.
- `DocumentWorkspace` passes projected cards and occurrence-specific preferred children into existing normal/overview spatial helpers. Preferred children select the first owned child, falling back to the first alias, for linked sources and reference branches. The remaining canonical branches retain normal child memory. Layout, column navigation, centering, React keys, and parent return use appearance ids; content, labels, owned counts, editing and mutations use fixed ids.
- Reference appearances use `TreeCardButton` and `CardIdentity` with a token-sized chain-link icon. Enter/type, active-card click and double-click canonicalize before opening an editor. References and inherited descendants are never edited in place. Missing appearances display `?`, a deleted placeholder, and no editing/child actions. Tall active reference cards use the existing viewport-top anchoring treatment.
- Keyboard and native-menu structural actions canonicalize reference paths before applying ordinary domain mutations. Direct aliases reject Delete/Backspace, cut, Shift+arrows and reorder actions; inherited owned descendants remain mutable at their real location. Clipboard interception respects overlay suspension and explorer mode. Copy preserves the underlying source id; structural paste redirects to the original.
- Tests cover deduplication/order and preferred-child geometry; ancestor suppression; alias-vs-owned identities; recursive paths and self-links; missing-target retention; source/inline removal reconciliation; bounded dense graphs; unchanged snapshot/count/export semantics; real workspace traversal and canonical editing; keyboard/menu creation; blocked alias mutation/cut; and undo restoration.

## Manuscript v1 architecture and acceptance

The desktop workspace, SQLite repository and MCP tools share the manuscript-aware document snapshot. [Manuscript v1 specification](manuscript_v1_proposal.md)

- **Storage.** The frontend shares document identity and command-error parsing across document, directory, and snapshot commands. Version 3 adds a singleton `manuscript` row with a UUID, rich-text JSON, and passage JSON. Each passage has its own UUID, a half-open pair of ProseMirror positions, and one owned-card ID per passage. Passages cannot overlap. Positions count UTF-16 text units and ProseMirror structural positions. Version 2 files and old revision snapshots have an absent manuscript. Current saves validate the rich document, scalar boundaries, surviving text, distinct passage IDs and a single valid target per range. Load drops invalid association metadata while keeping valid prose. Legacy overlaps give precedence to the later stored range and the last target in each old target list. Surviving fragments keep stable IDs across reads. Reopening a saved revision requires no remapping.
- **File format versioning.** Each build supports SQLite `PRAGMA user_version` values up to its migration count. Append a migration for every breaking on-disk change, including changes to serialized payloads. Migration SQL and the version bump commit in the same transaction. Check the version before configuring the connection or migrating, and again inside the transactions that read or write document state and history. Rename checks compatibility before moving the file. An unsupported version returns `unsupported_document_version` and an update message. Autosave treats this as a save conflict so pending edits remain available in a separate copy.
- **Manuscript compatibility.** An immediate transaction checks the base revision before replacing editable state and publishing one new revision. Current wire snapshots declare manuscript awareness. Older v0.5 writers rewrite `cards`, so a SQLite trigger rejects those writes while the manuscript row exists. Manuscript-aware writes replace the row and cards in the same transaction. Version 2 files migrate while preserving the live tree.
- **Concurrency.** Autosave and force-flush share one in-flight save per document session. The save completion attaches the revision to the exact saved snapshot, advances the base for subsequent local edits, and preserves dirty work created in flight. External reload checks the active document and dirty state again after asynchronous reads, including reloads that only change the revision. Undo and redo keep the latest disk base. Explicit recovery can write a separate .fable with a new document identity or reload the latest saved state.
- **Title.** Manuscript renders the same display name as Tree in a wrapped Heading 1 sized to the manuscript typography. The heading sits inside the pane scrollport and shares the prose column width. It sits outside the editor and the passage indicator surface, keeping saved content, text positions, and indicator measurements independent of the heading.
- On first keyboard or menu focus of the live manuscript editor, select the end of its document. Once the editor has received focus, reuse its current selection on return and scroll it into view.
- **Interaction.** Manuscript uses StarterKit prose with snapshot undo and no card-specific nodes or shortcuts. Tree and Manuscript editors stay mounted across workspace layout changes. The manuscript editor is writable before a manuscript row exists. Clearing its content retains the row and removes passage links in the same update. Its first document-changing transaction creates the row through the shared undo and autosave path. The split breakpoint is the sum of one minimum tree card, tree margins, minimum prose width, 32 px of manuscript padding on each side, and divider width. Below the breakpoint, manuscript side padding is 24 px. The divider cancels the primary pointer press default before capturing the drag so the webview cannot start a text selection or take editor focus. The separator stays keyboard-focusable and uses its single line as the focus indicator. Pane focus is announced without drawing pane outlines. Tree card selection continues to drive geometry and editor mounting, while pane focus controls the selected card’s surface and shadow. In Both, a manuscript selection touching a linked range selects and highlights the canonical Tree card while the manuscript retains editor focus. Per-document layout, active pane, and ratio live in local preferences. Directory focus routes shortcuts to the explorer while retaining the writing pane for re-entry. In Both, a plain Right from a navigated leaf or its end-of-card caret focuses Manuscript through the existing pane focus request. At the first collapsed Manuscript text position, plain Left restores the Tree selection captured on pane departure, including its appearance path when applicable, even after a linked range temporarily selects another card. The focus request uses the current Tree editing or navigation mode. These cross-pane boundaries only apply when both panes are visible. Manuscript Escape, and plain Left at the start with Manuscript alone, use the directory transition. In Tree, Escape returns to navigation and Left at the root boundary uses the directory transition. Composition, selection modifiers, History, and active dialogs retain their own handling. Choosing a manuscript link target is a transient Tree navigation mode. Cmd+L on macOS and Ctrl+L on Windows and Linux start that flow from selected prose. Control+L remains a macOS alias. Write Manuscript and Link Manuscript Passage are available through the command palette. It blocks structural edits and directory navigation, confirms the canonical card on Enter, and restores manuscript focus on confirmation or cancellation. Confirmation and backlinks position a caret at the passage start. Cancellation restores the original selection. Manuscript search alone uses text-highlight decorations. The pending range, focus, reveal, search, and cut token are transient interaction state.
- **Passages.** Normal editor transactions use position maps with inward endpoint bias for insertions. Full replacements get the new text range. New links trim or split earlier intersecting ranges, preserving non-intersecting portions. Editor and MCP range mapping resolve overlaps in favour of the later association. The clipboard carries a rich slice plus a pending cut token. The first valid same-manuscript paste matches inserted UTF-16 text positions after fitting the slice and moves each intersecting range independently. Clipboard history and undo prevent reusing a consumed or undone cut. Manuscript shorthand resolves IDs through the shared card-label lookup on typed paragraph text. An appended editor transaction consumes the recognised token. The text change and its full-paragraph link share a snapshot and undo boundary. A recognised tag in an empty paragraph tracks the target and draws its bar until prose in that paragraph can persist the link. Stored links use ordinary passage coordinates and fixed card IDs. Backlink excerpts and logical line labels are derived in manuscript order and indexed once per manuscript change. Snapshot comparison serializes manuscript and passage fields in a fixed order so local passage updates match their round trip through SQLite. Backlink reveal and overflow controls share the Notes badge resting color and full-contrast interaction color while keeping their regular text weight. The link icon follows the button color via `currentColor`. Each footer row has a separate remove button that verifies the passage ID and canonical card target, then deletes the association through the shared history and autosave path. The neutral 2 px margin bars use the editor’s rendered start and end coordinates so they span the linked rows after wrapping or resizing. They stay outside the rich-text document.
- **Markdown.** CommonMark tokens map to the manuscript schema with nested lists, code, hard breaks, links, strike and underline. The importer treats arbitrary raw HTML as text. Recognized underline and hard-break tags map to rich-text formatting. Image source becomes literal Markdown with a notice before applying the import. The serializer writes prose and supported formatting only. Imports allocate a new manuscript identity and are applied only after parsing and confirmation.
- **MCP.** Both desktop invocation and stdio use the same manuscript text projection. It joins text blocks in reading order with a newline, renders hard breaks as newlines, and omits horizontal rules, list markers, and rich-text syntax. `fablecraft_get_document` returns `manuscript: { wordCount, characterCount }` or null, calculated from that projection. With `format: "plainText"`, `fablecraft_get_manuscript` returns a bounded slice using optional `startChar` and `endChar`, clipped ProseMirror ranges for its text, intersecting passage records, and `nextStartChar` when more text remains in the requested range. An optional `revisionId` checks the current saved head. With `format: "richJson"`, the tool returns the full rich manuscript and rejects character offsets.
- **MCP edits.** `fablecraft_edit_manuscript` accepts `baseRevisionId` and either plain-text offsets with `replacementText` or ProseMirror positions with closed rich nodes. Plain edits map UTF-16 scalar boundaries to editor positions within one text block and reject replacement line breaks. Rich edits support inline changes within one text block and edits aligned to sibling block boundaries. Both forms share passage mapping, rich document validation, and the revision-checked write. Card tools preserve manuscript prose and prune targets deleted by the mutation. Deleting the final root leaves an empty tree, and document metadata then returns `tree: []` alongside the manuscript counts. Acceptance covers ranged pages above the payload cap, Unicode boundaries, nested blocks, linked replacements, formatting outside the edit, concurrent revision changes, and the original rich API.
- **Acceptance.** Cover legacy migration and reopen, protected legacy writes, both concurrent-writer outcomes, redo base revisions, the pane shortcut table, focus and selection through layout and directory transitions, blank manuscript reopen, empty tree persistence and recreation, latest-link precedence and exact jumps, clipboard moves and repeat pastes, target deletion and undo, and Markdown round trips. Native macOS, Windows and Linux shortcut verification and the representative performance sign-off are separate checks.

## History v1

- **Scroll boundaries.** Clip overflow at the desktop viewport and shell. Keep the History toolbar outside the snapshot list’s scroll container. The History layout tokens set the desktop panel width to 312 px and give the timeline toolbar and entries a shared 20 px inline inset. Notes and History share the card Heading 3 typography rules and use the user’s card text size as their base size. The heading inset follows each panel’s row padding and border width. The Current row centers its contents within a 52 px minimum height. Empty completed comparisons render no summary. The timeline follows the displayed pane’s background token. Its cards use a transparent background and the Tree card shadow for selection and keyboard focus. Timeline focus uses `preventScroll` and reveals the focused row by adjusting only the list’s scroll position. The historical manuscript reveal scrolls only the manuscript pane. The historical workspace shares the normal Tree and Manuscript surfaces.
- **Revision order and queries.** Schema version 4 uses legacy row IDs to initialize stable integer sequences in a metadata table. SQLite triggers keep that table in step with revision writes and deletions. Migration leaves existing snapshot bodies in place. Listing, head selection, cursors, and retention order use `created_at_ms DESC, sequence DESC`. New writes advance the save clock past the prior head. Live loads carry up to 20 metadata records. History pages metadata using the timestamp and sequence cursor and reads one validated editable body by document and revision ID. Legacy bodies without a manuscript still load. Document summaries expose the original SQLite creation timestamp. History displays it as plain text after the final page.
- **Comparisons.** Store each diff and its older retained baseline on the timeline row. A save writes the Current comparison. Scheduled pruning recomputes only affected edges. Page boundaries reuse the persisted comparisons. The client renders the live head as Current, suppresses any duplicate head row, and requests its comparison using the first visible historical save as the baseline. Grapheme diffs count additions and deletions and return the added ranges in the selected document's UTF-16 ProseMirror coordinates. Read-only ProseMirror decorations and the static tree-card renderer highlight those ranges. The repository identifies cards by stable ID, compares surviving sibling order, and retains historical display IDs and surviving focus targets for deletions. The timeline groups badges by stable ID, sums text changes across both panes, and refreshes its cache when maintenance changes a baseline.
- **Historical workspace.** History renders `DocumentWorkspace` with an isolated interaction store. Only the live workspace synchronizes with disk. Selecting a revision uses the comparison to choose the affected pane and reveal a change. Enter from the timeline focuses the read-only Tree stage or Manuscript editor. Enter in that surface requests a whole-document restore for the focused target. Escape returns focus to the row or dismisses confirmation first. Ordinary close restores the earlier live pane and focus. Cmd/Ctrl+C without a Tree text selection uses the subtree clipboard format. An expired revision remains readable and copyable while loaded.
- **Restore.** The repository validates document identity, retained revision, and expected head in the same immediate transaction that replaces editable tables and appends a restore revision. Restore commits without invoking pruning. The collapsed timeline includes the previous head when it still exists alongside the restore revision. Later scheduled retention follows its normal policy. The store installs the restored snapshot as clean and records one chronological undo step. On success the app closes History and requests the restored card or manuscript as the live editing target. Stale confirmations refresh Current before a further explicit restore attempt.
- **Persisted timeline.** SQLite schema 8 stores timeline membership, previous visible revision IDs, and diffs for the entire history. An existing file imports its last prepared rows and freezes membership for older pages once. Its first upgrade can require a one-time history pass. Normal autosave and restore writes update the previous head and new Current atomically. Legacy metadata backfill and new saves share the burst boundary and loss evidence rules. Read History over a read-only SQLite connection for current-schema files, using the indexed ten-row cursor query. The frontend preloads the first page per open document session, shares an in-flight request with the panel, and keeps the most recent ready first page in memory for reopening. Validate the cached version asynchronously and fetch the second page in the background. Starting to edit Current while History is in front closes History.
- **Adaptive maintenance.** A save compares its previous head with its new body. The preceding snapshot is retained if it marks a burst boundary or a substantial loss, is a restore checkpoint, or carries at least 12 uncovered recovery points in the same burst. Otherwise, the same save transaction removes it. An open desktop document can queue scheduled archive thinning every ten minutes. The worker evaluates only visible candidates against age-specific landmark and recovery budgets and can delete formerly hidden legacy bodies once they are over an hour old. It revalidates the archive in the deletion transaction and updates the affected comparisons atomically. Restore appends a head and keeps the intervening revisions.
- **Acceptance.** Use disposable files to cover schema migration, tied legacy timestamps, both elapsed cutoffs, repeated local hours, multipage archives, ranking across batch boundaries, maintenance rollback and retry, stale and failed restores, and exact recovery of a tree and linked manuscript. Verify preview isolation, paging, clipboard recovery, and one-step undo through the frontend. The timestamp formatter regression test covers the two-hour cutoff, local day labels, midnight, noon, and full-date fallback.

## Card notes implementation and acceptance

Product §2.8 applies in Tree. Keep the owned card graph as the authority for hierarchy, aliases, numbering, manuscript links and descendant counts.

- **Persistence.** Schema 9 stores an ordered JSON note collection in the card_notes table in the same transaction as card content. Each note has a stable ID, owner card ID, rich content and an optional ProseMirror range. Legacy guarded clients reject the newer schema. A trigger prevents older snapshot writers from deleting cards while saved notes exist. Load older snapshots with an empty note collection. Filter blank content at the snapshot and SQLite boundaries, including formatted empty lists. Validate ownership, ordering, unique IDs and anchor bounds. Include notes in revision-checked saves, undo/redo, History comparison, preview, restore and subtree recovery. Verify that older snapshot writers cannot silently discard notes, including clients predating the version guard.
- **Domain operations.** Keep note CRUD, ordering, conversion and structural clipboard rules in the document domain. Preserve rich-text links inside note prose as navigable inline links, without deriving reference children from a note. Check incoming inline links (including links from notes), manuscript links and owned dependants before demotion. Transfer the owning parent's child-passage mark to the new note range on demotion and reverse it on promotion. Use the existing child-anchor eligibility checks, including range overlap and code formatting; obtain explicit consent before promotion that would drop an ineligible anchor. Allocate identities from the destination type and restore original identities on undo. Replace source and destination atomically.
- **Passage mapping.** Map independent note ranges through editor transactions using the manuscript passage coordinate convention. Permit overlaps between notes and with child marks. Render the active note's source highlight with decorations. Apply explicit domain mappings on split, merge and subtree paste. When paste turns a card link into plain text, map attached note ranges across the replacement. New Document From Tree transfers notes for each moved owner. Cutting the only root removes its notes from the placeholder. A full deletion detaches the range and retains the note. A whole-span text replacement keeps the anchor on the replacement. Plain-text and rich-prose clipboard payloads omit attachment metadata.
- **Interaction and rendering.** Track panel visibility, panel activation and selected note independently from the active Tree card. The Notes toggle shortcut opens and activates a closed panel, activates a visible panel when focus is elsewhere, and closes it when active. Escape clears note focus and abandons the draft while keeping the panel visible. Plain Left in note navigation also returns focus to Tree. The note editor consumes plain Enter to finish editing and restore focus to the selected note row. An empty draft is discarded through the existing note deletion and focus rules. Reordering operates on saved notes only. Undo or redo that removes or restores a selected row transfers focus to an existing note or the first-note placeholder. Shift+Enter goes through the prose editor. Suppress repeated Enter events in both note navigation and editing. An empty list shows a clickable first-note placeholder and opens a local draft when activated. Only nonblank notes contribute to the speech bubble count. The open panel follows the canonical owner, including empty note lists. History and Notes share TimelinePanel for the sticky toolbar, scrolling entries, focus reveal, and row styling. The workspace uses the History timeline width with a proportional cap in narrow layouts. The app shell gives the latest opened panel precedence and keeps the background panel open. A covered History timeline and preview stay mounted to retain the selected revision, disable their shortcuts, and release live-edit protection until History returns to the front. History can be brought forward from the Notes editor. Toggling or closing the front panel reveals the other if still open. Note rows stay outside the spatial Tree projection, and a selected note highlights its anchor in the owner editor or preview. Insert a keyboard-created draft relative to the focused note and persist its position on the first nonblank edit. Removing all note prose removes the saved note immediately and keeps an unsaved replacement draft at the same position until focus leaves. Register Cmd+Shift+M on macOS and Ctrl+Shift+M on Windows and Linux through the native Tools menu to receive the toggle independently of editor focus. The app shell routes the native accelerator or browser keyboard fallback into the live Notes workspace, including when a historical snapshot is visible. Route shortcut, menu and palette activation through the same context-sensitive actions. Add Note and panel-focused Create Child append a note. When Notes is open, restrict the window drag region to the title strip so it cannot cover the close button. Capture editor selections before focus leaves. Ignore IME composition and key repeats for structural actions.
- **Other consumers.** Tree search returns typed note hits with owner context. History compares note edits, moves and conversions, and reveals the affected note or surviving owner. Retention scores note prose as a separate surface and note deletion at the same weight as a card placement. The revision before a note deletion receives loss protection through the first hour and remains eligible for recovery scoring in older buckets. MCP tree reads expose notes as a separate collection on their owner. Existing card or manuscript mutations must preserve unrelated notes; owner changes apply the same structural rules and revision checks as desktop operations. Card counts, aliases, exports and manuscript paste retain their existing card semantics.
- **Verification for implementation.** Exercise capture from selection and caret via all three command surfaces, source-range edits and deletion, overlapping highlights, badge count and activation, shared timeline structure, panel precedence in both directions and snapshot selection retention in wide and narrow layouts, the platform-specific Notes toggle with Tree or note editor focus, following selection across populated and empty cards, first-note focus, Enter in both modes, Shift+Enter line breaks, held Enter, Left and Escape return, empty-list draft cleanup, panel-focused Create Child, adjacent note creation, alias return and narrow layouts. Verify navigation and editing deletion, blank-draft cleanup and storage filtering, focus after undo and redo of a first note, subtree moves across files, link replacement during paste, deletion protection through recent History maintenance, reorder, both conversions and refusal cases, identity and order after undo, search reveal, structural split/merge/copy/delete, export exclusion, autosave/reopen, stale MCP writes, legacy upgrade and History restore. Check native shortcut dispatch on macOS, Windows and Linux, including platform focus traversal and editor formatting bindings, before shipping the proposed defaults.
