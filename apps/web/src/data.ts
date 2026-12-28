import { useEffect, useState } from "react";
import {
  useQuery,
  useQueryClient,
  type QueryClient,
} from "@tanstack/react-query";
import { z } from "zod";
import { request, RequestError } from "./api";
import { isCluster } from "./contracts";

export const cluster = z.custom<import("./contracts").Cluster>(isCluster);
export function read<T>(
  path: string,
  schema: z.ZodType<T>,
  signal: AbortSignal,
  method = "GET",
  body?: unknown,
) {
  return request(
    path,
    (x): x is T => schema.safeParse(x).success,
    signal,
    method,
    undefined,
    body,
  );
}
export function useData<T>(path: string, schema: z.ZodType<T>, enabled = true) {
  const client = useQueryClient();
  const q = useQuery({
    queryKey: ["admin", path],
    queryFn: ({ signal }) =>
      read(path, schema, signal, path.endsWith("/verify") ? "POST" : "GET"),
    retry: false,
    refetchOnWindowFocus: false,
    enabled,
  });
  useEffect(() => {
    if (q.error instanceof RequestError && q.error.kind === "expired")
      client.setQueryData(["session"], null);
  }, [q.error, client]);
  return q;
}
export function invalidate(client: QueryClient) {
  return client.invalidateQueries({ queryKey: ["admin"] });
}
export const limit = 10;
export function listing(resource: string, offset: number, search = "") {
  const query = new URLSearchParams({
    limit: String(limit),
    offset: String(offset),
  });
  if (search) query.set("search", search);
  return resource + "?" + query;
}
export function usePage() {
  const [offset, setOffset] = useState(0);
  return { offset, setOffset };
}
