// Seogi's texts live beside its screens, in Korean and English, as one
// namespace added to the app's i18next instance. Other languages fall back
// to English.

import i18n from "@/i18n";
import en from "./en";
import ko from "./ko";
import { troubleText } from "../lib/trouble";

export const NS = "seogi";

i18n.addResourceBundle("ko", NS, ko, true, true);
i18n.addResourceBundle("en", NS, en, true, true);

// `failed` is "{{reason, trouble}}": whatever the backend's error says, the
// user reads a sentence of ours, never its English (lib/trouble.ts).
i18n.services.formatter?.add("trouble", (value: unknown, lng) => {
  const { key, values } = troubleText(typeof value === "string" ? value : "");
  return i18n.t(key, { ns: NS, lng, ...values });
});

// The app settles its language a moment after it starts. A Korean system
// should not see a flash of English before that.
if (
  navigator.language.toLowerCase().startsWith("ko") &&
  i18n.language !== "ko"
) {
  void i18n.changeLanguage("ko");
}

export default i18n;
