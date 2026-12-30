import { Pool } from "./pool";
import { useEffect, useState } from "react";
import { NavLink, Route, Routes, Link, useLocation } from "react-router";
import {
  LayoutDashboard,
  Folder,
  Server,
  ArrowLeftRight,
  ShieldCheck,
  Activity,
  Settings as Cog,
  Menu,
  Database,
  Layers,
  Network,
  UserRound,
  HeartPulse,
  ArrowUpRight,
  Plus,
  ChevronRight,
} from "lucide-react";
import {
  Brand,
  ConfirmLogout,
  Title,
  Refresh,
  Result,
  Disk,
  Status,
  Empty,
} from "./components";
import { cluster, listing, useData } from "./data";
import { nodes } from "./contracts";
import { bytes, copies } from "./format";
import { Files } from "./files";
import { Nodes } from "./nodes";
import { Repairs, Transfers, Snapshot, Settings } from "./operations";
import { TransferProvider, LocalTasks } from "./queue";
import { Evidence } from "./evidence";
const links = [
  ["", "Overview", LayoutDashboard],
  ["files", "Files", Folder],
  ["nodes", "Storage nodes", Server],
  ["transfers", "Transfers", ArrowLeftRight],
  ["repairs", "Replication & repair", ShieldCheck],
  ["activity", "Activity", Activity],
  ["settings", "Settings", Cog],
] as const;
function Topology() {
  const q = useData(listing("nodes", 0), nodes);
  return (
    <section className="panel topology">
      <div className="bar">
        <h2>
          <Network />
          Storage topology
        </h2>
        <Link to="/nodes">
          All nodes
          <ArrowUpRight />
        </Link>
      </div>
      <Result q={q}>
        {(d) => (
          <div className="diagram">
            <div className="hub">
              <span className="pixel" />
              Coordinator
            </div>
            <div className="branches">
              {d.nodes.slice(0, 5).map((n) => (
                <Link key={n.node_id} to={"/nodes?id=" + n.node_id}>
                  <Disk mini />
                  <b>{n.display_name}</b>
                  <Status value={n.observed_health} />
                  <small>
                    {n.failure_domain ?? "Domain unknown"} ·{" "}
                    {n.operational_intent.toLowerCase()}
                    {n.observed_health === "HEALTHY" &&
                    n.operational_intent !== "RETIRED" &&
                    n.capacity_fresh === false
                      ? " · stale"
                      : ""}
                  </small>
                </Link>
              ))}
            </div>
            {d.total > 5 && (
              <small>First five of {d.total} registered nodes</small>
            )}
          </div>
        )}
      </Result>
    </section>
  );
}
function Overview() {
  const [staleAt, setStaleAt] = useState(0);
  const q = useData("cluster", cluster);
  useEffect(() => {
    const at = q.dataUpdatedAt;
    if (!at) return;
    const timer = setTimeout(
      () => setStaleAt(at),
      Math.max(0, at + 60000 - Date.now()),
    );
    return () => clearTimeout(timer);
  }, [q.dataUpdatedAt]);
  return (
    <>
      <Title
        name="Cluster overview"
        summary={
          q.dataUpdatedAt
            ? "Snapshot · " + new Date(q.dataUpdatedAt).toLocaleString()
            : "Coordinator observations"
        }
      >
        <Refresh />
        <Link className="button primary" to="/files?upload=1">
          <Plus />
          Upload files
        </Link>
      </Title>
      <Result q={q}>
        {(data) => (
          <>
            <div className="strip">
              {staleAt === q.dataUpdatedAt ? (
                <span className="badge warn">
                  Snapshot over 1 minute old · Refresh
                </span>
              ) : (
                <span className="badge good">Coordinator connected</span>
              )}
              <span className="muted">{location.host}</span>
              <Link to="/repairs">
                View repairs
                <ArrowUpRight />
              </Link>
            </div>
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
                  [Database, "Generations", data.replication.generations],
                ] as const
              ).map(([Icon, label, v]) => (
                <article
                  key={label}
                  title={
                    {
                      "Default replication":
                        "RF is the target number of copies on distinct nodes.",
                      "Registered nodes":
                        "Node records retained by the coordinator.",
                      "Eligible nodes":
                        "Healthy, active nodes. Each write also needs enough space.",
                      Generations:
                        "Stored versions of chunks that may be shared across files.",
                    }[label]
                  }
                >
                  <span>
                    <Icon />
                    {label}
                  </span>
                  <strong>{v}</strong>
                </article>
              ))}
            </div>
            {data.total_nodes > 0 && <Pool data={data} />}
            {data.total_nodes ? (
              <Topology />
            ) : (
              <Empty title="No storage nodes registered.">
                <h2>Welcome to MeshDrive</h2>
                <p>
                  The coordinator manages files and replicas. There is no
                  storage available yet. Install MeshDrive Node on a Fedora
                  computer to contribute disk space.
                </p>
                <Link className="primary button" to="/nodes?add=1">
                  <Plus />
                  Add storage node
                </Link>
                <a
                  href="https://github.com/muneeb-anjum0/meshDrive/blob/main/docs/deployment/private-lan.md"
                  target="_blank"
                  rel="noreferrer"
                >
                  Advanced setup
                </a>
              </Empty>
            )}
            <details>
              <summary>Advanced health details</summary>
              <Evidence data={data} />
            </details>
            <details>
              <summary>How to read this snapshot</summary>
              <p>
                Replication factor (RF) is the target number of copies on
                distinct nodes. Eligible nodes are healthy and active. Placement
                also checks capacity. Deduplication lets files share stored
                chunk generations. A receipt records a confirmed write, not a
                recent integrity check.
              </p>
              <p>
                Current reservations: {bytes(data.replication.reserved_bytes)}.
                This is a placement charge, not cluster capacity. Refresh to
                check for changes.
              </p>
            </details>
          </>
        )}
      </Result>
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
    <TransferProvider>
      <div className="shell">
        <aside>
          <div className="bar">
            <Brand />
            <button
              className="menu icon"
              aria-label="Navigation"
              aria-expanded={open}
              onClick={() => setOpen(!open)}
            >
              <Menu />
            </button>
          </div>
          <nav className={open ? "open" : ""}>
            {links
              .filter(
                ([path]) =>
                  !["", "nodes", "repairs", "activity"].includes(path),
              )
              .map(([path, label, Icon]) => (
                <div key={path}>
                  {(path === "" ||
                    path === "repairs" ||
                    path === "settings") && (
                    <small className="cap">
                      {path === ""
                        ? "Workspace"
                        : path === "repairs"
                          ? "Operations"
                          : "System"}
                    </small>
                  )}
                  <NavLink to={"/" + path} end onClick={() => setOpen(false)}>
                    <Icon />
                    {label}
                  </NavLink>
                </div>
              ))}
          </nav>
          <div className="sidebar-end">
            <ShieldCheck />
            HTTPS session
          </div>
        </aside>
        <div className="workspace">
          <header>
            <span>
              My drive <ChevronRight />{" "}
              <b>
                {links.find(([p]) => route.pathname === "/" + p)?.[1] ??
                  "Files"}
              </b>
            </span>
            <UserRound />
            Administrator <ConfirmLogout confirm={logout} />
          </header>
          <main tabIndex={-1} key={route.pathname}>
            <LocalTasks />
            <Routes>
              <Route index element={<Files />} />
              <Route path="overview" element={<Overview />} />
              <Route path="files" element={<Files />} />
              <Route path="nodes" element={<Nodes />} />
              <Route path="transfers" element={<Transfers />} />
              <Route path="repairs" element={<Repairs />} />
              <Route path="activity" element={<Snapshot />} />
              <Route path="settings" element={<Settings logout={logout} />} />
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
    </TransferProvider>
  );
}
