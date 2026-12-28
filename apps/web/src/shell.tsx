import { useEffect, useState } from "react";
import { NavLink, Route, Routes, Link, useLocation } from "react-router";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  LayoutDashboard,
  Folder,
  Server,
  ArrowLeftRight,
  ShieldCheck,
  Activity,
  Settings,
  RefreshCw,
  Menu,
  Database,
  Layers,
  Network,
  UserRound,
  HeartPulse,
} from "lucide-react";
import { Brand, Failure, Loading, ConfirmLogout } from "./components";
import { api, RequestError } from "./api";
import { bytes, copies } from "./format";
const links = [
  ["", "Overview", LayoutDashboard],
  ["files", "Files", Folder],
  ["nodes", "Storage nodes", Server],
  ["transfers", "Transfers", ArrowLeftRight],
  ["repairs", "Replication & repair", ShieldCheck],
  ["activity", "Activity", Activity],
  ["settings", "Settings", Settings],
] as const;
function Overview() {
  const client = useQueryClient();
  const result = useQuery({
    queryKey: ["admin", "cluster"],
    queryFn: ({ signal }) => api.cluster(signal),
    retry: false,
    refetchOnWindowFocus: false,
  });
  const { data, error } = result;
  useEffect(() => {
    if (error instanceof RequestError && error.kind === "expired")
      client.setQueryData(["session"], null);
  }, [error, client]);
  if (result.isFetching) return <Loading />;
  if (!data || error)
    return <Failure error={error} retry={() => result.refetch()} />;
  const { replication: r, recovery: j } = data;
  return (
    <>
      <div className="title">
        <div>
          <h1>Cluster overview</h1>
          <p>Updated {new Date(result.dataUpdatedAt).toLocaleTimeString()}</p>
        </div>
        <button onClick={() => result.refetch()}>
          <RefreshCw size={16} />
          Refresh
        </button>
      </div>
      <section className="connection">
        <Network />
        <div>
          <h2>Coordinator connected</h2>
          <p>{location.host}</p>
        </div>
        <span>
          {data.storage_mode === "remote_cluster"
            ? "Remote cluster"
            : "Unknown mode"}
        </span>
      </section>
      <div className="metrics">
        {(
          [
            [Server, "Registered nodes", data.total_nodes],
            [HeartPulse, "Eligible nodes", data.eligible_nodes],
            [
              Layers,
              "Default replication",
              copies(data.effective_replication_factor),
            ],
            [Database, "Generations", r.generations],
          ] as const
        ).map(([Icon, label, value]) => (
          <article key={label}>
            <Icon />
            <p>{label}</p>
            <strong>{value}</strong>
          </article>
        ))}
      </div>
      {!data.total_nodes && <p role="status">No storage nodes registered.</p>}
      <div className="panels">
        {(
          [
            [
              "Replica protection",
              {
                "Confirmed replicas": r.confirmed,
                "Under-replicated generations": r.under_replicated,
                "Missing replicas": r.missing,
                "Corrupt replicas": r.corrupt,
                "Reserved storage": bytes(r.reserved_bytes),
              },
            ],
            [
              "Recovery",
              {
                "Unavailable nodes": data.unavailable_nodes,
                "Draining nodes": j.draining,
                "Pending jobs": j.pending,
                "Running jobs": j.running,
                "Blocked jobs": j.blocked,
              },
            ],
          ] as const
        ).map(([name, rows]) => (
          <section key={name}>
            <h2>{name}</h2>
            <dl>
              {Object.entries(rows).map(([k, v]) => (
                <div key={k}>
                  <dt>{k}</dt>
                  <dd>{v}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </>
  );
}
export function Shell({ logout }: { logout: () => void }) {
  const [open, setOpen] = useState(false);
  const route = useLocation();
  useEffect(() => {
    document.querySelector("main")?.focus();
  }, [route.pathname]);
  return (
    <div className="shell">
      <aside>
        <div className="bar">
          <Brand />
          <button
            className="menu"
            aria-label="Navigation"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            <Menu />
          </button>
        </div>
        <nav className={open ? "open" : ""}>
          {links.map(([path, label, Icon]) => (
            <NavLink
              key={path}
              to={"/" + path}
              end
              onClick={() => setOpen(false)}
            >
              <Icon size={18} />
              {label}
            </NavLink>
          ))}
        </nav>
      </aside>
      <div className="workspace">
        <header>
          <span>Storage console</span>
          <UserRound size={17} /> Administrator{" "}
          <ConfirmLogout confirm={logout} />
        </header>
        <main tabIndex={-1}>
          <Routes>
            <Route index element={<Overview />} />
            {links.slice(1).map(([path, label]) => (
              <Route
                key={path}
                path={path}
                element={
                  <>
                    <h1>{label}</h1>
                    <p>
                      Planned for Phase 9.2. This view is not available yet.
                    </p>
                    <Link to="/">Back to overview</Link>
                  </>
                }
              />
            ))}
            <Route
              path="*"
              element={
                <>
                  <h1>Page not found</h1>
                  <Link to="/">Back to overview</Link>
                </>
              }
            />
          </Routes>
        </main>
      </div>
    </div>
  );
}
