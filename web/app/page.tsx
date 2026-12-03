import { redirect } from "next/navigation";

// Runs is home (docs/UX.md §3): what a scientist checks first is how their
// runs are doing.
export default function Home() {
  redirect("/runs");
}
