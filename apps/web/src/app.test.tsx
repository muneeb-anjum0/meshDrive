// @vitest-environment jsdom
import { afterEach, it, expect, vi } from "vitest";
import { render, screen, cleanup, fireEvent } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App } from "./auth";
import { replication, recovery } from "./contracts";
const lease = { remaining_ms: 600000 };
const empty = {
  total_nodes: 0,
  eligible_nodes: 0,
  unavailable_nodes: 0,
  effective_replication_factor: 2,
  storage_mode: "remote_cluster",
  replication: Object.fromEntries(replication.map((k) => [k, 0])),
  recovery: {
    ...Object.fromEntries(recovery.map((k) => [k, 0])),
    last_scrub: null,
  },
};
function start(path = "/", ...responses: unknown[]) {
  const fetcher = vi.fn(async () => {
    const body = responses.shift();
    if (body === undefined) throw new TypeError("Offline");
    return body === 401
      ? Response.json(
          {
            error: {
              code: "UNAUTHORIZED",
              message: "Unauthorized",
              request_id: "test",
            },
          },
          { status: 401 },
        )
      : Response.json(body);
  });
  vi.stubGlobal("fetch", fetcher);
  render(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter initialEntries={[path]}>
        <App />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  return fetcher;
}
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});
it("loads the session before redirecting and validates token input locally", async () => {
  const fetcher = start("/nodes", 401);
  expect(screen.getByRole("status")).toBeTruthy();
  const token = await screen.findByLabelText("Administrator token");
  fireEvent.change(token, { target: { value: "invalid" } });
  fireEvent.click(screen.getByText("Sign in"));
  expect(screen.getByRole("alert").textContent).toContain("Invalid");
  expect(fetcher).toHaveBeenCalledTimes(1);
});
it("restores the console and shows an empty cluster", async () => {
  start("/login", lease, empty);
  expect(
    await screen.findByText("Your files, together in one place."),
  ).toBeTruthy();
  expect(screen.getByRole("navigation")).toBeTruthy();
});
it("removes the shell on session expiry", async () => {
  start("/", lease, 401);
  expect(await screen.findByText(/Session expired/)).toBeTruthy();
  expect(screen.queryByRole("navigation")).toBeNull();
});
it("offers recovery after a network failure", async () => {
  start("/", lease);
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Connection interrupted",
  );
  expect(screen.getByText("Retry")).toBeTruthy();
});
it("shows a missing route inside the session", async () => {
  start("/unknown", lease);
  expect(await screen.findByText("Page not found")).toBeTruthy();
});
it("unlocks login when the browser fails to restore a newly created session", async () => {
  start("/login", 401, lease, 401);
  fireEvent.change(await screen.findByLabelText("Administrator token"), {
    target: { value: "0".repeat(64) },
  });
  fireEvent.click(screen.getByText("Sign in"));
  expect((await screen.findByRole("alert")).textContent).toContain("cookies");
  expect((screen.getByRole("button") as HTMLButtonElement).disabled).toBe(
    false,
  );
});

import { Pool, placement } from "./pool";
import { Setup } from "./nodes";
import { isCluster, node } from "./contracts";
it("shows RF2 as a theoretical estimate and warns about a shared domain", () => {
  const data = {
    ...empty,
    eligible_nodes: 2,
    pool: {
      configured_bytes: 2100000000000,
      reachable_bytes: 2100000000000,
      eligible_bytes: 2100000000000,
      allocatable_bytes: 2100000000000,
      logical_bytes: 0,
      observed_payload_bytes: 0,
      eligible_domains: 1,
      stale_nodes: 1,
    },
  };
  if (!isCluster(data)) throw Error("unexpected pool contract");
  render(<Pool data={data} />);
  expect(screen.getByText(/977.9 GiB/)).toBeTruthy();
  expect(screen.getByText(/fail together/)).toBeTruthy();
  expect(screen.getByText(/stale capacity/)).toBeTruthy();
  expect(
    isCluster({ ...data, pool: { ...data.pool, eligible_bytes: 0 } }),
  ).toBe(false);
});
it("does not present cached free bytes as live after a failed or stale observation", () => {
  const n = node.parse({
    node_id: "5fd4dbb3-4773-4312-b138-e3002cdb6b40",
    display_name: "desk",
    endpoint_url: "https://10.1.1.2:9000",
    failure_domain: null,
    operational_intent: "ACTIVE",
    observed_health: "HEALTHY",
    capacity_fresh: true,
    protocol_version: 1,
    configured_quota_bytes: 100,
    managed_payload_bytes: null,
    allocatable_bytes: 50,
    last_seen_at: null,
    consecutive_failures: 0,
    last_error: null,
  });
  expect(placement(n)).toBe("50 B");
  expect(placement({ ...n, allocatable_bytes: null })).toBe("Unknown");
  expect(placement({ ...n, capacity_fresh: false })).toBe("Stale observation");
  expect(placement({ ...n, observed_health: "OFFLINE" })).toBe("Unavailable");
  expect(placement({ ...n, operational_intent: "RETIRED" })).toBe("Retired");
});
it("explains provisioning before registration without collecting credentials", () => {
  render(<Setup />);
  expect(screen.getByText(/persistent folder/)).toBeTruthy();
  expect(screen.getByRole("link").getAttribute("href")).toContain(
    "private-lan.md",
  );
  expect(screen.queryByRole("textbox")).toBeNull();
});

import { proposal } from "./onboarding";
it("accepts only public proposals with an identity-bound credential reference", () => {
  const id = "37448e9a-ee5e-4c18-970f-5c5202ac0a33";
  const data = {
    expected_node_id: id,
    display_name: "desk",
    endpoint_url: "https://192.168.1.3:9444",
    failure_domain: "desk",
    outbound_credential_ref: "/state/credentials/" + id,
    quota_bytes: 1e9,
  };
  expect(proposal.safeParse(data).success).toBe(true);
  for (const extra of [
    { verifier: "private" },
    { endpoint_url: "http://node:80" },
    { outbound_credential_ref: "/credentials/other" },
    { quota_bytes: -1 },
  ])
    expect(proposal.safeParse({ ...data, ...extra }).success).toBe(false);
});
