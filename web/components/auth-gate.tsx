"use client";

import { useRouter } from "next/navigation";
import { useEffect, type ReactNode } from "react";

import { useToken } from "@/lib/session";

/** Shows its children only to a signed-in user; anyone else goes to sign in. */
export function AuthGate({ children }: { children: ReactNode }) {
  const token = useToken();
  const router = useRouter();

  // Redirecting is a side effect, so it happens in an effect, after React
  // has rendered, never during the render itself.
  useEffect(() => {
    if (token === null) router.replace("/sign-in");
  }, [token, router]);

  // `undefined`: not known yet (first render). `null`: about to redirect.
  if (!token) return null;
  return children;
}
