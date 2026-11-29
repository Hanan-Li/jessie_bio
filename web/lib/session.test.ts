import { act, renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { getToken, signIn, signOut, useSignOutReason, useToken } from "./session";

describe("session", () => {
  it("keeps the token in sessionStorage", () => {
    expect(getToken()).toBeNull();
    signIn("secret");
    expect(getToken()).toBe("secret");
    expect(window.sessionStorage.getItem("jessie.devToken")).toBe("secret");
    signOut();
    expect(getToken()).toBeNull();
  });

  it("remembers why the user was signed out, until they sign in", () => {
    const { result } = renderHook(() => useSignOutReason());
    expect(result.current).toBeNull();
    act(() => signOut("refused"));
    expect(result.current).toBe("refused");
    act(() => signIn("secret"));
    expect(result.current).toBeNull();
  });

  it("re-renders components when the token changes", () => {
    const { result } = renderHook(() => useToken());
    expect(result.current).toBeNull();
    act(() => signIn("secret"));
    expect(result.current).toBe("secret");
    act(() => signOut());
    expect(result.current).toBeNull();
  });
});
