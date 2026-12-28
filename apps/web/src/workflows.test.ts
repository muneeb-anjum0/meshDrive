import { expect, it, vi } from "vitest";
import { QueryClient } from "@tanstack/react-query";
import {
  file,
  drain,
  jobDetail,
  transfer,
  uploadStates,
  uuid,
  protection,
} from "./contracts";
import { matchesChange } from "./files";
import { verifyStream, receipt, maxDownload } from "./binary";
import { listing, invalidate } from "./data";
const id = "5fd4dbb3-4773-4312-b138-e3002cdb6b40",
  now = "2026-01-01T00:00:00Z";
const meta = file.parse({
  file_id: id,
  name: "東京",
  size_bytes: 0,
  file_plaintext_digest:
    "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
  chunk_size_bytes: 1024,
  chunk_count: 0,
  effective_replication_factor: 2,
  state: "COMMITTED",
  created_at: now,
  updated_at: now,
  deleted_at: null,
});
it("encodes searches without allowing extra paging parameters", () => {
  expect(listing("files", 10, " +&東京")).toBe(
    "files?limit=10&offset=10&search=+%2B%26%E6%9D%B1%E4%BA%AC",
  );
});
it("invalidates all admin pages without invalidating authentication", async () => {
  const client = new QueryClient();
  for (const key of [
    ["admin", "files?search=x"],
    ["admin", "cluster"],
    ["session"],
  ])
    client.setQueryData(key, 1);
  await invalidate(client);
  expect(
    client
      .getQueryCache()
      .getAll()
      .map((q) => q.state.isInvalidated),
  ).toEqual([true, true, false]);
  client.clear();
});
it("binds rename and logical deletion acknowledgements to identity and state", () => {
  expect(matchesChange(meta, id, "東京")).toBe(true);
  expect(matchesChange(meta, id, "different")).toBe(false);
  expect(matchesChange(meta, "wrong", "東京")).toBe(false);
  expect(matchesChange(meta, id)).toBe(false);
  expect(
    matchesChange({ ...meta, state: "DELETED", deleted_at: now }, id),
  ).toBe(true);
});
it("accepts only matching committed receipts", () => {
  const source = new File([], meta.name);
  expect(receipt(meta, source, "2")).toEqual(meta);
  for (const patch of [
    { state: "PENDING" },
    { effective_replication_factor: 1 },
    { name: "other" },
    { size_bytes: 1 },
    { file_id: "?" },
  ])
    expect(() => receipt({ ...meta, ...patch }, source, "2")).toThrow(
      /uncertain/,
    );
});
function response(body: BodyInit, n = 0) {
  return new Response(body, {
    headers: {
      "Content-Length": String(n),
      "X-MeshDrive-File-Digest": meta.file_plaintext_digest,
    },
  });
}
it("accepts the BLAKE3 empty reference vector", async () => {
  expect((await verifyStream(response(""), meta, vi.fn())).size).toBe(0);
});
it("rejects inconsistent size, excess data and oversized metadata", async () => {
  for (const n of [0, 2, maxDownload + 1])
    await expect(
      verifyStream(response("x", n), { ...meta, size_bytes: n }, vi.fn()),
    ).rejects.toThrow();
});
it("does not trust the digest header alone", async () => {
  await expect(
    verifyStream(response("x", 1), { ...meta, size_bytes: 1 }, vi.fn()),
  ).rejects.toThrow(/Integrity/);
});
it("propagates interrupted streams before offering a save", async () => {
  const body = new ReadableStream({
    start(c) {
      c.error(Error("interrupted"));
    },
  });
  await expect(verifyStream(response(body), meta, vi.fn())).rejects.toThrow(
    /interrupted/,
  );
});
it("requires an explicit drain verdict and a known intent", () => {
  const d = {
    intent: "DRAINING",
    remaining: 1,
    outstanding: 1,
    affected: 1,
    blocked: 1,
    capacity_blocked: 0,
    safe_to_retire: false,
  };
  expect(drain.parse(d).safe_to_retire).toBe(false);
  expect(drain.safeParse({ ...d, intent: "NEW" }).success).toBe(false);
  expect(drain.safeParse({ ...d, safe_to_retire: undefined }).success).toBe(
    false,
  );
});
it("reads flattened blocked jobs and rejects incomplete protection", () => {
  const j = {
    job_id: 1,
    generation_id: id,
    state: "BLOCKED",
    priority: 0,
    reason: "DRAIN",
    attempts: 1,
    created: 1,
    due: 2,
    finished: null,
    last_error: "capacity",
    source: id,
    destination: null,
  };
  expect(jobDetail.parse(j).last_error).toBe("capacity");
  expect(jobDetail.safeParse({ job: j }).success).toBe(false);
  expect(protection.safeParse({ generation_id: id }).success).toBe(false);
  expect(uuid.safeParse("../nodes").success).toBe(false);
});
it("distinguishes every durable transfer state and fails closed on new ones", () => {
  const row = {
    upload_id: id,
    target_file_name: "file",
    expected_size_bytes: null,
    bytes_received: 0,
    committed_file_id: null,
    error_code: null,
    error_message: null,
    created_at: now,
    updated_at: now,
  };
  for (const state of uploadStates)
    expect(transfer.parse({ ...row, state }).state).toBe(state);
  expect(transfer.safeParse({ ...row, state: "FINISHED" }).success).toBe(false);
});
