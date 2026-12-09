import { invoke, isTauri } from "@tauri-apps/api/core";

export function webLinkHref(value: unknown): string | null {
  if (typeof value !== "string" || !/^https?:\/\/[^\s]+$/i.test(value)) return null;
  try {
    return new URL(value).href;
  } catch {
    return null;
  }
}

export function openWebLink(href: string) {
  if (isTauri()) {
    void invoke("open_web_link", { url: href }).catch((error) =>
      console.error("Could not open web link", error));
  } else {
    window.open(href, "_blank", "noopener,noreferrer");
  }
}
