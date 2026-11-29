// A key that downloads a model in one long request (the minutes model
// through Ollama, the model that tells speakers apart): it says it is
// working and cannot be pressed again until the request ends, and when it
// fails it says so with a key to try again. The download is shared
// (lib/downloads.ts), so coming back to the settings, or opening them from
// the first-run screen mid-download, still shows it under way.

import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Result } from "@/bindings";
import { NS } from "../i18n";
import { downloading, startDownload, type Outcome } from "../lib/downloads";

export default function DownloadKey({
  name,
  label,
  run,
  onDone,
}: {
  /** Which download this is, so a second key joins the first. */
  name: string;
  /** What the key says before it is pressed. */
  label: string;
  run: () => Promise<Result<null, string>>;
  /** Called when the download ends either way, to read the state again. */
  onDone: () => void;
}) {
  const { t } = useTranslation(NS);
  const [state, setState] = useState<"idle" | "busy" | Outcome>(() =>
    downloading(name) ? "busy" : "idle",
  );

  const follow = (going: Promise<Outcome>) => {
    setState("busy");
    void going.then((outcome) => {
      setState(outcome);
      onDone();
    });
  };

  useEffect(() => {
    const going = downloading(name);
    if (going) follow(going);
    // Only when the key appears: a download started elsewhere is joined.
  }, [name]);

  if (state === "busy")
    return (
      <button type="button" className="btn" disabled aria-busy="true">
        {t("settings.downloadingNow")}
      </button>
    );
  return (
    <>
      {state === "failed" ? (
        <span className="rt">{t("settings.downloadFailed")}</span>
      ) : null}
      <button
        type="button"
        className="btn"
        onClick={() => follow(startDownload(name, run))}
      >
        {state === "failed" ? t("settings.downloadAgain") : label}
      </button>
    </>
  );
}
