/**
 * A Playwright-side mock of the Silicon Accounts API for screenshots and page work without the Rust server.
 * `mockApi(page, options)` answers the API's paths (/v1/*, /.well-known/*) inside the browser from the fixtures, at
 * whichever address the page calls them, with the CORS answer the server gives the site's own pages. Routes name the
 * API's paths (/v1/me); add or override them per screen with `routes`. Unknown routes answer 404 with an API error body,
 * like the server.
 *
 *   await mockApi(page, { as: "carbon", routes: [["GET /v1/me/apps", () => ({ json: { items: [], next_cursor: null } })]] });
 *
 * Requests the Next server makes itself (proxy.ts reading an app's allowed origins for the embed's frame-ancestors)
 * never reach the browser, so they go to the real SILICON_ACCOUNTS_BACKEND_URL; scripts/screens.ts handles that for the style
 * guide's embed samples.
 */
import type { Page, Route } from "@playwright/test";
import * as data from "./fixtures";

export interface MockRequest {
  method: string;
  path: string;
  params: Record<string, string>;
  query: URLSearchParams;
  body: unknown;
}

export interface MockReply {
  status?: number;
  json?: unknown;
  text?: string;
  headers?: Record<string, string>;
  /** Milliseconds before answering (to see loading states). */
  delay?: number;
}

export type MockHandler = (request: MockRequest) => MockReply | null | undefined | Promise<MockReply | null | undefined>;
/** `["GET /v1/apps/:appId", handler]`; later entries win over earlier ones and over the defaults. */
export type MockRoute = [string, MockHandler];

export interface MockOptions {
  /** Who is signed in: a Carbon (default) or nobody. */
  as?: "carbon" | "signed-out";
  routes?: MockRoute[];
  /** Called for every request the mock answers (for assertions). */
  onRequest?: (request: MockRequest) => void;
}

export const apiError = (status: number, code: string, message: string, hint?: string): MockReply => ({ status, json: { error: { code, message, hint: hint ?? null } } });

function compile(pattern: string): { method: string; regex: RegExp; keys: string[] } {
  const [method = "GET", path = "/"] = pattern.trim().split(/\s+/, 2);
  const keys: string[] = [];
  const source = path.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/\\:([A-Za-z_]\w*)|:([A-Za-z_]\w*)/g, (_, a: string | undefined, b: string | undefined) => {
    keys.push((a ?? b) as string);
    return "([^/]+)";
  });
  return { method: method.toUpperCase(), regex: new RegExp(`^${source}/?$`), keys };
}

/** The default answers: a signed-in Carbon with apps, Silicons, proofs and owned apps. */
export function defaultRoutes(signedIn: boolean): MockRoute[] {
  const auth = (reply: () => MockReply): MockHandler => () => (signedIn ? reply() : apiError(401, "unauthenticated", "This request needs a signed-in Carbon or Silicon, and this browser has no session.", "Sign in at /sign-in, then try again."));
  return [
    ["GET /healthz", () => ({ text: "ok" })],
    ["GET /readyz", () => ({ json: { database: "ok" } })],
    // The SDK learns the API's address here (CORS *, like the server).
    ["GET /.well-known/openid-configuration", () => ({ json: { issuer: data.meta.public_url, token_endpoint: `${data.meta.backend_url}/v1/oauth/token` }, headers: { "access-control-allow-origin": "*" } })],
    ["GET /v1/meta", () => ({ json: data.meta })],
    ["GET /v1/session", auth(() => ({ json: data.session }))],
    ["GET /v1/session/accounts", auth(() => ({ json: { accounts: [{ ...data.carbonSummary, org: null, is_main: true }] } }))],
    ["POST /v1/session/signout", () => ({ status: 204 })],
    ["GET /v1/me", auth(() => ({ json: data.carbon }))],
    ["PATCH /v1/me", auth(() => ({ json: data.carbon }))],
    ["GET /v1/me/emails", auth(() => ({ json: data.carbon.emails }))],
    ["GET /v1/me/phones", auth(() => ({ json: data.carbon.phones }))],
    ["GET /v1/me/identities", auth(() => ({ json: data.carbon.identities }))],
    ["GET /v1/me/apps", auth(() => ({ json: data.page(data.myApps) }))],
    ["GET /v1/me/sessions", auth(() => ({ json: data.page(data.sessions) }))],
    ["GET /v1/me/history", auth(() => ({ json: data.page(data.history) }))],
    ["GET /v1/me/proofs", auth(() => ({ json: data.page(data.proofs) }))],
    ["GET /v1/me/interface-sessions", auth(() => ({ json: { sessions: [] } }))],
    ["GET /v1/me/silicons", auth(() => ({ json: data.page(data.silicons) }))],
    ["GET /v1/me/custodian-requests", auth(() => ({ json: data.page(data.custodianRequests) }))],
    ["GET /v1/me/owned-apps", auth(() => ({ json: data.page(data.ownedApps()) }))],
    ["GET /v1/ids/available", ({ query }) => {
      const id = query.get("id") ?? "";
      const taken = ["c:saket", "c:shubham", "si:scout"].includes(id.toLowerCase());
      return { json: { id, available: !taken, reason: taken ? "taken" : null, message: taken ? `${id} is taken.` : `${id} is available.`, reclaimable: false, suggestions: taken ? [`${id}-2`, `${id}-dev`] : [] } };
    }],
    ["GET /v1/apps/:appId/public", ({ params }) => {
      // Like the server: CORS * on success and on errors, so the SDK on an app's page can read either.
      const app = data.appPublic(params.appId ?? "");
      const reply = app ? { json: app } : apiError(404, "app_not_found", `No app with app_id '${params.appId}' exists.`, "Check the app_id; apps are created in Silicon Apps.");
      return { ...reply, headers: { ...reply.headers, "access-control-allow-origin": "*" } };
    }],
    ["GET /v1/apps/:appId", ({ params }) => {
      if (!signedIn) return apiError(401, "unauthenticated", "This request needs a signed-in Carbon or Silicon, and this browser has no session.", "Sign in at /sign-in, then try again.");
      const detail = data.appDetail(params.appId ?? "");
      return detail ? { json: detail } : apiError(404, "app_not_found", `No app with app_id '${params.appId}' exists.`, "Check the app_id.");
    }],
    ["GET /v1/apps/:appId/users", auth(() => ({ json: data.page(data.appUsers) }))],
    ["GET /v1/apps/:appId/imports", auth(() => ({ json: data.page([data.importJob]) }))],
    ["GET /v1/apps/:appId/webhook/deliveries", auth(() => ({ json: data.page(data.deliveries) }))],
    ["GET /v1/apps/:appId/proofs", auth(() => ({ json: data.page([]) }))],
    ["GET /v1/apps/:appId/signin-config/history", auth(() => ({ json: data.page([]) }))],
    ["GET /v1/flows/:id", ({ params }) => {
      const [, appId = "briefcase"] = /^flow_(.+)$/.exec(params.id ?? "") ?? [];
      const flow = data.flowView(appId);
      return flow ? { json: { flow } } : apiError(404, "flow_not_found", "This sign-in has ended or never existed.", "Start again from the app.");
    }],
  ];
}

/** Installs the mock on a page. Call before page.goto(). */
export async function mockApi(page: Page, options: MockOptions = {}): Promise<void> {
  const signedIn = options.as !== "signed-out";
  const table = [...defaultRoutes(signedIn), ...(options.routes ?? [])].map(([pattern, handler]) => ({ ...compile(pattern), handler, pattern }));

  const handle = async (route: Route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname;
    let body: unknown = null;
    try {
      body = request.postDataJSON();
    } catch {
      body = request.postData();
    }
    const method = request.method().toUpperCase();
    // Like the server for the site's own pages: the exact origin, with credentials.
    const origin = request.headers().origin;
    const cors: Record<string, string> = origin ? { "access-control-allow-origin": origin, "access-control-allow-credentials": "true", "access-control-expose-headers": "x-request-id, retry-after" } : {};
    if (method === "OPTIONS") {
      return route.fulfill({ status: 204, headers: { ...cors, "access-control-allow-methods": "GET, POST, PATCH, DELETE", "access-control-allow-headers": request.headers()["access-control-request-headers"] ?? "" } });
    }
    // Later entries win: search from the end.
    for (let index = table.length - 1; index >= 0; index--) {
      const entry = table[index];
      if (!entry || entry.method !== method) continue;
      const match = entry.regex.exec(path);
      if (!match) continue;
      const params = Object.fromEntries(entry.keys.map((key, i) => [key, decodeURIComponent(match[i + 1] ?? "")]));
      const mockRequest: MockRequest = { method, path, params, query: url.searchParams, body };
      options.onRequest?.(mockRequest);
      const reply = await entry.handler(mockRequest);
      if (!reply) continue;
      if (reply.delay) await new Promise(resolve => setTimeout(resolve, reply.delay));
      const status = reply.status ?? 200;
      if (status === 204) return route.fulfill({ status, headers: { "x-request-id": "mock", ...cors } });
      return route.fulfill({
        status,
        headers: { "content-type": reply.text !== undefined ? "text/plain" : "application/json", "x-request-id": "mock", ...cors, ...reply.headers },
        body: reply.text ?? JSON.stringify(reply.json ?? null),
      });
    }
    const reply = apiError(404, "not_found", `${method} ${path} is not part of the mock API.`, "Add a route to the screen's mocks (see web/README.md).");
    return route.fulfill({ status: 404, headers: { "content-type": "application/json", "x-request-id": "mock", ...cors }, body: JSON.stringify(reply.json) });
  };

  await page.route(url => /^\/(v1|healthz|readyz|\.well-known)(\/|$)/.test(new URL(url).pathname), handle);
}
