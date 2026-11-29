import { test, expect } from "@playwright/test";

// Every Seogi screen opens in the browser preview (src/seogi/preview), on
// made-up data and without the backend, showing something and with no error
// in the console. Run with `bun run test:playwright`; it starts the dev
// server itself, but outside CI it reuses one already on port 1420, so stop
// another checkout's `bun run dev` first or the test checks that code.

// "waiting" is left out: the preview has no meeting behind the one being
// worked on, so that screen logs "no such meeting in the preview".
const screens = [
  "home",
  "home-going",
  "home-going-long",
  "home-many",
  "minutes",
  "minutes-edited",
  "minutes-editing",
  "minutes-fixed",
  "minutes-failed",
  "minutes-unwritten",
  "recording",
  "onboarding",
  "onboarding&step=2",
  "onboarding&step=3",
  "onboarding&step=3&os=windows",
  "settings",
  "settings-dictation",
  "settings-vocabulary",
  "banner-starting",
  "banner-ready",
  "card",
  "card-empty",
  "indicator-listening",
  "indicator-tidying",
  "indicator-note",
  "indicator-nowhere",
];

for (const screen of screens) {
  test(`${screen} opens without errors`, async ({ page }) => {
    const problems: string[] = [];
    page.on("pageerror", (error) => problems.push(String(error)));
    page.on("console", (message) => {
      // A missing file is told by its address below, not by this line.
      if (
        message.type() === "error" &&
        !message.text().startsWith("Failed to load resource")
      )
        problems.push(message.text());
    });
    page.on("response", (response) => {
      // The preview page has no icon; the browser asks for one anyway.
      const url = new URL(response.url());
      if (response.status() >= 400 && url.pathname !== "/favicon.ico")
        problems.push(`${response.status()} ${url.pathname}`);
    });
    await page.goto(`/src/seogi/preview/index.html?screen=${screen}`, {
      waitUntil: "networkidle",
    });
    await expect(page.locator("#root")).not.toBeEmpty();
    await expect(page.locator("#root")).not.toHaveText("");
    expect(problems).toEqual([]);
  });
}

// A recording that could not be transcribed, or whose minutes could not be
// written, says so and offers the way to try again right there and in the
// ··· menu (issue #139), not only under 자세히 › 이번 회의 정보.
test("a failed recording offers to transcribe it again", async ({ page }) => {
  await page.goto(`/src/seogi/preview/index.html?screen=minutes-failed`, {
    waitUntil: "networkidle",
  });
  const sheet = page.locator("article");
  await expect(sheet.getByText("받아쓰지 못했습니다.")).toBeVisible();
  await expect(sheet.getByText("회의록이 아직 없습니다.")).toHaveCount(0);
  await page.getByRole("button", { name: "더 보기" }).first().click();
  await expect(
    page.getByRole("menuitem", { name: "다시 받아쓰기" }),
  ).toBeVisible();
  await page.getByRole("button", { name: "더 보기" }).first().click();
  await sheet.getByRole("button", { name: "다시 받아쓰기" }).click();
  await expect(sheet.getByText("다시 하도록 줄을 세웠습니다.")).toBeVisible();
  await expect(
    page.evaluate(() =>
      (
        window as unknown as { __seogiCalls: { command: string }[] }
      ).__seogiCalls.map((call) => call.command),
    ),
  ).resolves.toContain("seogi_retranscribe");
});

test("a transcript without minutes offers to write them again", async ({
  page,
}) => {
  await page.goto(`/src/seogi/preview/index.html?screen=minutes-unwritten`, {
    waitUntil: "networkidle",
  });
  const sheet = page.locator("article");
  await expect(sheet.getByText("회의록을 쓰지 못했습니다.")).toBeVisible();
  await sheet.getByRole("button", { name: "받아쓴 글 보기" }).click();
  await expect(page.locator("#transcript-fold")).toHaveAttribute("open", "");
  await sheet.getByRole("button", { name: "회의록 다시 쓰기" }).click();
  await expect(
    page.evaluate(() =>
      (
        window as unknown as { __seogiCalls: { command: string }[] }
      ).__seogiCalls.map((call) => call.command),
    ),
  ).resolves.toContain("seogi_retry");
  // Writes the minutes again, not only puts the meeting back in the queue.
  await expect(
    page.evaluate(
      () =>
        (
          window as unknown as {
            __seogiCalls: { command: string; args: unknown }[];
          }
        ).__seogiCalls.find((call) => call.command === "seogi_retry")?.args,
    ),
  ).resolves.toMatchObject({ rewrite: true });
});
