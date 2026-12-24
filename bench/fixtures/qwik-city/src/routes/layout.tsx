import { Slot, component$ } from "@builder.io/qwik";
import type { RequestHandler } from "@builder.io/qwik-city";

export const onRequest: RequestHandler = ({ headers }) => {
  headers.set("cache-control", "no-store");
};

export default component$(() => <Slot />);
