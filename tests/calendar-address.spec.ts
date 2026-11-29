import { test, expect } from "@playwright/test";

// The calendar's address way in Settings › 보관과 일정 (#147). On Windows it
// is the only way, so it sits right under the calendar row; on the Mac the
// Calendar app comes first and the address way waits under "더 보기", which
// the calendar row says.

const field = "구글 캘린더 비공개 주소";

async function openKeep(page: import("@playwright/test").Page, os: string) {
  await page.goto(`/src/seogi/preview/index.html?screen=settings${os}`, {
    waitUntil: "networkidle",
  });
  await page.getByRole("tab", { name: "보관과 일정" }).first().click();
  await expect(
    page.getByRole("heading", { name: "보관과 일정" }),
  ).toBeVisible();
}

test("Windows shows the address field without opening 더 보기", async ({
  page,
}) => {
  await openKeep(page, "&os=windows");
  await expect(page.getByLabel(field)).toBeVisible();
  await expect(page.getByText("구글 캘린더 주소로 연결").first()).toBeVisible();
  // The address row comes right after the calendar row, not anywhere else.
  const calendarRow = page.locator(".srow", {
    has: page.locator(".l", { hasText: /^캘린더$/ }),
  });
  await expect(calendarRow).toHaveCount(1);
  const next = calendarRow.locator("xpath=following-sibling::*[1]");
  await expect(next.locator(".l")).toHaveText("구글 캘린더 주소로 연결");
  await expect(next.getByLabel(field)).toBeVisible();
  await expect(page.getByText("다른 방법")).toHaveCount(0);
  await expect(page.getByText("iCal 주소")).toHaveCount(0);
});

test("the Mac points from the calendar row to 더 보기", async ({ page }) => {
  await openKeep(page, "");
  await expect(page.getByLabel(field)).toBeHidden();
  await expect(page.getByText(/주소로 연결.*더 보기/)).toBeVisible();
  await page.getByText("더 보기").last().click();
  await expect(page.getByLabel(field)).toBeVisible();
  await expect(
    page.getByText("다른 방법: 구글 캘린더 주소로 연결"),
  ).toBeVisible();
});
