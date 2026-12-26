// The home's one line about what this computer does not have yet for
// meetings to come out whole (lib/missing.ts says which goes first): a model
// to download right here, or the AI that writes the minutes, set up in the
// settings. "나중에" puts it off for a day, or until the app is started
// again.

import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { NS } from "../i18n";
import { shortModel } from "../lib/format";
import { missingNow, modelFor } from "../lib/missing";
import { gigabytes, minutesToDownload } from "../lib/speech";
import { useSeogi } from "../store";
import { useNow } from "./common";
import SpeechDownload from "./SpeechDownload";

/** How often the AI is looked for again while the line says it is missing:
 *  a sign-in finished elsewhere, or Ollama still starting with the
 *  computer. */
const LOOK_EVERY_MS = 30_000;

export default function MissingNotice() {
  const { t } = useTranslation(NS);
  const readiness = useSeogi((s) => s.readiness);
  const config = useSeogi((s) => s.config);
  const downloads = useSeogi((s) => s.downloads);
  const downloadHere = useSeogi((s) => s.downloadHere);
  const putOff = useSeogi((s) => s.noticePutOff);
  const putOffNotice = useSeogi((s) => s.putOffNotice);
  const refreshReadiness = useSeogi((s) => s.refreshReadiness);
  const go = useSeogi((s) => s.go);
  const now = useNow(60_000);

  const missing = missingNow({
    config,
    readiness,
    downloads,
    downloadHere,
    putOff,
    now,
  });

  const noAi = missing === "summary";
  useEffect(() => {
    if (!noAi) return;
    const timer = window.setInterval(() => {
      if (!document.hidden) void refreshReadiness();
    }, LOOK_EVERY_MS);
    return () => window.clearInterval(timer);
  }, [noAi, refreshReadiness]);

  if (!missing || !readiness) return null;
  const model = modelFor(missing, readiness);
  const downloading = model !== null && downloads[model] !== undefined;
  const bytes = readiness.speech_model_bytes;
  const size =
    bytes > 0 && !downloading
      ? t("settings.speechSize", {
          gb: gigabytes(bytes),
          minutes: minutesToDownload(bytes),
        })
      : "";

  let title: string;
  let more = "";
  switch (missing) {
    case "speech":
      title = t("missing.speech");
      more = size;
      break;
    case "summary":
      title = t(
        readiness.summary_key_check === "no_credit"
          ? "missing.summaryNoCredit"
          : "missing.summary",
      );
      break;
    case "speakers":
      title = t("missing.speakers");
      break;
    case "betterSpeech": {
      // Someone who chose this model lost it; anyone else is offered the
      // better default.
      const chosen = readiness.speech_model_chosen;
      title = t(chosen ? "speechNotice.chosenMissing" : "speechNotice.title", {
        model: shortModel(readiness.speech_model),
      });
      const standIn = t(
        chosen ? "speechNotice.chosenStandIn" : "speechNotice.standIn",
        { model: shortModel(readiness.speech_model_stand_in ?? "") },
      );
      more = [standIn, size].filter(Boolean).join(" · ");
    }
  }

  return (
    <div
      role="status"
      className="flex flex-wrap items-center gap-x-3 gap-y-1 mb-2 px-3 py-2 rounded-[9px] bg-s1 text-[13.5px]"
    >
      <b>{title}</b>
      {more ? <span className="t3 basis-full order-last">{more}</span> : null}
      <span className="ml-auto flex items-center gap-3">
        {downloading ? null : (
          <button
            type="button"
            className="lnk"
            onClick={() => putOffNotice(missing)}
          >
            {t("speechNotice.later")}
          </button>
        )}
        {model ? (
          <SpeechDownload model={model} solid here />
        ) : (
          <button
            type="button"
            className="btn solid !h-[26px]"
            onClick={() => go({ name: "settings", part: "summary" })}
          >
            {t("missing.openSettings")}
          </button>
        )}
      </span>
    </div>
  );
}
