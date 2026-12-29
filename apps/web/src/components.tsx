import {
  Component,
  useRef,
  useState,
  useEffect,
  useId,
  type ReactNode,
  type FormEvent,
} from "react";
import {
  TriangleAlert,
  X,
  Copy,
  RefreshCw,
  ChevronLeft,
  ChevronRight,
  Check,
} from "lucide-react";
import { useQueryClient, type UseQueryResult } from "@tanstack/react-query";
import { RequestError } from "./api";
import { invalidate } from "./data";
import type { Page } from "./contracts";
export function Brand() {
  return (
    <div className="brand">
      <svg viewBox="0 0 30 30" width="30" aria-hidden="true">
        <path
          fill="currentColor"
          d="M0 6h6v6H0zm6-6h6v6H6zm12 0h6v6h-6zm6 6h6v6h-6zM0 14h6v12H0zm8-6h5v5H8zm9 0h5v5h-5zm-5 7h6v6h-6zm12-1h6v12h-6z"
        />
      </svg>{" "}
      MeshDrive
    </div>
  );
}
// Decorative storage glyph. Its number of layers is independent of replica counts.
export function Disk({ mini = false }: { mini?: boolean }) {
  return (
    <svg
      viewBox="0 0 96 84"
      className={mini ? "disk mini" : "disk"}
      aria-hidden="true"
      shapeRendering="crispEdges"
    >
      {[30, 15, 0].map((y, i) => (
        <g key={y} transform={"translate(0 " + y + ")"}>
          <path fill="#2946bb" d="M10 14h76v25h-5v4H15v-4h-5z" />
          <path
            fill={i === 2 ? "#8099ff" : "#718aff"}
            d="M10 13h5V8h6V3h54v5h6v5h5v12H10z"
          />
          <path fill="#4364ec" d="M10 24h76v11h-5v4H15v-4h-5z" />
          <path fill="#fff" d="M18 28h4v4h-4zm8 0h4v4h-4zM56 28h20v3H56z" />
        </g>
      ))}
      <path fill="#c9d4ff" d="M36 8h24v4h4v5H32v-5h4z" />
    </svg>
  );
}
export function Loading() {
  return (
    <p role="status" className="loading">
      <i aria-hidden="true" /> Loading…
    </p>
  );
}
export function Failure({
  error,
  retry,
}: {
  error: unknown;
  retry?: () => void;
}) {
  return (
    <div role="alert" className="notice error">
      <TriangleAlert size={17} />
      <span>
        {error instanceof RequestError
          ? error.message
          : "Something went wrong."}
      </span>
      {retry && <button onClick={retry}>Retry</button>}
    </div>
  );
}
export function Result<T>({
  q,
  children,
}: {
  q: UseQueryResult<T>;
  children: (data: T) => ReactNode;
}) {
  if (q.isError) return <Failure error={q.error} retry={() => q.refetch()} />;
  if (!q.isSuccess) return <Loading />;
  return children(q.data);
}
export function Empty({
  title,
  children,
}: {
  title: string;
  children: ReactNode;
}) {
  return (
    <div className="empty">
      <Disk mini />
      <h3>{title}</h3>
      <p>{children}</p>
    </div>
  );
}
export function Title({
  name,
  summary,
  children,
}: {
  name: string;
  summary: string;
  children?: ReactNode;
}) {
  return (
    <div className="title">
      <div>
        <h1>{name}</h1>
        <p>{summary}</p>
      </div>
      <div className="actions">{children}</div>
    </div>
  );
}
export function Refresh() {
  const client = useQueryClient();
  const [busy, set] = useState(false);
  return (
    <button
      disabled={busy}
      onClick={async () => {
        set(true);
        try {
          await invalidate(client);
        } finally {
          set(false);
        }
      }}
    >
      <RefreshCw />
      {busy ? "Refreshing…" : "Refresh"}
    </button>
  );
}
export function Status({ value }: { value: string }) {
  const tone =
    /^(HEALTHY|ACTIVE|COMPLETED|VALID|COMMITTED|PROTECTED|CONNECTED)$/.test(
      value,
    )
      ? "good"
      : /CORRUPT|FAILED|MISSING|INCONSISTENT|BLOCKED|NO_INTACT/.test(value)
        ? "bad"
        : /DRAIN|OFFLINE|UNAVAILABLE|UNREACHABLE|PENDING|RETRY|DEGRADED|UNKNOWN/.test(
              value,
            )
          ? "warn"
          : "neutral";
  return (
    <span className={"badge " + tone}>
      {value.toLowerCase().replaceAll("_", " ")}
    </span>
  );
}
export function Facts({ rows }: { rows: Record<string, ReactNode> }) {
  return (
    <dl>
      {Object.entries(rows).map(([k, v]) => (
        <div key={k}>
          <dt>{k}</dt>
          <dd>{v ?? "Not reported"}</dd>
        </div>
      ))}
    </dl>
  );
}
export function Code({ value }: { value: string }) {
  const [message, set] = useState("");
  return (
    <span className="code">
      <code>{value}</code>
      <button
        type="button"
        aria-label={"Copy " + value}
        title="Copy"
        className="icon ghost"
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(value);
            set("Copied");
          } catch {
            set("Select and copy manually");
          }
        }}
      >
        {message === "Copied" ? <Check /> : <Copy />}
      </button>
      <small role="status">{message}</small>
    </span>
  );
}
export function Pager({ page, set }: { page: Page; set: (n: number) => void }) {
  return (
    <div className="pager">
      <span>
        {page.offset < page.total ? page.offset + 1 : 0}–
        {Math.min(page.total, page.offset + page.limit)} of {page.total}
      </span>
      <button
        disabled={!page.offset}
        onClick={() => set(Math.max(0, page.offset - page.limit))}
      >
        <ChevronLeft />
        Previous
      </button>
      <button
        disabled={page.offset + page.limit >= page.total}
        onClick={() => set(page.offset + page.limit)}
      >
        Next
        <ChevronRight />
      </button>
    </div>
  );
}
export function Dialog({
  title,
  close,
  children,
  busy = false,
}: {
  title: string;
  close: () => void;
  children: ReactNode;
  busy?: boolean;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    const el = ref.current!;
    const previous = document.activeElement;
    el.showModal();
    return () => {
      el.close();
      if (previous instanceof HTMLElement && previous.isConnected)
        previous.focus();
    };
  }, []);
  return (
    <dialog
      ref={ref}
      aria-labelledby={id}
      onCancel={(e) => {
        e.preventDefault();
        if (!busy) close();
      }}
    >
      <div className="bar">
        <h2 id={id}>{title}</h2>
        <button
          className="icon ghost"
          type="button"
          aria-label="Close dialog"
          disabled={busy}
          onClick={close}
        >
          <X />
        </button>
      </div>
      {children}
    </dialog>
  );
}
export function Action({
  title,
  label,
  close,
  run,
  children,
  danger = false,
}: {
  title: string;
  label: string;
  close: () => void;
  run: (data: FormData, signal: AbortSignal) => Promise<void>;
  children: ReactNode;
  danger?: boolean;
}) {
  const client = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const active = useRef<AbortController | null>(null);
  useEffect(() => () => active.current?.abort(), []);
  const uncertain =
    error instanceof RequestError &&
    (error.kind === "uncertain" || error.kind === "enrollmentUnknown");
  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (active.current || uncertain) return;
    const controller = new AbortController();
    active.current = controller;
    setBusy(true);
    setError(null);
    try {
      await run(new FormData(e.currentTarget), controller.signal);
      void invalidate(client);
      close();
    } catch (ex) {
      if (ex instanceof RequestError && ex.kind === "expired")
        client.setQueryData(["session"], null);
      setError(ex);
    } finally {
      active.current = null;
      setBusy(false);
    }
  }
  return (
    <Dialog title={title} close={close} busy={busy}>
      <form onSubmit={submit}>
        <fieldset disabled={busy || uncertain}>{children}</fieldset>
        {!!error && <Failure error={error} />}
        <footer>
          <button type="button" autoFocus disabled={busy} onClick={close}>
            {uncertain ? "Acknowledge" : "Cancel"}
          </button>
          <button
            className={danger ? "danger" : "primary"}
            disabled={busy || uncertain}
          >
            {busy ? "Submitting…" : label}
          </button>
        </footer>
      </form>
    </Dialog>
  );
}
export function ConfirmLogout({ confirm }: { confirm: () => void }) {
  const [open, set] = useState(false);
  return (
    <>
      <button className="ghost" onClick={() => set(true)}>
        Sign out
      </button>
      {open && (
        <Dialog title="End this session?" close={() => set(false)}>
          <p>This signs you out in this browser.</p>
          <footer>
            <button
              ref={(el) => {
                if (el) queueMicrotask(() => el.focus());
              }}
              onClick={() => set(false)}
            >
              Cancel
            </button>
            <button className="primary" onClick={confirm}>
              Sign out
            </button>
          </footer>
        </Dialog>
      )}
    </>
  );
}
export class Boundary extends Component<{ children: ReactNode }> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    return this.state.failed ? (
      <Failure error={null} retry={() => location.reload()} />
    ) : (
      this.props.children
    );
  }
}
