// A new version, offered in the band on the home: what it says and the key
// that downloads it. The looking and the waiting to put it in place live in
// `../lib/update` and are kept going by the window (`useUpdates`), so a
// recording that takes the home away does not stop them.

import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { commands } from "@/bindings";
import { NS } from "../i18n";
import { useSeogi } from "../store";
import { LOOK_EVERY_MS, makeUpdates } from "../lib/update";

const updates = makeUpdates({
  check,
  agree: async () => {
    const answer = await commands.seogiBeginRestartForUpdate();
    return answer.status === "ok" && answer.data;
  },
  cancel: async () => {
    await commands.seogiCancelRestartForUpdate();
  },
  relaunch,
  setTimer: (run, ms) => window.setTimeout(run, ms),
  clearTimer: (id) => window.clearTimeout(id),
});

/** What decides whether the app may restart, as far as the screens know. */
function workKey(state: {
  recording: unknown;
  meetings: { id: string; status: string }[];
}): string {
  const statuses = state.meetings.map((m) => `${m.id}:${m.status}`).join(",");
  return `${state.recording !== null}|${statuses}`;
}

/** Keeps the new version looked for and, once downloaded, put in place as
 *  soon as the backend agrees. For the window, which stays while the
 *  screens change. */
export function useUpdates() {
  useEffect(() => {
    updates.start();
    const timer = window.setInterval(() => void updates.look(), LOOK_EVERY_MS);
    // A recording started or ended, or a meeting moved on: the answer may
    // have changed too. Not the clock or the level meter, which tick.
    const off = useSeogi.subscribe((now, before) => {
      if (workKey(now) !== workKey(before)) updates.nudge();
    });
    return () => {
      window.clearInterval(timer);
      off();
      updates.stop();
    };
  }, []);
}

/** The first lines of the release notes that say what changed. */
function changes(body: string | undefined): string {
  return (body ?? "")
    .split("\n")
    .filter((line) => !line.trimStart().startsWith("#"))
    .map((line) =>
      line
        .replace(/^[-*\s]+/, "")
        .replace(/\*\*/g, "")
        .trim(),
    )
    .filter((line) => line.length > 0)
    .slice(0, 2)
    .join(" ");
}

export default function UpdateNotice() {
  const { t } = useTranslation(NS);
  const recording = useSeogi((s) => s.recording);
  const meetings = useSeogi((s) => s.meetings);
  const { update, percent, downloaded, failed } = useStore(updates.store);

  if (!update) return null;

  const busy =
    recording !== null ||
    meetings.some(
      (meeting) =>
        meeting.status === "recording" || meeting.status === "working",
    );

  const about = changes(update.body);
  return (
    <div
      role="status"
      className="flex flex-wrap items-center gap-x-3 gap-y-1 mb-2 px-3 py-2 rounded-[9px] bg-s1 text-[13.5px]"
    >
      <b>{t("update.available", { version: update.version })}</b>
      {about ? (
        <span className="t3 min-w-0 flex-1 truncate">{about}</span>
      ) : null}
      <span className="ml-auto flex items-center gap-3">
        {failed ? <span className="rt">{t("update.failed")}</span> : null}
        {busy && percent < 0 ? (
          <span className="t3">{t("update.busy")}</span>
        ) : null}
        <button
          type="button"
          disabled={percent >= 0}
          onClick={() => void updates.download()}
          className="btn solid !h-[26px]"
        >
          {downloaded
            ? busy
              ? t("update.waiting")
              : t("update.restarting")
            : percent >= 0
              ? t("update.downloading", { percent })
              : t("update.install")}
        </button>
      </span>
    </div>
  );
}
