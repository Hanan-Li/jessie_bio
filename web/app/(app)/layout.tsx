// `(app)` in parentheses is a route group: it shares this layout between
// the pages inside it without adding `/app` to their URLs. Sign-in sits
// outside it, so it has no sidebar and no sign-in check.
import { AuthGate } from "@/components/auth-gate";
import { Sidebar } from "@/components/sidebar";

export default function AppLayout({ children }: LayoutProps<"/">) {
  return (
    <AuthGate>
      <div className="flex min-h-screen">
        <Sidebar />
        <main className="min-w-0 flex-1 px-8 py-6">{children}</main>
      </div>
    </AuthGate>
  );
}
