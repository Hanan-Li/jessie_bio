/**
 * The one way the UI talks to the API (docs/UX.md §10, layer 1).
 *
 * Every request goes to `/api/...` on this app's origin (Next forwards it
 * to the Rust API), carries the development token, and either returns the
 * parsed JSON or throws an `ApiError`. Components never call `fetch`
 * themselves; they use the query hooks built on this.
 */
import { getToken } from "@/lib/session";

/**
 * A failed request, in the API's own terms: every error reply is
 * `{ "error": { "code", "message", "details" } }` (docs/design/api.md), and
 * the UI branches on `code`, never on the message text.
 */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly details?: unknown,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

export type RequestOptions = {
  method?: "GET" | "POST";
  body?: unknown;
  /** Use this token instead of the stored one (the sign-in check). */
  token?: string;
};

export async function api<T>(path: string, options: RequestOptions = {}): Promise<T> {
  const headers: Record<string, string> = { Accept: "application/json" };
  const token = options.token ?? getToken();
  if (token) headers.Authorization = `Bearer ${token}`;
  if (options.body !== undefined) headers["Content-Type"] = "application/json";

  let response: Response;
  try {
    response = await fetch(path, {
      method: options.method ?? "GET",
      headers,
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
    });
  } catch {
    // `fetch` only throws when no reply came back at all.
    throw new ApiError(0, "network_error", "Couldn't reach the server. Check your connection.");
  }

  const text = await response.text();
  const json = parseJson(text);
  if (response.ok) return json as T;
  throw errorFrom(response.status, json);
}

/**
 * A file as text, with the token: how the run page reads a log. Logs are
 * shown as text, never as HTML, so they need no sandboxed iframe.
 */
export async function apiText(path: string): Promise<string> {
  const headers: Record<string, string> = {};
  const token = getToken();
  if (token) headers.Authorization = `Bearer ${token}`;
  let response: Response;
  try {
    response = await fetch(path, { headers });
  } catch {
    throw new ApiError(0, "network_error", "Couldn't reach the server. Check your connection.");
  }
  const text = await response.text();
  if (response.ok) return text;
  throw errorFrom(response.status, parseJson(text));
}

/**
 * Download a file the API serves as an attachment (an export, say): the
 * bytes and the file name from `Content-Disposition`. A plain link can't
 * carry the development token, so the browser fetches it here instead.
 */
export async function apiDownload(path: string): Promise<{ blob: Blob; fileName: string }> {
  const headers: Record<string, string> = {};
  const token = getToken();
  if (token) headers.Authorization = `Bearer ${token}`;
  let response: Response;
  try {
    response = await fetch(path, { headers });
  } catch {
    throw new ApiError(0, "network_error", "Couldn't reach the server. Check your connection.");
  }
  if (!response.ok) throw errorFrom(response.status, parseJson(await response.text()));
  const disposition = response.headers.get("Content-Disposition") ?? "";
  const fileName = /filename="([^"]+)"/.exec(disposition)?.[1] ?? "download";
  return { blob: await response.blob(), fileName };
}

function parseJson(text: string): unknown {
  if (text === "") return undefined;
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

/**
 * The error envelope, or, when the reply isn't one (the API is down and
 * the proxy answered instead), an error that says so.
 */
export function errorFrom(status: number, json: unknown): ApiError {
  const error = (json as { error?: { code?: unknown; message?: unknown; details?: unknown } })
    ?.error;
  if (error && typeof error.code === "string" && typeof error.message === "string") {
    return new ApiError(status, error.code, error.message, error.details);
  }
  return new ApiError(
    status,
    "api_unreachable",
    `The API didn't answer (HTTP ${status}). Is it running?`,
  );
}

/** 4xx errors won't change on a retry; network errors and 5xx might. */
export function isWorthRetrying(error: unknown): boolean {
  return !(error instanceof ApiError && error.status >= 400 && error.status < 500);
}
