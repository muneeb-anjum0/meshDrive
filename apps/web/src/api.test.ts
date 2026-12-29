import { afterEach, expect, it, vi } from "vitest";
import { api, normalize } from "./api";
import { isCluster, isSession } from "./contracts";
import {
  bytes,
  copies,
  date,
  duration,
  identifier,
  uploadState,
} from "./format";
afterEach(() => {
  vi.unstubAllGlobals();
});
it("rejects incomplete counts or invalid session leases", () => {
  expect(isCluster({ total_nodes: 0 })).toBe(false);
  expect(isSession({ remaining_ms: -1 })).toBe(false);
  expect(isSession({ remaining_ms: 1 })).toBe(true);
});
it("preserves error categories without reflecting diagnostics", () => {
  const problem = normalize(
    507,
    { error: { code: "INSUFFICIENT_CAPACITY", message: "private" } },
    true,
  );
  expect(problem.kind).toBe("capacity");
  expect(problem.code).toBe("INSUFFICIENT_CAPACITY");
  expect(problem.message).not.toContain("private");
  expect(normalize(401, null, false).kind).toBe("expired");
  expect(normalize(503, null, false).kind).toBe("unavailable");
  expect(normalize(409, null, true).kind).toBe("conflict");
});
it("reports invalid success bodies", async () => {
  vi.stubGlobal("fetch", async () => Response.json({}));
  await expect(api.cluster(new AbortController().signal)).rejects.toMatchObject(
    { kind: "invalid" },
  );
});
it("never replays a mutation after interruption", async () => {
  const fetcher = vi.fn().mockRejectedValue(new TypeError());
  vi.stubGlobal("fetch", fetcher);
  await expect(api.logout(new AbortController().signal)).rejects.toMatchObject({
    kind: "uncertain",
  });
  expect(fetcher).toHaveBeenCalledTimes(1);
});
it("propagates read cancellation", async () => {
  const signal = AbortSignal.abort();
  vi.stubGlobal("fetch", async () => signal.throwIfAborted());
  await expect(api.session(signal)).rejects.toMatchObject({
    name: "AbortError",
  });
});
it("formats metadata without fabricating values", () => {
  expect(bytes(1024)).toBe("1 KiB");
  expect(bytes(-1)).toBe("Unknown");
  expect(copies(2)).toBe("RF 2");
  expect(duration(61)).toBe("1m 1s");
  expect(date("bad")).toBe("Unknown");
  expect(identifier("12345678901234567")).toBe("12345678…4567");
});
it("requires acknowledgement and preserves cancellation uncertainty", () => {
  expect(uploadState(false, false, true)).toBe("cancelled locally");
  expect(uploadState(true, false, true)).toBe("outcome uncertain");
  expect(uploadState(true, false, false)).toBe("awaiting acknowledgement");
  expect(uploadState(true, true, false)).toBe("committed");
});
it("keeps writes same-origin with an origin-only referrer in Firefox", async () => {
  const fetcher = vi.fn().mockResolvedValue(Response.json({ remaining_ms: 0 }));
  vi.stubGlobal("fetch", fetcher);
  await api.logout(new AbortController().signal);
  expect(fetcher).toHaveBeenCalledWith(
    "/browser/session",
    expect.objectContaining({
      method: "DELETE",
      mode: "same-origin",
      redirect: "error",
      referrerPolicy: "strict-origin",
    }),
  );
});
it("explains duplicate registration and ambiguous connectivity without reflecting diagnostics", async () => {
  const { request } = await import("./api");
  for (const [status, kind] of [
    [400, "registration"],
    [409, "identity"],
    [503, "enrollmentUnknown"],
  ] as const) {
    const fetcher = vi
      .fn()
      .mockResolvedValue(
        Response.json({ error: { message: "private" } }, { status }),
      );
    vi.stubGlobal("fetch", fetcher);
    await expect(
      request(
        "nodes",
        (data): data is string => typeof data === "string",
        new AbortController().signal,
        "POST",
      ),
    ).rejects.toMatchObject({ kind });
    expect(fetcher).toHaveBeenCalledOnce();
  }
});
