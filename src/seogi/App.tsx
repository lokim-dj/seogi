// Seogi's window: one screen at a time. A first run shows the choices to
// make; a recording in progress takes the window over; otherwise the home,
// a meeting's minutes, or the settings.

import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { platform } from "@tauri-apps/plugin-os";
import { NS } from "./i18n";
import Home, { FIND_EVENT } from "./screens/Home";
import Minutes from "./screens/Minutes";
import { FIND_HERE_EVENT } from "./screens/minutes/FindHere";
import Onboarding from "./screens/Onboarding";
import Recording from "./screens/Recording";
import Settings from "./screens/Settings";
import { isDocument } from "./components/DocumentWords";
import { TrashedNote } from "./components/DeleteMeeting";
import { useUpdates } from "./components/UpdateNotice";
import { useSeogi } from "./store";
import { lookIn } from "./lib/latest";
import { allMissing, readForChosen } from "./lib/missing";
import { downloadEnded, downloadProgressed } from "./lib/speech";
import "./seogi.css";

interface DownloadProgress {
  model_id: string;
  percentage: number;
  downloaded: number;
  total: number;
  bytes_per_sec: number | null;
}

/** Where a key takes the window, if anywhere. */
function keyMove(event: KeyboardEvent): string | null {
  const target = event.target as HTMLElement | null;
  const typing =
    !!target &&
    (target.isContentEditable ||
      ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName));
  // On a Mac the menu bar has these keys; answering them here too would
  // move twice.
  const mac = platform() === "macos";
  const command = !mac && event.ctrlKey;
  if (command && !event.altKey && event.key === "[") return "back";
  if (command && !event.altKey && event.key === "]") return "forward";
  if (command && event.key === ",") return "settings";
  if (event.altKey && !command && !typing) {
    if (event.key === "ArrowLeft") return "back";
    if (event.key === "ArrowRight") return "forward";
  }
  return null;
}

/** Goes where a menu item, key or button says. */
function moveTo(where: string) {
  const state = useSeogi.getState();
  if (state.recording) return;
  switch (where) {
    case "back":
      state.goBack();
      break;
    case "forward":
      state.goForward();
      break;
    case "home":
      state.go({ name: "home" });
      break;
    case "settings":
      state.go({ name: "settings" });
      break;
    case "find":
      // In a meeting, finding is in that meeting; anywhere else, in them all.
      if (state.view.name === "minutes") {
        window.dispatchEvent(new Event(FIND_HERE_EVENT));
        break;
      }
      state.go({ name: "home" });
      window.setTimeout(() => window.dispatchEvent(new Event(FIND_EVENT)), 50);
      break;
    case "dictation":
      state.go({ name: "settings", part: "dictation" });
      break;
  }
}

export default function SeogiApp() {
  const { t } = useTranslation(NS);
  const loaded = useSeogi((s) => s.loaded);
  const init = useSeogi((s) => s.init);
  const config = useSeogi((s) => s.config);
  const view = useSeogi((s) => s.view);
  const isRecording = useSeogi((s) => s.recording !== null);
  const refreshRecording = useSeogi((s) => s.refreshRecording);
  const refreshSetup = useSeogi((s) => s.refreshSetup);
  const importPaths = useSeogi((s) => s.importPaths);
  const dropDocuments = useSeogi((s) => s.dropDocuments);
  const [dropping, setDropping] = useState(false);

  useEffect(() => {
    void init();
  }, [init]);

  // A new version is looked for and put in place whatever screen shows.
  useUpdates();

  // The clock and the level meter, while recording.
  useEffect(() => {
    if (!isRecording) return;
    const timer = window.setInterval(() => void refreshRecording(), 250);
    return () => window.clearInterval(timer);
  }, [isRecording, refreshRecording]);

  // Model downloads report their progress; the screens that care read it.
  useEffect(() => {
    const progress = listen<DownloadProgress>(
      "model-download-progress",
      (event) => {
        useSeogi.setState((state) => downloadProgressed(state, event.payload));
      },
    );
    const complete = listen<string>("model-download-complete", (event) => {
      // What is ready is read first: the key to download it must not show
      // again for the moment in between.
      void refreshSetup().finally(() =>
        useSeogi.setState((state) =>
          downloadEnded(state, event.payload, false),
        ),
      );
    });
    const failed = listen<{ model_id: string }>(
      "model-download-failed",
      (event) => {
        useSeogi.setState((state) =>
          downloadEnded(state, event.payload.model_id, true),
        );
        void refreshSetup();
      },
    );
    return () => {
      void progress.then((off) => off());
      void complete.then((off) => off());
      void failed.then((off) => off());
    };
  }, [refreshSetup]);

  // Coming back to the window, what was missing may have been set up in the
  // browser or a terminal meanwhile, and what was ready may be signed out.
  useEffect(() => {
    let later: number | undefined;
    const back = () => {
      window.clearTimeout(later);
      const { config, readiness, readinessAt, refreshReadiness } =
        useSeogi.getState();
      // Not before the first look, which comes by itself.
      if (!config || !readinessAt) return;
      const wait = lookIn(
        // One that failed, or was for the way chosen before, says nothing.
        !readiness ||
          !readForChosen(config, readiness) ||
          allMissing(config, readiness).length > 0,
        readinessAt,
        Date.now(),
      );
      if (wait === 0) void refreshReadiness();
      // Asked again then: it may have been looked at for another reason.
      else if (wait !== null) later = window.setTimeout(back, wait);
    };
    window.addEventListener("focus", back);
    return () => {
      window.clearTimeout(later);
      window.removeEventListener("focus", back);
    };
  }, []);

  // The menu bar's items that move about the app (macOS).
  useEffect(() => {
    const menu = listen<string>("seogi-menu", (event) => moveTo(event.payload));
    return () => {
      void menu.then((off) => off());
    };
  }, []);

  // Keys and mouse buttons that move about the app where the menu bar does
  // not: Alt+← / Alt+→ and Ctrl+, on Windows, ⌘[ / ⌘] as a fallback, and a
  // mouse's back and forward buttons. A text field keeps its own keys.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const move = keyMove(event);
      if (!move) return;
      event.preventDefault();
      moveTo(move);
    };
    const onMouse = (event: MouseEvent) => {
      if (event.button === 3) moveTo("back");
      if (event.button === 4) moveTo("forward");
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mouseup", onMouse);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mouseup", onMouse);
    };
  }, []);

  // A recording dropped on the window is brought in.
  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((event) => {
      if (event.payload.type === "over") setDropping(true);
      else if (event.payload.type === "drop") {
        setDropping(false);
        // Documents dropped on an open meeting are for its words; anything
        // else is a recording to bring in.
        const paths = event.payload.paths;
        const current = useSeogi.getState().view;
        if (
          current.name === "minutes" &&
          paths.length > 0 &&
          paths.every(isDocument)
        ) {
          dropDocuments({ id: current.id, paths });
        } else void importPaths(paths);
      } else setDropping(false);
    });
    return () => {
      void unlisten.then((off) => off());
    };
  }, [importPaths, dropDocuments]);

  if (!loaded || !config) return <div className="min-h-full bg-desk" />;

  let screen;
  if (!config.set_up) screen = <Onboarding />;
  else if (isRecording) screen = <Recording />;
  else if (view.name === "minutes") screen = <Minutes id={view.id} />;
  else if (view.name === "settings") screen = <Settings />;
  else screen = <Home />;

  return (
    <div className="h-full overflow-y-auto">
      {screen}
      <TrashedNote />
      {dropping && config.set_up ? (
        <div className="fixed inset-3 z-20 flex items-center justify-center border border-dashed border-t3 rounded-[14px] bg-bg/90 text-[16px] font-normal pointer-events-none">
          {t("home.dropHere")}
        </div>
      ) : null}
    </div>
  );
}
