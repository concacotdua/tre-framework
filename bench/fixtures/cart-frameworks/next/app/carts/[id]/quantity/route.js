import { nativeSubmit } from "../../../../../shared/cart.server.js";

export async function POST(request, { params }) {
  return nativeSubmit(request, (await params).id);
}
