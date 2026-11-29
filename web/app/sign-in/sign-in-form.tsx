"use client";

import { useRouter } from "next/navigation";
import { useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ApiError, api } from "@/lib/api/client";
import { signIn, useSignOutReason } from "@/lib/session";

const REFUSED = "The token was refused. Check JESSIE_DEV_TOKEN on the server.";

export function SignInForm() {
  const router = useRouter();
  const [token, setToken] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);

  // Sent here because a token stopped working? Say so (docs/UX.md §4.1),
  // unless this form has something newer to say.
  const reason = useSignOutReason();
  const shown = error ?? (reason === "refused" ? REFUSED : null);

  async function submit(event: FormEvent) {
    // A form's default is to reload the page with the fields in the URL;
    // the token must never end up there.
    event.preventDefault();
    const candidate = token.trim();
    if (!candidate) return;
    setChecking(true);
    setError(null);
    // Check the token before keeping it, so a typo fails here, next to
    // the field, rather than on the next page.
    try {
      await api("/api/pipelines", { token: candidate });
      signIn(candidate);
      router.replace("/pipelines");
    } catch (failure) {
      setError(
        failure instanceof ApiError && failure.status === 401
          ? REFUSED
          : String((failure as Error).message),
      );
      setChecking(false);
    }
  }

  return (
    <form onSubmit={submit} className="flex flex-col gap-3">
      <label htmlFor="token" className="text-sm font-medium">
        Development token
      </label>
      <Input
        id="token"
        type="password"
        autoComplete="off"
        autoFocus
        value={token}
        onChange={(event) => setToken(event.target.value)}
        aria-invalid={shown ? true : undefined}
        aria-describedby={shown ? "token-error" : "token-help"}
      />
      {shown ? (
        <p id="token-error" role="alert" className="text-sm text-destructive">
          {shown}
        </p>
      ) : (
        <p id="token-help" className="text-sm text-muted-foreground">
          The value of JESSIE_DEV_TOKEN the API was started with. Kept for this tab only.
        </p>
      )}
      <Button type="submit" disabled={checking || token.trim() === ""}>
        {checking ? "Checking…" : "Sign in"}
      </Button>
    </form>
  );
}
