import { defineConfig } from "astro/config";
import sitemap from "@astrojs/sitemap";

// GitHub Pages project site: https://edgel00p.github.io/HighTV/
export default defineConfig({
  site: "https://edgel00p.github.io",
  base: "/HighTV/",
  output: "static",
  outDir: "./dist",
  integrations: [sitemap()],
  build: {
    inlineStylesheets: "auto",
  },
  devToolbar: {
    enabled: false,
  },
});