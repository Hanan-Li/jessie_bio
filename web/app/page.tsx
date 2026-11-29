import { redirect } from "next/navigation";

// Pipelines is home until the runs list exists (docs/UX.md §3).
export default function Home() {
  redirect("/pipelines");
}
