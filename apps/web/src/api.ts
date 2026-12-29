import { isCluster, isSession, object } from "./contracts";
const messages = {
  registration:
    "Check the allowed HTTPS address, port, protocol version and credential path.",
  identity:
    "Check for an existing registration or a different node UUID at this address.",
  enrollmentUnknown:
    "Outcome uncertain. Check the node list, service readiness, firewall and TLS trust before trying again.",
  input: "Check the supplied values.",
  cookie:
    "Session not restored. Check that cookies are enabled and sign in again.",
  credentials: "Invalid administrator token.",
  expired: "Session expired. Sign in again.",
  denied: "Request refused. Check the console origin.",
  missing: "Resource not found.",
  conflict: "State changed. Refresh before continuing.",
  capacity: "Insufficient capacity or eligible storage nodes.",
  unavailable: "Coordinator unavailable. Try again.",
  network: "Connection interrupted. Check the coordinator.",
  timeout: "Request timed out.",
  integrity: "Integrity check failed. No download was offered.",
  invalid:
    "Unexpected coordinator response. Check the server version and refresh.",
  uncertain:
    "Outcome uncertain. Check the coordinator record before acting again.",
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
export async function request<T>(
  path: string,
  validate: (x: unknown) => x is T,
  signal: AbortSignal,
  method = "GET",
  token?: string,
  payload?: unknown,
) {
  const mutation = method !== "GET";
  const deadline = AbortSignal.timeout(
    path.endsWith("/verify") ? 120000 : 15000,
  );
  try {
    const headers = new Headers({ "X-MeshDrive-Browser": "1" });
    if (payload !== undefined) headers.set("Content-Type", "application/json");
    if (token) headers.set("Authorization", "Bearer " + token);
    const r = await fetch("/browser/" + path, {
      method,
      body: payload === undefined ? undefined : JSON.stringify(payload),
      headers,
      mode: "same-origin",
      // Firefox can send Origin: null on same-origin writes under no-referrer.
      // Limit the referrer to the origin, excluding console paths and queries.
      referrerPolicy: mutation ? "strict-origin" : "no-referrer",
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
    if (!r.ok) {
      const problem = normalize(r.status, body, mutation, !!token);
      if (path === "nodes" && method === "POST") {
        if (problem.kind === "input")
          throw new RequestError("registration", r.status, problem.code);
        if (problem.kind === "conflict")
          throw new RequestError("identity", r.status, problem.code);
        if (problem.kind === "uncertain")
          throw new RequestError("enrollmentUnknown", r.status, problem.code);
      }
      throw problem;
    }
    if (
      r.status !== (path === "nodes" && method === "POST" ? 201 : 200) ||
      !validate(body)
    )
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
