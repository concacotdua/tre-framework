import { manifest } from "@qwik-client-manifest";
import { renderToString } from "@builder.io/qwik/server";

import { BenchPage } from "./root";

export const render = () =>
  renderToString(
    <html lang="en">
      <head><meta charSet="utf-8" /><title>Resumable Counter</title></head>
      <body><BenchPage /></body>
    </html>,
    { manifest, base: "/build/" },
  );
