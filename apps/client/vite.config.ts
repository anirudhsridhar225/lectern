import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { viteStaticCopy } from "vite-plugin-static-copy";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [
    svelte(),
    // pdf.js runtime assets (CJK cmaps, standard fonts, wasm image decoders),
    // served from /pdfjs/* — see PdfReader.svelte / bookmeta.ts.
    viteStaticCopy({
      targets: ["cmaps", "standard_fonts", "wasm"].map((d) => ({
        src: `node_modules/pdfjs-dist/${d}`,
        dest: "pdfjs",
        rename: { stripBase: 2 },
      })),
    }),
  ],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: { target: "es2022" },
  optimizeDeps: { esbuildOptions: { target: "es2022" } },
});
