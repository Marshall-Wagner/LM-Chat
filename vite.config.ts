import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
// @ts-expect-error type error without @types/node package
import process from "node:process";
// @ts-expect-error type error without @types/node package
import { readFileSync, readdirSync } from "node:fs";

/** What pdf.js only loads for some PDFs: tables for Asian fonts, and decoders for scans. pdf.ts says where they are. */
function pdfFiles(): Plugin {
  const root = "node_modules/pdfjs-dist/";
  const tables = (readdirSync(`${root}cmaps`) as string[]).map((name) => `cmaps/${name}`);
  const files = new Set([...tables, "wasm/jbig2_nowasm_fallback.js", "wasm/openjpeg_nowasm_fallback.js", "wasm/LICENSE_JBIG2", "wasm/LICENSE_OPENJPEG", "LICENSE"]);
  return {
    name: "pdf-files",
    generateBundle() {
      for (const file of files) this.emitFile({ type: "asset", fileName: `pdf/${file}`, source: readFileSync(root + file) });
    },
    configureServer(server) {
      server.middlewares.use("/pdf/", (request, response, next) => {
        const file = request.url?.slice(1).split("?")[0] ?? "";
        if (!files.has(file)) return next();
        if (file.endsWith(".js")) response.setHeader("Content-Type", "text/javascript");
        response.end(readFileSync(root + file));
      });
    },
  };
}

const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react(), pdfFiles()],

  // Tauri serves the built assets from tauri://localhost, so use relative
  // asset paths. Absolute ones fail to resolve in release builds.
  base: './',

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
