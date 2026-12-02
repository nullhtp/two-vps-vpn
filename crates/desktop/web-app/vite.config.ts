import { fileURLToPath, URL } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig, loadEnv, type Plugin } from "vite";

// Keep HTML cookie-friendly (no crossorigin on same-origin assets) and strip URLs in CSS comments.
function cspSanitizeBundle(): Plugin {
  return {
    name: "csp-sanitize-bundle",
    enforce: "post",
    transformIndexHtml(html) {
      return html.replace(/ crossorigin(?:="[^"]*")?/g, "");
    },
    generateBundle(_options, bundle) {
      for (const item of Object.values(bundle)) {
        if (item.type === "asset" && item.fileName.endsWith(".css") && typeof item.source === "string") {
          item.source = item.source.replaceAll(" | https://tailwindcss.com", "");
        }
      }
    },
  };
}

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, ".", "VPN_");
  const apiTarget = `http://127.0.0.1:${env.VPN_PORT || "8080"}`;

  return {
    plugins: [react(), tailwindcss(), cspSanitizeBundle()],
    base: "/",
    resolve: {
      alias: {
        "@": fileURLToPath(new URL("./src", import.meta.url)),
      },
    },
    build: {
      outDir: "../web",
      emptyOutDir: true,
      cssCodeSplit: false,
      sourcemap: false,
      rollupOptions: {
        output: {
          entryFileNames: "app.js",
          inlineDynamicImports: true,
          assetFileNames: (assetInfo) => {
            if (
              assetInfo.names?.some((n) => n.endsWith(".css")) ||
              assetInfo.name?.endsWith(".css")
            ) {
              return "styles.css";
            }
            return "assets/[name]-[hash][extname]";
          },
        },
      },
    },
    server: {
      proxy: {
        "/api": {
          target: apiTarget,
          changeOrigin: true,
        },
        "/auth": {
          target: apiTarget,
          changeOrigin: true,
        },
      },
    },
  };
});
