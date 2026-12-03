export const cardNoteCommands = [
  { id: "note-add", label: "Add Note" },
  { id: "note-toggle", label: "Toggle Notes Panel" },
  { id: "note-open", label: "Open Note" },
  { id: "note-edit", label: "Edit Note" },
  { id: "note-delete", label: "Delete Note" },
  { id: "note-up", label: "Move Note Up" },
  { id: "note-down", label: "Move Note Down" },
  { id: "note-convert", label: "Convert Note / Child Card" },
] as const;

export type CardNoteCommand = (typeof cardNoteCommands)[number]["id"];

export function isNotesToggleShortcut(event: KeyboardEvent, apple: boolean) {
  const primary = apple ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  return primary && event.shiftKey && !event.altKey &&
    (event.code === "KeyM" || event.key.toLowerCase() === "m");
}
