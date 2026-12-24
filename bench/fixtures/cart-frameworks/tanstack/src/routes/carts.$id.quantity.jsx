import { createFileRoute } from "@tanstack/react-router";
import { nativeSubmit } from "../../../shared/cart.server.js";

export const Route = createFileRoute("/carts/$id/quantity")({
  server: { handlers: { POST: ({ request, params }) => nativeSubmit(request, params.id) } },
});
