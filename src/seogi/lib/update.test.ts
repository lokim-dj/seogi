// bun src/seogi/lib/update.test.ts
//
// A downloaded version waits for the backend to agree, and is put in place
// then, whatever screen is showing: the waiting lives here, not in the band
// on the home that a recording takes away. One timer asks again, however
// often the meetings change while it waits.

import assert from "node:assert/strict";
import { makeUpdates, type Found } from "./update";

interface Fake {
  answers: boolean[];
  asked: number;
  installed: number;
  relaunched: number;
  cancelled: number;
  timers: Map<number, () => void>;
  nextTimer: number;
  installFails: boolean;
}

function fake(answers: boolean[]): Fake {
  return {
    answers,
    asked: 0,
    installed: 0,
    relaunched: 0,
    cancelled: 0,
    timers: new Map(),
    nextTimer: 1,
    installFails: false,
  };
}

const settle = () => new Promise((done) => setTimeout(done, 0));

function setUp(state: Fake) {
  const found: Found = {
    version: "9.9.9",
    body: "- something better",
    download: async (onEvent) => {
      onEvent?.({ event: "Started", data: { contentLength: 10 } });
      onEvent?.({ event: "Progress", data: { chunkLength: 10 } });
      onEvent?.({ event: "Finished" });
    },
    install: async () => {
      state.installed += 1;
      if (state.installFails) throw new Error("no");
    },
  };
  const updates = makeUpdates({
    check: async () => found,
    agree: async () => {
      state.asked += 1;
      return state.answers.shift() ?? false;
    },
    cancel: async () => {
      state.cancelled += 1;
    },
    relaunch: async () => {
      state.relaunched += 1;
    },
    setTimer: (run) => {
      const id = state.nextTimer++;
      state.timers.set(id, run);
      return id;
    },
    clearTimer: (id) => {
      state.timers.delete(id);
    },
  });
  return updates;
}

function fireTimers(state: Fake) {
  const due = [...state.timers.values()];
  state.timers.clear();
  for (const run of due) run();
}

// Busy at first: refused, one timer; the meetings changing many times while
// it waits leaves one timer, not one per change.
{
  const state = fake([false, false, false, false, false, true]);
  const updates = setUp(state);
  await updates.look();
  assert.equal(updates.store.getState().update?.version, "9.9.9");
  await updates.download();
  await settle();
  assert.equal(updates.store.getState().downloaded, true);
  assert.equal(updates.store.getState().percent, 100);
  assert.equal(state.asked, 1);
  assert.equal(state.timers.size, 1);
  for (let i = 0; i < 4; i += 1) {
    updates.nudge();
    await settle();
  }
  assert.equal(state.timers.size, 1);
  assert.equal(state.installed, 0);
  // The recording ends: the next ask is agreed, and it is put in place.
  updates.nudge();
  await settle();
  assert.equal(state.installed, 1);
  assert.equal(state.relaunched, 1);
  assert.equal(state.timers.size, 0);
}

// Nothing on screen changes: the timer alone asks again.
{
  const state = fake([false, true]);
  const updates = setUp(state);
  await updates.look();
  await updates.download();
  await settle();
  assert.equal(state.installed, 0);
  fireTimers(state);
  await settle();
  assert.equal(state.asked, 2);
  assert.equal(state.installed, 1);
}

// A nudge while an ask is on its way is answered once it comes back.
{
  const state = fake([false, true]);
  const updates = setUp(state);
  await updates.look();
  const downloading = updates.download();
  updates.nudge();
  await downloading;
  updates.nudge();
  await settle();
  await settle();
  assert.equal(state.installed, 1);
}

// The install fails: recording is let go again, the band says so, and no
// timer is left asking.
{
  const state = fake([true]);
  state.installFails = true;
  const updates = setUp(state);
  await updates.look();
  await updates.download();
  await settle();
  assert.equal(state.cancelled, 1);
  assert.equal(state.relaunched, 0);
  const after = updates.store.getState();
  assert.equal(after.failed, true);
  assert.equal(after.downloaded, false);
  assert.equal(after.percent, -1);
  assert.equal(state.timers.size, 0);
  updates.nudge();
  await settle();
  assert.equal(state.asked, 1);
}

// Stopped (the window goes): the timer goes with it.
{
  const state = fake([false]);
  const updates = setUp(state);
  await updates.look();
  await updates.download();
  await settle();
  assert.equal(state.timers.size, 1);
  updates.stop();
  assert.equal(state.timers.size, 0);
}

console.log("update: ok");
