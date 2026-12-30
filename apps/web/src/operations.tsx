import { useState } from "react";
import { Link, useSearchParams } from "react-router";
import {
  Action,
  Code,
  ConfirmLogout,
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
  candidates,
  jobDetail,
  jobs,
  jobStates,
  nodes,
  protection,
  transfer,
  transfers,
  uploadStates,
  uuid,
} from "./contracts";
import { cluster, limit, listing, read, useData, usePage } from "./data";
import { bytes, copies, date, duration, identifier } from "./format";
import { Evidence } from "./evidence";
import { useQuery } from "@tanstack/react-query";
import { api } from "./api";
const epoch = (s: number) =>
  s <= 8640000000000 ? date(new Date(s * 1000).toISOString()) : "Unknown";
function Filter({
  options,
  value,
  set,
  label,
}: {
  options: readonly string[];
  value: string;
  set: (s: string) => void;
  label: string;
}) {
  return (
    <label className="choice">
      {label}
      <select value={value} onChange={(e) => set(e.target.value)}>
        <option value="">All states</option>
        {options.map((v) => (
          <option key={v}>{v}</option>
        ))}
      </select>
    </label>
  );
}
function TransferDetail({ id, close }: { id: string; close: () => void }) {
  const q = useData(
    "transfers/" + id,
    transfer.refine((t) => t.upload_id === id),
  );
  return (
    <Dialog close={close} title="Transfer details">
      <Result q={q}>
        {(t) => (
          <>
            <h3>{t.target_file_name}</h3>
            <Facts
              rows={{
                "Upload ID": <Code value={id} />,
                State: <Status value={t.state} />,
                "Expected size":
                  t.expected_size_bytes === null
                    ? null
                    : bytes(t.expected_size_bytes),
                Received: bytes(t.bytes_received),
                Created: date(t.created_at),
                Updated: date(t.updated_at),
                "Error code": t.error_code,
                "Error message": t.error_message,
              }}
            />
            {t.committed_file_id && (
              <Link to={"/files?id=" + t.committed_file_id}>
                Inspect committed file
              </Link>
            )}
            <Refresh />
          </>
        )}
      </Result>
    </Dialog>
  );
}
export function Transfers() {
  const [params, set] = useSearchParams();
  const id = params.get("id");
  const { offset, setOffset } = usePage();
  const [filter, change] = useState("");
  const q = useData(listing("transfers", offset), transfers);
  return (
    <>
      <Title
        name="Transfers"
        summary="Durable upload records. Received bytes alone do not mean a file was committed."
      >
        <Refresh />
      </Title>
      <Filter
        label="Filter this page"
        options={uploadStates}
        value={filter}
        set={change}
      />
      <Result q={q}>
        {(page) => {
          const rows = page.transfers.filter(
            (t) => !filter || t.state === filter,
          );
          return (
            <>
              {rows.length ? (
                <div className="table">
                  <table aria-label="Coordinator uploads">
                    <thead>
                      <tr>
                        <th>Filename</th>
                        <th>Upload ID</th>
                        <th>State</th>
                        <th>Received / expected</th>
                        <th>Last update</th>
                      </tr>
                    </thead>
                    <tbody>
                      {rows.map((t) => (
                        <tr key={t.upload_id}>
                          <td data-label="Filename">
                            <button
                              className="link"
                              onClick={() => set({ id: t.upload_id })}
                            >
                              <span
                                className="filename"
                                title={t.target_file_name}
                              >
                                {t.target_file_name}
                              </span>
                            </button>
                          </td>
                          <td data-label="Upload ID">
                            <code>{identifier(t.upload_id)}</code>
                          </td>
                          <td data-label="State">
                            <Status value={t.state} />
                            {t.error_code && <small>{t.error_code}</small>}
                          </td>
                          <td data-label="Received / expected">
                            {bytes(t.bytes_received)} /{" "}
                            {t.expected_size_bytes === null
                              ? "Unknown"
                              : bytes(t.expected_size_bytes)}
                          </td>
                          <td data-label="Last update">{date(t.updated_at)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              ) : (
                <Empty
                  title={
                    filter ? "No matches on this page" : "No transfers recorded"
                  }
                >
                  {filter ? (
                    "Select another state or page."
                  ) : (
                    <Link to="/files">Upload a file</Link>
                  )}
                </Empty>
              )}
              <Pager page={page} set={setOffset} />
            </>
          );
        }}
      </Result>
      <p>
        After an interrupted upload, compare name, time, size and digest with
        the committed file. A similar name cannot prove the outcome. Downloads
        are local to the browser.
      </p>
      {id && uuid.safeParse(id).success && (
        <TransferDetail id={id} close={() => set({})} />
      )}
    </>
  );
}

function JobInfo({ id, close }: { id: number; close: () => void }) {
  const q = useData(
    "repairs/" + id,
    jobDetail.refine((d) => d.job_id === id),
  );
  return (
    <Dialog title="Repair job" close={close}>
      <Result q={q}>
        {({ source, destination, ...j }) => (
          <>
            <h3>Job #{id}</h3>
            <Facts
              rows={{
                State: <Status value={j.state} />,
                Reason: j.reason,
                Priority: j.priority,
                Attempts: j.attempts,
                Created: epoch(j.created),
                Due: epoch(j.due),
                Finished: j.finished === null ? null : epoch(j.finished),
                "Last error": j.last_error,
                Generation: <Code value={j.generation_id} />,
                Source: source && (
                  <Link to={"/nodes?id=" + source}>{source}</Link>
                ),
                Destination: destination && (
                  <Link to={"/nodes?id=" + destination}>{destination}</Link>
                ),
              }}
            />
            <p>
              Source and destination describe the last attempt. They are not a
              complete ownership map.
            </p>
            <Link to={"/repairs?generation=" + j.generation_id}>
              Inspect protection
            </Link>
          </>
        )}
      </Result>
    </Dialog>
  );
}
function Protection({ id, close }: { id: string; close: () => void }) {
  const path = "generations/" + id + "/protection";
  const schema = protection.refine((r) => r.generation_id === id);
  const q = useData(path, schema);
  const [confirm, set] = useState(false);
  const [message, notify] = useState("");
  return (
    <Dialog title="Generation protection" close={close}>
      <Code value={id} />
      <Result q={q}>
        {(r) => (
          <>
            <Facts
              rows={{
                Health: <Status value={r.health} />,
                "Required replicas": r.rf,
                Receipts: r.receipts,
                Structural: r.structural,
                Available: r.available,
                Verified: r.verified,
                Readable: r.readable,
                Draining: r.draining,
                "Prolonged outage": r.prolonged,
                Bad: r.bad,
                Invalid: r.invalid,
                Unknown: r.unknown,
                "Blocked repair": r.blocked ? "Yes" : "No",
              }}
            />
            <p>
              Availability and integrity are separate observations. A
              temporarily unreachable copy may return.
            </p>
            {message && (
              <p className="notice good" role="status">
                {message}
              </p>
            )}
            <footer>
              <Refresh />
              <button className="primary" onClick={() => set(true)}>
                Evaluate protection
              </button>
            </footer>
            {confirm && (
              <Action
                title="Evaluate generation"
                label="Evaluate"
                close={() => set(false)}
                run={async (_, signal) => {
                  const result = await read(path, schema, signal, "POST");
                  notify(
                    "Evaluation returned " +
                      result.health +
                      ". Check jobs for any scheduled work.",
                  );
                }}
              >
                <code>{id}</code>
                <p>
                  Evaluation may schedule or update repair work and request
                  another integrity check. It does not confirm reconstruction.
                </p>
              </Action>
            )}
          </>
        )}
      </Result>
    </Dialog>
  );
}
export function CursorList({
  orphans,
  filter,
}: {
  orphans: boolean;
  filter: string;
}) {
  const [stack, move] = useState([0]);
  const after = stack.at(-1) ?? 0;
  const suffix =
    "?limit=" +
    (limit + 1) +
    "&after=" +
    after +
    (filter ? "&state=" + filter : "");
  const j = useData("repairs" + suffix, jobs, !orphans);
  const c = useData("orphans" + suffix, candidates, orphans);
  const rows = orphans ? c.data : j.data;
  const last = rows?.[limit - 1];
  return (
    <section className="panel">
      <h2>{orphans ? "Placement observations" : "Repair jobs"}</h2>
      <p>
        {orphans
          ? "Classification only. A candidate is not proof of an active replica or safe removal."
          : "Jobs are ordered by ascending ID. Open a job for attempts and errors."}
      </p>
      {orphans ? (
        <Result q={c}>
          {(items) => (
            <>
              {items.slice(0, limit).map((x) => (
                <div className="entryRow" key={x.cursor}>
                  <Link to={"?generation=" + x.generation_id}>
                    {identifier(x.generation_id)}
                  </Link>{" "}
                  ·{" "}
                  <Link to={"/nodes?id=" + x.node_id}>
                    {identifier(x.node_id)}
                  </Link>{" "}
                  · {x.classification}
                </div>
              ))}
            </>
          )}
        </Result>
      ) : (
        <Result q={j}>
          {(items) => (
            <>
              {items.slice(0, limit).map((x) => (
                <div className="task" key={x.job_id}>
                  <Link to={"?job=" + x.job_id}>Job #{x.job_id}</Link>
                  <code>{identifier(x.generation_id)}</code>
                  <Status value={x.state} />
                  <span>{x.reason}</span>
                  <span>{x.last_error}</span>
                  <small>{epoch(x.created)}</small>
                </div>
              ))}
            </>
          )}
        </Result>
      )}
      {rows?.length === 0 && (
        <Empty
          title={orphans ? "No placement records" : "No matching repair jobs"}
        >
          Refresh after new data or a protection evaluation.
        </Empty>
      )}
      <div className="pager">
        <button
          disabled={stack.length === 1}
          onClick={() => move(stack.slice(0, -1))}
        >
          Previous
        </button>
        <button
          disabled={!rows || rows.length <= limit}
          onClick={() => {
            if (last)
              move([...stack, "cursor" in last ? last.cursor : last.job_id]);
          }}
        >
          Next
        </button>
      </div>
    </section>
  );
}
export function Repairs() {
  const [params, set] = useSearchParams();
  const job = Number(params.get("job"));
  const id = params.get("generation");
  const [filter, change] = useState("");
  const [show, toggle] = useState(false);
  const q = useData("cluster", cluster);
  return (
    <>
      <Title
        name="Replication & repair"
        summary="Inspect placement, integrity evidence and recovery work."
      >
        <Refresh />
      </Title>
      <Result q={q}>
        {(d) => (
          <>
            <div className="strip">
              <b>Default {copies(d.effective_replication_factor)}</b> ·{" "}
              {d.replication.generations} generations · {d.recovery.completed}{" "}
              completed jobs · {d.recovery.checked} inspections
            </div>
            <Evidence data={d} />
            <p>
              Under-replication means fewer receipts than required. A recent
              check also needs fresh verification on a reachable node. Blocked
              jobs need capacity or an intact source. Open a job to see its
              reason.
            </p>
          </>
        )}
      </Result>
      <div className="bar">
        <Filter
          options={jobStates}
          value={filter}
          set={change}
          label="Job state"
        />
        <form
          className="actions"
          onSubmit={(e) => {
            e.preventDefault();
            set({
              generation: String(
                new FormData(e.currentTarget).get("generation"),
              ),
            });
          }}
        >
          <input
            aria-label="Generation ID"
            placeholder="Generation UUID"
            name="generation"
            required
          />
          <button>Inspect protection</button>
        </form>
      </div>
      <CursorList key={filter} filter={filter} orphans={false} />
      <button className="choice" onClick={() => toggle(!show)}>
        {show ? "Hide" : "Show"} placement observations
      </button>
      {show && <CursorList orphans filter="" />}
      {job > 0 && Number.isSafeInteger(job) && (
        <JobInfo key={job} id={job} close={() => set({})} />
      )}
      {id &&
        (uuid.safeParse(id).success ? (
          <Protection key={id} id={id} close={() => set({})} />
        ) : (
          <p role="alert">Enter a valid generation UUID.</p>
        ))}
    </>
  );
}
export function Snapshot() {
  const uploads = useData(listing("transfers", 0), transfers);
  const work = useData("repairs?limit=5", jobs);
  const inventory = useData(listing("nodes", 0), nodes);
  return (
    <>
      <Title
        name="Activity"
        summary="Operational snapshot from three independent reads. No historical event feed is available."
      >
        <Refresh />
      </Title>
      <section className="panel">
        <h2>Recent uploads</h2>
        <Result q={uploads}>
          {(d) =>
            d.transfers.length ? (
              d.transfers.map((t) => (
                <div className="task" key={t.upload_id}>
                  <Link to={"/transfers?id=" + t.upload_id}>
                    {t.target_file_name}
                  </Link>
                  <Status value={t.state} />
                  <small>{date(t.created_at)}</small>
                </div>
              ))
            ) : (
              <p>
                No uploads yet. <Link to="/files">Open files</Link>
              </p>
            )
          }
        </Result>
      </section>
      <div className="panels">
        <section className="panel">
          <h2>First five jobs by ID</h2>
          <Result q={work}>
            {(d) =>
              d.length ? (
                d.map((j) => (
                  <div className="task" key={j.job_id}>
                    <Link to={"/repairs?job=" + j.job_id}>Job #{j.job_id}</Link>
                    <Status value={j.state} />
                    <small>{epoch(j.created)}</small>
                  </div>
                ))
              ) : (
                <p>
                  No jobs yet. <Link to="/repairs">Check protection</Link>
                </p>
              )
            }
          </Result>
        </section>
        <section className="panel">
          <h2>Node observations · first ten</h2>
          <Result q={inventory}>
            {(d) =>
              d.nodes.length ? (
                d.nodes.map((n) => (
                  <div className="task" key={n.node_id}>
                    <Link to={"/nodes?id=" + n.node_id}>{n.display_name}</Link>
                    <Status value={n.operational_intent} />
                    <small>
                      {n.last_seen_at ? date(n.last_seen_at) : "Never seen"}
                    </small>
                  </div>
                ))
              ) : (
                <p>
                  No observations. <Link to="/nodes">Open nodes</Link>
                </p>
              )
            }
          </Result>
        </section>
      </div>
    </>
  );
}
export function Settings({ logout }: { logout: () => void }) {
  const data = useData("cluster", cluster);
  const session = useQuery({
    queryKey: ["session"],
    queryFn: ({ signal }) => api.session(signal),
    retry: false,
  });
  return (
    <>
      <Title
        name="Settings"
        summary="Read-only configuration. Deployment changes are managed on the coordinator."
      >
        <Refresh />
      </Title>
      <section className="panel">
        <h2>Storage administration</h2>
        <p>
          <Link to="/overview">Storage overview</Link>
        </p>
        <p>
          <Link to="/nodes">Manage connected computers</Link>
        </p>
        <p>Inspect storage protection and background work.</p>
        <p>
          <Link to="/repairs">Storage protection and repair</Link>
        </p>
        <p>
          <Link to="/activity">System activity</Link>
        </p>
      </section>
      <div className="panels">
        <section className="panel">
          <h2>Administrator session</h2>
          <Facts
            rows={{
              Origin: location.origin,
              "Time remaining at last check": session.data
                ? duration(session.data.remaining_ms / 1000)
                : null,
              "Last check": date(new Date(session.dataUpdatedAt).toISOString()),
              "Absolute lifetime": "8 hours",
            }}
          />
          <p>
            Data requests extend idle time. Sign out ends this browser session
            across tabs.
          </p>
          <ConfirmLogout confirm={logout} />
        </section>
        <section className="panel">
          <h2>Deployment</h2>
          <Result q={data}>
            {(d) => (
              <Facts
                rows={{
                  Mode: d.storage_mode,
                  "Default copies": d.effective_replication_factor,
                  Transport: "HTTPS",
                  Browser: navigator.userAgent,
                }}
              />
            )}
          </Result>
        </section>
      </div>
    </>
  );
}
