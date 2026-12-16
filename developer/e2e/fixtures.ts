import { type Page } from "@playwright/test";
import type { App } from "../components/publishing/types";
export const account = {
  uuid: "test-author",
  id: "c:author",
  display_name: "Author",
};
export const makeApp = (): App => ({
  app_id: "test-app",
  name: "A useful app",
  description:
    "A useful tool for keeping your ideas close and your work organized. Build small routines, connect your tools, and bring your projects together with a command line made for Carbons and Silicons. It fits into your existing workflow with clear help and dependable commands.",
  logo: "",
  logo_alt: "",
  banner: "",
  banner_alt: "",
  tags: ["productivity"],
  visibility: "public",
  domains: [],
  account_ids: [],
  links: {},
  carousel: [],
  published: false,
  setup_step: 1,
  created_at: "2026-10-08T12:00:00Z",
  updated_at: "2026-10-08T12:00:00Z",
  authors: [{ ...account, joined_at: "2026-10-08T12:00:00Z" }],
  targets: [],
  latest_production: null,
  latest_development: null,
  rating: null,
  review_count: 0,
  installs: 0,
  is_author: true,
  is_admin: true,
});
export async function mock(
  page: Page,
  signedIn = false,
  initial: Partial<ReturnType<typeof makeApp>> = {},
) {
  let app = { ...makeApp(), ...initial };
  const mutations: {
    path: string;
    body: Record<string, unknown>;
    headers: Record<string, string>;
  }[] = [];
  await page.route("**/api/organizations/publishing",route=>route.fulfill({json:{account_uuid:account.uuid,organizations:[]}}));
  await page.route("**/auth/session", route => route.fulfill({json: {signed_in: signedIn}}));
  await page.route("**/api/accounts/**", route => {
    const path = new URL(route.request().url()).pathname.replace("/api/accounts/", "");
    const detail = {app_id: app.app_id, name: app.name, description: app.description, logo_url: null, logo_dark_url: null, homepage_url: null, owner: {...account, kind: "carbon"}, status: "active", source: "silicon_apps", created_at: app.created_at, updated_at: app.updated_at, signin_config: {}, config_version: 1, webhook: {url: null, secret_set: false}, stats: {users: 0, active_last_30d: 0, imported_unclaimed: 0}};
    const body = path === "me" ? {...account, kind: "carbon", pfp_url: null, emails: [], phones: []} : path === "meta" ? {public_url: "https://accounts.teamofsilicons.com", docs_url: "https://accounts.teamofsilicons.com/docs", silicon_apps_url: "https://apps.teamofsilicons.com", features: {}, providers: {google: true, apple: true}, delivery: "local"} : path.startsWith("me/owned-apps") ? {items: [{...detail, users: 0}], next_cursor: null} : path === `apps/${app.app_id}` ? detail : {items: [], next_cursor: null};
    return route.fulfill({json: body});
  });
  await page.route("**/api/apps/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname.replace("/api/apps", "");
    const method = request.method();
    let body: Record<string, unknown> = {};
    try {
      body = request.postDataJSON() || {};
    } catch {}
    if (method !== "GET")
      mutations.push({ path, body, headers: request.headers() });
    let result: unknown = {};
    let status = 200;
    if (path === "/session")
      result = { authenticated: signedIn, account: signedIn ? account : null };
    else if (path === "/telemetry") result = { status: "queued" };
    else if (path === "/apps" && method === "GET")
      result = { items: [], total: 0 };
    else if (path.startsWith("/apps/availability/"))
      result = { available: true };
    else if (path === "/apps" && method === "POST") {
      app = { ...app, ...body };
      result = { app, app_secret: "test-secret-shown-once" };
    } else if (path === "/apps/test-app") {
      if (method === "PATCH") app = { ...app, ...body };
      result = app;
    } else if (path === "/apps/test-app/mcp" && method === "PUT") {
      app.mcp = body.endpoint ? {id: "rev-1", endpoint: body.endpoint as NonNullable<App["mcp"]>["endpoint"]} : null;
      result = app;
    } else if (path === "/apps/test-app/friendliness" && method === "POST") {
      result = app.friendliness_request = {id:"check-1",reason:"manual",requested_at:new Date().toISOString()};
    } else if (path === "/apps/test-app/access") {
      app = { ...app, ...body };
      result = app;
    } else if (path === "/apps/test-app/packages/linux-x86_64") {
      status = 422;
      result = {
        error: {
          code: "validation_failed",
          message: "silicon-accounts --json returned the wrong app_id.",
          hint: "Return test-app in the app_id field.",
          details: {
            command: "silicon-accounts --json",
            expected: "test-app",
            actual: "wrong-app",
            stderr: "contract mismatch",
          },
        },
      };
    } else if (path === "/apps/test-app/readiness")
      result = app.mcp ? {ready:true,errors:[],required_commands:[]} : {
        ready: false,
        errors: [
          {
            field: "packages",
            message: "Upload a validated package and create a release.",
          },
        ],
        required_commands: [],
      };
    else if (path === "/apps/test-app/reviews")
      result = { items: [], rating: null, count: 0 };
    else if (path === "/targets")
      result = { items: [], total_population: null, total_reach: null };
    else if (path === "/apps/test-app/webhook") result = { configured: false };
    else if (path === "/apps/test-app/review")
      result = {
        uuid: account.uuid,
        rating: 5,
        text: "Useful",
        id: account.id,
      };
    else if (
      path.endsWith("/packages") ||
      path.endsWith("/releases") ||
      path.endsWith("/invites") ||
      path === "/invites"
    )
      result = { items: [] };
    else if (path.endsWith("/authors")) result = { items: app.authors };
    else if (path.endsWith("/history")) result = { items: [], total: 0 };
    else if (path === "/auth/logout") result = { authenticated: false };
    await route.fulfill({
      status,
      contentType: "application/json",
      body: JSON.stringify(result),
    });
  });
  return mutations;
}
