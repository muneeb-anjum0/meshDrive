import { isCluster, isSession, object } from "./contracts";
const messages = {
  input: "Check the supplied values.",
  cookie:
    "Session not restored. Check that cookies are enabled and sign in again.",
  credentials: "Invalid administrator token.",
  expired: "Session expired. Sign in again.",
  denied: "Request refused. Check the console origin.",
  missing: "Resource not found.",
  conflict: "State changed. Refresh before continuing.",
  capacity: "Insufficient storage capacity.",
  unavailable: "Coordinator unavailable. Try again.",
  network: "Connection interrupted. Check the coordinator.",
  timeout: "Request timed out.",
  invalid: "Unexpected coordinator response.",
  uncertain:
    "Coordinator did not confirm the request. Reload to check your session before trying again.",
  unexpected: "Coordinator request failed.",
};
type Kind = keyof typeof messages;
export class RequestError extends Error {
  constructor(
    readonly kind: Kind,
    readonly status?: number,
    readonly code?: string,
  ) {
    super(messages[kind]);
  }
}
export function normalize(
  status: number,
  body: unknown,
  mutation: boolean,
  login = false,
) {
  const code =
    object(body) &&
    object(body.error) &&
    typeof body.error.code === "string" &&
    /^[A-Z_]{1,64}$/.test(body.error.code)
      ? body.error.code
      : undefined;
  const mapping: Record<number, Kind> = {
    400: "input",
    401: login ? "credentials" : "expired",
    403: "denied",
    404: "missing",
    408: "timeout",
    409: "conflict",
    413: "input",
    422: "input",
    502: "unavailable",
    503: "unavailable",
    504: "unavailable",
    507: "capacity",
  };
  const ambiguous =
    mutation && (status === 408 || (status >= 500 && status !== 507));
  return new RequestError(
    ambiguous ? "uncertain" : (mapping[status] ?? "unexpected"),
    status,
    code,
  );
}
async function request<T>(
  path: "session" | "cluster",
  validate: (x: unknown) => x is T,
  signal: AbortSignal,
  method = "GET",
  token?: string,
) {
  const mutation = method !== "GET";
  const deadline = AbortSignal.timeout(10000);
  try {
    const headers = new Headers({ "X-MeshDrive-Browser": "1" });
    if (token) headers.set("Authorization", "Bearer " + token);
    const r = await fetch("/browser/" + path, {
      method,
      headers,
      mode: "same-origin",
      credentials: "same-origin",
      redirect: "error",
      cache: "no-store",
      signal: AbortSignal.any([signal, deadline]),
    });
    let body: unknown;
    try {
      body = await r.json();
    } catch (e) {
      if (!(e instanceof SyntaxError)) throw e;
    }
    if (!r.ok) throw normalize(r.status, body, mutation, !!token);
    if (r.status !== 200 || !validate(body))
      throw new RequestError(mutation ? "uncertain" : "invalid", r.status);
    return body;
  } catch (e) {
    if (e instanceof RequestError) throw e;
    if (!mutation) signal.throwIfAborted();
    throw new RequestError(
      mutation ? "uncertain" : deadline.aborted ? "timeout" : "network",
    );
  }
}
export const api = {
  session: async (signal: AbortSignal) => {
    try {
      return await request("session", isSession, signal);
    } catch (e) {
      if (e instanceof RequestError && e.kind === "expired") return null;
      throw e;
    }
  },
  login: (token: string, signal: AbortSignal) =>
    request("session", isSession, signal, "POST", token),
  logout: (signal: AbortSignal) =>
    request("session", isSession, signal, "DELETE"),
  cluster: (signal: AbortSignal) => request("cluster", isCluster, signal),
};
