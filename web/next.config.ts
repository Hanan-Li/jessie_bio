import type { NextConfig } from "next";

// Where the Rust API listens. The browser never talks to it directly: it
// calls `/api/...` on this app's own origin and Next forwards the request
// (docs/UX.md §6), so the two look like one site and no CORS is needed.
const apiUrl = process.env.JESSIE_API_URL ?? "http://127.0.0.1:8470";

const nextConfig: NextConfig = {
  cacheComponents: true,
  partialPrefetching: true,
  experimental: {
    // In development, Next 16 checks that every page can be shown at once
    // from a shell prerendered on the server. This app draws its pages in
    // the browser after sign-in (the server has no token, so `AuthGate`
    // renders nothing there), so every page would be reported as an error
    // in the console and the dev overlay. Only check pages that ask for it
    // with `export const instant = true`.
    instantInsights: { validationLevel: "manual-warning" },
  },
  turbopack: {
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
    },
  },
  async rewrites() {
    return [{ source: "/api/:path*", destination: `${apiUrl}/api/:path*` }];
  },
};

export default nextConfig;
