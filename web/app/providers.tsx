"use client";
// "use client" marks this file as running in the browser: it holds state
// (the query cache) and React context, which only exist there. The root
// layout, a Server Component, renders it around every page.

import { QueryCache, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";

import { ApiError, isWorthRetrying } from "@/lib/api/client";
import { signOut } from "@/lib/session";

export function makeQueryClient() {
  return new QueryClient({
    queryCache: new QueryCache({
      // A refused token anywhere sends the user back to sign in
      // (docs/UX.md §4.1); `AuthGate` sees the token disappear.
      onError: (error) => {
        if (error instanceof ApiError && error.status === 401) signOut("refused");
      },
    }),
    defaultOptions: {
      queries: {
        retry: (failures, error) => isWorthRetrying(error) && failures < 2,
        staleTime: 10_000,
      },
    },
  });
}

export function Providers({ children }: { children: ReactNode }) {
  // `useState` with a function creates the client once per browser tab and
  // keeps it across re-renders; a plain `new QueryClient()` here would
  // throw the cache away on every render.
  const [client] = useState(makeQueryClient);
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}
