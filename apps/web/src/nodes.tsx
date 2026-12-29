import { placement } from "./pool";
import { useState } from "react";
import { useSearchParams } from "react-router";
import { Plus } from "lucide-react";
import {
  Action,
  Dialog,
  Disk,
  Empty,
  Facts,
  Pager,
  Refresh,
  Result,
  Status,
  Title,
  Code,
} from "./components";
import { drain, node, nodes, uuid } from "./contracts";
import { listing, read, useData, usePage } from "./data";
import { bytes, date } from "./format";
import { RequestError } from "./api";
export const capacity = (n: number | null) =>
  n === null ? "Unknown" : bytes(n);
const transitions = {
  "Start drain": [
    "POST",
    "drain",
    "DRAINING",
    "Stop new placement. Existing data may still need relocation and verification.",
  ],
  "Cancel drain": [
    "DELETE",
    "drain",
    "ACTIVE",
    "Allow new placements again. Completed replica copies remain.",
  ],
  "Retire node": [
    "POST",
    "retire",
    "RETIRED",
    "Retirement is permanent. The coordinator must approve it and checks dependencies again. Stored physical data is not deleted.",
  ],
} as const;
function NodeDetails({ id, close }: { id: string; close: () => void }) {
  const path = "nodes/" + id;
  const q = useData(
    path,
    node.refine((n) => n.node_id === id),
  );
  const status = useData(path + "/drain", drain);
  const [action, set] = useState<keyof typeof transitions | null>(null);
  const [message, notify] = useState("");
  return (
    <Dialog title="Node details" close={close}>
      {message && (
        <p role="status" className="notice good">
          {message}
        </p>
      )}
      <Result q={q}>
        {(n) => (
          <>
            <h3>{n.display_name}</h3>
            <Facts
              rows={{
                "Node ID": <Code value={id} />,
                Endpoint: n.endpoint_url,
                Health: <Status value={n.observed_health} />,
                Intent: <Status value={n.operational_intent} />,
                "Failure domain": n.failure_domain,
                "Last seen": n.last_seen_at ? date(n.last_seen_at) : null,
                Quota: bytes(n.configured_quota_bytes),
                "Last managed payloads": capacity(n.managed_payload_bytes),
                "Placement space": placement(n),
                Reserved: capacity(n.reserved_bytes ?? null),
                "Consecutive failures": n.consecutive_failures,
                "Last error": n.last_error,
              }}
            />
            {n.observed_health !== "HEALTHY" && (
              <p className="notice warn">
                Check service readiness, address, firewall and certificate
                trust. The last observed bytes are excluded until the node
                reconnects.
              </p>
            )}
            <Result q={status}>
              {(d) => {
                const work = {
                  "Current intent": d.intent,
                  "Affected generations": d.affected,
                  "Remaining dependencies": d.remaining,
                  "Outstanding writes": d.outstanding,
                  "Blocked jobs": d.blocked,
                  "Capacity blocked": d.capacity_blocked,
                };
                return (
                  <>
                    <h3>Drain status</h3>
                    <Facts rows={work} />
                    <div className="actions">
                      <Refresh />
                      {d.intent === "ACTIVE" && (
                        <button onClick={() => set("Start drain")}>
                          Start drain
                        </button>
                      )}
                      {d.intent === "DRAINING" && (
                        <>
                          <button onClick={() => set("Cancel drain")}>
                            Cancel drain
                          </button>
                          <button
                            disabled={!d.safe_to_retire}
                            className="danger"
                            onClick={() => set("Retire node")}
                          >
                            Retire node
                          </button>
                        </>
                      )}
                    </div>
                    {d.intent === "DRAINING" && (
                      <p role="status">
                        {d.safe_to_retire
                          ? "Coordinator reports safe to retire."
                          : "Retirement unavailable until dependencies and outstanding work clear. Refresh to check again."}
                      </p>
                    )}
                    {action && (
                      <Action
                        title={action}
                        label={action}
                        danger={action === "Retire node"}
                        close={() => set(null)}
                        run={async (_, signal) => {
                          const [method, route, target] = transitions[action];
                          const result = await read(
                            path + "/" + route,
                            drain,
                            signal,
                            method,
                          );
                          if (result.intent !== target)
                            throw new RequestError("uncertain");
                          notify(
                            n.display_name +
                              " · Coordinator confirmed " +
                              result.intent +
                              " · " +
                              result.remaining +
                              " dependencies remaining.",
                          );
                        }}
                      >
                        <h3>{n.display_name}</h3>
                        <code>{id}</code>
                        <p>{transitions[action][3]}</p>
                        <Facts rows={work} />
                      </Action>
                    )}
                  </>
                );
              }}
            </Result>
          </>
        )}
      </Result>
    </Dialog>
  );
}
export function Nodes() {
  const [params, set] = useSearchParams();
  const [register, show] = useState(false);
  const [message, notify] = useState("");
  const id = params.get("id");
  const { offset, setOffset } = usePage();
  const q = useData(listing("nodes", offset), nodes);
  return (
    <>
      <Title
        name="Storage nodes"
        summary="Health describes reachability. Intent controls placement."
      >
        <Refresh />
        <button className="primary" onClick={() => show(true)}>
          <Plus />
          Register node
        </button>
      </Title>
      <details>
        <summary>Connect another computer</summary>
        <Setup />
      </details>
      {message && (
        <div className="notice good" role="status">
          {message}
        </div>
      )}
      <Result q={q}>
        {(d) => (
          <>
            {d.nodes.length ? (
              <div className="cards">
                {d.nodes.map((n) => (
                  <article key={n.node_id} className="card">
                    <div className="bar">
                      <Disk mini />
                      <Status value={n.observed_health} />
                    </div>
                    <h2>
                      <button
                        className="link"
                        onClick={() => set({ id: n.node_id })}
                      >
                        {n.display_name}
                      </button>
                    </h2>
                    <small>{n.endpoint_url}</small>
                    <Facts
                      rows={{
                        "Node ID": <Code value={n.node_id} />,
                        Intent: <Status value={n.operational_intent} />,
                        "Last managed payloads": capacity(
                          n.managed_payload_bytes,
                        ),
                        Quota: bytes(n.configured_quota_bytes),
                        "Placement space": placement(n),
                        Reserved: capacity(n.reserved_bytes ?? null),
                        "Failure domain": n.failure_domain,
                        "Last seen": n.last_seen_at
                          ? date(n.last_seen_at)
                          : null,
                      }}
                    />
                  </article>
                ))}
              </div>
            ) : (
              <Empty title="No storage nodes registered">
                Provision credentials on the coordinator, then register a node.
              </Empty>
            )}
            <Pager page={d} set={setOffset} />
          </>
        )}
      </Result>
      {id &&
        (uuid.safeParse(id).success ? (
          <NodeDetails key={id} id={id} close={() => set({})} />
        ) : (
          <p role="alert">Invalid node ID.</p>
        ))}
      {register && (
        <Action
          title="Register storage node"
          label="Register node"
          close={() => show(false)}
          run={async (data, signal) => {
            const fields = Object.fromEntries(data);
            const result = await read("nodes", node, signal, "POST", {
              ...fields,
              failure_domain: fields.failure_domain || null,
            });
            if (result.node_id !== fields.expected_node_id)
              throw new RequestError("uncertain");
            notify(
              "Registered " +
                result.display_name +
                " · " +
                result.node_id +
                " · " +
                result.operational_intent +
                " · " +
                result.observed_health +
                ". Check placement space after the next poll.",
            );
          }}
        >
          <Setup />
          <label>
            Node ID
            <input
              name="expected_node_id"
              pattern="[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}"
              required
              placeholder="Expected UUID"
            />
          </label>
          <label>
            Display name
            <input required maxLength={128} name="display_name" />
          </label>
          <label>
            HTTPS endpoint
            <input
              type="url"
              pattern="https://.+"
              required
              name="endpoint_url"
            />
          </label>
          <label>
            Failure domain (optional)
            <input name="failure_domain" maxLength={64} />
          </label>
          <label>
            Coordinator credential reference
            <input
              required
              name="outbound_credential_ref"
              placeholder="State directory / credentials / node ID"
              pattern=".*/credentials/[a-f0-9\x2d]{36}"
            />
          </label>
          <p>
            Enter the provisioned file path on the coordinator. Never paste a
            node secret.
          </p>
        </Action>
      )}
    </>
  );
}

export function Setup() {
  return (
    <div>
      <p>
        Install MeshDrive Node on the computer that will store encrypted chunks.
        Choose a persistent folder and quota. Provision its UUID, certificate
        and credential verifier, then start the service.
      </p>
      <p>
        Allow its HTTPS address on the coordinator. Use one failure-domain label
        per physical computer. Register the node, refresh and check for Healthy,
        Active and positive placement space.
      </p>
      <p>
        Registration conflicts can mean a duplicate endpoint or identity
        mismatch. Check protocol version, TLS trust and the coordinator
        credential reference before retrying.
      </p>
      <a
        href="https://github.com/muneeb-anjum0/meshDrive/blob/main/docs/deployment/private-lan.md"
        target="_blank"
        rel="noreferrer"
      >
        Private LAN setup guide
      </a>
    </div>
  );
}
