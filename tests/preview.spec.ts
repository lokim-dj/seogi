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

// A meeting is renamed after the fact (issue #238): its title on the minutes
// turns into a box; Escape and an empty box keep the old name, Enter or a
// click elsewhere saves the new one. The meeting's line has it in its menu.
test("the title on the minutes renames the meeting in place", async ({
  page,
}) => {
  await page.goto(`/src/seogi/preview/index.html?screen=minutes`, {
    waitUntil: "networkidle",
  });
  const calls = () =>
    page.evaluate(() =>
      (
        window as unknown as {
          __seogiCalls: { command: string; args: { title?: string } }[];
        }
      ).__seogiCalls.filter((call) => call.command === "seogi_rename_meeting"),
    );
  const heading = page.locator("article h1");
  const old = (await heading.textContent()) ?? "";
  const box = page.getByRole("textbox", { name: "회의 이름" });

  // Escape leaves it as it was.
  await heading.getByRole("button").click();
  await expect(box).toBeFocused();
  await box.fill("아무 이름");
  await box.press("Escape");
  await expect(box).toHaveCount(0);
  await expect(heading).toHaveText(old);

  // Emptied, the old name comes back and nothing is saved.
  await heading.getByRole("button").click();
  await box.fill("   ");
  await box.press("Enter");
  await expect(heading).toHaveText(old);
  expect(await calls()).toEqual([]);

  // Enter saves.
  await heading.getByRole("button").click();
  await box.fill("  현장 견적 회의 ");
  await box.press("Enter");
  await expect(heading).toHaveText("현장 견적 회의");

  // A click elsewhere saves too.
  await heading.getByRole("button").click();
  await box.fill("현장 견적 2차");
  await page.locator(".a-meta").click();
  await expect(heading).toHaveText("현장 견적 2차");
  expect((await calls()).map((call) => call.args.title)).toEqual([
    "현장 견적 회의",
    "현장 견적 2차",
  ]);
});

test("a meeting's line renames it from its menu", async ({ page }) => {
  await page.goto(`/src/seogi/preview/index.html?screen=home`, {
    waitUntil: "networkidle",
  });
  const line = page.locator(".a-line").first();
  await line.hover();
  await line.locator(".a-more").click();
  await page.getByRole("menuitem", { name: "이름 바꾸기" }).click();
  const box = page.getByRole("textbox", { name: "회의 이름" });
  await expect(box).toBeFocused();
  await box.fill("현장 견적 회의");
  await box.press("Enter");
  await expect(box).toHaveCount(0);
  await expect(page.locator(".a-line").first()).toContainText("현장 견적 회의");
});

test("⌘F on the minutes finds in that meeting, the transcript too", async ({
  page,
}) => {
  await page.goto("/src/seogi/preview/index.html?screen=minutes", {
    waitUntil: "networkidle",
  });
  await page.keyboard.press("ControlOrMeta+f");
  const field = page.getByRole("searchbox", { name: "이 회의에서 찾기" });
  await expect(field).toBeFocused();
  // Still the meeting, not the home's search of every meeting.
  await expect(
    page.getByRole("heading", { name: "이서진 1차 상담" }),
  ).toBeVisible();

  await field.fill("천장고");
  const count = page.locator("span[aria-live=polite]").first();
  await expect(count).toHaveText("1/5");
  await field.press("Shift+Enter");
  await expect(count).toHaveText("5/5");
  // The last place is in the transcript: its fold opens to show it.
  await expect(page.locator("#transcript-fold")).toHaveJSProperty("open", true);
  await field.press("Enter");
  await expect(count).toHaveText("1/5");

  await field.fill("어디에도없는말");
  await expect(count).toHaveText("0");

  await field.press("Escape");
  await expect(field).toBeHidden();
  expect(
    await page.evaluate(() => CSS.highlights?.has("seogi-find") ?? false),
  ).toBe(false);
});

test("⌘F leaves a dialog on the minutes alone", async ({ page }) => {
  await page.goto("/src/seogi/preview/index.html?screen=minutes", {
    waitUntil: "networkidle",
  });
  await page.getByRole("button", { name: "더 보기" }).click();
  await page.getByRole("menuitem", { name: /휴지통/ }).click();
  await expect(
    page.getByRole("dialog").or(page.getByRole("alertdialog")),
  ).toBeVisible();
  await page.keyboard.press("ControlOrMeta+f");
  await expect(
    page.getByRole("searchbox", { name: "이 회의에서 찾기" }),
  ).toHaveCount(0);
});
