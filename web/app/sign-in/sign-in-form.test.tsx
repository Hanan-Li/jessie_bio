import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

import { getToken, signOut } from "@/lib/session";

import { SignInForm } from "./sign-in-form";

// The form navigates with Next's router, which only exists inside a
// running Next app; a stand-in records where it was sent.
const replace = vi.fn();
vi.mock("next/navigation", () => ({ useRouter: () => ({ replace }) }));

function answer(status: number, body: unknown) {
  const fetch = vi.fn().mockResolvedValue(new Response(JSON.stringify(body), { status }));
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

afterEach(() => {
  vi.unstubAllGlobals();
  replace.mockReset();
});

describe("SignInForm", () => {
  it("checks the token, keeps it and goes to the pipelines", async () => {
    const fetch = answer(200, { pipelines: [] });
    render(<SignInForm />);

    await userEvent.type(screen.getByLabelText("Development token"), "secret");
    await userEvent.click(screen.getByRole("button", { name: "Sign in" }));

    expect(fetch.mock.calls[0][1].headers.Authorization).toBe("Bearer secret");
    expect(getToken()).toBe("secret");
    expect(replace).toHaveBeenCalledWith("/pipelines");
  });

  it("says when the token is refused, and keeps nothing", async () => {
    answer(401, { error: { code: "unauthorized", message: "missing or invalid token" } });
    render(<SignInForm />);

    await userEvent.type(screen.getByLabelText("Development token"), "typo");
    await userEvent.click(screen.getByRole("button", { name: "Sign in" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("The token was refused");
    expect(getToken()).toBeNull();
    expect(replace).not.toHaveBeenCalled();
  });

  it("explains why a refused session ended", () => {
    signOut("refused");
    render(<SignInForm />);
    expect(screen.getByRole("alert")).toHaveTextContent("The token was refused");
  });
});
