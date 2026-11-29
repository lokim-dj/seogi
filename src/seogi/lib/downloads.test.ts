// Run with: bun src/seogi/lib/downloads.test.ts

import assert from "node:assert/strict";
import type { Result } from "@/bindings";
import { downloading, startDownload } from "./downloads";

const later = <T>(value: T) =>
  new Promise<T>((resolve) => setTimeout(() => resolve(value), 10));

// A second press while one runs joins it: the request is sent once.
{
  let sent = 0;
  const run = () => {
    sent += 1;
    return later<Result<null, string>>({ status: "ok", data: null });
  };
  const first = startDownload("model", run);
  const second = startDownload("model", run);
  assert.equal(second, first);
  assert.equal(downloading("model"), first);
  assert.equal(sent, 1);
  assert.equal(await first, "ok");
  // Ended, so it is no longer under way and the next press starts anew.
  assert.equal(downloading("model"), undefined);
  assert.equal(await startDownload("model", run), "ok");
  assert.equal(sent, 2);
}

// Different names do not join each other.
{
  const a = startDownload("a", () =>
    later<Result<null, string>>({ status: "ok", data: null }),
  );
  const b = startDownload("b", () =>
    later<Result<null, string>>({ status: "ok", data: null }),
  );
  assert.notEqual(a, b);
  await Promise.all([a, b]);
}

// An error answer and a thrown request both end as "failed", and clear.
{
  const answered = startDownload("bad", () =>
    later<Result<null, string>>({ status: "error", error: "offline" }),
  );
  assert.equal(await answered, "failed");
  assert.equal(downloading("bad"), undefined);

  const thrown = startDownload("thrown", () =>
    Promise.reject(new Error("no connection")),
  );
  assert.equal(await thrown, "failed");
  assert.equal(downloading("thrown"), undefined);
}

console.log("downloads: ok");
