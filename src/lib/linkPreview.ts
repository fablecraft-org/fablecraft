import { invoke, isTauri } from "@tauri-apps/api/core";
import { webLinkHref } from "./webLinks";

interface Preview {
  title: string;
  description: string;
  image?: string;
}

const previews = new Map<string, Promise<Preview>>();
const cacheKey = "fablecraft.linkPreviews";

export function pageMetadata(html: string, base: string) {
  // Template contents stay inert, including scripts, images and frames.
  const template = document.createElement("template");
  template.innerHTML = html;
  const fields = new Map<string, string>();
  for (const meta of template.content.querySelectorAll("meta")) {
    const name = (meta.getAttribute("property") || meta.getAttribute("name"))?.toLowerCase();
    const value = meta.getAttribute("content")?.trim();
    if (name && value && !fields.has(name)) fields.set(name, value);
  }
  const title = fields.get("og:title") || fields.get("twitter:title") ||
    template.content.querySelector("title")?.textContent?.trim() || new URL(base).hostname;
  const description = fields.get("og:description") || fields.get("description") || fields.get("twitter:description") || "";
  const image = fields.get("og:image") || fields.get("twitter:image");
  return {
    title: title.slice(0, 180),
    description: description.slice(0, 350),
    image: image && URL.canParse(image, base) ? webLinkHref(new URL(image, base).href) : null,
  };
}

async function fetchPreview(url: string): Promise<Preview> {
  const [base, html] = await invoke<[string, string]>("fetch_preview_resource", { url, image: false });
  const { title, description, image } = pageMetadata(html, base);
  if (image) {
    try {
      const [, data] = await invoke<[string, string]>("fetch_preview_resource", { url: image, image: true });
      const source = new Image();
      source.src = data;
      await source.decode();
      const canvas = document.createElement("canvas");
      canvas.width = 256;
      canvas.height = 192;
      const scale = Math.max(canvas.width / source.width, canvas.height / source.height);
      const w = source.width * scale, h = source.height * scale;
      canvas.getContext("2d")!.drawImage(source, (canvas.width - w) / 2, (canvas.height - h) / 2, w, h);
      return { title, description, image: canvas.toDataURL("image/jpeg", 0.78) };
    } catch {
      // Keep the page text when a thumbnail is missing or too large.
    }
  }
  return { title, description };
}

function cachedPreviews(): [string, Preview][] {
  try {
    const entries = JSON.parse(localStorage.getItem(cacheKey) ?? "[]");
    return Array.isArray(entries) ? entries : [];
  } catch {
    return [];
  }
}

// Only Enter initiates a request. Reading an existing document uses local data.
export function requestPreview(url: string) {
  const id = crypto.randomUUID();
  if (isTauri()) {
    const pending = fetchPreview(url).then((preview) => {
      try {
        localStorage.setItem(cacheKey, JSON.stringify([[id, preview], ...cachedPreviews().slice(0, 59)]));
      } catch {
        // The live panel still works if storage is full.
      }
      return preview;
    });
    previews.set(id, pending);
    void pending.catch(() => previews.delete(id));
    if (previews.size > 60) previews.delete(previews.keys().next().value!);
  }
  return id;
}

export function showPreview(anchor: HTMLElement, id: string) {
  const pending = previews.get(id) ?? Promise.resolve(cachedPreviews().find(([key]) => key === id)?.[1]);
  void pending.then((preview) => {
    if (!preview || anchor.dataset.preview !== id) return;
    anchor.dataset.title = preview.title;
    if (preview.description) anchor.dataset.description = preview.description;
    if (preview.image?.startsWith("data:image/jpeg;base64,")) {
      anchor.dataset.image = "true";
      anchor.style.setProperty("--fc-preview-image", `url("${preview.image}")`);
    }
  }).catch(() => { /* The URL remains clickable offline. */ });
}
