/**
 * Next 16 proxy (formerly middleware), run before every page and every API call: the API's paths are forwarded to the
 * backend or refused (lib/server/backend.ts), and pages get a fresh CSP nonce per request and the security headers.
 * Static files and the agent files (llms.txt, robots.txt, sitemap.xml, security.txt, the web manifest) never pass
 * through here: the agent files are route handlers with headers of their own.
 *
 * - Content-Security-Policy with the nonce: script-src 'self' 'nonce-…' 'strict-dynamic' (Next adds the nonce to its
 *   own scripts; the root layout adds it to the theme boot script), style-src 'self' 'unsafe-inline',
 *   img-src 'self' https: data: blob: (plus a local stack's own image hosts, see localImageSources),
 *   font-src 'self' data:, connect-src 'self', frame-ancestors 'none', form-action 'self' https:, base-uri 'none'.
 *   Development adds 'unsafe-eval' (React's dev tooling needs it; production never does).
 * - X-Frame-Options DENY, nosniff, Referrer-Policy, and HSTS in production over https.
 * - /embed/v1/buttons: frame-ancestors 'self' <the app's allowed_origins> from GET /v1/apps/{app_id}/public (cached
 *   briefly), and no X-Frame-Options; none configured (or the field missing, or the app unknown) → frame-ancestors
 *   'none' and the page explains why when opened on its own.
 *
 * Request headers handed to the render: x-nonce, x-sa-surface and x-sa-embed-framing (allowed | none). The surface is
 *   public  "/" without a live session: rewritten to the landing page's own route (app/landing), server-rendered with
 *           no account shell and no client providers (its links are plain links, so leaving it is a full page load).
 *           A page load of "/" with a session cookie asks GET /v1/session first (staleSession); a cookie the API no
 *           longer accepts (401) gets the landing too, and is cleared, so the next load needs no question. Client
 *           navigations (RSC) never ask. A direct visit to /landing goes back to "/" (308).
 *   embed   /embed/v1/buttons, a transparent document inside an app's iframe
 *   site    everything else: the account pages, the hosted sign-in pages, device approval
 *
 * /developer and everything under it moved to the developer site (developers.teamofsilicons.com): a 307 to the address
 * GET /v1/meta names as `developer_url` (cached briefly; SILICON_DEVELOPERS_URL, then the production address, when the
 * API cannot say). /developer → its home, /developer/{app_id}[/{tab}] → /apps/{app_id}[/{tab}] there, query kept.
 *
 * Documentation moved to the same developer site: permanent 308 redirects preserve deep paths and queries.
 * Old Accounts articles and Markdown live under /docs/accounts; /docs is shared. /llms.txt and /llms-full.txt are this
 * site's own (app/llms.txt, app/llms-full.txt: web/llms/ as written).
 */
import { NextResponse, type NextRequest } from "next/server";
import { developerDocsPath } from "@/lib/docs-redirects";
import { accountsBackendUrl, accountsUrl, interfacesBackendUrl } from "@/lib/endpoints";
import { forward, nameVisitor } from "@/lib/server/backend";
import { developerUrl, organizationsFormOrigin } from "@/lib/server/meta";
import { SESSION_COOKIES, hasSessionCookie } from "@/lib/server/session";

const isDev = process.env.NODE_ENV === "development";

const APP_ID = /^(?:[a-z0-9_-]{3,30}|[a-z][a-z0-9-]{1,39})$/;
const ORIGIN_TTL_MS = 30_000;
const originCache = new Map<string, { origins: string[]; until: number }>();

/** Keeps only clean `scheme://host[:port]` origins (the same rule as the API's own embed handler). */
function cleanOrigins(list: unknown): string[] {
  if (!Array.isArray(list)) return [];
  const out: string[] = [];
  for (const entry of list) {
    if (typeof entry !== "string") continue;
    let origin: string;
    try {
      const url = new URL(entry.trim());
      if (url.protocol !== "https:" && url.protocol !== "http:") continue;
      if (url.protocol === "http:" && !["localhost", "127.0.0.1", "[::1]"].includes(url.hostname)) continue;
      origin = url.origin;
    } catch {
      continue;
    }
    if (/[\s;,'"*]/.test(origin) || origin === "null" || out.includes(origin)) continue;
    out.push(origin);
  }
  return out;
}

/**
 * The origins allowed to frame the embed for `appId`. The public config gains `allowed_origins` in the API; a config
 * without the field, an unknown or disabled app, or an unreachable API all mean "none configured" (fail closed).
 */
async function frameAncestors(appId: string | null, visitor: Headers): Promise<string[]> {
  const id = appId?.trim() ?? "";
  if (!APP_ID.test(id)) return [];
  const cached = originCache.get(id);
  if (cached && cached.until > Date.now()) return cached.origins;
  let origins: string[] = [];
  try {
    const response = await fetch(`${accountsBackendUrl()}/v1/apps/${encodeURIComponent(id)}/public`, {
      headers: nameVisitor(new Headers({ Accept: "application/json" }), visitor),
      cache: "no-store",
      signal: AbortSignal.timeout(2500),
    });
    if (response.ok) origins = cleanOrigins(((await response.json()) as { allowed_origins?: unknown }).allowed_origins);
  } catch {
    origins = [];
  }
  originCache.set(id, { origins, until: Date.now() + ORIGIN_TTL_MS });
  if (originCache.size > 500) originCache.delete(originCache.keys().next().value as string);
  return origins;
}

/** The address visitors use. Behind another server's proxy, request.url names this deployment instead. */
function publicBase(request: NextRequest): string {
  return accountsUrl() ?? request.url;
}

/** Where an old /developer address of this site lives on the developer site. */
async function developerRedirect(request: NextRequest): Promise<NextResponse> {
  const { pathname, search } = request.nextUrl;
  const rest = pathname.replace(/^\/developer\/?/, "").replace(/\/+$/, "");
  const target = new URL(`${await developerUrl()}/`);
  target.pathname = `${target.pathname.replace(/\/+$/, "")}${rest ? `/apps/${rest}` : "/"}`;
  target.search = search;
  return NextResponse.redirect(target, 307);
}

/**
 * Images come over https in production, which `https:` allows. A local stack serves some over plain http from this
 * machine, and only such loopback origins are ever added:
 *
 * - default profile photos, from the testkit's mock Iris (ACCOUNTS_IRIS_BASE_URL). In development without the variable
 *   (the site started on its own, beside `scripts/dev.sh --web=external`) it is the stack's default mock Iris;
 * - uploaded photos, from the backend's own address ({backend}/v1/photos/…);
 * - Interface logos, from the local Interfaces API (SILICON_INTERFACES_BACKEND_URL).
 */
const DEV_MOCK_IRIS = "http://127.0.0.1:8594";

/** The loopback http origins behind `raw`: its own, and with `aliases` both names of this machine (CSP takes no IPv6 host). */
function loopbackOrigins(raw: string | null | undefined, aliases: boolean): string[] {
  if (!raw) return [];
  try {
    const url = new URL(raw);
    if (url.protocol !== "http:" || !["localhost", "127.0.0.1", "[::1]"].includes(url.hostname)) return [];
    const port = url.port ? `:${url.port}` : "";
    return aliases ? [`http://localhost${port}`, `http://127.0.0.1${port}`] : [url.origin];
  } catch {
    return [];
  }
}

function localImageSources(): string {
  const iris = process.env.ACCOUNTS_IRIS_BASE_URL?.trim() || (process.env.NODE_ENV === "development" ? DEV_MOCK_IRIS : "");
  const origins = [...loopbackOrigins(iris, false), ...loopbackOrigins(accountsBackendUrl(), true), ...loopbackOrigins(interfacesBackendUrl(), true)];
  return [...new Set(origins)].map(origin => ` ${origin}`).join("");
}

/**
 * Whether the session cookie on a page load of "/" is one the API no longer accepts: true only on a 401 from
 * GET /v1/session. Anything else (signed in, the API slow or unreachable) is false, and the account shell decides in
 * the browser as before. The visitor's address goes along, so the API counts the call against the visitor.
 */
async function staleSession(request: NextRequest): Promise<boolean> {
  const cookie = request.headers.get("cookie");
  if (!hasSessionCookie(cookie)) return false;
  const headers = nameVisitor(new Headers({ Accept: "application/json", Cookie: cookie ?? "" }), request.headers);
  const forwarded = request.headers.get("x-forwarded-for");
  if (forwarded) headers.set("X-Forwarded-For", forwarded);
  try {
    const response = await fetch(`${accountsBackendUrl()}/v1/session`, { headers, cache: "no-store", redirect: "manual", signal: AbortSignal.timeout(2500) });
    await response.body?.cancel();
    return response.status === 401;
  } catch {
    return false;
  }
}

/** Clears the session cookies a request carried (the API's own attributes: Path=/, HttpOnly, SameSite=Lax). */
function clearSessionCookies(request: NextRequest, response: NextResponse): void {
  for (const name of SESSION_COOKIES) {
    if (!request.cookies.has(name)) continue;
    response.cookies.set({ name, value: "", path: "/", maxAge: 0, httpOnly: true, sameSite: "lax", secure: name.startsWith("__Host-") });
  }
}

function contentSecurityPolicy(nonce: string, frameAncestorsValue: string, orgFormOrigin = "", connect = ""): string {
  return [
    "default-src 'self'",
    `script-src 'self' 'nonce-${nonce}' 'strict-dynamic'${isDev ? " 'unsafe-eval'" : ""}`,
    "style-src 'self' 'unsafe-inline'",
    `img-src 'self' https: data: blob:${localImageSources()}`,
    "font-src 'self' data:",
    `connect-src 'self'${connect}`,
    "object-src 'none'",
    `frame-ancestors ${frameAncestorsValue}`,
    `form-action 'self' https:${orgFormOrigin}`,
    "base-uri 'none'",
  ].join("; ");
}

export async function proxy(request: NextRequest) {
  const api = forward(request);
  if (api) return api;
  const { pathname, searchParams } = request.nextUrl;
  if (pathname === "/developer" || pathname.startsWith("/developer/")) return developerRedirect(request);
  const docsPath = developerDocsPath(pathname);
  if (docsPath) {
    const target = new URL(`${await developerUrl()}/`);
    target.pathname = `${target.pathname.replace(/\/+$/, "")}${docsPath}`;
    target.search = request.nextUrl.search;
    // Fragments are never sent in HTTP requests. Omitting a fragment in Location lets the browser inherit it.
    return NextResponse.redirect(target, 308);
  }
  // The landing page lives at "/" only.
  if (pathname === "/landing" || pathname.startsWith("/landing/")) return NextResponse.redirect(new URL(`/${request.nextUrl.search}`, publicBase(request)), 308);
  const nonce = btoa(crypto.randomUUID());
  const embed = pathname === "/embed/v1/buttons" || pathname.startsWith("/embed/");
  // "/" is public without a session cookie, and with one the API no longer accepts (asked on page loads only).
  const pageLoad = (request.method === "GET" || request.method === "HEAD") && !request.headers.has("rsc");
  const stale = pathname === "/" && pageLoad && (await staleSession(request));
  const surface = embed ? "embed" : pathname === "/" && (stale || !hasSessionCookie(request.headers.get("cookie"))) ? "public" : "site";
  const ancestors = embed ? await frameAncestors(searchParams.get("app_id") ?? searchParams.get("client_id"), request.headers) : [];
  const orgFormOrigin = pathname.startsWith("/work-invitations/") ? await organizationsFormOrigin() : "";
  // The style guide runs the SDK as an app's page does, so it calls the backend's own address.
  const connect = pathname === "/__kitchen" ? ` ${new URL(accountsBackendUrl()).origin}` : "";
  const csp = contentSecurityPolicy(nonce, ancestors.length ? `'self' ${ancestors.join(" ")}` : "'none'", orgFormOrigin, connect);

  const requestHeaders = new Headers(request.headers);
  // The render must not see a cookie the API refused (the root layout reads it as a hint of a session).
  if (stale) requestHeaders.set("cookie", (request.headers.get("cookie") ?? "").split(";").filter(part => !(SESSION_COOKIES as readonly string[]).includes(part.split("=")[0]?.trim() ?? "")).join(";"));
  requestHeaders.set("x-nonce", nonce);
  requestHeaders.set("Content-Security-Policy", csp);
  requestHeaders.set("x-sa-surface", surface);
  requestHeaders.set("x-sa-embed-framing", embed && ancestors.length ? "allowed" : "none");

  const response = surface === "public"
    ? NextResponse.rewrite(new URL(`/landing${request.nextUrl.search}`, request.url), { request: { headers: requestHeaders } })
    : NextResponse.next({ request: { headers: requestHeaders } });
  if (stale) clearSessionCookies(request, response);
  response.headers.set("Content-Security-Policy", csp);
  if (!ancestors.length) response.headers.set("X-Frame-Options", "DENY");
  response.headers.set("X-Content-Type-Options", "nosniff");
  response.headers.set("Referrer-Policy", pathname.startsWith("/work-invitations/") ? "strict-origin" : "strict-origin-when-cross-origin");
  const https = request.nextUrl.protocol === "https:" || request.headers.get("x-forwarded-proto") === "https";
  if (process.env.NODE_ENV === "production" && https) response.headers.set("Strict-Transport-Security", "max-age=63072000; includeSubDomains");
  return response;
}

export const config = {
  matcher: [
    // The API's paths, whatever headers the request has (lib/server/backend.ts). security.txt is this site's own file.
    "/api/v1/:path*", "/v1/:path*", "/oauth/callback/:path*", "/openapi.json", "/.well-known/((?!security\\.txt$).*)",
    // Documentation must redirect even for prefetch/RSC requests and generated static Markdown files.
    "/docs/:path*", "/docs.md",
    {
      // Every page: not the API's paths (above), Next's static assets, the SDK, public files or the agent files (route
      // handlers with their own headers).
      source: "/((?!api/v1/|v1/|v1$|\\.well-known/|openapi\\.json|_next/static|_next/image|sdk/|fonts/|favicon\\.ico|icon\\.svg|icon-\\d+\\.png|icon-maskable-\\d+\\.png|apple-touch-icon\\.png|og\\.png|robots\\.txt|sitemap\\.xml|llms\\.txt|llms-full\\.txt|manifest\\.webmanifest).*)",
      missing: [
        { type: "header", key: "next-router-prefetch" },
        { type: "header", key: "purpose", value: "prefetch" },
      ],
    },
  ],
};
