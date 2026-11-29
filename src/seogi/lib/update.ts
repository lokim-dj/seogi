// A new version: found quietly, downloaded when the user presses the key in
// the band, and put in place with a restart only once the backend agrees
// that nothing is being recorded or written up. The waiting lives here, not
// in the band: a recording takes the home (and the band) away, and the
// version must still go in when it ends. One timer asks again; a change in
// the meetings asks at once.

import { createStore } from "zustand/vanilla";
import type { DownloadEvent, Update } from "@tauri-apps/plugin-updater";

/** How often to look for a new version. */
export const LOOK_EVERY_MS = 6 * 60 * 60 * 1000;
/** How soon to ask again when the backend said not yet. */
export const ASK_AGAIN_MS = 30 * 1000;

/** What of a found version is used here. */
export type Found = Pick<Update, "version" | "body" | "install"> & {
  download(onEvent?: (event: DownloadEvent) => void): Promise<void>;
};

export interface UpdateState {
  update: Found | null;
  /** -1 before the download; then how far it is, in percent. */
  percent: number;
  downloaded: boolean;
  failed: boolean;
}

/** What the waiting needs from outside, so it can be tried without the app. */
export interface UpdateDeps {
  check(): Promise<Found | null>;
  /** Whether the backend agrees to restart now (and holds recordings). */
  agree(): Promise<boolean>;
  /** The install failed: recordings may start again. */
  cancel(): Promise<void>;
  relaunch(): Promise<void>;
  setTimer(run: () => void, ms: number): number;
  clearTimer(id: number): void;
}

export function makeUpdates(deps: UpdateDeps) {
  const store = createStore<UpdateState>(() => ({
    update: null,
    percent: -1,
    downloaded: false,
    failed: false,
  }));
  let downloading = false;
  let asking = false;
  // Something changed while an ask was on its way: ask again after it.
  let again = false;
  let timer: number | null = null;
  // The window went: nothing new is set going until it starts again.
  let stopped = false;

  const clear = () => {
    if (timer !== null) deps.clearTimer(timer);
    timer = null;
  };

  const look = async () => {
    if (downloading) return;
    try {
      const found = await deps.check();
      if (!downloading) store.setState({ update: found });
    } catch {
      // No connection, or no release yet: looked at again later.
    }
  };

  const tryRestart = async (): Promise<void> => {
    const { update, downloaded } = store.getState();
    if (!update || !downloaded) return;
    if (asking) {
      again = true;
      return;
    }
    clear();
    asking = true;
    again = false;
    let agreed = false;
    try {
      agreed = await deps.agree();
    } catch {
      agreed = false;
    }
    if (!agreed) {
      asking = false;
      if (again) return tryRestart();
      if (stopped) return;
      timer = deps.setTimer(() => {
        timer = null;
        void tryRestart();
      }, ASK_AGAIN_MS);
      return;
    }
    try {
      await update.install();
      await deps.relaunch();
    } catch {
      await deps.cancel().catch(() => undefined);
      downloading = false;
      asking = false;
      store.setState({ downloaded: false, percent: -1, failed: true });
    }
  };

  const download = async () => {
    const { update } = store.getState();
    if (!update || downloading) return;
    downloading = true;
    store.setState({ failed: false, percent: 0 });
    let total = 0;
    let received = 0;
    try {
      await update.download((event) => {
        if (event.event === "Started") total = event.data.contentLength ?? 0;
        if (event.event === "Progress") {
          received += event.data.chunkLength;
          if (total > 0)
            store.setState({ percent: Math.round((received / total) * 100) });
        }
      });
    } catch {
      downloading = false;
      store.setState({ percent: -1, failed: true });
      return;
    }
    store.setState({ percent: 100, downloaded: true });
    void tryRestart();
  };

  return {
    store,
    look,
    download,
    /** A recording or a meeting changed: ask again now if waiting. */
    nudge: () => void tryRestart(),
    /** The window is up: look now, and wait again if a version is in. */
    start: () => {
      stopped = false;
      void look();
      void tryRestart();
    },
    /** The window goes: no timer is left behind. */
    stop: () => {
      stopped = true;
      clear();
    },
  };
}

export type Updates = ReturnType<typeof makeUpdates>;
