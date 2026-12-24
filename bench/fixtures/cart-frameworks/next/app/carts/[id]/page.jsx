import { notFound } from "next/navigation";
import { readCart } from "../../../../shared/cart.server.js";
import { CartView } from "./view.jsx";

export const dynamic = "force-dynamic";

export default async function Page({ params }) {
  const { id } = await params;
  const cart = await readCart(id);
  if (!cart) notFound();
  return <CartView initial={cart} />;
}
