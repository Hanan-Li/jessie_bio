import type { NextConfig } from "next";

// Where the Rust API listens. The browser never talks to it directly: it
// calls `/api/...` on this app's own origin and Next forwards the request
// (docs/UX.md §6), so the two look like one site and no CORS is needed.
const apiUrl = process.env.JESSIE_API_URL ?? "http://127.0.0.1:8470";

const nextConfig: NextConfig = {
  cacheComponents: true,
  partialPrefetching: true,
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
