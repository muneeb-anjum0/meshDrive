import { useState } from "react";
import { z } from "zod";
import { Action, Code, Dialog, Disk, Facts } from "./components";
import { node, uuid, type NodeSummary } from "./contracts";
import { read } from "./data";
import { RequestError } from "./api";
import { bytes } from "./format";

export const proposal = z
  .strictObject({
    expected_node_id: uuid,
    display_name: z
      .string()
      .trim()
      .min(1)
      .refine((n) => new TextEncoder().encode(n).length <= 128),
    endpoint_url: z.string().regex(/^https:\/\/[A-Za-z0-9._-]+:[0-9]{1,5}$/),
    failure_domain: z
      .string()
      .regex(/^[A-Za-z0-9_.-]{1,64}$/)
      .nullable(),
    outbound_credential_ref: z.string().startsWith("/").max(4096),
    quota_bytes: z.int().positive().optional(),
  })
  .refine((d) =>
    d.outbound_credential_ref.endsWith("/credentials/" + d.expected_node_id),
  );
type Proposal = z.infer<typeof proposal>;

function Steps({ step }: { step: number }) {
  return (
    <ol className="setupSteps">
      {["Prepare", "Details", "Approve"].map((title, i) => (
        <li key={title} aria-current={step === i ? "step" : undefined}>
          <b>{i + 1}</b>
          {title}
        </li>
      ))}
    </ol>
  );
}
export function AddDevice({
  close,
  confirmed,
}: {
  close: () => void;
  confirmed: (n: NodeSummary) => void;
}) {
  const [step, go] = useState(0);
  const [manual, toggle] = useState(false);
  const [device, review] = useState<Proposal>();
  const [problem, fail] = useState("");
  if (device) {
    const { quota_bytes, ...request } = device;
    return (
      <Action
        title="Approve device"
        label="Approve registration"
        close={close}
        run={async (_, signal) => {
          const result = await read("nodes", node, signal, "POST", request);
          if (result.node_id !== device.expected_node_id)
            throw new RequestError("uncertain");
          confirmed(result);
        }}
      >
        <Steps step={2} />
        <h3>{device.display_name}</h3>
        <small>Proposed device · awaiting coordinator verification</small>
        <Facts
          rows={{
            "Node ID": device.expected_node_id,
            Endpoint: device.endpoint_url,
            "Failure domain": device.failure_domain,
            "Requested quota": quota_bytes
              ? quota_bytes.toLocaleString("en") +
                " bytes (" +
                bytes(quota_bytes) +
                ")"
              : "Check on registration",
            "Credential path": device.outbound_credential_ref,
          }}
        />
        <p>
          Confirm the UUID and endpoint with the operator. MeshDrive checks the
          live identity and capacity. A different physical computer needs a
          distinct domain label.
        </p>
        <label className="approval">
          <input type="checkbox" required /> I verified the proposed device with
          its operator.
        </label>
      </Action>
    );
  }
  return (
    <Dialog key={step} title="Add device" close={close}>
      <Steps step={step} />
      {step === 0 ? (
        <div className="prepare">
          <div className="bar">
            <Disk mini />
            <div>
              <h3>Install MeshDrive Node</h3>
              <small>Fedora Linux · Windows is currently unsupported</small>
            </div>
          </div>
          <p>
            On the storage computer, run from source. Choose an empty folder,
            quota and physical domain.
          </p>
          <Code value="python3 deploy/setup.py install node" />
          <Code value="python3 deploy/setup.py request" />
          <p>
            On the coordinator, verify the fingerprint with the operator and
            approve locally. Return the response privately. Restart for a new
            LAN address, then sign in again.
          </p>
          <Code value="python3 deploy/setup.py restart coordinator" />
          <a
            href="https://github.com/muneeb-anjum0/meshDrive/blob/main/docs/deployment/onboarding.md"
            target="_blank"
            rel="noreferrer"
          >
            Two-computer guide · docs/deployment/onboarding.md
          </a>
          <p>Start the configured node before continuing.</p>
          <footer>
            <button onClick={close}>Cancel</button>
            <button className="primary" onClick={() => go(1)}>
              Enter device details
            </button>
          </footer>
        </div>
      ) : (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const form = new FormData(e.currentTarget);
            try {
              const fields = manual
                ? {
                    ...Object.fromEntries(form),
                    failure_domain: form.get("failure_domain") || null,
                  }
                : JSON.parse(String(form.get("proposal")));
              review(proposal.parse(fields));
            } catch {
              fail(
                "Check the public fields, HTTPS port, UUID and matching credential path. Never paste a response file.",
              );
            }
          }}
        >
          <fieldset>
            <label className="approval">
              <input
                type="checkbox"
                checked={manual}
                onChange={(e) => {
                  toggle(e.target.checked);
                  fail("");
                }}
              />{" "}
              Enter manually for an existing installation
            </label>
            {manual ? (
              <>
                <label>
                  Node ID
                  <input name="expected_node_id" required />
                </label>
                <label>
                  Display name
                  <input name="display_name" required />
                </label>
                <label>
                  HTTPS endpoint
                  <input name="endpoint_url" required type="url" />
                </label>
                <label>
                  Failure domain (optional)
                  <input name="failure_domain" />
                </label>
                <label>
                  Coordinator credential reference
                  <input name="outbound_credential_ref" required />
                </label>
                <small>
                  Enter the path only. Never enter the credential itself.
                </small>
              </>
            ) : (
              <>
                <p>
                  Paste only the public registration JSON printed by the
                  coordinator setup command. Keep the request, response and keys
                  outside the console.
                </p>
                <label>
                  Public registration JSON
                  <textarea
                    name="proposal"
                    required
                    maxLength={8192}
                    rows={7}
                    spellCheck={false}
                    autoComplete="off"
                  />
                </label>
              </>
            )}
          </fieldset>
          {problem && (
            <p role="alert" className="notice error">
              {problem}
            </p>
          )}
          <footer>
            <button
              type="button"
              onClick={() => {
                go(0);
                fail("");
              }}
            >
              Back
            </button>
            <button type="button" onClick={close}>
              Cancel
            </button>
            <button className="primary">Review device</button>
          </footer>
        </form>
      )}
    </Dialog>
  );
}
