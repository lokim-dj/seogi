// Walks Seogi's main flows in the browser preview (src/seogi/preview) and
// checks that each press asks the backend for the right thing. No app, no
// window, no sound:
//
//   bun run dev            # in another terminal
//   node scripts/seogi-flows.mjs

import { chromium } from "@playwright/test";

const base = "http://localhost:1420/src/seogi/preview/index.html?screen=";
const browser = await chromium
  .launch()
  .catch(() => chromium.launch({ channel: "chrome" }));
let failed = 0;

async function flow(name, screen, steps) {
  const page = await browser.newPage({
    viewport: { width: 1280, height: 800 },
    locale: "ko-KR",
  });
  const errors = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  await page.goto(base + screen, { waitUntil: "networkidle" });
  await page.waitForTimeout(500);
  const calls = () => page.evaluate(() => window.__seogiCalls);
  const called = async (command, test = () => true) =>
    (await calls()).some((call) => call.command === command && test(call.args));
  try {
    await steps(page, called);
    if (errors.length) throw new Error(`page errors: ${errors.join(" | ")}`);
    console.log(`PASS  ${name}`);
  } catch (error) {
    failed += 1;
    console.log(`FAIL  ${name}: ${error.message.split("\n")[0]}`);
  }
  await page.close();
}

/** Opens a folded part of the minutes by its title. */
const unfold = async (page, title) => {
  await page.locator("summary", { hasText: title }).first().click();
  await page.waitForTimeout(200);
};

/** Opens a group of the settings from the side list. */
const part = async (page, name) => {
  await page.getByRole("tab", { name, exact: true }).click();
  await page.waitForTimeout(200);
};

const expect = (ok, what) => {
  if (!ok) throw new Error(what);
};

/** Walks the first run forward to step 3 (있으면 좋은 것). */
const toNiceToHave = async (page) => {
  for (let i = 0; i < 2; i += 1) {
    await page.getByRole("button", { name: "다음", exact: true }).click();
    await page.waitForTimeout(150);
  }
  await page
    .getByRole("heading", { name: "있으면 더 편한 것들" })
    .waitFor({ timeout: 3000 });
};

await flow(
  "first run: start saves the choice and watches the folder",
  "onboarding",
  async (page, called) => {
    expect(
      (await page.getByRole("button", { name: "서기 시작하기" }).count()) === 0,
      "the first step can already start",
    );
    await toNiceToHave(page);
    await page.getByRole("button", { name: "서기 시작하기" }).click();
    await page
      .getByRole("region", { name: "회의함" })
      .waitFor({ timeout: 5000 });
    expect(
      await called(
        "seogi_set_config",
        (a) => a.after.set_up === true && a.after.summary.kind === "claude_cli",
      ),
      "the settings were not saved as set up with the chosen summary model",
    );
    expect(
      await called("seogi_watch_folder", (a) =>
        String(a.path).endsWith("녹음함"),
      ),
      "the recordings folder was not watched",
    );
  },
);

await flow(
  "first run: making the folder in the chosen Drive",
  "onboarding",
  async (page, called) => {
    await toNiceToHave(page);
    await page
      .getByRole("button", { name: "이 드라이브에 녹음함 만들기" })
      .click();
    await page.getByText("폴더를 만들었어요").waitFor({ timeout: 5000 });
    expect(
      await called("seogi_watch_folder", (a) =>
        String(a.path).includes("me@example.com"),
      ),
      "the folder was not made in the first account's Drive",
    );
  },
);

await flow(
  "home: a meeting goes to the trash from its line, and comes back",
  "home",
  async (page, called) => {
    const box = page.getByRole("region", { name: "회의함" });
    const rows = box.locator(".a-row");
    const before = await rows.count();
    await rows.first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "휴지통으로 옮기기" }).click();
    const ask = page.getByRole("alertdialog", {
      name: "이 회의를 휴지통으로 옮길까요?",
    });
    expect(
      (await ask.getByText("Dock 오른쪽 끝").count()) === 1,
      "the question does not say where the trash is",
    );
    await ask.getByRole("button", { name: "휴지통으로" }).click();
    await page.waitForTimeout(300);
    expect(await called("seogi_delete_meeting"), "the meeting was not deleted");
    await page
      .getByRole("status")
      .getByRole("button", { name: "휴지통 열기" })
      .click();
    await page.waitForTimeout(200);
    expect(await called("seogi_open_trash"), "the trash was not opened");
    expect((await rows.count()) === before - 1, "the line stayed in the list");
    await page
      .getByRole("status")
      .getByRole("button", { name: "되돌리기" })
      .click();
    await page.waitForTimeout(300);
    expect(await called("seogi_undo_delete"), "undo was not asked for");
    expect((await rows.count()) === before, "the line did not come back");
  },
);

await flow(
  "minutes: deleting asks first, inside the window",
  "minutes",
  async (page, called) => {
    await page.getByRole("button", { name: "더 보기" }).first().click();
    await page.getByRole("menuitem", { name: "휴지통으로 옮기기" }).click();
    const ask = page.getByRole("alertdialog");
    await ask.getByRole("button", { name: "취소" }).click();
    expect((await ask.count()) === 0, "the question did not close");
    expect(
      !(await called("seogi_delete_meeting")),
      "it was deleted without a yes",
    );
  },
);

await flow("record, mark, stop", "home", async (page, called) => {
  await page
    .getByRole("button", { name: /^녹음 시작/ })
    .first()
    .click();
  await page
    .getByRole("button", { name: "끝내기", exact: true })
    .waitFor({ timeout: 5000 });
  expect(
    await called("plugin:macos-permissions|check_microphone_permission"),
    "the microphone was not asked for first",
  );
  expect(await called("seogi_start_recording"), "recording was not started");
  await page.getByRole("button", { name: /^중요 표시/ }).click();
  await page.waitForTimeout(300);
  expect(await called("seogi_mark"), "the mark was not sent");
  await page.getByRole("button", { name: "끝내기", exact: true }).click();
  await page.getByRole("region", { name: "회의함" }).waitFor({ timeout: 5000 });
  expect(await called("seogi_stop_recording"), "recording was not stopped");
});

await flow("recording an event from the band", "home", async (page, called) => {
  await page.getByRole("button", { name: /김서윤 \/ 초도 상담/ }).click();
  await page
    .getByRole("button", { name: "끝내기", exact: true })
    .waitFor({ timeout: 5000 });
  expect(
    await called(
      "seogi_start_recording",
      (a) => a.eventUid === "consult" && typeof a.eventStartMs === "number",
    ),
    "the recording was not tied to the event",
  );
});

await flow("ticking a task off", "minutes", async (page, called) => {
  await page.getByRole("checkbox").first().check();
  await page.waitForTimeout(300);
  expect(
    await called(
      "seogi_set_action_done",
      (a) => a.done === true && a.index === 0,
    ),
    "the task was not ticked off",
  );
});

await flow(
  "changing a task's words, and seeing the words as written",
  "minutes",
  async (page, called) => {
    const row = page.locator("[data-task='1']").first();
    await row.hover();
    await row.getByRole("button", { name: "고치기" }).click();
    const box = page.getByRole("textbox", { name: "할 일 고치기" });
    await box.fill("주방 가구 견적을 세 곳에 확인하기로 했다.");
    await box.press("Enter");
    await page.waitForTimeout(400);
    expect(
      await called(
        "seogi_edit_task",
        (a) => a.index === 1 && String(a.text).includes("세 곳"),
      ),
      "the task's new words were not kept",
    );
    await page.getByText("주방 가구 견적을 세 곳에 확인하기로 했다.").waitFor();
    await row.getByRole("button", { name: "고침" }).click();
    await page.getByText(/원래 말.*업체에 확인해서/).waitFor({ timeout: 2000 });
  },
);

await flow(
  "taking a task out and putting it back",
  "minutes",
  async (page, called) => {
    const text = "냉장고 치수를 받으면 주방 도면을 바로 고치기로 했다.";
    const row = page.locator(".task", { hasText: text }).first();
    await row.hover();
    await row.getByRole("button", { name: "지우기" }).click();
    await page.waitForTimeout(400);
    expect(
      await called("seogi_remove_task", (a) => a.index === 4),
      "the task was not taken out",
    );
    expect(
      (await page.locator(".task", { hasText: text }).count()) === 0,
      "the task is still in the list",
    );
    await page.getByRole("button", { name: /지운 할 일 1/ }).click();
    await page.waitForTimeout(400);
    expect(
      await called("seogi_restore_task", (a) => a.removed === 0),
      "the task was not put back",
    );
    await page.locator(".task", { hasText: text }).first().waitFor();
  },
);

await flow("adding a task", "minutes", async (page, called) => {
  await page.getByRole("button", { name: "+ 할 일 더하기" }).first().click();
  const box = page.getByRole("textbox", { name: "더할 할 일" });
  await box.fill("현관 중문 견적을 받아 보기로 했다.");
  await page.getByRole("button", { name: "고친 대로 두기" }).click();
  await page.waitForTimeout(400);
  expect(
    await called("seogi_add_task", (a) => String(a.text).includes("중문")),
    "the task was not added",
  );
  await page.locator(".task", { hasText: "현관 중문 견적" }).first().waitFor();
});

await flow(
  "fixing a transcript line, and the transcript as first written",
  "minutes",
  async (page, called) => {
    await unfold(page, "받아쓴 글");
    const line = page.locator(".tline").nth(3);
    await line.hover();
    await line.getByRole("button", { name: /고치기/ }).click();
    const box = page.getByRole("textbox", { name: "받아쓴 글 고치기" });
    const before = await box.inputValue();
    await box.fill(before.replace("우물천장탄", "우물천장"));
    await page.getByRole("button", { name: "고친 대로 두기" }).click();
    await page.waitForTimeout(400);
    expect(
      await called(
        "seogi_edit_lines",
        (a) => typeof a.fromMs === "number" && !String(a.text).includes("탄"),
      ),
      "the line's new words were not kept",
    );
    await line.getByRole("button", { name: "고침" }).click();
    await line.getByText(/원래 말.*우물천장탄/).waitFor({ timeout: 2000 });
    await page.getByRole("button", { name: "처음 받아쓴 글 보기" }).click();
    await page
      .locator(".tline")
      .nth(3)
      .getByText(/우물천장탄/)
      .waitFor({ timeout: 2000 });
    await page.getByRole("button", { name: "고친 글 보기" }).waitFor();
  },
);

await flow(
  "writing the minutes again asks first when tasks were changed",
  "minutes-edited",
  async (page, called) => {
    const rewrite = async () => {
      await page
        .getByRole("button", { name: /더 보기|…|more/i })
        .first()
        .click();
      await page.getByRole("menuitem", { name: "회의록 다시 쓰기" }).click();
    };
    await rewrite();
    const ask = page.getByRole("alertdialog", {
      name: "회의록을 다시 쓸까요?",
    });
    await ask
      .getByText(
        "고친 항목 1개, 더한 할 일 1개, 지운 할 일 1개가 처음 모습으로 돌아가요.",
      )
      .waitFor({ timeout: 2000 });
    await ask.getByText("고친 받아쓴 글은 그대로 두고").waitFor();
    await ask.getByRole("button", { name: "그만두기" }).click();
    await page.waitForTimeout(300);
    expect(!(await called("seogi_retry")), "it wrote again without a yes");
    await rewrite();
    await ask.getByRole("button", { name: "다시 쓰기" }).click();
    await page.waitForTimeout(300);
    expect(await called("seogi_retry"), "it did not write again after a yes");
  },
);

await flow(
  "writing the minutes again goes straight on when nothing was changed",
  "minutes",
  async (page, called) => {
    await page
      .getByRole("button", { name: /더 보기|…|more/i })
      .first()
      .click();
    await page.getByRole("menuitem", { name: "회의록 다시 쓰기" }).click();
    await page.waitForTimeout(300);
    expect(
      (await page.getByRole("alertdialog").count()) === 0,
      "it asked with nothing to lose",
    );
    expect(await called("seogi_retry"), "it did not write again");
  },
);

await flow(
  "settling lines to check: right, fixed, left alone, put back",
  "minutes-checks",
  async (page, called) => {
    const fold = page.locator("#check-fold");
    const left = async (n, when) => {
      await page.waitForTimeout(300);
      const top = page.getByRole("button", { name: `확인 필요 ${n}곳` });
      expect((await top.count()) === (n > 0 ? 1 : 0), `not ${n} left ${when}`);
      const shown = await fold.locator("summary").innerText();
      expect(
        shown.replace(/\D/g, "") === (n > 0 ? String(n) : ""),
        `the list does not say ${n} ${when}`,
      );
    };
    await unfold(page, "확인 필요");
    await left(8, "at first");
    await fold.getByRole("button", { name: /^붙박이장.*맞아요$/ }).click();
    await left(7, "after one is right");
    expect(
      await called(
        "seogi_settle_check",
        (a) => a.section === "decisions" && a.index === 5 && a.text === null,
      ),
      "the line was not settled as it stands",
    );
    // Left alone: nothing is asked for.
    await fold.getByRole("button", { name: /^계약금.*고치기$/ }).click();
    const box = fold.getByRole("textbox");
    await box.fill("계약금은 총액의 20%이다.");
    await box.press("Escape");
    await left(7, "after leaving a change");
    await fold.getByRole("button", { name: /^계약금.*고치기$/ }).click();
    await box.fill("계약금은 총액의 20%이다.");
    await box.press("Enter");
    await left(6, "after a fix");
    // The line stays in its part, in the user's words.
    await unfold(page, "예산");
    await page
      .locator("li", { hasText: "계약금은 총액의 20%이다." })
      .getByRole("button", { name: "고침" })
      .waitFor({ timeout: 2000 });
    // The faint ones can be settled too, so the count can reach nothing.
    await fold.getByRole("button", { name: "여기서 보기" }).click();
    for (let n = 5; n >= 0; n -= 1) {
      await fold
        .getByRole("button", { name: /맞아요$/ })
        .first()
        .click();
      await left(n, "on the way to none");
    }
    await page.getByText("모두 확인했습니다.").waitFor({ timeout: 2000 });
    await fold.getByRole("button", { name: /^확인한 것 8/ }).click();
    await fold.getByRole("button", { name: /^계약금.*되돌리기$/ }).click();
    await left(1, "after putting one back");
    await fold
      .getByRole("button", { name: /^계약금은 총액의 10%이다. 맞아요$/ })
      .waitFor({ timeout: 2000 });
  },
);

await flow(
  "a line to check: a double click answers one line, not the next one too",
  "minutes-checks",
  async (page) => {
    await unfold(page, "확인 필요");
    // Two lines of one height: with the first gone, the next one's button
    // is where it was.
    const spot = await page.evaluate(() => {
      const lines = [...document.querySelectorAll("#check-fold .check")];
      const tall = (line) => Math.round(line.getBoundingClientRect().height);
      const line = lines.find(
        (one, n) => lines[n + 1] && tall(one) === tall(lines[n + 1]),
      );
      line.scrollIntoView({ block: "center" });
      const right = [...line.querySelectorAll("button")].find((key) =>
        key.innerText.includes("맞아요"),
      );
      const box = right.getBoundingClientRect();
      return [box.x + box.width / 2, box.y + box.height / 2];
    });
    await page.mouse.click(...spot);
    await page.waitForTimeout(150);
    await page.mouse.down({ clickCount: 2 });
    await page.mouse.up({ clickCount: 2 });
    await page.waitForTimeout(300);
    await page
      .getByRole("button", { name: "확인 필요 7곳" })
      .waitFor({ timeout: 2000 });
  },
);

await flow(
  "a line to check: every reason said, one press one answer, typed words kept",
  "minutes-checks",
  async (page, called) => {
    const fold = page.locator("#check-fold");
    const answers = async () =>
      (await page.evaluate(() => window.__seogiCalls)).filter(
        (call) => call.command === "seogi_settle_check",
      ).length;
    // Changed in the list of tasks, where the reasons are not shown, the
    // line stays to be checked.
    const row = page.locator("[data-task='1']").first();
    await row.hover();
    await row.getByRole("button", { name: "고치기" }).click();
    const task = page.getByRole("textbox", { name: "할 일 고치기" });
    await task.fill("주방 가구 견적을 세 곳에 확인하기로 했다.");
    await task.press("Enter");
    await page.waitForTimeout(300);
    expect(
      await called("seogi_edit_task", (a) => a.index === 1),
      "the task was not changed",
    );
    await page
      .getByRole("button", { name: "확인 필요 8곳" })
      .waitFor({ timeout: 2000 });
    await unfold(page, "확인 필요");

    // Every reason, the amounts and the conflict first.
    const several = fold.locator(".check", { hasText: "아트월은" });
    expect(
      (await several.locator(".check-why .rt").allInnerTexts()).join("|") ===
        "금액이나 숫자가 다르게 나왔어요|앞뒤에 다른 말이 있어요. 어느 쪽인지 들어 보세요|받아쓰기가 흐릿했던 대목입니다|근거가 약합니다",
      "not every reason is shown, the weighty ones first",
    );

    // Held down, Enter answers the one line it was pressed on.
    await several.getByRole("button", { name: /맞아요$/ }).focus();
    for (let n = 0; n < 6; n += 1) {
      await page.keyboard.down("Enter");
      await page.waitForTimeout(120);
    }
    await page.keyboard.up("Enter");
    expect((await answers()) === 1, "a held key answered more than one line");

    // Words being typed stay while another line is answered and put back.
    await fold.getByRole("button", { name: /^계약금.*고치기$/ }).click();
    const box = fold.getByRole("textbox");
    await box.fill("계약금은 총액의 1.5%이다.");
    await fold.getByRole("button", { name: /^붙박이장.*맞아요$/ }).click();
    await page.waitForTimeout(300);
    await fold.getByRole("button", { name: /^확인한 것 2/ }).click();
    await fold.getByRole("button", { name: /^붙박이장.*되돌리기$/ }).click();
    await page.waitForTimeout(300);
    expect(
      (await box.inputValue()) === "계약금은 총액의 1.5%이다.",
      "the words typed were lost",
    );

    // The line changed meanwhile: refused, shown as it reads now, and the
    // words can be kept with the next press.
    const budget = (change) =>
      page.evaluate((text) => {
        const { sections } = window.__meeting.minutes[0];
        const { entries } = sections.find((s) => s.key === "budget");
        if (text) entries[4].text = text;
        else entries.splice(4, 1);
      }, change);
    await budget("계약금은 총액의 15%이다.");
    await box.press("Enter");
    await fold.getByText("계약금은 총액의 15%이다.").waitFor({ timeout: 2000 });
    expect(
      (await box.inputValue()) === "계약금은 총액의 1.5%이다.",
      "the words typed were lost when refused",
    );
    await box.press("Enter");
    await fold.getByText("확인한 것 2").waitFor({ timeout: 2000 });
    expect((await box.count()) === 0, "the box stayed after it was kept");

    // Gone altogether: the words are still there to copy.
    await fold.getByRole("button", { name: /^계약금.*되돌리기$/ }).click();
    await fold.getByRole("button", { name: /^계약금.*고치기$/ }).click();
    await box.fill("계약금은 총액의 12%이다.");
    await budget("");
    await box.press("Enter");
    await fold.getByText("계약금은 총액의 12%이다.").waitFor({ timeout: 2000 });
    await fold.getByRole("button", { name: "복사" }).waitFor({ timeout: 500 });
    await fold.getByRole("button", { name: "닫기" }).click();
    await page.waitForTimeout(100);
    expect(
      (await fold.getByText("계약금은").count()) === 0,
      "the words left behind did not go",
    );

    // Transcribing again starts from no minutes: the answers are named.
    await unfold(page, "이번 회의 정보");
    await page.getByRole("button", { name: "받아쓰기부터 다시" }).click();
    await page
      .getByText("고친 항목 1개, 확인한 것 1개가 처음 모습으로 돌아가요.")
      .waitFor({ timeout: 2000 });
  },
);

await flow(
  "a line being fixed while the draft grows, and is replaced",
  "minutes-checks",
  async (page) => {
    const fold = page.locator("#check-fold");
    await unfold(page, "확인 필요");
    // Another part of the draft came, or the minutes did: more lines, and a
    // new id for each.
    const grow = async (gone = "") => {
      await page.evaluate(async (gone) => {
        const { sections } = window.__meeting.minutes[0];
        for (const section of sections) {
          section.entries = section.entries.filter(
            (entry) => !gone || !entry.text.startsWith(gone),
          );
          section.entries.unshift({
            ...structuredClone(section.entries[0]),
            text: `새로 읽은 줄 ${crypto.randomUUID()}`,
            reasons: ["unsure_speech"],
            faint: false,
          });
          for (const entry of section.entries) entry.id = crypto.randomUUID();
        }
        await window.__changed();
      }, gone);
      await page.waitForTimeout(300);
    };
    const fix = (words) =>
      fold.getByRole("button", { name: new RegExp(`^${words}.*고치기$`) });
    const box = (words) =>
      fold.getByRole("textbox", { name: new RegExp(`^${words}`) });
    const holds = async (words, text, when) =>
      expect(
        (await box(words).count()) === 1 &&
          (await box(words).inputValue()) === text,
        `the words typed were lost ${when}`,
      );

    await fix("계약금은").click();
    await box("계약금은").fill("계약금은 총액의 1.5%이다.");
    await grow();
    await holds("계약금은", "계약금은 총액의 1.5%이다.", "as the draft grew");
    expect(
      await box("계약금은").evaluate((e) => e === document.activeElement),
      "the box lost the keyboard as the draft grew",
    );

    // Another line is changed meanwhile: neither takes the other's words.
    await fix("붙박이장은").click();
    await holds("계약금은", "계약금은 총액의 1.5%이다.", "to another line");
    await box("붙박이장은").fill("붙박이장은 미닫이로 하기로 했다.");
    await grow();
    await holds("계약금은", "계약금은 총액의 1.5%이다.", "with two open");
    await holds("붙박이장은", "붙박이장은 미닫이로 하기로 했다.", "beside it");
    await box("붙박이장은").press("Enter");
    await fold.getByText("확인한 것 1").waitFor({ timeout: 2000 });
    await holds("계약금은", "계약금은 총액의 1.5%이다.", "as another was kept");

    // The line itself went: its words stay, whatever is opened next. A box
    // nobody typed in makes room for the next.
    await grow("계약금은");
    const kept = fold.getByText("계약금은 총액의 1.5%이다.");
    await kept.waitFor({ timeout: 2000 });
    await fix("아트월은").click();
    await fix("고객이").click();
    expect((await fold.getByRole("textbox").count()) === 1, "two empty boxes");
    expect((await kept.count()) === 1, "the words kept were dropped");
  },
);

await flow(
  "hearing five seconds of a doubtful line",
  "minutes",
  async (page, called) => {
    await unfold(page, "확인 필요");
    await page
      .getByRole("button", { name: /부터 5초 듣기/ })
      .first()
      .click();
    await page.waitForTimeout(800);
    expect(
      await called("seogi_audio_snippet", (a) => a.endMs - a.startMs === 6000),
      "the piece of the recording was not asked for",
    );
  },
);

await flow(
  "asking the recording a question",
  "minutes",
  async (page, called) => {
    await unfold(page, "이 녹음에 묻기");
    await page
      .getByRole("textbox", { name: "이 녹음에 묻기" })
      .fill("도면은 언제까지 보내나요?");
    await page.getByRole("button", { name: "묻기", exact: true }).click();
    await page
      .getByText("금요일까지 보내기로 했습니다")
      .waitFor({ timeout: 5000 });
    expect(
      await called("seogi_ask", (a) => String(a.question).includes("도면")),
      "the question was not asked",
    );
  },
);

await flow(
  "minutes: this meeting's site and note are kept, then used again",
  "minutes",
  async (page, called) => {
    await unfold(page, "이번 회의 정보");
    const place = page.getByRole("textbox", { name: "현장" });
    await place.fill("새봄마을 101동 1203호");
    await page.getByRole("textbox", { name: "메모" }).click();
    await page
      .getByRole("textbox", { name: "메모" })
      .fill("주방 위치를 정하는 회의");
    await page.getByRole("textbox", { name: "현장" }).click();
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_set_meeting_info",
        (a) => a.info.place === "새봄마을 101동 1203호",
      ),
      "the site was not saved",
    );
    expect(
      await called(
        "seogi_set_meeting_info",
        (a) => a.info.note === "주방 위치를 정하는 회의",
      ),
      "the note was not saved",
    );
    await page.getByRole("button", { name: "받아쓰기부터 다시" }).click();
    await page.waitForTimeout(300);
    expect(
      await called("seogi_retranscribe"),
      "transcribing again was not asked for",
    );
  },
);

await flow(
  "minutes: words are taken from documents by ticking only",
  "minutes",
  async (page, called) => {
    await unfold(page, "이번 회의 정보");
    await page.getByRole("button", { name: "자료에서 단어 뽑기" }).click();
    await page.getByRole("checkbox", { name: "포세린 타일" }).waitFor();
    expect(
      (await page.getByText("내 컴퓨터 모델로는 건너뜁니다").count()) > 0,
      "the skipped picture is not explained",
    );
    await page.getByRole("checkbox", { name: "걸레받이" }).uncheck();
    await page.getByRole("checkbox", { name: /용어집에도 넣기/ }).check();
    await page.getByRole("button", { name: "고른 단어 3개 넣기" }).click();
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_set_meeting_info",
        (a) =>
          Array.isArray(a.info.terms) &&
          a.info.terms.includes("새봄마루") &&
          !a.info.terms.includes("걸레받이"),
      ),
      "the ticked words were not added to the meeting",
    );
    expect(
      await called("seogi_add_to_vocabulary", (a) => a.terms.length === 3),
      "the vocabulary was not given the words",
    );
    await page.getByText("회의 단어").first().waitFor();
    expect(
      (await page.getByText("새봄마루", { exact: true }).count()) > 0,
      "the words are not shown as the meeting's",
    );
  },
);

await flow(
  "minutes: a speaker is named from here on, picked from the people",
  "minutes",
  async (page, called) => {
    await unfold(page, "받아쓴 글");
    await page
      .getByRole("button", { name: "박도현 소장 이름 바꾸기" })
      .first()
      .click();
    const namer = page.getByRole("group", { name: "말한 사람 이름 바꾸기" });
    await namer.getByRole("button", { name: "여기부터" }).click();
    await namer.getByRole("button", { name: "이서진", exact: true }).click();
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_name_speaker",
        (a) => a.name === "이서진" && a.scope === "from_here" && a.fromMs > 0,
      ),
      "the name was not given from that line on",
    );
    expect(
      (await namer.count()) === 0,
      "the namer stayed open after the change",
    );
  },
);

await flow(
  "minutes: a consultation shows its talking and feedback with times",
  "minutes",
  async (page, called) => {
    await unfold(page, "상담 피드백");
    await page.getByRole("region", { name: "상담 피드백" }).waitFor();
    expect(await called("seogi_talk"), "the talking was not measured");
    // The talking is measured from the made-up transcript (three speakers,
    // none under 1%), so each one has their own share and nobody is "기타".
    const region = page.getByRole("region", { name: "상담 피드백" });
    const shares = await region
      .getByRole("img")
      .first()
      .getAttribute("aria-label");
    expect(
      (shares ?? "").split(", ").length === 3,
      `the talking is not shown per speaker: ${shares}`,
    );
    expect(
      (await region.getByText(/^기타 \d+명/).count()) === 0,
      "someone who talked is counted as one of the others",
    );
    expect(
      (await page.getByText("잘한 점", { exact: true }).count()) === 1,
      "the points are not shown",
    );
  },
);

await flow(
  "minutes: an unnamed speaker is named from what they said",
  "minutes",
  async (page, called) => {
    await page
      .getByRole("main")
      .getByRole("button", { name: "누구 목소리인지 고르기" })
      .click();
    const card = page.getByRole("region", {
      name: "말한 사람에게 이름 붙이기",
    });
    await card.getByText("이 말은 누가 했나요?").waitFor();
    expect(
      (await card.getByText(/^「/).count()) >= 1,
      "no line of theirs is shown",
    );
    // Four lines given the same name settle it, on one more press.
    for (let i = 0; i < 4; i += 1) {
      await card.getByRole("button", { name: "이서진", exact: true }).click();
      await page.waitForTimeout(150);
    }
    expect(
      !(await called("seogi_name_speaker")),
      "the speaker was named before it was settled",
    );
    await card.getByRole("button", { name: "이서진으로 정하기" }).click();
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_name_speaker",
        (a) => a.name === "이서진" && a.scope === "all",
      ),
      "the speaker was not named",
    );
  },
);

await flow(
  "minutes: who was there is typed one name at a time, nothing suggested",
  "minutes",
  async (page, called) => {
    await page.getByRole("button", { name: /^참석/ }).first().click();
    expect(
      // "+ 할 일 더하기" under the tasks is not a name.
      (await page
        .getByRole("button", { name: /^\+ (?!할 일 더하기)/ })
        .count()) === 0,
      "names are still suggested from elsewhere",
    );
    await page
      .getByText("밖으로 나가지 않아요")
      .first()
      .waitFor({ timeout: 2000 });
    const typed = page.getByRole("textbox", { name: "이름 입력" }).first();
    await typed.fill("한별");
    await typed.press("Enter");
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_set_meeting_info",
        (a) => Array.isArray(a.info.people) && a.info.people.includes("한별"),
      ),
      "a typed name was not added",
    );
  },
);

await flow(
  "minutes: says it is the minutes, offers its files and renaming speakers",
  "minutes",
  async (page, called) => {
    await page.getByText("회의록", { exact: true }).first().waitFor();
    // Renaming lists the speakers, each named at once and put back; whose
    // voice it is can still be found out by listening.
    await page.getByRole("button", { name: "말한 사람 이름 바꾸기" }).click();
    const list = page.getByRole("region", { name: "말한 사람 이름 바꾸기" });
    await list
      .getByRole("group", { name: "말한 사람 3 이름 바꾸기" })
      .getByRole("button", { name: "이서진", exact: true })
      .click();
    await list.getByRole("group", { name: "이서진 이름 바꾸기" }).waitFor();
    expect(
      await called(
        "seogi_name_speaker",
        (a) => a.name === "이서진" && a.scope === "all",
      ),
      "the speaker was not named from the list",
    );
    await page.getByRole("button", { name: "되돌리기" }).click();
    await list
      .getByRole("group", { name: "말한 사람 3 이름 바꾸기" })
      .waitFor();
    await list.getByRole("button", { name: "누구 목소리인지 고르기" }).click();
    await page
      .getByRole("region", { name: "말한 사람에게 이름 붙이기" })
      .getByText("이 말은 누가 했나요?")
      .waitFor({ timeout: 2000 });
    await page
      .getByRole("button", { name: /더 보기|…|more/i })
      .first()
      .click();
    await page.getByRole("menuitem", { name: "회의록 파일 보기" }).click();
    await page.waitForTimeout(200);
    expect(
      await called("seogi_reveal", (a) => a.what === "minutes"),
      "the minutes file was not shown",
    );
  },
);

await flow(
  "recording: a note for the minutes can be left while recording",
  "recording",
  async (page, called) => {
    await page.locator("summary", { hasText: "고객 이름, 현장, 메모" }).click();
    const note = page.getByRole("textbox", { name: "회의 메모" });
    await note.fill("마감재 샘플 확인");
    await page.getByRole("textbox", { name: "현장" }).click();
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_set_meeting_info",
        (a) => a.info.note === "마감재 샘플 확인",
      ),
      "the note was not saved",
    );
  },
);

await flow(
  "settings: the minutes model in use is named, and can be tried",
  "settings",
  async (page, called) => {
    await page.getByText("지금 이걸로 써요: Claude").waitFor({ timeout: 2000 });
    await page.getByRole("button", { name: "시험해 보기" }).click();
    await page.getByText("됨 · 2.1초").waitFor({ timeout: 2000 });
    expect(await called("seogi_try_summary"), "the model was not tried");
  },
);

await flow(
  "settings: choosing this computer",
  "settings",
  async (page, called) => {
    await page.getByRole("radio", { name: "내 컴퓨터" }).check();
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_set_config",
        (a) => a.after.summary.kind === "ollama",
      ),
      "the summary model was not changed",
    );
  },
);

await flow(
  "settings: the model is picked from a list, the recommended first",
  "settings",
  async (page, called) => {
    const model = page.getByRole("combobox", { name: "모델" });
    const first = await model.locator("option").first().textContent();
    expect(first?.includes("권장"), "the recommended model is not first");
    expect(
      (await page.getByRole("textbox", { name: /모델/ }).count()) === 0,
      "a model name can still be typed in",
    );
    await model.selectOption("claude-opus-5-5");
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_set_config",
        (a) =>
          a.after.summary.kind === "claude_cli" &&
          a.after.summary.model === "claude-opus-5-5",
      ),
      "the chosen model was not saved",
    );
  },
);

await flow(
  "settings: the Mac's calendars are asked for once, then ticked",
  "settings",
  async (page, called) => {
    await part(page, "보관과 일정");
    await page
      .getByRole("button", { name: "맥 캘린더 앱에서 가져오기" })
      .click();
    await page.getByRole("checkbox", { name: /업무/ }).check();
    await page
      .getByText("맥 캘린더 연결됨", { exact: true })
      .waitFor({ timeout: 5000 });
    expect(
      await called("seogi_mac_calendar_request"),
      "the system was not asked",
    );
    expect(
      await called("seogi_set_config", (a) =>
        a.after.mac_calendars.includes("work"),
      ),
      "the chosen calendar was not saved",
    );
    expect(
      await called("seogi_refresh_calendar"),
      "the calendar was not read after choosing it",
    );
  },
);

await flow(
  "settings: a pasted calendar address is checked, saved and read",
  "settings",
  async (page, called) => {
    await part(page, "보관과 일정");
    await unfold(page, "더 보기");
    const field = page.getByRole("textbox", {
      name: "구글 캘린더 비공개 주소",
    });
    await field.fill("webcal://calendar.example/private-2/basic.ics");
    await field.press("Enter");
    await page.getByText("캘린더 2 · 연결됨").waitFor({ timeout: 5000 });
    expect(await called("seogi_check_calendar"), "the address was not checked");
    expect(
      await called("seogi_set_config", (a) =>
        a.after.calendar_urls.includes(
          "https://calendar.example/private-2/basic.ics",
        ),
      ),
      "the address was not saved as https",
    );
    expect(
      await called("seogi_refresh_calendar"),
      "the calendar was not read after saving",
    );
    expect(
      (await page.getByText("다음 일정:").count()) > 0,
      "the next event is not shown",
    );
  },
);

await flow(
  "settings: an address that is not one says why",
  "settings",
  async (page) => {
    await part(page, "보관과 일정");
    await unfold(page, "더 보기");
    const field = page.getByRole("textbox", {
      name: "구글 캘린더 비공개 주소",
    });
    await field.fill("someone@example.com");
    // Exact: the phone's "연결 끊기" is in the same group.
    await page.getByRole("button", { name: "연결", exact: true }).click();
    await page.getByRole("alert").waitFor({ timeout: 5000 });
    const text = await page.getByRole("alert").textContent();
    expect(
      text?.includes("구글 캘린더 설정의 '비공개 주소'"),
      "no reason was given",
    );
  },
);

await flow(
  "settings: the side list moves by arrow keys and is remembered",
  "settings",
  async (page) => {
    const first = page.getByRole("tab", { name: "회의록 정리" });
    expect(
      (await first.getAttribute("aria-selected")) === "true",
      "the first group is not chosen at the start",
    );
    await first.focus();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("ArrowDown");
    const dictation = page.getByRole("tab", { name: "말로 입력", exact: true });
    expect(
      (await dictation.getAttribute("aria-selected")) === "true",
      "two arrow presses did not reach dictation",
    );
    expect(
      await dictation.evaluate((el) => el === document.activeElement),
      "the focus did not follow the arrow keys",
    );
    await page
      .getByRole("switch", { name: "말로 입력", exact: true })
      .waitFor();
    await page.getByRole("button", { name: "회의함" }).click();
    await page.getByRole("button", { name: "설정" }).first().click();
    await page.waitForTimeout(300);
    expect(
      (await page
        .getByRole("tab", { name: "말로 입력", exact: true })
        .getAttribute("aria-selected")) === "true",
      "the group looked at last was not opened again",
    );
  },
);

await flow(
  "first run: a calendar pasted just before start is kept",
  "onboarding",
  async (page, called) => {
    await toNiceToHave(page);
    await page.getByRole("radio", { name: "주소로 넣기" }).click();
    await page
      .getByRole("textbox", { name: "구글 캘린더 비공개 주소" })
      .fill("https://calendar.example/private-3/basic.ics");
    await page.getByRole("button", { name: "서기 시작하기" }).click();
    await page
      .getByRole("region", { name: "회의함" })
      .waitFor({ timeout: 5000 });
    expect(
      await called("seogi_set_config", (a) =>
        a.after.calendar_urls.includes(
          "https://calendar.example/private-3/basic.ics",
        ),
      ),
      "the calendar address was lost",
    );
  },
);

await flow(
  "first run: deciding later goes on to the permissions and keeps the way",
  "onboarding",
  async (page, called) => {
    await page.getByRole("radio", { name: "내 컴퓨터" }).check();
    await page.getByRole("button", { name: "나중에 정하기" }).click();
    await page
      .getByRole("heading", { name: "먼저 이것만 허락해 주세요" })
      .waitFor({ timeout: 3000 });
    expect(
      (await page.getByText("회의를 녹음하거나 말로 입력할 때 써요.").count()) >
        0,
      "deciding later skipped the microphone",
    );
    expect(
      !(await called("seogi_set_config")),
      "deciding later saved before the last step",
    );
    await page.getByRole("button", { name: "다음", exact: true }).click();
    await page.getByRole("button", { name: "서기 시작하기" }).click();
    await page
      .getByRole("region", { name: "회의함" })
      .waitFor({ timeout: 5000 });
    expect(
      await called(
        "seogi_set_config",
        (a) => a.after.set_up === true && a.after.summary.kind === "claude_cli",
      ),
      "the way of writing the minutes did not stay as it was",
    );
  },
);

await flow(
  "first run: going back a step keeps what was chosen",
  "onboarding",
  async (page) => {
    await page.getByRole("radio", { name: "내 컴퓨터" }).check();
    await toNiceToHave(page);
    await page.getByRole("radio", { name: "주소로 넣기" }).click();
    const field = page.getByRole("textbox", {
      name: "구글 캘린더 비공개 주소",
    });
    await field.fill("https://calendar.example/private-4/basic.ics");
    await page.getByRole("button", { name: "이전" }).click();
    await page.getByRole("button", { name: "이전" }).click();
    expect(
      await page.getByRole("radio", { name: "내 컴퓨터" }).isChecked(),
      "the way of writing the minutes was forgotten",
    );
    await toNiceToHave(page);
    expect(
      (await field.inputValue()) ===
        "https://calendar.example/private-4/basic.ics",
      "the calendar address was forgotten",
    );
  },
);

await flow(
  "first run: skipping step 3 keeps the choice and connects nothing",
  "onboarding",
  async (page, called) => {
    await toNiceToHave(page);
    await page.getByRole("radio", { name: "주소로 넣기" }).click();
    await page
      .getByRole("textbox", { name: "구글 캘린더 비공개 주소" })
      .fill("https://calendar.example/private-5/basic.ics");
    await page.getByRole("button", { name: "건너뛰고 시작하기" }).click();
    await page
      .getByRole("region", { name: "회의함" })
      .waitFor({ timeout: 5000 });
    expect(
      await called(
        "seogi_set_config",
        (a) => a.after.set_up === true && a.after.summary.kind === "claude_cli",
      ),
      "the chosen way of writing the minutes was not saved",
    );
    expect(
      !(await called("seogi_set_config", (a) =>
        a.after.calendar_urls.includes(
          "https://calendar.example/private-5/basic.ics",
        ),
      )),
      "a skipped calendar address was saved",
    );
    expect(
      !(await called("seogi_watch_folder")),
      "a skipped folder was watched",
    );
  },
);

await flow(
  "first run: the Mac's Calendar is the first choice and asks the Mac",
  "onboarding",
  async (page, called) => {
    await toNiceToHave(page);
    expect(
      await page.getByRole("radio", { name: "맥 캘린더" }).isChecked(),
      "the Mac's Calendar is not the first choice",
    );
    expect(
      (await page
        .getByRole("textbox", { name: "구글 캘린더 비공개 주소" })
        .count()) === 0,
      "the address field shows without '주소로 넣기'",
    );
    await page
      .getByRole("table", { name: "일정과 폰 녹음 연결" })
      .getByRole("button", { name: "허락하기" })
      .click();
    await page.waitForTimeout(300);
    expect(
      await called("seogi_mac_calendar_request"),
      "the Mac was not asked for the calendar",
    );
  },
);

await flow(
  "first run on Windows: the calendar is an address",
  "onboarding&os=windows",
  async (page) => {
    await toNiceToHave(page);
    expect(
      (await page.getByRole("radio", { name: "맥 캘린더" }).count()) === 0,
      "Windows is offered the Mac's Calendar",
    );
    await page
      .getByRole("textbox", { name: "구글 캘린더 비공개 주소" })
      .waitFor({ timeout: 2000 });
  },
);

await flow(
  "home: a new version is downloaded, and waits while minutes are written",
  "home&update",
  async (page, called) => {
    await page.getByText("새 버전 0.1.1이 있어요").waitFor({ timeout: 5000 });
    await page.getByText("녹음·정리가 끝나면 설치해요").waitFor();
    await page.getByRole("button", { name: "설치", exact: true }).click();
    const key = page.getByRole("button", { name: "끝나면 설치하고 다시 켜요" });
    await key.waitFor({ timeout: 5000 });
    expect(await key.isDisabled(), "it could be pressed again while waiting");
    expect(
      await called("seogi_begin_restart_for_update"),
      "the app was not asked whether it may restart",
    );
  },
);

await flow(
  "banner: record the meeting that is starting",
  "banner-starting",
  async (page, called) => {
    await page.getByRole("button", { name: "녹음 시작" }).click();
    await page.waitForTimeout(300);
    expect(
      await called("seogi_banner_action", (a) => a.action === "record"),
      "the banner's record key did nothing",
    );
  },
);

await flow(
  "banner: open the minutes that are ready",
  "banner-ready",
  async (page, called) => {
    await page.getByRole("button", { name: "회의록 열기" }).click();
    await page.waitForTimeout(300);
    expect(
      await called("seogi_banner_action", (a) => a.action === "open"),
      "the banner's open key did nothing",
    );
  },
);

await flow(
  "dictation: turning it on saves it and shows the rest",
  "settings",
  async (page, called) => {
    await part(page, "말로 입력");
    expect(
      (await page.getByRole("combobox", { name: "말로 입력 모델" }).count()) ===
        0,
      "the dictation choices show while dictation is off",
    );
    await page.getByRole("switch", { name: "말로 입력", exact: true }).check();
    await page.waitForTimeout(300);
    expect(
      await called("seogi_set_dictation", (a) => a.dictation.enabled === true),
      "turning dictation on was not saved",
    );
    await page
      .getByRole("combobox", { name: "말로 입력 모델" })
      .waitFor({ timeout: 3000 });
  },
);

await flow(
  "dictation: where to allow typing is said on the screen, without asking for it",
  "settings-dictation",
  async (page, called) => {
    await page.getByText("손쉬운 사용에서").waitFor({ timeout: 3000 });
    await page.getByRole("button", { name: "시스템 설정 열기" }).click();
    await page.waitForTimeout(200);
    expect(
      await called("seogi_open_typing_permission"),
      "the button did not open System Settings",
    );
    expect(
      !(await called(
        "plugin:macos-permissions|request_accessibility_permission",
      )),
      "the screen asked the system for the permission itself",
    );
  },
);

await flow(
  "dictation: Option+Space by default, with a warning while Handy runs",
  "settings-dictation",
  async (page, called) => {
    const keys = page.getByRole("combobox", { name: "단축키" });
    const first = await keys.locator("option").first().textContent();
    expect(
      first?.startsWith("Option+Space"),
      "Option+Space is not the default",
    );
    await page.getByText("다른 앱 Handy 도").waitFor({ timeout: 2000 });
    await keys.selectOption("ctrl+shift+space");
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_set_dictation",
        (a) => a.dictation.shortcut === "ctrl+shift+space",
      ),
      "the chosen shortcut was not saved",
    );
    expect(
      (await page.getByText("다른 앱 Handy 도").count()) === 0,
      "the Handy warning stays on a key Handy does not use",
    );
  },
);

await flow(
  "dictation: the tidying model is a list, fast ones recommended, slow ones warned",
  "settings-dictation",
  async (page, called) => {
    const tidy = page.getByRole("combobox", { name: "다듬는 모델" });
    const options = await tidy.locator("option").allTextContents();
    expect(
      options[0].includes("빠름") && options[0].includes("권장"),
      "the fast one is not first and recommended",
    );
    expect(
      options.some((o) => o.includes("느림") && o.includes("비추천")),
      "a slow one is not warned about",
    );
    await page.getByText("돈이 들지 않아요").waitFor({ timeout: 2000 });
    await tidy.selectOption({ index: 2 });
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_set_dictation",
        (a) => a.dictation.tidy_with.kind === "claude_cli",
      ),
      "the chosen tidying model was not saved",
    );
    await page
      .getByText("다 쓰면 다듬지 않은 글이 그대로 들어가요")
      .waitFor({ timeout: 2000 });
  },
);

await flow(
  "dictation: words with nowhere to go are offered to copy",
  "indicator-nowhere",
  async (page, called) => {
    await page
      .locator(".scard")
      .getByText("넣을 곳이 없어요")
      .waitFor({ timeout: 3000 });
    await page.getByText("최근 말로 입력한 글에도 있어요").waitFor();
    await page.getByRole("button", { name: "복사" }).click();
    await page.getByText("복사됨").waitFor({ timeout: 2000 });
    expect(
      await called("seogi_copy_last_dictation"),
      "the words were not copied",
    );
  },
);

/** Picks `word` in the transcript's `line`-th paragraph, as a drag would. */
const pickWords = async (page, line, word) => {
  await page.locator(".tline").nth(line).scrollIntoViewIfNeeded();
  await page.evaluate(
    ({ line, word }) => {
      const lines = document
        .querySelectorAll(".tline")
        [line].querySelectorAll("[data-seg]");
      for (const words of lines) {
        const walker = document.createTreeWalker(words, NodeFilter.SHOW_TEXT);
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
          const at = node.textContent.indexOf(word);
          if (at < 0) continue;
          const range = document.createRange();
          range.setStart(node, at);
          range.setEnd(node, at + word.length);
          window.getSelection().removeAllRanges();
          window.getSelection().addRange(range);
          return;
        }
      }
      throw new Error(`${word} is not in the line`);
    },
    { line, word },
  );
  await page.waitForTimeout(200);
};

await flow(
  "fixing a misheard word picked in the transcript, then undoing it",
  "minutes",
  async (page, called) => {
    await unfold(page, "받아쓴 글");
    await pickWords(page, 6, "청했어요");
    await page.getByRole("button", { name: "틀린 말 고치기" }).click();
    const panel = page.getByRole("dialog", { name: "틀린 말 고치기" });
    await panel.getByText("「청했어요」").waitFor({ timeout: 2000 });
    expect(
      await called("seogi_word_places", (a) => a.from === "청했어요"),
      "the places were not counted",
    );
    expect(
      await panel.getByRole("checkbox", { name: /다음 회의에도/ }).isChecked(),
      "'다음 회의에도' did not start on",
    );
    await panel.getByRole("textbox").fill("정했어요");
    await panel.getByRole("button", { name: /고치기$/ }).click();
    await page.waitForTimeout(400);
    expect(
      await called(
        "seogi_fix_word",
        (a) =>
          a.from === "청했어요" &&
          a.to === "정했어요" &&
          a.remember === true &&
          typeof a.at === "number",
      ),
      "the word was not fixed with the vocabulary learning it",
    );
    const line = page.locator(".tline").nth(6);
    await line.locator(".word-fixed", { hasText: "정했어요" }).waitFor();
    await line.getByRole("button", { name: "고침 · 「청했어요」" }).waitFor();
    const note = page.getByRole("status");
    await note
      .getByText("1곳을 「정했어요」로 고치고 용어집에 넣었어요")
      .waitFor();
    expect(
      !(await called("seogi_retry")),
      "the minutes were written again on their own",
    );
    await note.getByRole("button", { name: "되돌리기" }).click();
    await page.waitForTimeout(400);
    expect(
      await called(
        "seogi_unfix_words",
        (a) => a.forget === true && a.before.length === 1,
      ),
      "the fix was not undone with the vocabulary",
    );
    expect(
      (await line.locator(".word-fixed").count()) === 0,
      "the fixed word stayed",
    );
  },
);

await flow(
  "a fix kept for this meeting only, and the minutes written again",
  "minutes",
  async (page, called) => {
    await unfold(page, "받아쓴 글");
    await pickWords(page, 3, "우물천장탄");
    // From the keyboard: Enter while words are picked.
    await page.getByRole("button", { name: "틀린 말 고치기" }).waitFor();
    await page.keyboard.press("Enter");
    const panel = page.getByRole("dialog", { name: "틀린 말 고치기" });
    // The vocabulary's look-alike word is offered.
    await panel.getByRole("button", { name: "우물천장", exact: true }).click();
    await panel.getByText("용어집에 있는 말이에요").waitFor();
    await panel.getByRole("textbox").fill("우물 천장");
    // The vocabulary fixes these words to another word already: it is not
    // taken over from here.
    await panel
      .getByText(
        "「우물천장탄」은 이미 「우물천장」으로 고치게 되어 있어요. 용어집에서 바꿔 주세요.",
      )
      .waitFor({ timeout: 2000 });
    expect(
      await panel.getByRole("checkbox", { name: /다음 회의에도/ }).isDisabled(),
      "the vocabulary could take over another word's misheard form",
    );
    await page.waitForTimeout(400);
    expect(
      await called("seogi_word_places", (a) => a.to === "우물 천장"),
      "the places were not counted for the right word",
    );
    await panel.getByRole("textbox").press("Enter");
    await page.waitForTimeout(400);
    expect(
      await called(
        "seogi_fix_word",
        (a) => a.to === "우물 천장" && a.remember === false,
      ),
      "the fix did not stay with this meeting",
    );
    await page
      .getByRole("status")
      .getByText("1곳을 「우물 천장」으로 고쳤어요")
      .waitFor();
    await page.getByRole("button", { name: "회의록 다시 쓰기" }).click();
    await page.waitForTimeout(400);
    expect(await called("seogi_retry"), "the minutes were not written again");
  },
);

await flow(
  "a fixed word says what was heard, and it can be put back",
  "minutes-fixed",
  async (page, called) => {
    await unfold(page, "받아쓴 글");
    // The one the vocabulary fixed says so.
    const auto = page.locator(".tline", { hasText: "3연동" });
    await auto.getByRole("button", { name: "고침 · 「삼연동」" }).click();
    await auto.getByText("용어집이 알아서 고쳤어요").waitFor();
    const line = page.locator(".tline").nth(3);
    await line.scrollIntoViewIfNeeded();
    await line.getByRole("button", { name: "고침 · 「우물천장탄」" }).click();
    await line.getByText("처음엔 「우물천장탄」으로 받아썼어요").waitFor();
    await line.getByText("직접 고쳤어요").waitFor();
    await line.getByRole("button", { name: "원래 말로 되돌리기" }).click();
    await page.waitForTimeout(400);
    expect(
      await called(
        "seogi_unfix_word",
        (a) => a.from === "우물천장탄" && a.to === "우물천장",
      ),
      "the words were not put back",
    );
    await line.getByText("우물천장탄을").waitFor({ timeout: 2000 });
  },
);

await flow(
  "the vocabulary: a list of words to add, change and take out",
  "settings",
  async (page, called) => {
    await part(page, "녹음");
    await page.getByRole("button", { name: "용어집 열기" }).click();
    const list = page.getByRole("region", { name: "용어집" });
    await list
      .getByText("「우물천장탄」「우물 천정」")
      .waitFor({ timeout: 2000 });
    await list.getByRole("textbox", { name: "새 낱말" }).fill("아일랜드 식탁");
    await list.getByRole("button", { name: "더하기" }).click();
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_save_word",
        (a) => a.old === null && a.term === "아일랜드 식탁",
      ),
      "the word was not added",
    );
    await list.getByRole("button", { name: "고치기 우물천장" }).click();
    const forms = list.getByRole("textbox", { name: "이렇게 잘못 들려요" });
    await forms.fill("우물천장탄, 우물 천정, 우물전장");
    await list.getByRole("button", { name: "고친 대로 두기" }).click();
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_save_word",
        (a) =>
          a.old === "우물천장" &&
          a.misheard.length === 3 &&
          a.misheard[0].meeting !== "",
      ),
      "the misheard forms were not kept, with where the first came from",
    );
    await list.getByRole("button", { name: "지우기 간접등" }).click();
    await list.getByText("「간접등」 지웠어요").waitFor({ timeout: 2000 });
    expect(
      await called("seogi_remove_word", (a) => a.term === "간접등"),
      "the word was not taken out",
    );
    await list.getByRole("button", { name: "되살리기" }).click();
    await page.waitForTimeout(300);
    expect(
      await called(
        "seogi_save_word",
        (a) => a.old === null && a.term === "간접등",
      ),
      "the word taken out was not put back",
    );
  },
);

await flow(
  "a dialog keeps the keyboard, and gives it back",
  "minutes",
  async (page) => {
    const opener = page.locator("[data-card-open]");
    await opener.press("Enter");
    const card = page.getByRole("dialog", { name: "한 장 요약" });
    await card.waitFor();
    const inside = () =>
      card.evaluate((box) => box.contains(document.activeElement));
    for (const key of ["Tab", "Shift+Tab"]) {
      for (let i = 0; i < 12; i += 1) {
        await page.keyboard.press(key);
        expect(await inside(), `${key} left the dialog`);
      }
    }
    await page.keyboard.press("Escape");
    await card.waitFor({ state: "detached" });
    expect(
      await opener.evaluate((key) => key === document.activeElement),
      "the keyboard did not go back to the key",
    );
  },
);

await flow("home: ↓ goes into what was found", "home", async (page) => {
  await page.keyboard.press("Control+k");
  const box = page.getByRole("searchbox", { name: "찾기" });
  await box.fill("상담");
  await page.locator(".a-hit").first().waitFor({ timeout: 3000 });
  await box.press("ArrowDown");
  expect(
    await page
      .locator("button.a-row")
      .first()
      .evaluate((row) => row === document.activeElement),
    "↓ did not go to the first meeting found",
  );
  await page.keyboard.press("ArrowUp");
  expect(
    await box.evaluate((field) => field === document.activeElement),
    "↑ did not go back to the box",
  );
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "더 보기" }).first().waitFor();
});

await flow(
  "minutes: Escape leaves who was there as it was",
  "minutes",
  async (page, called) => {
    const line = page.getByRole("button", { name: /^참석/ }).first();
    await line.click();
    await page.keyboard.type("한별");
    await page.keyboard.press("Escape");
    await line.waitFor({ timeout: 2000 });
    expect(
      !(await called("seogi_set_meeting_info")),
      "the name being typed was kept",
    );
    expect(
      await line.evaluate((key) => key === document.activeElement),
      "the keyboard did not go back to the line",
    );
  },
);

await flow(
  "a recording that could not be read can be tried again",
  "minutes-failed",
  async (page, called) => {
    await page.getByText(/이 파일은 읽을 수 없습니다/).waitFor();
    await page.getByRole("button", { name: "더 보기" }).first().click();
    await page.getByRole("menuitem", { name: "다시 받아쓰기" }).waitFor();
    await page.keyboard.press("Escape");
    await page.getByText("이번 회의 정보", { exact: true }).click();
    await page.getByRole("button", { name: "받아쓰기부터 다시" }).waitFor();
    await page
      .getByRole("button", { name: "다시 받아쓰기", exact: true })
      .click();
    await page.waitForTimeout(300);
    expect(await called("seogi_retranscribe"), "it was not transcribed again");
  },
);

await flow(
  "a name put back leaves the name given to another speaker in between",
  "minutes",
  async (page) => {
    await page.getByRole("button", { name: "말한 사람 이름 바꾸기" }).click();
    const list = page.getByRole("region", { name: "말한 사람 이름 바꾸기" });
    const give = async (from, name) => {
      const box = list
        .getByRole("group", { name: `${from} 이름 바꾸기` })
        .getByRole("textbox", { name: "이름 입력" });
      await box.fill(name);
      await box.press("Enter");
      await list.getByRole("group", { name: `${name} 이름 바꾸기` }).waitFor();
    };
    await give("말한 사람 3", "가가가");
    // Another speaker, named in the transcript and not in the list.
    await unfold(page, "받아쓴 글");
    await page
      .getByRole("button", { name: "박도현 소장 이름 바꾸기" })
      .first()
      .click();
    const namer = page.getByRole("group", {
      name: "말한 사람 이름 바꾸기",
      exact: true,
    });
    await namer.getByRole("textbox", { name: "이름 입력" }).fill("나나나");
    await namer.getByRole("textbox", { name: "이름 입력" }).press("Enter");
    await list.getByRole("group", { name: "나나나 이름 바꾸기" }).waitFor();
    await give("가가가", "다다다");
    await page.getByRole("button", { name: "되돌리기" }).click();
    await list.getByRole("group", { name: "가가가 이름 바꾸기" }).waitFor();
    await list
      .getByRole("group", { name: "나나나 이름 바꾸기" })
      .waitFor({ timeout: 2000 });
  },
);

await flow(
  "a name typed while another is being saved is kept",
  "minutes",
  async (page, called) => {
    await page.getByRole("button", { name: "말한 사람 이름 바꾸기" }).click();
    const list = page.getByRole("region", { name: "말한 사람 이름 바꾸기" });
    // Saving takes a while.
    await page.evaluate(() => {
      const inside = window.__TAURI_INTERNALS__;
      const invoke = inside.invoke;
      inside.invoke = async (command, ...rest) => {
        if (command === "seogi_name_speaker")
          await new Promise((done) => setTimeout(done, 1000));
        return invoke(command, ...rest);
      };
    });
    const box = list.getByRole("textbox", { name: "이름 입력" });
    await list
      .getByRole("group", { name: "말한 사람 3 이름 바꾸기" })
      .getByRole("button", { name: "이서진", exact: true })
      .click();
    await box.first().fill("한별");
    await box.first().press("Enter");
    expect((await box.first().inputValue()) === "한별", "the name was lost");
    await list.getByRole("group", { name: "이서진 이름 바꾸기" }).waitFor();
    expect(
      (await box.first().inputValue()) === "한별",
      "the name was lost once the other was saved",
    );
    await box.first().press("Enter");
    await list.getByRole("group", { name: "한별 이름 바꾸기" }).waitFor();
    expect(
      await called("seogi_name_speaker", (a) => a.name === "한별"),
      "the kept name could not be given",
    );
  },
);

await flow(
  "with one dialog over another, Escape closes only the one on top",
  "minutes",
  async (page) => {
    await page.locator("[data-card-open]").click();
    const card = page.getByRole("dialog", { name: "한 장 요약" });
    await card.waitFor();
    // Behind the card, so not with the mouse.
    await page
      .getByRole("button", { name: "더 보기" })
      .first()
      .evaluate((key) => key.click());
    await page
      .getByRole("menuitem", { name: "휴지통으로 옮기기" })
      .evaluate((key) => key.click());
    const dialogs = page.locator('[role="dialog"], [role="alertdialog"]');
    await page.waitForTimeout(200);
    expect((await dialogs.count()) === 2, "the second dialog did not open");
    await page.keyboard.press("Escape");
    await page.waitForTimeout(200);
    expect((await dialogs.count()) === 1, "Escape did not close just one");
    expect(await card.isVisible(), "the one underneath was closed");
    await page.keyboard.press("Escape");
    await card.waitFor({ state: "detached" });
  },
);

await flow(
  "settings: removing a key asks first",
  "settings&summary=key&key=anthropic",
  async (page, called) => {
    await page.getByRole("button", { name: "키 지우기" }).click();
    await page.getByText("저장한 키를 지울까요?").waitFor();
    expect(!(await called("seogi_remove_key")), "the key went at once");
    await page.getByRole("button", { name: "그만두기" }).click();
    await page.getByRole("button", { name: "키 지우기" }).click();
    await page.getByRole("button", { name: "지우기", exact: true }).click();
    await page.getByText("키가 저장되어 있습니다.").waitFor({
      state: "detached",
    });
    expect(await called("seogi_remove_key"), "the key was not removed");
  },
);

await flow(
  "settings: another storage folder says where earlier meetings are",
  "settings-keep",
  async (page, called) => {
    await page
      .getByRole("button", { name: "바꾸기", exact: true })
      .first()
      .click();
    await page.getByText("지난 회의는 전 폴더에 그대로 있고").waitFor();
    expect(
      await called("seogi_set_config", (a) =>
        a.after.library_dir.endsWith("새 회의 보관"),
      ),
      "the folder was not saved",
    );
  },
);

await browser.close();
process.exit(failed ? 1 : 0);
