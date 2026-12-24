"use client";

import { memo, useEffect, useState } from "react";

const money = (cents) => `$${(cents / 100).toFixed(2)}`;

export function mergeCart(cart, updated) {
  return {
    lines: cart.lines.map((line) => line.id === updated.line.id && BigInt(updated.line.revision) > BigInt(line.revision)
      ? updated.line : line),
    summary: BigInt(updated.summary.revision) > BigInt(cart.summary.revision) ? updated.summary : cart.summary,
  };
}

const CartLine = memo(function CartLine({ cartId, line, save }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function submit(event) {
    event.preventDefault();
    if (busy) return;
    const form = new FormData(event.currentTarget);
    const payload = new URLSearchParams({ cart: cartId, item: line.id, revision: line.revision, quantity: form.get("quantity") });
    setBusy(true);
    setError("");
    try {
      const result = await save(String(payload));
      if (result.status !== 200) setError(result.message);
    } catch {
      setError("We could not confirm this submission. Check whether it was saved before trying again.");
    } finally { setBusy(false); }
  }

  return <div data-tre-region="cart-line" data-tre-key={line.id} data-tre-revision={line.revision}>
    <h2>{line.name}</h2><p>Line total <output>{money(line.price * line.quantity)}</output></p>
    <form method="post" action={`/carts/${cartId}/quantity`} onSubmit={submit} aria-busy={busy || undefined}>
      <input type="hidden" name="item" value={line.id} />
      <input type="hidden" name="revision" value={line.revision} />
      <label>Quantity <input key={line.revision} type="number" name="quantity" min="1" max="9" required defaultValue={line.quantity} /></label>{" "}
      <button type="submit" disabled={busy}>Save quantity</button>
      {error && <p role="alert">{error}</p>}
    </form>
  </div>;
});

export function Cart({ cart, save }) {
  const [ready, setReady] = useState(false);
  useEffect(() => setReady(true), []);
  return <main data-tre-region-scope="" data-cart-ready={ready ? "yes" : undefined}>
    <h1>Shopping cart</h1><section aria-label="Products">
      {cart.lines.map((item) => <CartLine key={item.id} cartId={cart.summary.id} line={item} save={save} />)}
    </section>
    <div data-tre-region="cart-summary" data-tre-key={cart.summary.id} data-tre-revision={cart.summary.revision}>
      <h2>Cart total</h2><p><output>{money(cart.summary.totalCents)}</output></p>
    </div>
  </main>;
}
