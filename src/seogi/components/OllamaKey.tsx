// The key that opens Ollama's own download page, for minutes written on this
// computer. Like the sign-in lines' (SignInRows.tsx) it looks again by itself
// while the installation is under way, and whoever shows the key takes it
// away once Ollama answers. Seogi does not run the installer.

import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { openUrl } from "@tauri-apps/plugin-opener";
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
    const timer = window.setInterval(() => {
      if (Date.now() - since > GIVE_UP_MS) setSince(null);
      else void refreshReadiness();
    }, LOOK_EVERY_MS);
    return () => window.clearInterval(timer);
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
