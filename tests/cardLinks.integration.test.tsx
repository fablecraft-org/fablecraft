import desktopStyles from "../src/styles/globals.css?raw";
import { act } from "react";
import { createRoot } from "react-dom/client";
import type { Editor } from "@tiptap/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { loadCurrentDocumentSnapshot } from "../src/storage/documentSnapshots";
import { DocumentWorkspace } from "../src/components/DocumentWorkspace";
import { useDocumentStore } from "../src/state/documentStore";
import { useInteractionStore } from "../src/state/interactionStore";
import { useAppStore } from "../src/state/appStore";
import { cardContent, contentJsonForPlainText, replaceCardContent } from "../src/domain/document/content";
import { createChildCard, deleteCardSubtree, moveCardWithinParent } from "../src/domain/document/tree";
import { dispatchNativeMenuAction } from "../src/lib/nativeMenu";
import { appearanceId } from "../src/domain/document/references";
import { makeDocumentSnapshot } from "./documentSnapshotFactory";

vi.mock("../src/storage/documentSnapshots", () => ({ loadCurrentDocumentSnapshot: vi.fn() }));
vi.mock("../src/storage/fableDirectory", () => ({
  listCurrentDocumentDirectory: vi.fn(async () => ({
    currentDocumentPath: "/tmp/story.fable", entries: [], folderName: "tmp", folderPath: "/tmp", parentFolderPath: "/",
  })),
}));
vi.mock("../src/storage/useDocumentAutosave", () => ({ useDocumentAutosave: () => {} }));
vi.mock("../src/storage/useExternalDocumentReload", () => ({ useExternalDocumentReload: () => {} }));

const originalWidth = window.innerWidth;
beforeEach(() => { Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 }); });
const originalResizeObserver = globalThis.ResizeObserver;
const actEnvironment = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
const originalAct = actEnvironment.IS_REACT_ACT_ENVIRONMENT;
afterEach(() => {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: originalWidth });
  globalThis.ResizeObserver = originalResizeObserver;
  actEnvironment.IS_REACT_ACT_ENVIRONMENT = originalAct;
  document.body.innerHTML = "";
});

function referenceSnapshot(ownedChildren = true) {
  let snapshot = makeDocumentSnapshot();
  snapshot = createChildCard(snapshot, "card-b", "target-child");
  if (ownedChildren) snapshot = createChildCard(snapshot, "card-a", "owned-child");
  for (const card of snapshot.cards) snapshot = replaceCardContent(snapshot, { cardId: card.id, contentJson: contentJsonForPlainText(`Text for ${card.id}`) });
  return replaceCardContent(snapshot, { cardId: "card-a", contentJson: JSON.stringify({ type: "doc", content: [{ type: "paragraph", content: [
    { type: "text", text: "See " },
    { type: "cardLink", attrs: { targetCardId: "card-b", label: "B02" } },
    { type: "cardLink", attrs: { targetCardId: "card-b", label: "B02" } },
  ] }] }) });
}

async function mountReferences(ownedChildren = true) {
  actEnvironment.IS_REACT_ACT_ENVIRONMENT = true;
  globalThis.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;
  useDocumentStore.getState().clearDocument();
  const snapshot = referenceSnapshot(ownedChildren);
  vi.mocked(loadCurrentDocumentSnapshot).mockResolvedValue(snapshot);
  useDocumentStore.getState().hydrateSnapshot(snapshot);
  useInteractionStore.setState({ activeCardId: "card-a", previousCardIds: [], rememberedChildIds: {}, referencePath: null });
  useAppStore.setState({ activeDocument: snapshot.summary, mode: "navigation", screen: "workspace", notice: null });
  const container = document.createElement("div");
  document.body.appendChild(container);
  const root = createRoot(container);
  await act(async () => { root.render(<DocumentWorkspace document={snapshot.summary} />); });
  return { root, container, snapshot };
}

async function key(key: string, options: KeyboardEventInit = {}, target: EventTarget = window) {
  await act(async () => { target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...options })); });
}

function toggleNotesKey() {
  const mac = /Mac/.test(navigator.platform);
  return key("M", { code: "KeyM", shiftKey: true, metaKey: mac, ctrlKey: !mac });
}

describe("inline references in the real workspace and editor", () => {
  it("enters owned children first, explores aliases above, returns through the path and edits at the original", async () => {
    const { root, container } = await mountReferences();
    const ownedBefore = container.querySelector('[data-appearance-id="owned-child"]');
    expect(ownedBefore).not.toBeNull();
    expect(container.querySelectorAll('[data-reference="true"]')).toHaveLength(1);
    await key("ArrowRight");
    expect(useInteractionStore.getState().activeCardId).toBe("owned-child");
    await key("ArrowUp");
    expect(useInteractionStore.getState().activeCardId).toBe("card-b");
    const path = useInteractionStore.getState().referencePath!;
    expect(path[path.length - 1]).toEqual({ cardId: "card-b", alias: true });
    const aliasElement = Array.from(container.querySelectorAll<HTMLElement>("[data-appearance-id]")).find((element) => element.dataset.appearanceId === appearanceId(path));
    expect(aliasElement?.querySelector(".fc-reference-icon")).toBeTruthy();
    await key("ArrowRight");
    expect(useInteractionStore.getState().activeCardId).toBe("target-child");
    expect(useInteractionStore.getState().referencePath).toHaveLength(path.length + 1);
    await key("ArrowLeft");
    expect(useInteractionStore.getState().referencePath).toEqual(path);
    await key("ArrowLeft");
    expect(useInteractionStore.getState().activeCardId).toBe("card-a");
    expect(useInteractionStore.getState().referencePath).toBeNull();
    await key("ArrowRight");
    await key("ArrowUp");
    await key("ArrowRight");
    await key("Enter");
    expect(useInteractionStore.getState().activeCardId).toBe("target-child");
    expect(useInteractionStore.getState().referencePath).toBeNull();
    expect(useAppStore.getState().mode).toBe("editing");
    expect(container.querySelector('[data-testid="active-card-shell"] .ProseMirror')).not.toBeNull();
    await act(async () => { root.unmount(); });
  });

  it("blocks direct alias deletion, cut and reparenting, and creates children at the original via keyboard and native menu", async () => {
    const { root } = await mountReferences(false);
    await key("ArrowRight");
    expect(useInteractionStore.getState().activeCardId).toBe("card-b");
    expect(useInteractionStore.getState().referencePath).not.toBeNull();
    const before = useDocumentStore.getState().snapshot;
    for (const name of ["Delete", "Backspace"]) await key(name);
    for (const name of ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]) await key(name, { shiftKey: true });
    await act(async () => { dispatchNativeMenuAction("shift-up"); });
    const cut = new Event("cut", { bubbles: true, cancelable: true });
    await act(async () => { window.dispatchEvent(cut); });
    expect(cut.defaultPrevented).toBe(true);
    expect(useDocumentStore.getState().snapshot).toEqual(before);
    expect(useInteractionStore.getState().referencePath).not.toBeNull();
    await key("Tab");
    await key("ArrowRight");
    await act(async () => { window.dispatchEvent(new KeyboardEvent("keyup", { key: "Tab" })); });
    const created = useInteractionStore.getState().activeCardId!;
    expect(useDocumentStore.getState().snapshot?.cards.find((card) => card.id === created)?.parentId).toBe("card-b");
    expect(useInteractionStore.getState().referencePath).toBeNull();
    expect(useAppStore.getState().mode).toBe("editing");
    // Re-enter the reference and exercise the menu entry point as well.
    await act(async () => {
      useInteractionStore.getState().setActiveCardId("card-a");
      useAppStore.getState().setMode("navigation");
    });
    await key("ArrowRight");
    await act(async () => { dispatchNativeMenuAction("create-child"); });
    expect(useInteractionStore.getState().referencePath).toBeNull();
    expect(useDocumentStore.getState().snapshot?.cards.find((card) => card.id === useInteractionStore.getState().activeCardId)?.parentId).toBe("card-b");
    await act(async () => { root.unmount(); });
  });

  it("keeps a deleted target selectable as ?, restores it with undo, and removes the alias only with its final inline reference", async () => {
    const { root, container } = await mountReferences(false);
    await key("ArrowRight");
    const path = useInteractionStore.getState().referencePath;
    await act(async () => { useDocumentStore.getState().applyNavigationChange((snapshot) => deleteCardSubtree(snapshot, "card-b")); });
    expect(useInteractionStore.getState().referencePath).toEqual(path);
    expect(container.querySelector('[data-reference="true"] .fc-card-identity')?.textContent).toBe("?");
    await key("ArrowRight");
    await key("Enter");
    expect(useAppStore.getState().mode).toBe("navigation");
    await act(async () => { useDocumentStore.getState().undoNavigation(); });
    expect(container.querySelector('[data-reference="true"] .fc-card-identity')?.textContent).toContain("B02");
    await act(async () => { useDocumentStore.getState().updateSnapshot((snapshot) => {
      const document = JSON.parse(cardContent(snapshot, "card-a"));
      document.content[0].content.pop();
      return replaceCardContent(snapshot, { cardId: "card-a", contentJson: JSON.stringify(document) });
    }); });
    expect(useInteractionStore.getState().referencePath).toEqual(path);
    await act(async () => { useDocumentStore.getState().updateSnapshot((snapshot) => replaceCardContent(snapshot, { cardId: "card-a", contentJson: contentJsonForPlainText("See") })); });
    expect(useInteractionStore.getState().activeCardId).toBe("card-a");
    expect(useInteractionStore.getState().referencePath).toBeNull();
    expect(container.querySelector('[data-reference="true"]')).toBeNull();
    expect(useDocumentStore.getState().snapshot?.cards.some((card) => card.id === "card-b")).toBe(true);
    await act(async () => { root.unmount(); });
  });

  it("copies a card, pastes a link, follows its new label after reorder, and activates preview links", async () => {
    actEnvironment.IS_REACT_ACT_ENVIRONMENT = true;
    globalThis.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;
    useDocumentStore.getState().clearDocument();
    const snapshot = replaceCardContent(makeDocumentSnapshot(), {
      cardId: "card-root", contentJson: contentJsonForPlainText("See "),
    });
    vi.mocked(loadCurrentDocumentSnapshot).mockResolvedValue(snapshot);
    useDocumentStore.getState().hydrateSnapshot(snapshot);
    useInteractionStore.setState({ activeCardId: "card-a", previousCardIds: [], rememberedChildIds: {} });
    useAppStore.setState({ activeDocument: snapshot.summary, mode: "navigation", screen: "workspace", notice: null });
    const container = document.createElement("div");
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => { root.render(<DocumentWorkspace document={snapshot.summary} />); });
    const clipboard = new Map<string, string>();
    const event = (type: string) => {
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperty(event, "clipboardData", { value: {
        getData: (type: string) => clipboard.get(type) ?? "",
        setData: (type: string, text: string) => clipboard.set(type, text), files: [],
      } });
      return event;
    };
    await act(async () => { window.dispatchEvent(event("copy")); });
    await act(async () => {
      useInteractionStore.getState().setActiveCardId("card-root");
      useAppStore.getState().setMode("editing");
    });
    const editor = container.querySelector(".ProseMirror") as HTMLElement & { editor: Editor };
    await act(async () => {
      editor.editor.commands.setTextSelection(5);
      editor.dispatchEvent(event("paste"));
    });
    expect(cardContent(useDocumentStore.getState().snapshot!, "card-root")).toContain('"targetCardId":"card-a"');
    expect(useDocumentStore.getState().snapshot?.cards).toHaveLength(3);
    await act(async () => {
      useDocumentStore.getState().applyNavigationChange((snapshot) => moveCardWithinParent(snapshot, "card-a", 1));
    });
    expect(editor.querySelector(".fc-card-link")?.textContent).toBe("B02");
    await act(async () => { (editor.querySelector(".fc-card-link") as HTMLElement).click(); });
    expect(useInteractionStore.getState().activeCardId).toBe("card-a");
    expect(useAppStore.getState().mode).toBe("navigation");
    // The source is now a parent preview. Activating its chip must not select the parent.
    const previewChip = container.querySelector(".fc-preview .fc-card-link") as HTMLElement;
    expect(previewChip.textContent).toBe("B02");
    await act(async () => { previewChip.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); });
    expect(useInteractionStore.getState().activeCardId).toBe("card-a");
    expect(useAppStore.getState().mode).toBe("navigation");
    await act(async () => { root.unmount(); });
  });
});


describe("card notes in the workspace", () => {
  it("keeps a blank draft out of saved ordering and focuses the adjacent note when finished", async () => {
    const { root, container } = await mountReferences();
    const run = (action: Parameters<typeof dispatchNativeMenuAction>[0]) =>
      act(async () => { dispatchNativeMenuAction(action); });
    const editorElement = () => container.querySelector<HTMLElement & { editor: Editor }>(".fc-note-row .ProseMirror");
    try {
      await run("note-add");
      await act(async () => { editorElement()!.editor.commands.insertContent("Keep this note"); });
      const saved = useDocumentStore.getState().snapshot?.notes;
      await run("note-add");
      await act(async () => { editorElement()!.editor.commands.toggleBulletList(); });
      await run("note-up");
      expect(useDocumentStore.getState().snapshot?.notes).toEqual(saved);
      await key("Enter", {}, editorElement()!);
      const existing = container.querySelector('.fc-note-row[aria-current="true"]');
      expect(existing?.textContent).toBe("Keep this note");
      await act(async () => { await vi.waitFor(() => expect(document.activeElement).toBe(existing)); });
      expect(useDocumentStore.getState().snapshot?.notes).toEqual(saved);
    } finally {
      await act(async () => root.unmount());
    }
  });

  it("keeps focus in Notes when undo removes the first note and redo brings it back", async () => {
    const { root, container } = await mountReferences();
    const modifier = /Mac/.test(navigator.platform) ? { metaKey: true } : { ctrlKey: true };
    try {
      await toggleNotesKey();
      const editor = container.querySelector<HTMLElement & { editor: Editor }>(".fc-note-row .ProseMirror")!;
      await act(async () => { editor.editor.view.focus(); editor.editor.commands.insertContent("First note"); });
      const saved = useDocumentStore.getState().snapshot?.notes;
      await key("z", modifier, editor);
      expect(useDocumentStore.getState().snapshot?.notes ?? []).toEqual([]);
      const placeholder = container.querySelector<HTMLButtonElement>(".fc-note-placeholder")!;
      expect(placeholder.textContent?.trim()).toBe("Write a note…");
      await act(async () => { await vi.waitFor(() => expect(document.activeElement).toBe(placeholder)); });
      await key("z", { ...modifier, shiftKey: true }, placeholder);
      expect(useDocumentStore.getState().snapshot?.notes).toEqual(saved);
      const row = container.querySelector('.fc-note-row[aria-current="true"]');
      expect(row?.textContent).toBe("First note");
      await act(async () => { await vi.waitFor(() => expect(document.activeElement).toBe(row)); });
    } finally {
      await act(async () => root.unmount());
    }
  });

  it("uses Enter to finish and reopen the focused note while Escape and Left return to Tree", async () => {
    const { root, container } = await mountReferences();
    const panel = () => container.querySelector('[aria-label="Card notes"]');
    const row = () => panel()?.querySelector<HTMLElement>('[aria-current="true"]');
    const editorElement = () => row()?.querySelector<HTMLElement & { editor: Editor }>(".ProseMirror");
    try {
      await toggleNotesKey();
      await key("Enter", {}, editorElement()!);
      expect(panel()?.textContent).toContain("Write a note…");
      expect(useDocumentStore.getState().snapshot?.notes ?? []).toEqual([]);
      await key("ArrowLeft");
      expect(document.activeElement?.getAttribute("data-testid")).toBe("document-stage");

      await act(async () => { panel()?.querySelector<HTMLButtonElement>(".fc-note-placeholder")?.click(); });
      await act(async () => {
        const editor = editorElement()!.editor;
        editor.commands.insertContent("Research this");
        editor.commands.setTextSelection(editor.state.doc.content.size - 1);
      });
      const beforeBreak = editorElement()!.editor.state.doc;
      await key("Enter", { repeat: true }, editorElement()!);
      expect(useAppStore.getState().mode).toBe("editing");
      expect(editorElement()!.editor.state.doc.eq(beforeBreak)).toBe(true);
      await key("Enter", { shiftKey: true }, editorElement()!);
      expect(editorElement()!.editor.state.doc.firstChild?.lastChild?.type.name).toBe("hardBreak");
      await act(async () => { editorElement()!.editor.commands.insertContent("Check the source"); });
      const savedNote = useDocumentStore.getState().snapshot?.notes?.[0];
      expect(savedNote).toBeDefined();

      await key("Enter", {}, editorElement()!);
      expect(useAppStore.getState().mode).toBe("navigation");
      expect(editorElement()).toBeNull();
      expect(useDocumentStore.getState().snapshot?.notes).toEqual([savedNote]);
      await act(async () => { await vi.waitFor(() => expect(document.activeElement).toBe(row())); });
      await key("Enter", { repeat: true }, row()!);
      expect(useAppStore.getState().mode).toBe("navigation");
      await key("Enter", {}, row()!);
      expect(editorElement()).toBeTruthy();
      await key("Enter", {}, editorElement()!);
      await key("ArrowLeft", {}, row()!);
      expect(document.activeElement?.getAttribute("data-testid")).toBe("document-stage");
      expect(panel()).toBeTruthy();

      await toggleNotesKey();
      await toggleNotesKey();
      await toggleNotesKey();
      await key("Enter", {}, row()!);
      await key("Escape", {}, editorElement()!);
      expect(document.activeElement?.getAttribute("data-testid")).toBe("document-stage");
      expect(panel()).toBeTruthy();
      expect(useDocumentStore.getState().snapshot?.notes).toEqual([savedNote]);
    } finally {
      await act(async () => { root.unmount(); });
    }
  });

  it("opens on an empty card, follows selection, and stays open until closed", async () => {
    const { root, container } = await mountReferences();
    const panel = () => container.querySelector('[aria-label="Card notes"]');
    const child = () => container.querySelector('[data-appearance-id="owned-child"]');
    expect(panel()).toBeNull();
    expect(container.querySelector(".fc-card-note-badge")).toBeNull();
    const toggle = toggleNotesKey;
    await toggle();
    expect(panel()?.querySelector('[aria-label="New note"]')).toBeTruthy();
    expect(useAppStore.getState().mode).toBe("editing");
    expect(child()).toBeTruthy();
    await key("Escape");
    expect(panel()?.textContent).toContain("Write a note…");
    expect(container.querySelector('[data-notes-active="false"]')).toBeTruthy();
    expect(useDocumentStore.getState().snapshot?.notes ?? []).toEqual([]);
    expect(document.activeElement?.getAttribute("data-testid")).toBe("document-stage");
    await toggle();
    expect(panel()?.querySelector('[aria-label="New note"]')).toBeTruthy();
    await toggle();
    expect(panel()).toBeNull();
    expect(useAppStore.getState().mode).toBe("navigation");
    expect(useDocumentStore.getState().snapshot?.notes ?? []).toEqual([]);
    await toggle();
    const editor = (panel()?.querySelector(".ProseMirror") as HTMLElement & { editor: Editor }).editor;
    await act(async () => { editor.commands.insertContent("Owner note"); });
    await act(async () => { editor.view.focus(); dispatchNativeMenuAction("create-child"); });
    expect(panel()?.querySelector('[aria-label="New note"]')).toBeTruthy();
    await key("Escape");
    expect(child()).toBeTruthy();
    await key("ArrowDown");
    expect(useInteractionStore.getState().activeCardId).toBe("card-b");
    expect(panel()?.textContent).toContain("Write a note…");
    await key("ArrowUp");
    expect(panel()?.textContent).toContain("Owner note");
    await toggle();
    expect(panel()?.querySelector('[aria-current="true"]')?.textContent).toBe("Owner note");
    await toggle();
    expect(panel()).toBeNull();
    await toggle();
    expect(panel()?.querySelector('[aria-current="true"]')?.textContent).toBe("Owner note");
    await act(async () => {
      await vi.waitFor(() => expect(document.activeElement).toBe(panel()?.querySelector('[aria-current="true"]')));
    });
    expect(useAppStore.getState().mode).toBe("navigation");
    await toggle();
    expect(panel()).toBeNull();
    await act(async () => { container.querySelector<HTMLButtonElement>('[aria-label="Open 1 note"]')?.click(); });
    expect(panel()?.textContent).toContain("Owner note");
    await act(async () => { panel()?.querySelector<HTMLButtonElement>('[aria-label="Close Notes"]')?.click(); });
    expect(panel()).toBeNull();
    await act(async () => { root.unmount(); });
  });

  it("deletes notes with Backspace in navigation and discards a cleared note on Escape", async () => {
    const { root, container } = await mountReferences();
    const panel = () => container.querySelector('[aria-label="Card notes"]');
    const activate = toggleNotesKey;
    const insert = async (text: string) => {
      const editor = (panel()?.querySelector(".ProseMirror") as HTMLElement & { editor: Editor }).editor;
      await act(async () => { editor.commands.insertContent(text); });
      return editor;
    };
    try {
      await activate();
      await insert("First");
      await act(async () => { dispatchNativeMenuAction("note-add"); });
      await insert("Second");
      await key("Escape");
      await activate();
      expect(panel()?.querySelector('[aria-current="true"]')?.textContent).toBe("First");
      await activate();
      expect(panel()).toBeNull();
      await activate();
      expect(panel()?.querySelector('[aria-current="true"]')?.textContent).toBe("First");
      await key("Backspace");
      expect(panel()?.querySelector('[aria-current="true"]')?.textContent).toBe("Second");
      expect(useDocumentStore.getState().snapshot?.notes).toHaveLength(1);
      await key("Enter");
      const editor = (panel()?.querySelector(".ProseMirror") as HTMLElement & { editor: Editor }).editor;
      await act(async () => { editor.commands.clearContent(); });
      expect(useDocumentStore.getState().snapshot?.notes ?? []).toEqual([]);
      expect(container.querySelector(".fc-card-note-badge")).toBeNull();
      await key("Escape");
      expect(panel()?.textContent).toContain("Write a note…");
      expect(panel()?.querySelector("[data-note-card]")).toBeNull();
    } finally {
      await act(async () => { root.unmount(); });
    }
  });

  it.each([
    ["MacIntel", { metaKey: true }, { ctrlKey: true }],
    ["Win32", { ctrlKey: true }, { metaKey: true }],
    ["Linux x86_64", { ctrlKey: true }, { metaKey: true }],
  ])("uses the primary modifier to toggle Notes on %s", async (platform, primary, other) => {
    const platformMock = vi.spyOn(navigator, "platform", "get").mockReturnValue(platform);
    const { root, container } = await mountReferences();
    const panel = () => container.querySelector('[aria-label="Card notes"]');
    const press = (modifiers: KeyboardEventInit) => key("M", { code: "KeyM", shiftKey: true, ...modifiers });
    try {
      await press(other);
      expect(panel()).toBeNull();
      await press(primary);
      const draft = panel()?.querySelector('[aria-label="New note"]');
      expect(draft).toBeTruthy();
      await press(other);
      expect(panel()?.querySelector('[aria-label="New note"]')).toBe(draft);
      await press(primary);
      expect(panel()).toBeNull();
    } finally {
      platformMock.mockRestore();
      await act(async () => { root.unmount(); });
    }
  });

  it("uses the native toggle action exactly once with the draft editor focused", async () => {
    const { root, container } = await mountReferences();
    const toggle = () => act(async () => { dispatchNativeMenuAction("note-toggle"); });
    const panel = () => container.querySelector('[aria-label="Card notes"]');
    const platformMock = vi.spyOn(navigator, "platform", "get").mockReturnValue("MacIntel");
    vi.stubGlobal("isTauri", true);
    try {
      await toggle();
      const editorElement = panel()?.querySelector<HTMLElement & { editor: Editor }>(".ProseMirror");
      expect(editorElement).toBeTruthy();
      await act(async () => { editorElement!.editor.view.focus(); });
      expect(document.activeElement).toBe(editorElement);
      const chord = new KeyboardEvent("keydown", {
        key: "M", code: "KeyM", metaKey: true, shiftKey: true, bubbles: true, cancelable: true,
      });
      await act(async () => { document.activeElement?.dispatchEvent(chord); });
      expect(panel()?.querySelector(".ProseMirror")).toBe(editorElement);
      await toggle();
      expect(panel()).toBeNull();
      expect(useDocumentStore.getState().snapshot?.notes ?? []).toEqual([]);
      expect(document.activeElement?.getAttribute("data-testid")).toBe("document-stage");
    } finally {
      vi.unstubAllGlobals();
      platformMock.mockRestore();
      await act(async () => { root.unmount(); });
    }
  });

  it("keeps the close button below the desktop drag strip and closes an empty panel", async () => {
    const { root, container } = await mountReferences();
    const style = document.createElement("style");
    style.textContent = desktopStyles;
    document.head.append(style);
    try {
      const notesDragRule = Array.from(style.sheet?.cssRules ?? []).find((rule): rule is CSSStyleRule =>
        "selectorText" in rule && typeof rule.selectorText === "string" &&
        rule.selectorText.includes('.fc-desktop-shell:has(.fc-notes-workspace[data-notes-open="true"]) .fc-window-drag-region'));
      expect(notesDragRule?.style.height).toBe("var(--fc-window-title-strip-height)");

      await toggleNotesKey();
      const toolbar = container.querySelector('[aria-label="Card notes"] .fc-history-toolbar');
      const buttons = toolbar?.querySelectorAll<HTMLButtonElement>("button");
      expect(Array.from(buttons ?? [], (button) => button.getAttribute("aria-label"))).toEqual(["Close Notes"]);
      await act(async () => { buttons?.[0]?.focus(); buttons?.[0]?.click(); });
      expect(container.querySelector('[aria-label="Card notes"]')).toBeNull();
      expect(container.querySelector('.fc-notes-workspace')?.getAttribute("data-notes-open")).toBe("false");
      expect(document.activeElement?.getAttribute("data-testid")).toBe("document-stage");
    } finally {
      style.remove();
      await act(async () => { root.unmount(); });
    }
  });

  it("creates adjacent whole-card notes with Tab+Up and Tab+Down and opens the ordered list from its count badge", async () => {
    const { root, container } = await mountReferences();
    const editor = () => (container.querySelector(".fc-note-row[aria-current='true'] .ProseMirror") as HTMLElement & { editor: Editor }).editor;
    const releaseTab = () => act(async () => {
      window.dispatchEvent(new KeyboardEvent("keyup", { key: "Tab", bubbles: true }));
    });
    await act(async () => { dispatchNativeMenuAction("note-add"); });
    await act(async () => { editor().commands.insertContent("Middle"); });
    await key("Tab");
    await key("ArrowUp");
    await releaseTab();
    await act(async () => { editor().commands.insertContent("First"); });
    await key("Escape");
    const middle = container.querySelector<HTMLElement>('.fc-note-row[aria-label="Middle"]');
    await act(async () => { middle?.focus(); });
    await key("Tab");
    await key("ArrowDown");
    await releaseTab();
    await act(async () => { editor().commands.insertContent("Last"); });
    const saved = useDocumentStore.getState().snapshot!;
    expect(saved.notes?.map(({ ownerId, anchor }) => [ownerId, anchor])).toEqual([
      ["card-a", null], ["card-a", null], ["card-a", null],
    ]);
    expect(saved.notes?.map(({ contentJson }) => JSON.parse(contentJson).content[0].content[0].text)).toEqual([
      "First", "Middle", "Last",
    ]);
    await key("Escape");
    const badge = container.querySelector<HTMLButtonElement>('.fc-card-note-badge[aria-expanded="true"]');
    expect(badge?.textContent).toBe("3");
    const panel = container.querySelector('[aria-label="Card notes"]');
    expect(panel?.querySelector("h2")?.textContent).toBe("Notes");
    expect(Array.from(panel?.querySelectorAll(".fc-history-row") ?? [], (row) => row.textContent))
      .toEqual(["First", "Middle", "Last"]);
    await act(async () => { root.unmount(); });
  });

  it("keeps passage anchors when converting between panel notes and child cards", async () => {
    const { root, container } = await mountReferences();
    await key("Enter");
    const owner = (container.querySelector(".ProseMirror") as HTMLElement & { editor: Editor }).editor;
    await act(async () => { owner.commands.setTextSelection({ from: 1, to: 4 }); });
    await act(async () => { dispatchNativeMenuAction("note-add"); });
    expect(container.querySelector(".fc-note-row")).toBeTruthy();
    const noteEditor = (container.querySelector(".fc-note-row[aria-current='true'] .ProseMirror") as HTMLElement & { editor: Editor }).editor;
    await act(async () => { noteEditor.commands.insertContent("Check the source."); });
    const [note] = useDocumentStore.getState().snapshot?.notes ?? [];
    expect(note).toMatchObject({ ownerId: "card-a", anchor: { from: 1, to: 4 } });
    expect(container.querySelector('[data-appearance-id="owned-child"]')).toBeTruthy();
    expect(container.querySelector(".fc-note-anchor")?.textContent).toBe("See");
    await act(async () => { dispatchNativeMenuAction("note-convert"); });
    const promotedId = useInteractionStore.getState().activeCardId!;
    const promoted = useDocumentStore.getState().snapshot!;
    expect(promoted.cards.find((card) => card.id === promotedId)?.parentId).toBe("card-a");
    expect(cardContent(promoted, promotedId)).toContain("Check the source.");
    expect(cardContent(promoted, "card-a")).toContain(promotedId);
    await act(async () => { useDocumentStore.getState().undoNavigation(); });
    expect(container.querySelector(".fc-note-row[aria-current=true]")?.textContent).toContain("Check the source.");
    expect(useDocumentStore.getState().snapshot?.notes?.[0].anchor).toEqual({ from: 1, to: 4 });
    await act(async () => { useDocumentStore.getState().redoNavigation(); });
    expect(useInteractionStore.getState().activeCardId).toBe(promotedId);
    await act(async () => { dispatchNativeMenuAction("note-convert"); });
    expect(useDocumentStore.getState().snapshot?.notes?.[0].anchor).toEqual({ from: 1, to: 4 });
    expect(container.querySelector(".fc-note-row[aria-current=true]")?.textContent).toContain("Check the source.");
    await act(async () => { root.unmount(); });
  });
});
