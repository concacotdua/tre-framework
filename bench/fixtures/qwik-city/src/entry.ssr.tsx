import { manifest } from "@qwik-client-manifest";
import { renderToStream, type RenderToStreamOptions } from "@builder.io/qwik/server";

import Root from "./root";

export default function render(options: RenderToStreamOptions) {
  return renderToStream(<Root />, { ...options, manifest });
}
