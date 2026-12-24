import { defineConfig } from "vite";
import { qwikVite } from "@builder.io/qwik/optimizer";

export default defineConfig(({ isSsrBuild }) => ({
  plugins: [qwikVite()],
  build: isSsrBuild
    ? { outDir: "server", rollupOptions: { output: { entryFileNames: "entry.ssr.js" } } }
    : { outDir: "dist" },
  ssr: { noExternal: ["@builder.io/qwik"] },
}));
