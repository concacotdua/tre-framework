import type { GiongCtx } from "../../../../packages/city/src/index.ts";
import { Panel as OrderPanel } from "./ui/panel.view.tsx";

export function get() {
  return { title: "Streaming order board" };
}

export const stream = {
  history: async (ctx: GiongCtx) => {
    const row = await ctx.pg.queryOne<{ message: string }>(
      "SELECT 'Order history loaded'::text AS message FROM pg_sleep(0.75)",
    );
    return { message: row?.message ?? "No order history" };
  },
  summary: async (ctx: GiongCtx) => {
    const row = await ctx.pg.queryOne<{ message: string }>(
      "SELECT 'Fast <ready> & safe'::text AS message",
    );
    return { message: row?.message ?? "No order summary" };
  },
};

export default function Board(props: { title: string; message: string }) {
  return (
    <main>
      <h1>{props.title}</h1>
      <OrderPanel title="Order history" headingId="history-title">
        <defer name="history" fallback={<p>Loading history…</p>}>
          <p id="history-panel">{props.message}</p>
        </defer>
      </OrderPanel>
      <OrderPanel title="Order summary" headingId="summary-title">
        <defer name="summary" fallback={<p>Loading summary…</p>}>
          <p id="summary-panel">{props.message}</p>
        </defer>
      </OrderPanel>
    </main>
  );
}
