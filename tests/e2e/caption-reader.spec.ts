import { readFileSync } from "node:fs";

import { expect, test, type Page } from "@playwright/test";

// The page a visitor gets on GitHub Pages: YouTube refuses the browser, and the helper on the
// visitor's computer either answers or does not. Both are mocked; nothing leaves the machine.

const HELPER = "http://127.0.0.1:1420";
const VIDEO = "https://www.youtube.com/watch?v=jNQXAC9IVRw";

/** Automatic captions as yt-dlp saves them: each cue repeats the line before it. */
const SCROLLING_VTT = `WEBVTT
Kind: captions
Language: en

00:00:00.000 --> 00:00:02.480 align:start position:0%

the<00:00:00.469><c> elephants</c><00:00:01.469><c> are</c>

00:00:02.480 --> 00:00:02.490 align:start position:0%
the elephants are


00:00:02.490 --> 00:00:05.240 align:start position:0%
the elephants are
cool<00:00:02.580><c> and</c><00:00:03.000><c> elephants</c><00:00:03.629><c> walk</c>

00:00:05.240 --> 00:00:05.250 align:start position:0%
cool and elephants walk

`;

type Helper = {
  running: boolean;
  /** Status and body for a caption request, by the first language asked for. */
  captions?: (language: string) => { status: number; body: unknown } | "hang";
};

async function open(page: Page, path = "/?mode=browser", helper: Helper = { running: false }) {
  await page.route(/^https:\/\/[^/]*(youtube|googleapis|youtube-nocookie|ytimg)\.com\//, (route) =>
    route.abort(),
  );
  await page.route(`${HELPER}/**`, async (route) => {
    if (!helper.running) return route.abort("connectionrefused");
    const headers = {
      "access-control-allow-origin": "*",
      "access-control-allow-headers": "content-type",
    };
    if (route.request().method() === "OPTIONS") return route.fulfill({ status: 204, headers });
    if (route.request().url().endsWith("/api/database-status")) {
      return route.fulfill({ headers, json: { configured: false, databaseUrl: null } });
    }
    const { preferredLanguages } = route.request().postDataJSON() as {
      preferredLanguages: string[];
    };
    const answer = helper.captions?.(preferredLanguages[0]!) ?? "hang";
    if (answer === "hang") return;
    return route.fulfill({ status: answer.status, headers, json: answer.body });
  });
  // Chromium asks the visitor before a page may contact this computer; here they allowed it.
  if (helper.running) await page.context().grantPermissions(["local-network-access"]);
  await page.goto(path);
}

function captions(preferred: string) {
  const language = preferred.split("-")[0]!;
  return {
    status: 200,
    body: {
      videoId: "jNQXAC9IVRw",
      transcriptText: SCROLLING_VTT,
      track: { languageCode: language, name: `${language} captions`, sourceKind: "caption_auto" },
      player: { playabilityStatus: "OK", title: "Me at the zoo", author: "jawed" },
    },
  };
}

function refusal(message: string) {
  return { status: 502, body: { error: { message } } };
}

async function expectNoSidewaysScroll(page: Page) {
  const [content, window] = await page.evaluate(() => [
    document.documentElement.scrollWidth,
    innerWidth,
  ]);
  expect(content).toBeLessThanOrEqual(window!);
}

test("the example shows topics, search and downloads without any helper", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "See an example result" }).click();
  await expect(page.getByRole("heading", { name: "Why bread rises" })).toBeFocused();
  await expect(page).toHaveURL(/example=1/);

  await page.getByRole("button", { name: /^gluten \d+×, first at 0:28/ }).click();
  await expect(page.getByLabel("Search the transcript")).toHaveValue("gluten");
  const count = page.getByText(/^1 of \d+$/);
  await expect(count).toBeVisible();
  await page.getByRole("button", { name: "Next match" }).click();
  await expect(page.getByText(/^2 of \d+$/)).toBeVisible();

  // A phrase that runs over a line break is still one match.
  await page.getByLabel("Search the transcript").fill("lump of dough turns into");
  await expect(page.getByText("1 of 1")).toBeVisible();
  await expect(page.locator(".transcript-lines mark")).toHaveCount(2);
  await page.getByLabel("Search the transcript").fill("xylophone");
  await expect(page.getByText("Not found")).toBeVisible();

  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download srt" }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe("why-bread-rises.srt");
  expect(readFileSync(await file.path(), "utf8")).toMatch(
    /^1\n00:00:00,000 --> 00:00:05,000\nBread needs four ingredients/,
  );
  await expectNoSidewaysScroll(page);
});

test("without the helper the page says why and how to start it", async ({ page }) => {
  await open(page);
  await expect(page.getByText("YouTube refuses nearly every web page")).toBeVisible();
  await page.getByLabel("Video link").fill("youtu.be/jNQXAC9IVRw?si=abc");
  await page.getByRole("button", { name: "Get captions" }).click();

  const alert = page.getByRole("alert");
  await expect(alert).toContainText("The helper is not running");
  await expect(alert.locator("> p")).not.toContainText(/CORS|loopback|bridge/);
  await page.getByRole("button", { name: "Show the three steps" }).click();
  await expect(page.getByText("cargo run --release -- --no-open")).toBeVisible();
  await expectNoSidewaysScroll(page);
});

test("a link that is not a video is explained next to the field", async ({ page }) => {
  await open(page);
  const field = page.getByLabel("Video link");
  for (const [link, problem] of [
    ["", "Paste the link of a YouTube video first."],
    ["https://www.youtube.com/playlist?list=PL1", "playlist"],
    ["https://www.youtube.com/@blender", "channel"],
    ["https://vimeo.com/1", "vimeo.com"],
    ["hello there", "not a video link"],
  ] as const) {
    await field.fill(link);
    await page.getByRole("button", { name: "Get captions" }).click();
    await expect(page.locator("#youtube-url-problem")).toContainText(problem);
    await expect(field).toBeFocused();
  }
});

test("a shared link restores the video through the helper", async ({ page }) => {
  await open(page, `/?mode=browser&url=${encodeURIComponent(VIDEO)}`, {
    running: true,
    captions,
  });
  await expect(page.getByRole("heading", { name: "Me at the zoo" })).toBeVisible();
  await expect(page.getByText("The helper is running on this computer.")).toBeVisible();
  await expect(page.getByText(/jawed · English · automatic captions/)).toBeVisible();

  // The repeated lines of scrolling captions are listed once.
  const lines = page.locator(".transcript-lines .transcript-segment");
  await expect(lines).toHaveCount(2);
  await expect(lines.nth(1).getByRole("link")).toHaveAttribute("href", `${VIDEO}&t=2s`);

  await page.getByLabel("Caption language").selectOption("de");
  await expect(page.getByText(/jawed · German · automatic captions/)).toBeVisible();
  await expect(page).toHaveURL(/lang=de/);
});

test("a shared link waits for the visitor when the browser would ask for permission", async ({
  page,
}) => {
  const asked: string[] = [];
  page.on("request", (request) => {
    if (request.url().startsWith(HELPER)) asked.push(request.url());
  });
  await open(page, `/?mode=browser&url=${encodeURIComponent(VIDEO)}`);
  await expect(page.getByText("This link names a video.")).toBeVisible();
  await expect(page.getByLabel("Video link")).toHaveValue(VIDEO);
  expect(asked).toEqual([]);
});

test("reading can be canceled, and failures name the reason", async ({ page }) => {
  let answer: Exclude<Helper["captions"], undefined> = () => "hang";
  await open(page, "/?mode=browser", { running: true, captions: (language) => answer(language) });
  await page.getByLabel("Video link").fill("jNQXAC9IVRw");
  await page.getByRole("button", { name: "Get captions" }).click();
  await expect(page.getByText("The helper is reading the captions.")).toBeVisible();
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByText("Canceled.")).toBeVisible();

  answer = () => refusal("ERROR: [youtube] jNQXAC9IVRw: Private video. Sign in if you've been");
  await page.getByRole("button", { name: "Get captions" }).click();
  await expect(page.getByRole("heading", { name: "This video is private" })).toBeVisible();

  answer = captions;
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(page.getByRole("heading", { name: "Me at the zoo" })).toBeVisible();
});

test("captions still arrive when the page's own parser cannot be loaded", async ({ page }) => {
  await page.route("**/*.wasm*", (route) => route.abort());
  await open(page, "/?mode=browser", { running: true, captions });
  await page.getByLabel("Video link").fill(VIDEO);
  await page.getByRole("button", { name: "Get captions" }).click();
  await expect(page.getByRole("heading", { name: "Me at the zoo" })).toBeVisible();
});
