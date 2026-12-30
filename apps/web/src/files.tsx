import { useRef, useState } from "react";
import { Link, useSearchParams } from "react-router";
import { Download, FileText, Plus, Search } from "lucide-react";
import {
  Disk,
  Loading,
  Action,
  Code,
  Dialog,
  Empty,
  Facts,
  Pager,
  Refresh,
  Result,
  Status,
  Title,
} from "./components";
import {
  file,
  files,
  inspection,
  verification,
  uuid,
  type FileMetadata,
} from "./contracts";
import { listing, read, useData, usePage } from "./data";
import { bytes, copies, date } from "./format";
import { UploadDialog, useQueue } from "./queue";
import { maxDownload } from "./binary";
import { RequestError } from "./api";
export function matchesChange(d: FileMetadata, id: string, name?: string) {
  return (
    d.file_id === id &&
    (name === undefined
      ? d.state === "DELETED" && !!d.deleted_at
      : d.state === "COMMITTED" && d.name === name)
  );
}
function DownloadFile({ data }: { data: FileMetadata }) {
  const { download, tasks } = useQueue();
  const large = data.size_bytes > maxDownload;
  const busy = tasks.some(
    (t) => !t.done && t.direction === "Download" && t.name === data.name,
  );
  return large ? (
    <small>Over 64 MiB · use CLI download</small>
  ) : (
    <button disabled={busy} onClick={() => download(data)}>
      <Download />
      {busy ? "Receiving…" : "Download"}
    </button>
  );
}
function FileDetails({
  id,
  close,
  notify,
}: {
  id: string;
  close: () => void;
  notify: (s: string) => void;
}) {
  const path = "files/" + id;
  const q = useData(
    path,
    inspection.refine((d) => d.file.file_id === id),
  );
  const [action, set] = useState<"Rename" | "Delete" | null>(null);
  const verify = useData(
    path + "/verify",
    verification.refine((d) => d.file_id === id),
    false,
  );
  return (
    <Dialog title="File details" close={close}>
      <Result q={q}>
        {({ file: f, manifest_entries: entries, manifest_truncated }) => (
          <>
            <h3>{f.name}</h3>
            <details>
              <summary>Technical file details</summary>
              <Facts
                rows={{
                  "File ID": <Code value={id} />,
                  State: <Status value={f.state} />,
                  Size: bytes(f.size_bytes),
                  Created: date(f.created_at),
                  Updated: date(f.updated_at),
                  Replication: copies(f.effective_replication_factor),
                  Chunks: f.chunk_count,
                  "Chunk size": bytes(f.chunk_size_bytes),
                  BLAKE3: <Code value={f.file_plaintext_digest} />,
                }}
              />
            </details>
            <p>
              {bytes(f.size_bytes)} · {f.effective_replication_factor} copies
              requested
            </p>
            <p>
              Select Verify file to check that every part has enough readable
              copies.
            </p>
            {f.state === "COMMITTED" && (
              <div className="actions">
                <DownloadFile data={f} />
                <button
                  disabled={verify.isFetching}
                  onClick={() => verify.refetch()}
                >
                  Verify file
                </button>
                <button onClick={() => set("Rename")}>Rename</button>
                <button className="danger" onClick={() => set("Delete")}>
                  Delete
                </button>
              </div>
            )}
            {verify.isFetching ? (
              <Loading />
            ) : !verify.isPending ? (
              <Result q={verify}>
                {(v) => (
                  <section aria-live="polite">
                    <h3>
                      {v.status === "VALID"
                        ? "File checked successfully"
                        : "File needs attention"}
                    </h3>
                    <p>
                      {v.replicas.verified} verified part copies. Required
                      copies per part: {f.effective_replication_factor}. This
                      check covers every part of the file.
                    </p>
                    <small>
                      Checked {new Date(verify.dataUpdatedAt).toLocaleString()}
                    </small>
                    <p>{v.message}</p>
                    <Facts
                      rows={{
                        "Chunks verified":
                          v.verified_chunks + " / " + v.total_chunks,
                        "Verified replicas": v.replicas.verified,
                        Unreachable: v.replicas.unreachable,
                        Missing: v.replicas.missing,
                        Corrupt: v.replicas.corrupt,
                        "Authentication failed":
                          v.replicas.authentication_failed,
                        Unknown: v.replicas.unknown,
                        "Below requirement": v.replicas.below_requirement,
                      }}
                    />
                  </section>
                )}
              </Result>
            ) : null}
            {entries.length > 0 && (
              <details>
                <summary>Manifest · {entries.length} entries</summary>
                {entries.map((e) => (
                  <div key={e.chunk_index} className="entryRow">
                    <small>
                      Chunk {e.chunk_index} · {bytes(e.plaintext_length)} at
                      offset {e.plaintext_offset}
                    </small>
                    <Link to={"/repairs?generation=" + e.generation_id}>
                      Inspect protection
                    </Link>
                    <Code value={e.generation_id} />
                  </div>
                ))}
                {manifest_truncated && (
                  <p>Coordinator returned a partial manifest.</p>
                )}
              </details>
            )}
            {action && (
              <Action
                title={action + " file"}
                label={action === "Delete" ? "Delete logically" : "Save name"}
                danger={action === "Delete"}
                close={() => set(null)}
                run={async (data, signal) => {
                  const name =
                    action === "Rename" ? String(data.get("name")) : undefined;
                  const changed = await read(
                    path,
                    file,
                    signal,
                    name === undefined ? "DELETE" : "PATCH",
                    name === undefined ? undefined : { name },
                  );
                  if (!matchesChange(changed, id, name))
                    throw new RequestError("uncertain");
                  notify(
                    name === undefined
                      ? "Removed from the file listing: " + f.name
                      : "Renamed to " + name + " · " + changed.file_id,
                  );
                  close();
                }}
              >
                <b>{f.name}</b>
                <code>{id}</code>
                {action === "Rename" ? (
                  <label>
                    New filename
                    <input
                      name="name"
                      defaultValue={f.name}
                      required
                      maxLength={255}
                    />
                  </label>
                ) : (
                  <p>
                    This removes the file from the logical listing. Physical
                    chunks may remain stored and shared content may still be
                    referenced. This does not erase physical data.
                  </p>
                )}
              </Action>
            )}
          </>
        )}
      </Result>
    </Dialog>
  );
}
export function Files() {
  const [params, set] = useSearchParams();
  const id = params.get("id");
  const quickPicker = useRef<HTMLInputElement>(null);
  const quickQueue = useQueue();
  const [term, type] = useState("");
  const [search, filter] = useState("");
  const [sort, order] = useState("");
  const [message, notify] = useState("");
  const { offset, setOffset } = usePage();
  const query = useData(listing("files", offset, search), files);
  function close() {
    set({});
  }
  return (
    <>
      <Title name="Files" summary="Your files, together in one place.">
        <Refresh />
        <button
          className="primary"
          onClick={() => quickPicker.current?.click()}
        >
          <Plus />
          Upload files
        </button>
      </Title>
      <input
        hidden
        type="file"
        multiple
        ref={quickPicker}
        aria-label="Upload files directly"
        onChange={(e) => {
          if (e.target.files) quickQueue.upload(Array.from(e.target.files), "");
          e.target.value = "";
        }}
      />
      <section
        className="drive-drop"
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => {
          e.preventDefault();
          quickQueue.upload(Array.from(e.dataTransfer.files), "");
        }}
      >
        <Disk />
        <h2>A little space for everything.</h2>
        <p>Drop files here to upload, or choose Upload files above.</p>
        <small>Keep this tab open until your upload finishes.</small>
      </section>
      {message && (
        <div role="status" className="notice good">
          {message}
        </div>
      )}
      <div className="bar">
        <form
          className="actions"
          onSubmit={(e) => {
            e.preventDefault();
            setOffset(0);
            filter(term);
          }}
        >
          <input
            type="search"
            aria-label="Search filenames"
            value={term}
            placeholder="Search filenames"
            onChange={(e) => type(e.target.value)}
          />
          <button>
            <Search />
            Search
          </button>
          {search && (
            <button
              type="button"
              onClick={() => {
                type("");
                filter("");
                setOffset(0);
              }}
            >
              Clear
            </button>
          )}
        </form>
        <label className="choice">
          Sort page
          <select value={sort} onChange={(e) => order(e.target.value)}>
            <option value="">Server order</option>
            <option value="name">Name A–Z</option>
            <option value="size">Largest first</option>
          </select>
        </label>
      </div>
      <Result q={query}>
        {(data) => (
          <>
            {data.files.length ? (
              <div className="table">
                <table aria-label="Files">
                  <thead>
                    <tr>
                      {["Filename", "Size", "State", "Created", "Actions"].map(
                        (k) => (
                          <th key={k}>{k}</th>
                        ),
                      )}
                    </tr>
                  </thead>
                  <tbody>
                    {[...data.files]
                      .sort((a, b) =>
                        sort === "size"
                          ? b.size_bytes - a.size_bytes
                          : sort
                            ? a.name.localeCompare(b.name)
                            : 0,
                      )
                      .map((f) => (
                        <tr key={f.file_id}>
                          <td data-label="Filename">
                            <button
                              className="link"
                              onClick={() => set({ id: f.file_id })}
                            >
                              <FileText />
                              <span className="filename" title={f.name}>
                                {f.name}
                              </span>
                            </button>
                          </td>
                          <td data-label="Size">{bytes(f.size_bytes)}</td>

                          <td data-label="State">
                            <Status value={f.state} />
                          </td>
                          <td data-label="Created">{date(f.created_at)}</td>
                          <td data-label="Actions">
                            <DownloadFile data={f} />
                          </td>
                        </tr>
                      ))}
                  </tbody>
                </table>
              </div>
            ) : (
              <Empty
                title={
                  search
                    ? "No matching files"
                    : offset
                      ? "No files on this page"
                      : "No files stored"
                }
              >
                {search
                  ? "Try another name or clear your search."
                  : offset
                    ? "Return to the previous page."
                    : "Choose Upload files to get started."}
              </Empty>
            )}
            <Pager page={data} set={setOffset} />
          </>
        )}
      </Result>
      <small>
        Select a filename to rename, check or delete it. Browser downloads
        support files up to 64 MiB.
      </small>
      {params.has("upload") && <UploadDialog close={close} />}
      {id &&
        (uuid.safeParse(id).success ? (
          <FileDetails key={id} id={id} close={close} notify={notify} />
        ) : (
          <p role="alert">Invalid file identifier.</p>
        ))}
    </>
  );
}
