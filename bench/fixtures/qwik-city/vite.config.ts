import { qwikVite } from "@builder.io/qwik/optimizer";
import { qwikCity } from "@builder.io/qwik-city/vite";
import { defineConfig } from "vite";

export default defineConfig(({ isSsrBuild }) => ({
  ssr: { external: ["bun"] },
  plugins: [qwikCity({ trailingSlash: false }), qwikVite()],
  build: isSsrBuild
    ? {
        outDir: "server",
        rollupOptions: {
          external: ["bun"],
          output: { entryFileNames: "entry.server.js" },
        },
      }
    : { outDir: "dist" },
}));
