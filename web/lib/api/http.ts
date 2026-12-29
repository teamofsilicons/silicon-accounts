/**
 * The fetch wrapper every endpoint goes through: straight to the backend's own address, with its cookies (another origin
 * but the same site; the backend lets this site's exact origin in), JSON in and out, errors mapped to ApiError (message + hint), Idempotency-Key support, headers set once for every
 * request (the telemetry opt-out) and a 401 hook so the shell can send people to sign in.
 *
 * Callers name the API's own paths (/v1/me); `apiUrl` is the one place that puts the backend's address before them. The
 * address comes from the server with the page (Providers), so one build works with any backend. A new kind of route or
 * request header also needs the backend's leave: crates/server/src/paths.rs `is_site_page_path`, middleware/policy.rs.
 *
 * Framework-free: the TanStack Query hooks (lib/query) and any plain code call these functions.
 */
import { devAnswer, devFailure } from "../dev-states";
import { ApiError, errorFromResponse, networkError } from "./errors";

export type HttpMethod = "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
export type QueryValue = string | number | boolean | null | undefined | readonly (string | number)[];

export interface RequestOptions {
  method?: HttpMethod;
  query?: Record<string, QueryValue>;
  /** JSON body (serialized). */
  body?: unknown;
  /** A raw body (an image, CSV text, a form) sent as is with `contentType`. */
  raw?: BodyInit;
  contentType?: string;
  headers?: Record<string, string>;
  /** Sends `Idempotency-Key`. `true` generates a fresh key; pass your own to make retries of the same action safe. */
  idempotencyKey?: string | true;
  /** Credentials for app-authenticated endpoints (tools and docs only; the account site never holds a secret). */
  auth?: { basic: { appId: string; secret: string } } | { bearer: string };
  signal?: AbortSignal;
  /** Do not call the global 401 handler (for calls that expect 401, such as reading the session). */
  quiet401?: boolean;
}

export interface ApiConfig {
  /** The backend's address, without a slash at the end. */
  backendUrl?: string;
  /** Called once per request that fails with 401, unless the call passed `quiet401`. */
  onUnauthenticated?: (error: ApiError) => void;
}

const config: ApiConfig = {};
/** Headers sent with every request, merged by name (setApiHeader), never replaced wholesale. */
const globalHeaders = new Map<string, string>();

/** Changes how the client talks to Silicon Accounts. */
export function configureApi(next: Partial<ApiConfig>): void {
  Object.assign(config, next);
}

/** Sets (or with null, removes) one header sent with every request, for example `X-Accounts-Telemetry: off`. */
export function setApiHeader(name: string, value: string | null): void {
  if (value === null) globalHeaders.delete(name);
  else globalHeaders.set(name, value);
}

/** The backend's address for an API path: /v1/me → https://backend.…/v1/me. */
export const apiUrl = (path: string): string => `${config.backendUrl ?? ""}${path}`;

/**
 * The last step after a page changed who is signed in: the browser itself (never a fetch) goes here and the backend sends
 * it on, to a finished sign-in's own redirect or to a path of this site. On the way it sets the session cookies again,
 * because Safari keeps those a fetch from this address received for 7 days only.
 */
export const sessionReturnUrl = (onwards: { flow: string } | { to: string }): string => apiUrl(`/v1/session/return${queryString(onwards)}`);

/** A fresh Idempotency-Key (1..200 chars). Keep it for the retries of one logical action. */
export function newIdempotencyKey(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") return crypto.randomUUID();
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("");
}

/** Encodes a path segment (ids such as `c:saket`, emails, app ids). */
export const seg = (value: string | number): string => encodeURIComponent(String(value));

export function queryString(query: Record<string, QueryValue> | undefined): string {
  if (!query) return "";
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value === undefined || value === null || value === "") continue;
    if (Array.isArray(value)) for (const item of value) params.append(key, String(item));
    else params.set(key, String(value));
  }
  const text = params.toString();
  return text ? `?${text}` : "";
}

function basic(appId: string, secret: string): string {
  const bytes = new TextEncoder().encode(`${appId}:${secret}`);
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return `Basic ${btoa(binary)}`;
}

async function readBody(response: Response): Promise<unknown> {
  if (response.status === 204 || response.status === 205) return null;
  const text = await response.text();
  if (!text) return null;
  const type = response.headers.get("content-type") ?? "";
  if (type.includes("json") || /^[\s]*[[{]/.test(text)) {
    try {
      return JSON.parse(text);
    } catch {
      return text;
    }
  }
  return text;
}

// Bind account-page requests to the identity this tab rendered. A cookie can change in another tab.
let renderedProfile: string | undefined;

/** Performs one API call. Resolves with the parsed JSON body (or null for 204); rejects with ApiError. */
export async function request<T>(path: string, options: RequestOptions = {}): Promise<T> {
  const method = options.method ?? (options.body !== undefined || options.raw !== undefined ? "POST" : "GET");
  const headers: Record<string, string> = { Accept: "application/json", ...Object.fromEntries(globalHeaders), ...options.headers };
  if (renderedProfile && !options.auth && (path === "/v1/me" || path.startsWith("/v1/me/") || path.startsWith("/v1/session/"))) {
    headers["X-Accounts-Profile"] = renderedProfile;
  }
  let body: BodyInit | undefined;
  if (options.raw !== undefined) {
    body = options.raw;
    if (options.contentType) headers["Content-Type"] = options.contentType;
  } else if (options.body !== undefined) {
    body = JSON.stringify(options.body);
    headers["Content-Type"] = options.contentType ?? "application/json";
  }
  if (options.idempotencyKey) headers["Idempotency-Key"] = options.idempotencyKey === true ? newIdempotencyKey() : options.idempotencyKey;
  if (options.auth) headers.Authorization = "basic" in options.auth ? basic(options.auth.basic.appId, options.auth.basic.secret) : `Bearer ${options.auth.bearer}`;
  const url = `${apiUrl(path)}${queryString(options.query)}`;

  // Development only: the dev states (lib/dev-states.ts) may answer this read themselves, delay it, fail it, or change
  // the API's answer. Production builds never ask.
  const dev = process.env.NODE_ENV === "development" ? devAnswer(method, path) : null;
  if (dev?.delay) await new Promise(resolve => setTimeout(resolve, dev.delay));
  if (dev?.replace !== undefined) return dev.replace as T;

  let response: Response;
  try {
    // The NODE_ENV test (not just `dev`) lets production builds drop devFailure and its text.
    response = process.env.NODE_ENV === "development" && dev?.fail ? devFailure() : await fetch(url, { method, headers, body, credentials: "include", signal: options.signal, cache: "no-store" });
  } catch (error) {
    throw networkError(error, method, path);
  }
  let parsed = await readBody(response).catch(() => null);
  if (dev?.patch && response.ok) parsed = dev.patch(parsed);
  if (!response.ok) {
    const error = errorFromResponse(response, parsed, method, path);
    if (error.code === "browser_account_changed" && typeof window !== "undefined") window.location.replace("/");
    if (error.status === 401 && !options.quiet401) config.onUnauthenticated?.(error);
    throw error;
  }
  if (typeof window !== "undefined" && path === "/v1/session" && !options.auth) {
    const profile = (parsed as { account?: { uuid?: string } } | null)?.account?.uuid;
    if (profile && renderedProfile && renderedProfile !== profile) window.location.replace("/");
    else if (profile) renderedProfile = profile;
  }
  return parsed as T;
}

/** Form-encoded POST body (the OAuth endpoints accept both; forms are what generic OAuth clients send). */
export function formBody(fields: Record<string, string | undefined>): URLSearchParams {
  const form = new URLSearchParams();
  for (const [key, value] of Object.entries(fields)) if (value !== undefined) form.set(key, value);
  return form;
}
