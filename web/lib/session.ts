/**
 * The development token, kept for this browser tab only (`sessionStorage`,
 * docs/UX.md §4.1), so closing the tab signs out.
 *
 * React components read it with `useToken()`, built on React's
 * `useSyncExternalStore`: the store lives outside React, and the hook
 * re-renders every component that uses it whenever `notify()` runs.
 */
import { useSyncExternalStore } from "react";

const TOKEN_KEY = "jessie.devToken";
const REASON_KEY = "jessie.signOutReason";

/** Why the user was sent back to sign in, shown on the sign-in page. */
export type SignOutReason = "refused";

const listeners = new Set<() => void>();

function notify() {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

// Storage can throw (private windows, blocked site data), and doesn't
// exist at all while Next prerenders a page on the server. Either way the
// answer is "no token".
function read(key: string): string | null {
  try {
    return window.sessionStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string | null) {
  try {
    if (value === null) window.sessionStorage.removeItem(key);
    else window.sessionStorage.setItem(key, value);
  } catch {
    // Nothing to do: the user signs in again next time.
  }
}

export function getToken(): string | null {
  return read(TOKEN_KEY);
}

export function signIn(token: string) {
  write(TOKEN_KEY, token);
  write(REASON_KEY, null);
  notify();
}

export function signOut(reason?: SignOutReason) {
  write(TOKEN_KEY, null);
  write(REASON_KEY, reason ?? null);
  notify();
}

function getSignOutReason(): SignOutReason | null {
  return read(REASON_KEY) === "refused" ? "refused" : null;
}

/** Why the user was last signed out, until they sign in again. */
export function useSignOutReason(): SignOutReason | null {
  return useSyncExternalStore(subscribe, getSignOutReason, () => null);
}

/**
 * The token, `null` when signed out, or `undefined` while it can't be known
 * yet: on the server, and during the first render in the browser, which
 * must match the server's HTML. Callers wait for a real answer before
 * redirecting.
 */
export function useToken(): string | null | undefined {
  return useSyncExternalStore(subscribe, getToken, () => undefined);
}
