/**
 * What this site answers on addresses that belong to the API. The site never passes a request on: a page's own calls go
 * straight to the backend (lib/api/http.ts), and here a browser is only redirected there or told where to go.
 *
 *   /oauth/callback/google, …/apple    → 307 to {backend}/v1/oauth/callback/…, query, method and body intact. Google and
 *                                         Apple send browsers to this address; it is registered with them.
 *   /.well-known/*                      → 307 to {backend}, same path; but security.txt and the two names of the
 *                                         discovery document are this site's own files (app/.well-known).
 *   /v1/*, /api/v1/*, /openapi.json     → 404, naming the backend's address
 */
import { accountsBackendUrl } from "@/lib/endpoints";
import { CORS_HEADERS, errorResponse } from "./public-response";

const CALLBACKS = new Set(["/oauth/callback/google", "/oauth/callback/apple"]);
const isApi = (pathname: string) => pathname === "/openapi.json" || /^(\/api)?\/v1(\/|$)/.test(pathname);

/** The answer to a request for one of the API's addresses, or null when the address is the site's own. */
export function backendAnswer({ pathname, search }: { pathname: string; search: string }): Response | null {
  const callback = CALLBACKS.has(pathname);
  if (callback || pathname.startsWith("/.well-known/")) {
    const location = `${accountsBackendUrl()}${callback ? "/v1" : ""}${pathname}${search}`;
    return new Response(null, { status: 307, headers: { Location: location, "Cache-Control": "no-store", ...(callback ? {} : CORS_HEADERS) } });
  }
  if (!isApi(pathname)) return null;
  return errorResponse(404, { code: "not_found", message: "The Silicon Accounts API is not at this address.", hint: `Use ${accountsBackendUrl()}${pathname === "/openapi.json" ? pathname : "/v1"} instead.` });
}
