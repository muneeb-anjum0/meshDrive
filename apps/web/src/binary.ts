import { blake3 } from "@noble/hashes/blake3.js";
import { bytesToHex } from "@noble/hashes/utils.js";
import { file, type FileMetadata } from "./contracts";
import { normalize, RequestError } from "./api";
export const maxDownload = 64 * 1024 * 1024;
export function receipt(body: unknown, source: File, rf: string) {
  const result = file.safeParse(body);
  if (
    !result.success ||
    result.data.state !== "COMMITTED" ||
    result.data.name !== source.name ||
    result.data.size_bytes !== source.size ||
    (rf && result.data.effective_replication_factor < Number(rf))
  )
    throw new RequestError("uncertain");
  return result.data;
}
export function send(
  source: File,
  rf: string,
  signal: AbortSignal,
  progress: (stage: string, n: number) => void,
) {
  return new Promise<FileMetadata>((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open("POST", "/browser/files");
    xhr.timeout = 600000;
    xhr.setRequestHeader("X-MeshDrive-Browser", "1");
    xhr.setRequestHeader(
      "X-File-Name-Hex",
      bytesToHex(new TextEncoder().encode(source.name)),
    );
    xhr.setRequestHeader("X-Expected-Size", String(source.size));
    if (rf) xhr.setRequestHeader("X-Replication-Factor", rf);
    xhr.upload.onprogress = (e) => progress("Sending", e.loaded);
    xhr.upload.onload = () => progress("Awaiting acknowledgement", source.size);
    xhr.onerror =
      xhr.onabort =
      xhr.ontimeout =
        () => reject(new RequestError("uncertain"));
    xhr.responseType = "json";
    xhr.onload = () => {
      if (xhr.status !== 201 && xhr.status !== 200) {
        reject(normalize(xhr.status, xhr.response, true));
        return;
      }
      try {
        resolve(receipt(xhr.response, source, rf));
      } catch (e) {
        reject(e);
      }
    };
    const stop = () => xhr.abort();
    signal.throwIfAborted();
    signal.addEventListener("abort", stop, { once: true });
    xhr.onloadend = () => signal.removeEventListener("abort", stop);
    progress("Sending", 0);
    xhr.send(source);
  });
}
export async function verifyStream(
  response: Response,
  meta: FileMetadata,
  progress: (n: number) => void,
) {
  if (
    meta.size_bytes > maxDownload ||
    !response.body ||
    response.headers.get("content-length") !== String(meta.size_bytes) ||
    response.headers.get("x-meshdrive-file-digest") !==
      meta.file_plaintext_digest
  ) {
    await response.body?.cancel();
    throw new RequestError("invalid");
  }
  const reader = response.body.getReader();
  const chunks: BlobPart[] = [];
  const hash = blake3.create();
  let n = 0;
  try {
    while (true) {
      const part = await reader.read();
      if (part.done) break;
      n += part.value.byteLength;
      if (n > meta.size_bytes) throw new RequestError("invalid");
      hash.update(part.value);
      chunks.push(new Uint8Array(part.value));
      progress(n);
    }
    if (
      n !== meta.size_bytes ||
      bytesToHex(hash.digest()) !== meta.file_plaintext_digest
    )
      throw new RequestError("integrity");
    return new Blob(chunks, { type: "application/octet-stream" });
  } finally {
    await reader.cancel().catch(() => undefined);
    hash.destroy();
  }
}
export async function receive(
  meta: FileMetadata,
  signal: AbortSignal,
  progress: (n: number) => void,
) {
  const response = await fetch("/browser/files/" + meta.file_id + "/download", {
    signal: AbortSignal.any([signal, AbortSignal.timeout(600000)]),
    mode: "same-origin",
    redirect: "error",
    cache: "no-store",
    headers: { "X-MeshDrive-Browser": "1" },
  });
  if (response.status !== 200) throw normalize(response.status, null, false);
  const blob = await verifyStream(response, meta, progress);
  signal.throwIfAborted();
  const link = document.createElement("a");
  link.download = meta.name.replace(
    /[\\/:*?"<>|\u202a-\u202e\u2066-\u2069]/g,
    "_",
  );
  link.href = URL.createObjectURL(blob);
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
}
