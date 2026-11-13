import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// Static landing page. `base` is relative so the build works from any path
// (GitHub Pages project URL, a subfolder, or a custom domain).
export default defineConfig({
  plugins: [svelte()],
  base: "./",
  server: { port: 1430, strictPort: true },
  build: { target: "es2022" },
});
