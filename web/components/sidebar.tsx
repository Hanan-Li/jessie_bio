"use client";

import { Boxes, Database, LogOut, Play, Workflow } from "lucide-react";
import Link from "next/link";
import { usePathname } from "next/navigation";

import { signOut } from "@/lib/session";
import { cn } from "@/lib/utils";

// The four places of docs/UX.md §3, in its order.
const places = [
  { href: "/runs", label: "Runs", icon: Play },
  { href: "/pipelines", label: "Pipelines", icon: Workflow },
  { href: "/datasets", label: "Datasets", icon: Database },
  { href: "/compute", label: "Compute", icon: Boxes },
];

export function Sidebar() {
  const pathname = usePathname();
  return (
    <nav className="flex w-52 shrink-0 flex-col border-r bg-muted/40 p-3" aria-label="Main">
      <div className="px-2 pb-4 pt-1 font-semibold">Jessie Bio</div>
      <ul className="flex flex-col gap-0.5">
        {places.map(({ href, label, icon: Icon }) => {
          const active = pathname === href || pathname.startsWith(`${href}/`);
          return (
            <li key={href}>
              <Link
                href={href}
                aria-current={active ? "page" : undefined}
                className={cn(
                  "flex items-center gap-2 rounded-md px-2 py-1.5 text-sm text-muted-foreground hover:bg-muted hover:text-foreground",
                  active && "bg-muted font-medium text-foreground",
                )}
              >
                <Icon className="size-4" aria-hidden />
                {label}
              </Link>
            </li>
          );
        })}
      </ul>
      <div className="mt-auto flex items-center justify-between border-t px-2 pt-3 text-sm">
        <span className="text-muted-foreground">Developer</span>
        <button
          type="button"
          onClick={() => signOut()}
          className="rounded-md p-1 text-muted-foreground hover:bg-muted hover:text-foreground cursor-pointer"
          title="Sign out"
          aria-label="Sign out"
        >
          <LogOut className="size-4" aria-hidden />
        </button>
      </div>
    </nav>
  );
}
