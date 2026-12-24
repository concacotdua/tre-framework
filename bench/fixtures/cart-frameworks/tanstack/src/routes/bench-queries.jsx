import { createFileRoute } from "@tanstack/react-router";
import { queryCounts } from "../../../shared/cart.server.js";

export const Route = createFileRoute("/bench-queries")({
  server: { handlers: { GET: queryCounts } },
});
