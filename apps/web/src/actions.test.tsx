// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Pager, Action, Status } from "./components";
import { RequestError } from "./api";
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});
it("disables the ends of a listing", () => {
  const set = vi.fn();
  const view = render(
    <Pager page={{ limit: 10, offset: 0, total: 11 }} set={set} />,
  );
  fireEvent.click(screen.getByText("Previous"));
  fireEvent.click(screen.getByText("Next"));
  view.rerender(
    <Pager page={{ limit: 10, offset: 10, total: 11 }} set={set} />,
  );
  fireEvent.click(screen.getByText("Next"));
  fireEvent.click(screen.getByText("Previous"));
  expect(set.mock.calls).toEqual([[10], [0]]);
});
it("labels unfamiliar observations without a healthy badge", () => {
  render(<Status value="NEW_STATE" />);
  expect(screen.getByText("new state").className).toContain("neutral");
});
it("names the dialog and blocks duplicate or uncertain submissions", async () => {
  HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  HTMLDialogElement.prototype.close = function () {
    this.open = false;
  };
  const run = vi.fn().mockRejectedValue(new RequestError("uncertain"));
  const close = vi.fn();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Action title="Drain node" label="Start" run={run} close={close}>
        <p>node1</p>
      </Action>
    </QueryClientProvider>,
  );
  const form = screen
    .getByRole("dialog", { name: "Drain node" })
    .querySelector("form")!;
  fireEvent.submit(form);
  fireEvent.submit(form);
  expect((await screen.findByRole("alert")).textContent).toMatch(/uncertain/);
  fireEvent.submit(form);
  expect(run).toHaveBeenCalledTimes(1);
  expect(close).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Acknowledge"));
  expect(close).toHaveBeenCalledOnce();
});
import { MemoryRouter } from "react-router";
import { CursorList } from "./operations";
it("paginates blocked jobs using the last displayed ID and restores the previous cursor", async () => {
  const client = new QueryClient({
    defaultOptions: { queries: { staleTime: Infinity } },
  });
  const jobs = Array.from({ length: 11 }, (_, i) => ({
    job_id: i + 20,
    generation_id: "5fd4dbb3-4773-4312-b138-e3002cdb6b40",
    state: "BLOCKED",
    created: 10,
    last_error: "insufficient capacity",
  }));
  for (const after of [0, 29])
    client.setQueryData(
      ["admin", "repairs?limit=11&after=" + after + "&state=BLOCKED"],
      jobs.filter((j) => j.job_id > after),
    );
  render(
    <MemoryRouter>
      <QueryClientProvider client={client}>
        <CursorList orphans={false} filter="BLOCKED" />
      </QueryClientProvider>
    </MemoryRouter>,
  );
  expect(screen.getAllByText("insufficient capacity")).toHaveLength(10);
  expect(screen.queryByText("Job #30")).toBeNull();
  fireEvent.click(screen.getByText("Next"));
  expect(screen.getByText("Job #30")).toBeTruthy();
  fireEvent.click(screen.getByText("Previous"));
  expect(screen.getByText("Job #20")).toBeTruthy();
  client.clear();
});
