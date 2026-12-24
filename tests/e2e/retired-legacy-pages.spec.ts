import { expect, test, type Page } from "@playwright/test";

// #161: the legacy Add sources (#add) and Downloaded files (#files) pages were consolidated into
// the canonical Sources and Videos pages. Old links redirect there; file visibility moved onto
// the Videos catalog.

const corpus = {
  id: "c-main",
  slug: "c-main",
  name: "Main",
  isDefault: true,
  description: null,
  videoCount: 2,
  sourceCount: 0,
  createdAt: "2026-01-01T00:00:00Z",
  updatedAt: "2026-01-01T00:00:00Z",
};

function video(id: string, localVideoPath: string | null, transcriptFiles: number) {
  return {
    id,
    youtubeId: id,
    sourceUrl: `https://www.youtube.com/watch?v=${id}`,
    title: `Video ${id}`,
    channel: null,
    channelId: null,
    channelUrl: null,
    thumbnailUrl: null,
    durationSeconds: 60,
    uploadDate: null,
    transcriptStreams: 1,
    transcriptSegments: 4,
    transcriptSourceKinds: ["caption_manual"],
    localVideoPath,
    transcriptFiles,
    processingRevision: null,
    lastRetrievedAt: null,
    updatedAt: "2026-01-01T00:00:00Z",
    labels: [],
    sources: [],
    addedDirectly: true,
    youtubeCategories: [],
    youtubeTags: [],
  };
}

const videos = [video("downloaded", "/media/downloaded.mp4", 1), video("captions-only", null, 2)];

async function mockApi(page: Page) {
  await page.route("**/api/**", (route) => {
    const path = new URL(route.request().url()).pathname;
    const json = (
      {
        "/api/corpora": [corpus],
        "/api/corpora/c-main/sources": [],
        "/api/corpora/c-main/channels": { channels: [], videosWithoutChannel: 0 },
        "/api/corpora/c-main/labels": [],
        "/api/corpora/c-main/videos": videos,
        "/api/corpora/c-main/transcript-quality": [],
      } as Record<string, unknown>
    )[path];
    if (json !== undefined) return route.fulfill({ json });
    return route.fulfill({
      status: 404,
      json: { error: { message: `not mocked: ${path}` } },
    });
  });
}

test.beforeEach(async ({ page }) => {
  await mockApi(page);
});

test("an old #add link opens the Sources page instead of the analyzer", async ({ page }) => {
  await page.goto("/#add");

  await expect(page).toHaveURL(/\/sources(\?|$)/);
  await expect(page.getByRole("heading", { name: "Tracked sources", exact: true })).toBeVisible();
  await expect(page.getByRole("form", { name: "Add source" })).toBeVisible();
  await expect(page.getByRole("heading", { name: /Analyze a YouTube video/ })).toHaveCount(0);
});

test("an old #files link opens Videos with each video's local files", async ({ page }) => {
  await page.goto("/#files");

  await expect(page).toHaveURL(/\/videos(\?|$)/);
  const downloaded = page.getByLabel("Local files of Video downloaded");
  await expect(downloaded.getByText("media file", { exact: true })).toBeVisible();
  await expect(downloaded.getByText("1 transcript file")).toBeVisible();
  await expect(downloaded.getByText("/media/downloaded.mp4")).toBeVisible();
  await expect(downloaded.getByRole("button", { name: "Copy path" })).toBeVisible();

  const captionsOnly = page.getByLabel("Local files of Video captions-only");
  await expect(captionsOnly.getByText("no media file")).toBeVisible();
  await expect(captionsOnly.getByText("2 transcript files")).toBeVisible();
  await expect(captionsOnly.getByRole("button", { name: "Copy path" })).toHaveCount(0);
});

test("changing the hash to a retired page in a running app redirects too", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: /Analyze a YouTube video/ })).toBeVisible();

  await page.evaluate(() => {
    window.location.hash = "#add";
  });

  await expect(page).toHaveURL(/\/sources(\?|$)/);
  await expect(page.getByRole("heading", { name: "Tracked sources", exact: true })).toBeVisible();
});

test("the advanced local UI navigates to the canonical pages, not the retired ones", async ({
  page,
}) => {
  await page.goto("/#legacy");
  await expect(page.getByRole("heading", { name: "Transcript search" })).toBeVisible();

  await page.getByRole("button", { name: "Corpus" }).click();
  await expect(page.getByRole("link", { name: "Sources", exact: true })).toBeVisible();
  await expect(page.getByText("Add sources")).toHaveCount(0);
  await expect(page.getByText("Downloaded files")).toHaveCount(0);
  await expect(page.locator('a[href="#add"], a[href="#files"]')).toHaveCount(0);

  await page.getByRole("link", { name: "Videos", exact: true }).click();
  await expect(page).toHaveURL(/\/videos(\?|$)/);
  await expect(page.getByLabel("Local files of Video downloaded")).toBeVisible();
});
