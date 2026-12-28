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
  expect(await screen.findByText("No storage nodes registered.")).toBeTruthy();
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
