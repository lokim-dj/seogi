// The key that opens Ollama's own download page, for minutes written on this
// computer. Like the sign-in lines' (SignInRows.tsx) it looks again by itself
// while the installation is under way, only at whether Ollama answers; once
// it does, what is ready is read and whoever shows the key takes it away.
// Seogi does not run the installer.

import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { openUrl } from "@tauri-apps/plugin-opener";
import { commands } from "@/bindings";
import { NS } from "../i18n";
import { useSeogi } from "../store";

const OLLAMA_PAGE = "https://ollama.com/download";

/** How often it looks while the installation is open, and when it stops
 *  looking by itself: the window coming back still looks (App.tsx). */
const LOOK_EVERY_MS = 5000;
const GIVE_UP_MS = 10 * 60 * 1000;

export default function OllamaKey({ compact = false }: { compact?: boolean }) {
  const { t } = useTranslation(NS);
  const refreshReadiness = useSeogi((s) => s.refreshReadiness);
  const [since, setSince] = useState<number | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (since === null) return;
    let timer: number | undefined;
    let stop = false;
    const look = async () => {
      if (Date.now() - since > GIVE_UP_MS) {
        setSince(null);
        return;
      }
      const answers = await commands
        .seogiOllamaAnswers()
        .then((result) => result.status === "ok" && result.data)
        .catch(() => false);
      if (stop) return;
      if (answers) void refreshReadiness();
      // The next look waits for this one's answer.
      else timer = window.setTimeout(() => void look(), LOOK_EVERY_MS);
    };
    timer = window.setTimeout(() => void look(), LOOK_EVERY_MS);
    return () => {
      stop = true;
      window.clearTimeout(timer);
    };
  }, [since, refreshReadiness]);

  const press = async () => {
    try {
      await openUrl(OLLAMA_PAGE);
      setFailed(false);
      setSince(Date.now());
    } catch {
      setFailed(true);
    }
  };

  return (
    <>
      {failed || since !== null ? (
        <span
          role="status"
          className={`text-[13px] ${failed ? "rt" : "t3"} ${compact ? "block mb-1.5" : ""}`}
        >
          {t(failed ? "signIn.pageFailed" : "signIn.waitingInstall")}
        </span>
      ) : null}
      <button
        type="button"
        className={compact ? "key key-small" : "btn"}
        onClick={() => void press()}
      >
        {t("signIn.download")}
      </button>
    </>
  );
}
