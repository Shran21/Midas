import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// The authenticated local stack serves the panel over HTTPS so the session cookie and passkey origin match production.
const certificate = process.env.MIDAS_DEV_TLS_CERT;
const key = process.env.MIDAS_DEV_TLS_KEY;
const api = process.env.MIDAS_DEV_API ?? "http://127.0.0.1:7443";
const proxy = { target: api, secure: false, ws: true };

// The server sends these to browsers that accept gzip; it does not compress by itself.
const compress = {
  name: "compress",
  apply: "build" as const,
  closeBundle() {
    const assets = new URL("./dist/assets/", import.meta.url);
    for (const name of readdirSync(assets)) {
      if (!/\.(js|css)$/.test(name)) continue;
      const file = new URL(name, assets);
      writeFileSync(
        new URL(`${name}.gz`, assets),
        gzipSync(readFileSync(file), { level: 9 }),
      );
    }
  },
};

export default defineConfig({
  plugins: [react(), compress],
  server: {
    host: certificate ? "localhost" : "127.0.0.1",
    port: 5173,
    strictPort: true,
    https:
      certificate && key
        ? { cert: readFileSync(certificate), key: readFileSync(key) }
        : undefined,
    proxy: { "/health": proxy, "/api": proxy },
  },
});
