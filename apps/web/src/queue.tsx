import {
  useEffect,
  useContext,
  createContext,
  useState,
  useRef,
  type ReactNode,
} from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Link } from "react-router";
import { Upload } from "lucide-react";
import { Dialog } from "./components";
import { RequestError } from "./api";
import { invalidate } from "./data";
import { bytes } from "./format";
import { maxDownload, receive, send } from "./binary";
import type { FileMetadata } from "./contracts";

interface Task {
  id: string;
  name: string;
  size: number;
  direction: "Upload" | "Download";
  stage: string;
  sent: number;
  controller: AbortController;
  done?: boolean;
  warning?: boolean;
  fileId?: string;
}
interface Queue {
  tasks: Task[];
  upload: (files: File[], rf: string) => void;
  download: (file: FileMetadata) => void;
  dismiss: (id: string) => void;
}
const Context = createContext<Queue | null>(null);
export function useQueue() {
  return useContext(Context)!;
}
export function TransferProvider({ children }: { children: ReactNode }) {
  const [tasks, set] = useState<Task[]>([]);
  const client = useQueryClient();
  const active = useRef(new Set<AbortController>());
  const chain = useRef(Promise.resolve());
  useEffect(() => {
    const running = active.current;
    return () => running.forEach((c) => c.abort());
  }, []);
  function enqueue(source: File | FileMetadata, rf = "") {
    const upload = source instanceof File;
    if (!upload && source.size_bytes > maxDownload) return;
    const controller = new AbortController();
    const task: Task = {
      id: crypto.randomUUID(),
      name: source.name,
      size: upload ? source.size : source.size_bytes,
      direction: upload ? "Upload" : "Download",
      stage: "Preparing",
      sent: 0,
      controller,
    };
    active.current.add(controller);
    set((old) => [...old, task]);
    function update(change: Partial<Task>) {
      set((old) =>
        old.map((t) => (t.id === task.id ? { ...t, ...change } : t)),
      );
    }
    const { signal } = controller;
    signal.addEventListener("abort", () => update({ stage: "Stopping…" }), {
      once: true,
    });
    chain.current = chain.current.then(async () => {
      let dispatched = false;
      try {
        signal.throwIfAborted();
        if (source instanceof File) {
          const meta = await send(source, rf, signal, (stage, sent) => {
            dispatched = true;
            update({ stage, sent });
          });
          update({
            stage: "Committed",
            sent: source.size,
            fileId: meta.file_id,
          });
          void invalidate(client);
        } else {
          update({ stage: "Receiving" });
          await receive(source, signal, (sent) => update({ sent }));
          update({ stage: "BLAKE3 verified · Save requested" });
        }
      } catch (e) {
        const problem = e instanceof RequestError ? e : undefined;
        if (problem?.kind === "expired") client.setQueryData(["session"], null);
        const uncertain =
          dispatched && (!problem || problem.kind === "uncertain");
        const stage = uncertain
          ? "Outcome uncertain. Check transfer records and file details before resubmitting. No upload ID was returned."
          : signal.aborted
            ? "Cancelled locally"
            : "Failed · " + (problem?.message ?? "Transfer interrupted");
        update({ stage, warning: !signal.aborted || uncertain });
        if (uncertain) void invalidate(client);
      } finally {
        active.current.delete(controller);
        update({ done: true });
      }
    });
  }
  const queue: Queue = {
    tasks,
    download: (file) => enqueue(file),
    upload: (files, rf) => files.forEach((f) => enqueue(f, rf)),
    dismiss: (id) => set((old) => old.filter((t) => t.id !== id)),
  };
  return <Context.Provider value={queue}>{children}</Context.Provider>;
}
export function LocalTasks() {
  const { tasks, dismiss } = useQueue();
  if (!tasks.length) return null;
  return (
    <section className="panel">
      <div className="bar">
        <h2>Browser transfers</h2>
        <Link to="/transfers">Coordinator records</Link>
      </div>
      {tasks.map((t) => (
        <div key={t.id} className="task">
          <div>
            <b>{t.name}</b>
            <small>
              {t.direction} · {bytes(t.sent)} of {bytes(t.size)}
            </small>
            <span role="status" className={t.warning ? "warn" : ""}>
              {t.stage}
            </span>{" "}
            {t.fileId && <Link to={"/files?id=" + t.fileId}>Inspect file</Link>}
          </div>
          {t.done ? (
            <button onClick={() => dismiss(t.id)}>
              {t.warning ? "Acknowledge" : "Dismiss"}
            </button>
          ) : (
            <button onClick={() => t.controller.abort()}>Cancel</button>
          )}
        </div>
      ))}
    </section>
  );
}
export function UploadDialog({ close }: { close: () => void }) {
  const [files, set] = useState<File[]>([]);
  const [rf, select] = useState("");
  const { upload } = useQueue();
  const picker = useRef<HTMLInputElement>(null);
  function add(list: FileList | null) {
    if (list) set((old) => old.concat(Array.from(list)));
  }
  return (
    <Dialog title="Upload files" close={close}>
      <div
        className="drop"
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => {
          e.preventDefault();
          add(e.dataTransfer.files);
        }}
      >
        <Upload />
        <h3>Drop files here</h3>
        <button onClick={() => picker.current?.click()}>Choose files</button>
        <input
          type="file"
          multiple
          hidden
          ref={picker}
          aria-label="Select files"
          onChange={(e) => {
            add(e.target.files);
            e.target.value = "";
          }}
        />
      </div>
      {files.map((f, i) => (
        <div className="task" key={i}>
          <b>{f.name}</b>
          <small>{bytes(f.size)}</small>
          <button onClick={() => set(files.filter((_, j) => j !== i))}>
            Remove
          </button>
        </div>
      ))}
      <label>
        Replication factor
        <select value={rf} onChange={(e) => select(e.target.value)}>
          <option value="">Cluster default</option>
          {[1, 2, 3, 4, 5].map((n) => (
            <option key={n} value={n}>
              RF {n}
            </option>
          ))}
        </select>
      </label>
      <p>
        Copies on distinct eligible nodes. Sending all bytes does not confirm
        storage. Keep this tab open until the coordinator responds.
      </p>
      <footer>
        <button disabled={!files.length} onClick={() => set([])}>
          Clear queue
        </button>
        <button
          className="primary"
          disabled={!files.length}
          onClick={() => {
            upload(files, rf);
            close();
          }}
        >
          Start upload
        </button>
      </footer>
    </Dialog>
  );
}
