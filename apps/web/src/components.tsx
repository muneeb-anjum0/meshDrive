import { Component, useRef, type ReactNode } from "react";
import { Box, LoaderCircle, TriangleAlert } from "lucide-react";
import { RequestError } from "./api";
export function Brand() {
  return (
    <div className="brand">
      <span>
        <Box size={25} />
      </span>{" "}
      MeshDrive
    </div>
  );
}
export function Topology() {
  return (
    <svg className="topology" viewBox="0 0 480 300" aria-hidden="true">
      <defs>
        <pattern id="grid" width="32" height="18" patternUnits="userSpaceOnUse">
          <path d="M0 0L32 18M32 0L0 18" stroke="#254264" strokeWidth=".6" />
        </pattern>
        <g id="disk" stroke="#81c0ff" strokeLinejoin="round">
          <path fill="#124995" d="M-54 0v17L0 47 54 17V0" />
          <path fill="#1966cf" d="M-54 0v17L0 47V30Z" />
          <path fill="#3687f6" d="M-54 0L0 -30 54 0 0 30Z" />
          <path stroke="#a7d6ff" strokeWidth="3" d="M-41 16l20 11" />
          <circle cx="40" cy="16" r="2.5" fill="#65ffdd" />
        </g>
        <g id="rack">
          <use href="#disk" />
          <use href="#disk" y="-23" />
          <use href="#disk" y="-46" />
          <path
            d="M-19 -46L0 -57 19 -46 0 -35Z"
            fill="none"
            stroke="white"
            strokeWidth="2"
          />
        </g>
      </defs>
      <rect width="480" height="300" fill="url(#grid)" />
      <path
        d="M88 189L240 104 392 189 240 274Z M240 104V274M88 189H392"
        fill="none"
        stroke="#62c8ff"
        strokeWidth="2"
        strokeDasharray="5 5"
      />
      <use href="#rack" x="240" y="85" />
      <use href="#rack" x="88" y="170" />
      <use href="#rack" x="392" y="170" />
      <g transform="translate(240 189)">
        <circle r="21" fill="#10366a" stroke="#50ceff" />
        <circle r="9" fill="#6cf3d7" />
      </g>
    </svg>
  );
}
export function Loading() {
  return (
    <p role="status">
      <LoaderCircle className="spin" /> Loading…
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
    <div role="alert">
      <TriangleAlert size={18} />
      <span>
        {error instanceof RequestError
          ? error.message
          : "Something went wrong."}
      </span>
      {retry && <button onClick={retry}>Retry</button>}
    </div>
  );
}
export function ConfirmLogout({ confirm }: { confirm: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  return (
    <>
      <button onClick={() => dialog.current?.showModal()}>Sign out</button>
      <dialog ref={dialog} aria-labelledby="confirm">
        <h2 id="confirm">End this session?</h2>
        <p>This signs you out of the console in this browser.</p>
        <form method="dialog">
          <button autoFocus>Cancel</button>
          <button className="primary" onClick={confirm}>
            Sign out
          </button>
        </form>
      </dialog>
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
