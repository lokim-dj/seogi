// Downloads that run as one long request (the minutes model through Ollama,
// the model that tells speakers apart), shared by every screen that offers
// them: a second press, or a second screen, joins the one under way instead
// of starting another. Kept outside the screens so leaving one keeps it.

import type { Result } from "@/bindings";

export type Outcome = "ok" | "failed";

/** The downloads under way, by name. */
const underWay = new Map<string, Promise<Outcome>>();

/** The download named `name` while it runs; `undefined` once it ended. */
export function downloading(name: string): Promise<Outcome> | undefined {
  return underWay.get(name);
}

/** Starts the download named `name`, or joins the one already under way. */
export function startDownload(
  name: string,
  run: () => Promise<Result<null, string>>,
): Promise<Outcome> {
  const going = underWay.get(name);
  if (going) return going;
  const started = run()
    .then((result): Outcome => (result.status === "ok" ? "ok" : "failed"))
    .catch((): Outcome => "failed")
    .finally(() => underWay.delete(name));
  underWay.set(name, started);
  return started;
}
