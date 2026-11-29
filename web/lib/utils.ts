import { type ClassValue, clsx } from "clsx";
import { twMerge } from "tailwind-merge";

/**
 * Join Tailwind classes, letting later ones win: `cn("p-2", "p-4")` is
 * `"p-4"`. Components take a `className` prop and merge it with their own
 * classes this way, so a caller can override any of them.
 */
export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}
