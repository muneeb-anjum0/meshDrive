import { useEffect, useRef, useState, type FormEvent } from "react";
import { Navigate, useLocation } from "react-router";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowRight, KeyRound, ShieldCheck } from "lucide-react";
import { api, RequestError } from "./api";
import { Brand, Topology, Failure, Loading } from "./components";
import { Shell } from "./shell";
const key = ["session"];
function Login({
  expired,
  success,
}: {
  expired: boolean;
  success: () => Promise<boolean>;
}) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>();
  const input = useRef<HTMLInputElement>(null);
  const abort = useRef<AbortController | null>(null);
  useEffect(() => {
    input.current?.focus();
    return () => abort.current?.abort();
  }, []);
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!input.current || pending) return;
    const token = input.current.value.trim();
    input.current.value = "";
    if (!/^[a-fA-F0-9]{64}$/.test(token)) {
      setError(new RequestError("credentials"));
      input.current.focus();
      return;
    }
    setPending(true);
    setError(undefined);
    const controller = new AbortController();
    abort.current = controller;
    try {
      await api.login(token, controller.signal);
      if (!(await success())) throw new RequestError("cookie");
    } catch (e) {
      setError(e);
      setPending(false);
      input.current?.focus();
    }
  }
  return (
    <main className="login">
      <section className="art">
        <Brand />
        <Topology />
        <div>
          <strong>Distributed storage</strong>
          <p>Encrypted chunks, replicated across independent nodes.</p>
        </div>
      </section>
      <section className="entry">
        <form onSubmit={submit}>
          <Brand />
          <div className="symbol">
            <KeyRound />
          </div>
          <h1>Administrator sign in</h1>
          <p>
            {expired
              ? "Session expired. Sign in again."
              : "Enter your administrator token to access the storage console."}
          </p>
          <label htmlFor="token">Administrator token</label>
          <input
            ref={input}
            id="token"
            type="password"
            autoComplete="off"
            spellCheck={false}
            placeholder="64-character token"
            required
            readOnly={pending}
            aria-invalid={!!error}
          />
          {!!error && <Failure error={error} />}
          <button className="primary" disabled={pending}>
            {pending ? "Signing in…" : "Sign in"}
            <ArrowRight size={18} />
          </button>
          <small>
            <ShieldCheck size={16} /> Secure connection · {location.host}
          </small>
        </form>
      </section>
    </main>
  );
}
export function App() {
  const client = useQueryClient();
  const route = useLocation();
  const [wasIn, setWasIn] = useState(false);
  const [ending, setEnding] = useState(false);
  const [logoutError, setLogoutError] = useState<unknown>();
  const session = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => api.session(signal),
    retry: false,
    refetchOnWindowFocus: "always",
    refetchInterval: (q) =>
      q.state.data ? Math.max(100, q.state.data.remaining_ms) : false,
  });
  const signedIn = !!session.data;
  useEffect(() => {
    if (signedIn) setWasIn(true);
    else client.removeQueries({ queryKey: ["admin"] });
  }, [signedIn, client]);
  async function logout() {
    setEnding(true);
    setLogoutError(undefined);
    await client.cancelQueries();
    client.removeQueries({ queryKey: ["admin"] });
    try {
      await api.logout(new AbortController().signal);
      setWasIn(false);
      client.setQueryData(key, null);
    } catch (e) {
      setLogoutError(e);
    } finally {
      setEnding(false);
    }
  }
  if (ending || session.isPending) return <Loading />;
  if (logoutError)
    return <Failure error={logoutError} retry={() => location.reload()} />;
  if (session.isError)
    return <Failure error={session.error} retry={() => session.refetch()} />;
  if (!signedIn)
    return route.pathname === "/login" ? (
      <Login
        expired={wasIn}
        success={async () => !!(await session.refetch()).data}
      />
    ) : (
      <Navigate to="/login" replace />
    );
  if (route.pathname === "/login") return <Navigate to="/" replace />;
  return <Shell logout={logout} />;
}
