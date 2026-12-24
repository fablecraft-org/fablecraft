import { describe, expect, it, vi } from "vitest";
import { pageMetadata, requestPreview, showPreview } from "../src/lib/linkPreview";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke, isTauri: () => true }));

describe("web previews", () => {
  it("uses page metadata and resolves the thumbnail against the redirected URL", () => {
    expect(pageMetadata(`<title>Page</title>
      <meta name="description" content="Intro &amp; overview">
      <meta property="og:title" content="Story">
      <meta property="og:image" content="../cover.jpg">`, "https://example.org/a/b")).toEqual({
        title: "Story", description: "Intro & overview", image: "https://example.org/cover.jpg",
      });
    expect(pageMetadata('<meta property="og:image" content="file:///secret">', "https://example.org").image).toBeNull();
  });

  it("keeps the title and description when the image fails and uses local data on redisplay", async () => {
    const url = "https://example.org/article";
    invoke.mockResolvedValueOnce([url, '<title>Article</title><meta name="description" content="About"><meta property="og:image" content="/image.jpg">'])
      .mockRejectedValueOnce(new Error("offline"));
    const id = requestPreview(url);
    const link = document.createElement("a");
    link.dataset.preview = id;
    showPreview(link, id);
    await vi.waitFor(() => expect(link.dataset.title).toBe("Article"));
    expect(link.dataset.description).toBe("About");
    expect(invoke).toHaveBeenLastCalledWith("fetch_preview_resource", { url: "https://example.org/image.jpg", image: true });
    showPreview(link, id);
    expect(invoke).toHaveBeenCalledTimes(2);
  });
});
