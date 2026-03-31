import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import path from "node:path";

export default defineConfig({
  base: "./",
  root: path.resolve(__dirname, "ui"),
  plugins: [react()],
  server: {
    host: "127.0.0.1",
    port: 5173
  },
  build: {
    outDir: path.resolve(__dirname, "ui-dist"),
    emptyOutDir: true
  }
});
