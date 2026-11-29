import { useSyncExternalStore } from "react";

const noop = () => () => {};

/**
 * `false` while Next renders on the server and during the browser's first
 * render (which must match the server's HTML), `true` after. Code that
 * reads browser-only things such as `localStorage` waits for `true`.
 */
export function useIsClient(): boolean {
  return useSyncExternalStore(
    noop,
    () => true,
    () => false,
  );
}
