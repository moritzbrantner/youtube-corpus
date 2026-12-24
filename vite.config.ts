import path from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

import { devProxyTarget } from "./src/app/local-server.ts";

export default defineConfig({
  base: "./",
  plugins: [react(), tailwindcss()],
  resolve: {
    dedupe: ["react", "react-dom"],
    alias: {
      react: path.resolve(process.cwd(), "node_modules/react"),
      "react-dom": path.resolve(process.cwd(), "node_modules/react-dom"),
      "react/jsx-runtime": path.resolve(process.cwd(), "node_modules/react/jsx-runtime.js"),
      "react/jsx-dev-runtime": path.resolve(process.cwd(), "node_modules/react/jsx-dev-runtime.js"),
    },
  },
  clearScreen: false,
  server: {
    port: 5173,
    host: "127.0.0.1",
    proxy: {
      "/api": devProxyTarget(process.env.YOUTUBE_CORPUS_SERVER),
    },
    watch: {
      ignored: ["**/target/**"],
    },
  },
});
