/**
 * How this site reaches the API (accountsBackendUrl in lib/endpoints.ts). The browser only ever calls this site, so its
 * cookies stay on this host and the API's Origin check sees this site's own address. proxy.ts asks `forward` first:
 *
 *   /api/v1/*                                     → {backend}/v1/*          every call a page makes (lib/api/http.ts)
 *   /oauth/callback/google, …/apple              → {backend}/v1/oauth/callback, keeping the provider URL unversioned
 *   /.well-known/* (but security.txt, our own)    → {backend}, same path    where discovery looks for it
 *   any other /v1/*, /openapi.json                → 404, naming the backend's address
 *
 * Forwarding is a rewrite: method, body, cookies, Origin, query, Set-Cookie, Location and streams pass through as they
 * are. The one thing added is who the visitor is: the API sees this server's address, not the visitor's, so the site
 * names the visitor (X-Accounts-Visitor-Address) and proves it may (X-Accounts-Site-Key, the server's
 * ACCOUNTS_SITE_KEY). Whatever a visitor sends under those names is dropped, and the key never goes to a browser.
 */
import { isIP } from "node:net";
import { NextResponse, type NextRequest } from "next/server";
import { accountsBackendUrl } from "@/lib/endpoints";
import { errorResponse } from "./public-response";

const VISITOR_ADDRESS = "x-accounts-visitor-address";
const SITE_KEY = "x-accounts-site-key";

/** Provider callbacks have a stable public URL while the API route remains versioned internally. */
const CALLBACKS = new Set(["/oauth/callback/google", "/oauth/callback/apple"]);

/** The visitor's address as the host (Vercel) tells it, or null. */
function visitorAddress(headers: Headers): string | null {
  const address = headers.get("x-forwarded-for")?.split(",")[0]?.trim() || headers.get("x-real-ip")?.trim() || "";
  return isIP(address) ? address : null;
}

/** Puts the visitor behind `visitor` (a request's headers) on `headers`, replacing anything already there. */
export function nameVisitor(headers: Headers, visitor: Headers): Headers {
  headers.delete(VISITOR_ADDRESS);
  headers.delete(SITE_KEY);
  const key = process.env.ACCOUNTS_SITE_KEY?.trim();
  const address = visitorAddress(visitor);
  if (key && address) {
    headers.set(VISITOR_ADDRESS, address);
    headers.set(SITE_KEY, key);
  }
  return headers;
}

/** Where an address of this site goes on the API: a path there, null for a 404, undefined when it is not the API's. */
export function backendPath(pathname: string): string | null | undefined {
  if (pathname === "/api/v1/oauth/callback" || pathname.startsWith("/api/v1/oauth/callback/")) return null;
  if (pathname.startsWith("/api/v1/")) return pathname.slice("/api".length);
  if (CALLBACKS.has(pathname)) return `/v1${pathname}`;
  if (pathname.startsWith("/.well-known/") && pathname !== "/.well-known/security.txt") return pathname;
  if (pathname === "/v1" || pathname.startsWith("/v1/") || pathname === "/openapi.json") return null;
  return undefined;
}

/** The answer to a request for the API, or null when the address is the site's own. */
export function forward(request: NextRequest): Response | null {
  const { pathname, search } = request.nextUrl;
  const path = backendPath(pathname);
  if (path === undefined) return null;
  const backend = accountsBackendUrl();
  if (path === null) {
    return errorResponse(404, { code: "not_found", message: "The Silicon Accounts API is not at this address.", hint: `Use ${backend}${pathname === "/openapi.json" ? pathname : "/v1"} instead.` });
  }
  return NextResponse.rewrite(`${backend}${path}${search}`, { request: { headers: nameVisitor(new Headers(request.headers), request.headers) } });
}
