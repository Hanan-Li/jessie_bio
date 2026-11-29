// Written by `npx shadcn init`. `cn` joins Tailwind classes, letting later
// ones win: `cn("p-2", "p-4")` is `"p-4"`. Components take a `className`
// prop and merge it with their own classes this way, so a caller can
// override any of them. shadcn's components import it from `cn` directly.
export { cn } from "cn";
