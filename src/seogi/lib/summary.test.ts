// bun src/seogi/lib/summary.test.ts

import assert from "node:assert/strict";
import type { Provider, Readiness } from "@/bindings";
import { isCloudModel, modelOptions } from "./summary";

// https://docs.ollama.com/cloud/models: through a local Ollama a cloud model
// has the `cloud` tag, older ones a `-cloud` tag.
for (const name of ["gemma4:cloud", "gpt-oss:120b-cloud", "X:480B-CLOUD"]) {
  assert.equal(isCloudModel(name), true, name);
}
for (const name of ["gemma3:12b", "cloudy:7b", "gemma3", "qwen3:latest"]) {
  assert.equal(isCloudModel(name), false, name);
}

// A cloud model saved before is shown for what it is, not as one to install.
const readiness = { ollama_models: ["gemma3:12b"] } as unknown as Readiness;
const saved: Provider = {
  kind: "ollama",
  base_url: "http://localhost:11434",
  model: "gemma4:cloud",
};
const options = modelOptions(saved, readiness);
assert.deepEqual(
  options.map((option) => [option.id, option.aboutKey]),
  [
    ["gemma3:12b", "settings.models.local"],
    ["gemma4:cloud", "settings.models.cloud"],
  ],
);

console.log("summary: ok");
