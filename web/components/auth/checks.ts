/**
 * Interaction checks of the hosted sign-in, CLI device approval, the embed and the SDK, in a real browser. Each check
 * fails on a broken expectation, a page error, or a console error other than the failed requests it provokes on
 * purpose. Screenshots of the same pages are in ./screens.ts.
 *
 *   pnpm -C web exec tsx components/auth/checks.ts --base http://localhost:8590
 *        mock API (the browser's /v1 calls answered by scripts/mock with ./mocks/flows.ts), against any running site
 *   … --engine webkit                    the same in WebKit (Safari)
 *   … --only phone                       checks whose name contains "phone"
 *   pnpm -C web exec tsx components/auth/checks.ts --live http://localhost:8590
 *        end to end against a running site and accounts-api: the dev outbox on (ACCOUNTS_EXPOSE_DEV_OUTBOX=true), a
 *        database seeded from testkit/fake-apps.json and the testkit's mock Google/Apple (LIVE_OIDC_URL, default
 *        http://127.0.0.1:8591). LIVE_PSQL="psql … -d <db>" enables the expired-flow check. Each browser sends its own
 *        X-Forwarded-For; with ACCOUNTS_TRUST_FORWARDED_FOR=true per-network send limits then apply per check.
 *   CHECKS_SHOTS=<dir>  screenshots of every open page of a check that failed.
 *
 * The fake apps' own pages (their callbacks, and app pages that embed the buttons or load the SDK) are answered inside
 * the browser on their registered origin (LIVE_APP_ORIGIN, default http://127.0.0.1:8593): what matters is the
 * address the browser was sent to, and that origin is in the fake apps' allowed_origins.
 */
import { execSync } from "node:child_process";
import { generateKeyPairSync, randomBytes } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { deflateSync } from "node:zlib";
import * as esbuild from "esbuild";
import { chromium, expect, webkit, type Browser, type BrowserContext, type Locator, type Page } from "@playwright/test";
import type { FlowView } from "../../lib/api/types";
import { mockApi, type MockRequest } from "../../scripts/mock/api";
import type { MockRoute } from "../../scripts/screens-types";
import { SAMPLE_ACCOUNT, sampleFlow } from "./mocks/flows";
import { apiError, appOf, deviceRoutes, flowJson, flowPath, flowRoutes, typeBirthDate } from "./screens";

const webRoot = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
/** The fake apps' registered origin (their redirect URIs and allowed_origins). */
const APP_ORIGIN = process.env.LIVE_APP_ORIGIN ?? "http://127.0.0.1:8593";

/* ------------------------------------------------------------------------------------------------------------------ */
/* Helpers                                                                                                             */
/* ------------------------------------------------------------------------------------------------------------------ */

export interface CheckEnv {
  page: Page;
  context: BrowserContext;
  /** The site under test. */
  base: string;
  /** An app's own origin (answered inside the browser). */
  appOrigin: string;
  /** Every request the mock API answered, in order. */
  requests: MockRequest[];
  /** Serves `html` as a page of the app's origin at `path`; returns its URL. */
  host: (path: string, html: string) => string;
}

export interface MockCheck {
  name: string;
  /** Where the check starts, on the site. Without it the check navigates itself. */
  path?: string;
  /** Who the mock API says is signed in (default: nobody). */
  as?: "carbon" | "signed-out";
  /** Mock routes on top of the flow and device samples (a function gets fresh state for every run). */
  routes?: MockRoute[] | (() => MockRoute[]);
  width?: number;
  dark?: boolean;
  /** The browser's timezone (default Asia/Kolkata): it decides the phone field's starting country. */
  timezone?: string;
  /** Console errors the check provokes on purpose (anything else still fails it). */
  allowConsole?: RegExp[];
  run: (env: CheckEnv) => Promise<void>;
}

const heading = (page: Page, name: string | RegExp) => page.getByRole("heading", { level: 1, name });
const routeFlow = (make: () => FlowView): MockRoute => ["GET /v1/flows/:id", () => flowJson(make())];
const isoIn = (minutes: number) => new Date(Date.now() + minutes * 60_000).toISOString();
const doc = (body: string, style = "margin:0;padding:24px;background:#ffffff") =>
  `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>App</title></head><body style="${style}">${body}</body></html>`;
const rand = () => Math.random().toString(36).slice(2, 8);
const digits = (count: number) => Array.from({ length: count }, () => Math.floor(Math.random() * 10)).join("");
const flowIdOf = (page: Page) => decodeURIComponent(new URL(page.url()).pathname.split("/").pop() ?? "");
/** An Interface's sign-in: what it asks for, for two apps. */
const INTERFACE_PATH = "/interface-authorize?interface_id=potato&redirect_uri=https%3A%2F%2Fpotato.example%2Fcallback&state=s1&code_challenge=sample&code_challenge_method=S256";
const INTERFACE_FLOW = {
  flow_id: "if_sample", interface: { interface_id: "potato", name: "Potato", logo_url: null, branding: {} },
  apps: [
    { app_id: "profile", name: "Profile", logo_url: null, description: "Manage your account and keep your profile up to date across every app.", scopes: ["profile"], optional_scopes: ["email", "phone", "account_profile.write", "silicons.manage"] },
    { app_id: "dm", name: "DM", logo_url: "/icons/dm/web/icon-192-maskable.png", scopes: ["profile", "dob"], optional_scopes: [] },
  ], consent_required: true,
};
/** Creates the account on the sign-up page: the date of birth, the look back, yes. */
async function createAccount(page: Page): Promise<void> {
  await typeBirthDate(page);
  await page.getByRole("button", { name: "Create Account" }).click();
  await page.getByRole("button", { name: "Yes, That’s Right" }).click();
}
/** The key that moves keyboard focus on: WebKit, like Safari on macOS, reaches buttons and links with Option+Tab only. */
const tabKey = (page: Page) => (page.context().browser()?.browserType().name() === "webkit" ? "Alt+Tab" : "Tab");

/** A long step has one reading area. Scroll it all the way and check both edges of the action area. */
async function checkPinnedActions(page: Page) {
  const body = page.locator("[data-signin-scroll]");
  const controls = page.locator("[data-signin-actions] :is(button, a), [data-powered-by] p");
  const positions = () => controls.evaluateAll(nodes => nodes.map(node => {
    const { top, bottom, left, right } = node.getBoundingClientRect();
    return { top, bottom, left, right };
  }));
  await expect(page.locator("[data-signin-actions]")).toBeVisible();
  await expect(page.locator("[data-powered-by] p")).toBeVisible();
  await expect(page.locator("main [data-powered-by]")).toHaveCount(0);
  await expect(page.locator("[data-powered-by] p")).toHaveAttribute("data-sq", "surface");
  await body.evaluate(el => { el.scrollTop = 0; });
  const before = await positions();
  const { width, height } = page.viewportSize()!;
  expect(before.length).toBeGreaterThan(1);
  const area = await body.boundingBox();
  expect(area!.height).toBeGreaterThan(0);
  expect(before.every(box => box.top >= area!.y + area!.height && box.bottom <= height && box.left >= 0 && box.right <= width)).toBe(true);
  expect(before.slice(0, -1).every(box => box.bottom <= before.at(-1)!.top)).toBe(true);
  expect(await body.evaluate(el => {
    el.scrollTop = el.scrollHeight;
    return el.scrollTop;
  })).toBeGreaterThan(0);
  expect(await positions()).toEqual(before);
  expect(await page.evaluate(() => window.scrollY === 0 && document.documentElement.scrollHeight <= innerHeight)).toBe(true);
}

/** A paste as the browser fires it (the clipboard's text on the event). */
async function paste(field: Locator, text: string): Promise<void> {
  await field.focus();
  await field.evaluate((el, value) => {
    const data = new DataTransfer();
    data.setData("text/plain", value);
    el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, text);
}

/** The JSON body of the next POST whose path ends with `suffix`. */
function nextPost(page: Page, suffix: string): Promise<Record<string, unknown>> {
  return page
    .waitForRequest(request => request.method() === "POST" && new URL(request.url()).pathname.endsWith(suffix))
    .then(request => (request.postDataJSON() ?? {}) as Record<string, unknown>);
}

type Rgba = [number, number, number, number];
function rgba(css: string): Rgba {
  const match = /rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:\s*[,/]\s*([\d.]+))?\s*\)/.exec(css);
  if (!match) throw new Error(`not an rgb() colour: ${css}`);
  return [Number(match[1]), Number(match[2]), Number(match[3]), match[4] === undefined ? 1 : Number(match[4])];
}
function contrast(a: string, b: string): number {
  const lum = ([r, g, bl]: Rgba) => {
    const channel = (value: number) => {
      const c = value / 255;
      return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    };
    return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(bl);
  };
  const [x, y] = [lum(rgba(a)), lum(rgba(b))].sort((p, q) => q - p) as [number, number];
  return (x + 0.05) / (y + 0.05);
}

/** Any CSS colour (lab(), oklch(), a hex…) as rgb()/rgba(), as the browser paints it on a canvas. */
function rgbIn(page: Page, css: string): Promise<string> {
  return page.evaluate(colour => {
    const context = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
    if (!context) throw new Error("no 2d context");
    context.clearRect(0, 0, 1, 1);
    context.fillStyle = colour;
    context.fillRect(0, 0, 1, 1);
    const [r = 0, g = 0, b = 0, a = 255] = context.getImageData(0, 0, 1, 1).data;
    return a === 255 ? `rgb(${r}, ${g}, ${b})` : `rgba(${r}, ${g}, ${b}, ${a / 255})`;
  }, css);
}

/** The colour on screen at one CSS pixel of the viewport. */
async function pixel(page: Page, x: number, y: number): Promise<[number, number, number]> {
  const png = await page.screenshot({ clip: { x: Math.round(x), y: Math.round(y), width: 1, height: 1 } });
  return page.evaluate(async data => {
    const image = new Image();
    image.src = `data:image/png;base64,${data}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    const context = canvas.getContext("2d");
    if (!context) throw new Error("no 2d context");
    context.drawImage(image, 0, 0, 1, 1);
    const [r = 0, g = 0, b = 0] = context.getImageData(0, 0, 1, 1).data;
    return [r, g, b] as [number, number, number];
  }, png.toString("base64"));
}

/**
 * Moves keyboard focus from `start` to `target` (Tab, or Option+Tab in WebKit) and tells whether what `area` (default:
 * the target, with 4 px around it) paints differs between focused and blurred.
 */
async function focusPaintShows(page: Page, target: Locator, start: Locator, area?: Locator): Promise<boolean> {
  await start.focus();
  for (let press = 0; press < 30 && !(await target.evaluate(el => el === document.activeElement)); press++) await page.keyboard.press(tabKey(page));
  if (!(await target.evaluate(el => el === document.activeElement && el.matches(":focus-visible")))) throw new Error("Tab never reached the control with keyboard focus");
  const box = await (area ?? target).boundingBox();
  if (!box) throw new Error("the focused part is not laid out");
  const clip = { x: Math.max(0, box.x - 4), y: Math.max(0, box.y - 4), width: box.width + 8, height: box.height + 8 };
  await page.waitForTimeout(250);
  const focused = await page.screenshot({ clip });
  await target.evaluate(el => (el as HTMLElement).blur());
  await page.waitForTimeout(250);
  return !focused.equals(await page.screenshot({ clip }));
}

let axeSource: string | undefined;
/** axe-core's browser build from the site's node_modules (eslint-config-next brings it). */
function axeCode(): string {
  if (axeSource) return axeSource;
  const store = join(webRoot, "node_modules/.pnpm");
  const version = readdirSync(store).filter(name => /^axe-core@\d/.test(name)).sort().pop();
  if (!version) throw new Error("axe-core is not in web/node_modules/.pnpm: run pnpm -C web install");
  axeSource = readFileSync(join(store, version, "node_modules/axe-core/axe.min.js"), "utf8");
  return axeSource;
}

/** The nodes `rules` of axe-core flag in the page's main (evaluated, so the page's CSP does not apply). */
async function axeViolations(page: Page, rules: string[]): Promise<string[]> {
  if (!(await page.evaluate(() => "axe" in window))) await page.evaluate(axeCode());
  return page.evaluate(async ruleIds => {
    const axe = (window as unknown as { axe: { run: (context: Element, options: unknown) => Promise<{ violations: Array<{ id: string; nodes: Array<{ html: string }> }> }> } }).axe;
    const result = await axe.run(document.querySelector("main") ?? document.body, { runOnly: { type: "rule", values: ruleIds } });
    return result.violations.flatMap(violation => violation.nodes.map(node => `${violation.id}: ${node.html}`));
  }, rules);
}

/** What the SDK drew in `#sa`: its theme and the "Powered by" pill's colours. */
function sdkLook(page: Page) {
  return page.locator("#sa").evaluate(host => {
    const shadow = host.shadowRoot;
    const root = shadow?.querySelector<HTMLElement>(".sa");
    const pill = shadow?.querySelector<HTMLElement>(".w");
    const link = pill?.querySelector("a");
    if (!root || !pill || !link) return null;
    const primary = shadow?.querySelector<HTMLElement>(".b.p");
    return {
      theme: root.dataset.theme ?? "",
      pillBg: getComputedStyle(pill).backgroundColor,
      pillText: getComputedStyle(pill).color,
      pillLink: getComputedStyle(link).color,
      primaryFill: primary ? getComputedStyle(root).getPropertyValue("--pr").trim() : null,
      native: CSS.supports("corner-shape", "squircle"),
      buttons: shadow?.querySelectorAll(".b").length ?? 0,
      shaped: Array.from(shadow?.querySelectorAll<HTMLElement>(".b") ?? []).filter(button => button.hasAttribute("data-fb") && button.style.getPropertyValue("--p").startsWith("path(")).length,
    };
  });
}

/** A tiny valid PNG (8x8, brand blue), for the photo upload. */
function png(): Buffer {
  const table = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (data: Buffer) => {
    let c = 0xffffffff;
    for (const byte of data) c = (table[(c ^ byte) & 0xff] ?? 0) ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Buffer) => {
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const body = Buffer.concat([Buffer.from(type), data]);
    const sum = Buffer.alloc(4);
    sum.writeUInt32BE(crc(body));
    return Buffer.concat([length, body, sum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(8, 0);
  header.writeUInt32BE(8, 4);
  header[8] = 8;
  header[9] = 2;
  const rows = Buffer.alloc(8 * (1 + 8 * 3));
  for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) rows.set([31, 95, 184], y * 25 + 1 + x * 3);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", header), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
}

let sdkBundle: Promise<string> | undefined;
/** sdk/v1.ts built the way `pnpm build:sdk` ships it (one IIFE), so the checks always run the current source. */
function sdkCode(): Promise<string> {
  sdkBundle ??= esbuild
    .build({ entryPoints: [join(webRoot, "sdk/v1.ts")], bundle: true, write: false, format: "iife", globalName: "SiliconAccountsSdk", platform: "browser", target: ["es2019"], minify: true, define: { __ACCOUNTS_WEB_VERSION__: JSON.stringify("checks") }, logLevel: "error" })
    .then(result => result.outputFiles[0]?.text ?? "");
  return sdkBundle;
}

/** Serves the current SDK at {base}/sdk/v1.js for this context. */
async function serveSdk(context: BrowserContext, base: string): Promise<void> {
  const code = await sdkCode();
  await context.route(`${base}/sdk/v1.js`, route => route.fulfill({ status: 200, contentType: "text/javascript", headers: { "access-control-allow-origin": "*" }, body: code }));
}

/**
 * The embed page's frame-ancestors comes from the server asking the API for the app's allowed origins; with the mock
 * API the browser lets the app's origin frame it, as a configured app would.
 */
async function allowFraming(context: BrowserContext, appOrigin: string): Promise<void> {
  await context.route(url => url.pathname === "/embed/v1/buttons", async route => {
    const response = await route.fetch();
    const headers = { ...response.headers() };
    if (headers["content-security-policy"]) headers["content-security-policy"] = headers["content-security-policy"].replace(/frame-ancestors [^;]*/, `frame-ancestors 'self' ${appOrigin}`);
    delete headers["x-frame-options"];
    return route.fulfill({ response, headers });
  });
}

/* ------------------------------------------------------------------------------------------------------------------ */
/* Mock checks: the hosted flow                                                                                        */
/* ------------------------------------------------------------------------------------------------------------------ */

/**
 * A Chromium virtual authenticator (CDP WebAuthn domain) on the page, holding one passkey for this site, so the
 * browser's own ceremony runs (the mock API answers for the server). Returns its credential id.
 */
async function virtualPasskey(page: Page, base: string): Promise<string> {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("WebAuthn.enable");
  const { authenticatorId } = await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: { protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
  });
  const { privateKey } = generateKeyPairSync("ec", { namedCurve: "prime256v1" });
  const credentialId = randomBytes(16).toString("base64url");
  await cdp.send("WebAuthn.addCredential", {
    authenticatorId,
    credential: {
      credentialId: Buffer.from(credentialId, "base64url").toString("base64"),
      isResidentCredential: true,
      rpId: new URL(base).hostname,
      privateKey: privateKey.export({ format: "der", type: "pkcs8" }).toString("base64"),
      userHandle: Buffer.from("a8K").toString("base64"),
      signCount: 0,
    },
  });
  return credentialId;
}

const passkeyFlow = () => {
  const flow = sampleFlow(appOf("briefcase"), "choose_method");
  return { ...flow, methods: [...flow.methods.filter(method => method !== "passkey"), "passkey"] } as FlowView;
};

const hostedChecks: MockCheck[] = [
  {
    name: "handoff: a late logo keeps its fallback and occupies the same space after decoding",
    routes: [routeFlow(() => {
      const flow = sampleFlow(appOf("briefcase"), "complete");
      return { ...flow, app: { ...flow.app, logo_url: "/late-logo.svg", branding: { ...flow.app.branding, logo_url: null } } };
    })],
    run: async ({ page, base }) => {
      let release!: () => void;
      const waiting = new Promise<void>(resolve => { release = resolve; });
      await page.emulateMedia({ reducedMotion: "no-preference" });
      await page.route("**/late-logo.svg", async route => {
        await waiting;
        await route.fulfill({ contentType: "image/svg+xml", body: '<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><circle cx="10" cy="10" r="10"/></svg>' });
      });
      await page.goto(base + flowPath("briefcase", "complete"), { waitUntil: "domcontentloaded" });
      const mark = page.locator('main img[src="/late-logo.svg"]').locator("..");
      await expect(mark).toContainText("B");
      await expect(mark).not.toHaveAttribute("data-ready", "true");
      const width = await mark.evaluate(el => el.clientWidth);
      release();
      await expect(mark).toHaveAttribute("data-ready", "true");
      expect(await mark.evaluate(el => el.clientWidth)).toBe(width);
      await expect(mark.locator("img")).toHaveCSS("opacity", "1");
    },
  },
  {
    name: "interface: collapsed permissions, critical actions, partial selection and a limited handoff",
    as: "carbon", width: 320,
    path: INTERFACE_PATH,
    routes: [
      ["POST /v1/interface-auth/flows", () => ({ json: INTERFACE_FLOW })],
      ["POST /v1/interface-auth/flows/:id/decision", () => ({ json: { redirect_to: "https://potato.example/callback?code=sample" } })],
    ],
    run: async ({ page }) => {
      const box = (name: string) => page.getByRole("checkbox", { name, exact: true });
      await expect(box("Select all apps")).toBeChecked();
      await expect(page.getByRole("button", { name: "Deny" })).toHaveAttribute("data-variant", "soft");
      await expect(page.getByText("c:saket", { exact: true })).toHaveCSS("font-family", /allo/i);
      const apps = page.getByRole("list", { name: "Apps" });
      const logo = apps.locator("img");
      await expect(logo).toHaveCSS("opacity", "1");
      expect(await logo.evaluate(img => img.clientWidth)).toBe(44);
      const headers = apps.locator("li > div:first-child");
      const heights = () => headers.evaluateAll(rows => rows.map(row => row.clientHeight));
      const [height] = await heights();
      expect(await heights()).toEqual([height, height]);
      const description = apps.getByText("Manage your account and keep", { exact: false });
      await expect(description).toHaveCSS("text-overflow", "ellipsis");
      expect(await description.evaluate(el => el.scrollWidth > el.clientWidth)).toBe(true);
      await expect(box("Edit your account profile · Profile")).toBeChecked();
      await expect(box("Phone number · Profile")).toHaveCount(0);
      const group = apps.getByRole("group", { name: "Profile", exact: true });
      const manage = box("Create and manage your Silicons · Profile");
      const checkHierarchy = async (rows: number) => {
        await expect(group.getByRole("checkbox")).toHaveCount(rows);
        const parent = await box("Profile").boundingBox();
        const child = await box("Edit your account profile · Profile").boundingBox();
        const mark = await apps.getByRole("listitem").first().locator("[data-sq=clip]").first().boundingBox();
        expect(child!.height).toBe(36);
        expect(await box("Edit your account profile · Profile").evaluate(el => el.closest("label")!.clientHeight)).toBe(36);
        expect(Math.abs(child!.x + child!.width / 2 - mark!.x - mark!.width / 2)).toBeLessThan(1);
        const children = await group.getByRole("checkbox").evaluateAll(boxes => boxes.map(el => el.getBoundingClientRect().left));
        expect(children.every(left => left > parent!.x && left === children[0])).toBe(true);
        const labels = await group.locator("label > span").evaluateAll(items => items.map(el => el.getBoundingClientRect().left));
        expect(new Set(labels).size).toBe(1);
        const lines = await group.evaluate(el => [el, ...el.children].map(row => getComputedStyle(row, "::before").content));
        expect(lines.every(content => content === "none" || content === "normal")).toBe(true);
        const gap = await group.evaluate(el => el.getBoundingClientRect().bottom - el.lastElementChild!.getBoundingClientRect().bottom);
        expect(gap).toBe(8);
        const wrapped = await manage.evaluate(el => {
          const range = document.createRange();
          range.selectNodeContents(el.closest("label")!.querySelector(":scope > span")!);
          const text = range.getClientRects();
          const check = el.getBoundingClientRect();
          const glyph = el.querySelector("svg")!.getBoundingClientRect();
          return {
            lines: text.length,
            x: glyph.left + glyph.width / 2 - check.left - check.width / 2,
            y: glyph.top + glyph.height / 2 - text[0].top - text[0].height / 2,
          };
        });
        expect(wrapped.lines).toBeGreaterThan(1);
        expect(Math.abs(wrapped.x)).toBeLessThan(0.5);
        expect(Math.abs(wrapped.y)).toBeLessThan(2);
      };
      await checkHierarchy(2);
      expect(await apps.getByRole("listitem").last().evaluate(el => getComputedStyle(el, "::before").borderTopWidth)).toBe("1px");
      await box("Select all apps").click();
      await expect(page.getByRole("button", { name: "Continue" })).toBeDisabled();
      expect(await heights()).toEqual([height, height]);
      await box("Select all apps").click();
      await box("DM").click();
      await page.setViewportSize({ width: 320, height: 480 });
      await page.getByRole("button", { name: "Permissions for Profile" }).click();
      await checkHierarchy(6);
      await checkPinnedActions(page);
      await box("Select all for Profile").click();
      await expect(box("Email · Profile")).not.toBeChecked();
      await expect(box("Profile")).toHaveAttribute("aria-checked", "mixed");
      await box("Select all for Profile").click();
      await box("Phone number · Profile").click();
      await manage.click();
      expect(await heights()).toEqual([height, height]);
      await expect(box("Select all apps")).toHaveAttribute("aria-checked", "mixed");
      const sent = nextPost(page, "/decision");
      await page.getByRole("button", { name: "Continue" }).click();
      expect(await sent).toEqual({ approve: true, approved_app_ids: ["profile"], optional_scopes: { profile: ["email", "account_profile.write"] } });
      await expect(heading(page, "Securely signed into Potato")).toBeVisible();
      await expect(page.locator("[data-recipient]")).toHaveAttribute("data-recipient", "profile");
      await expect(page.locator("[data-scope='account_profile.write']")).toHaveCount(1);
      await expect(page.locator("[data-scope=email]")).toHaveCount(1);
      await expect(page.locator("[data-scope=phone], [data-scope=dob], [data-scope='silicons.manage']")).toHaveCount(0);
    },
  },
  {
    name: "verify: only the last three attempts show a warning",
    path: flowPath("briefcase", "verify_code"),
    routes: [["POST /v1/flows/:id/verify", () => apiError(422, "invalid_code", "Wrong code", undefined, { remaining_attempts: 3 })]],
    run: async ({ page }) => {
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type("111111");
      await expect(page.getByText(/Incorrect code\. 3 more tries left\. Please check/).first()).toBeVisible();
    },
  },
  {
    name: "passkey: the button runs the browser's passkey sheet and the answer signs in",
    path: flowPath("briefcase", "choose_method"),
    // The checks run on localhost (--base), the RP ID the options name.
    routes: () => [
      routeFlow(passkeyFlow),
      ["POST /v1/flows/:id/passkey/options", () => ({ json: { challenge: randomBytes(32).toString("base64url"), rpId: "localhost", timeout: 60_000, userVerification: "preferred" } })],
      ["POST /v1/flows/:id/passkey", () => flowJson(sampleFlow(appOf("briefcase"), "details"))],
    ],
    run: async ({ page, base }) => {
      const credentialId = await virtualPasskey(page, base);
      const button = page.getByRole("button", { name: "Sign In with a Passkey" });
      await expect(button).toBeVisible();
      const posted = nextPost(page, "/passkey");
      await button.click();
      const body = await posted;
      const credential = body.credential as { rawId?: string; type?: string; response?: Record<string, string> };
      expect(credential.type).toBe("public-key");
      expect(credential.rawId).toBe(credentialId);
      expect(credential.response?.signature?.length ?? 0).toBeGreaterThan(20);
      expect(credential.response?.authenticatorData?.length ?? 0).toBeGreaterThan(40);
      // Signed in: the page moved on from the methods.
      await expect(button).toHaveCount(0);
    },
  },
  {
    name: "passkey: a button press while the autofill's challenge is on its way signs the button's challenge",
    // Like the server, the mock keeps only the latest challenge. The autofill's request (the first) is held until the
    // button's arrives (or 3s pass), then lands last: an answer to a challenge that isn't the latest is refused. The
    // check opens the page itself: the harness's `path` waits for the network to go quiet, which the held request blocks.
    routes: () => {
      let latest = "";
      const issued: string[] = [];
      let buttonArrived = () => {};
      const button = new Promise<void>(resolve => (buttonArrived = resolve));
      return [
        routeFlow(passkeyFlow),
        ["POST /v1/flows/:id/passkey/options", async () => {
          const challenge = randomBytes(32).toString("base64url");
          if (issued.push(challenge) === 1) await Promise.race([button, new Promise(resolve => setTimeout(resolve, 3000))]);
          else buttonArrived();
          latest = challenge;
          return { json: { challenge, rpId: "localhost", timeout: 60_000, userVerification: "preferred" } };
        }],
        ["POST /v1/flows/:id/passkey", ({ body }) => {
          const json = (body as { credential?: { response?: { clientDataJSON?: string } } }).credential?.response?.clientDataJSON ?? "";
          const signed = (JSON.parse(Buffer.from(json, "base64url").toString("utf8")) as { challenge?: string }).challenge;
          if (signed !== latest) return apiError(401, "passkey_invalid", "This passkey couldn't be checked, so it didn't sign you in.", "Try again, or sign in another way.");
          return flowJson(sampleFlow(appOf("briefcase"), "details"));
        }],
      ];
    },
    run: async ({ page, base, requests }) => {
      await page.goto(`${base}${flowPath("briefcase", "choose_method")}`);
      await virtualPasskey(page, base);
      // The autofill asked first (it starts when the page shows the methods).
      await expect.poll(() => requests.filter(r => r.path.endsWith("/passkey/options")).length).toBe(1);
      const button = page.getByRole("button", { name: "Sign In with a Passkey" });
      await button.click();
      await expect(button).toHaveCount(0);
      const posts = (suffix: string) => requests.filter(r => r.method === "POST" && r.path.endsWith(suffix)).length;
      expect(posts("/passkey"), "the button's answer was refused: the autofill's challenge replaced its own").toBe(1);
      expect(posts("/passkey/options")).toBe(2);
    },
  },
  {
    name: "passkey: an unknown passkey is explained on the methods and the button works again",
    path: flowPath("briefcase", "choose_method"),
    routes: () => {
      let refused = false;
      return [
        routeFlow(() => (refused ? { ...passkeyFlow(), error: { code: "passkey_unknown", message: "This passkey isn't on any Silicon Accounts account, or it was removed.", hint: "Sign in another way, then add a passkey under Security on the account site." } } as FlowView : passkeyFlow())),
        ["POST /v1/flows/:id/passkey/options", () => ({ json: { challenge: randomBytes(32).toString("base64url"), rpId: "localhost", timeout: 60_000, userVerification: "preferred" } })],
        ["POST /v1/flows/:id/passkey", () => {
          refused = true;
          return apiError(401, "passkey_unknown", "This passkey isn't on any Silicon Accounts account, or it was removed.", "Sign in another way, then add a passkey under Security on the account site.");
        }],
      ];
    },
    run: async ({ page, base }) => {
      await virtualPasskey(page, base);
      await page.getByRole("button", { name: "Sign In with a Passkey" }).click();
      await expect(page.locator("[data-error-code]")).toHaveAttribute("data-error-code", "passkey_unknown");
      await expect(page.getByRole("button", { name: "Sign In with a Passkey" })).toBeEnabled();
    },
  },
  {
    name: "passkey: the sign-up page doesn't offer a passkey (it only signs in an account that has one)",
    path: flowPath("briefcase", "signup_intent"),
    routes: () => {
      const flow = sampleFlow(appOf("briefcase"), "signup_intent");
      return [routeFlow(() => ({ ...flow, methods: [...flow.methods, "passkey"] } as FlowView))];
    },
    run: async ({ page }) => {
      await expect(page.getByRole("heading", { name: /Sign up/ }).first()).toBeVisible();
      await expect(page.getByRole("button", { name: "Sign In with a Passkey" })).toHaveCount(0);
    },
  },
  {
    name: "change: a refused address stays under its field instead of jumping back to the old code",
    path: flowPath("campus-connect", "verify_code"),
    routes: () => {
      let calls = 0;
      // One stored flow, as the server keeps it: a re-read returns the same challenge.
      const stored = sampleFlow(appOf("campus-connect"), "verify_code");
      return [routeFlow(() => stored), ["POST /v1/flows/:id/email", () => (++calls === 1
        ? apiError(403, "email_domain_not_allowed", "Campus Connect only accepts email addresses at university.test; gmail.test is not one of them.", "Sign in with an email address at university.test.")
        : apiError(403, "method_not_enabled", "Campus Connect doesn't offer sign-in with email; it offers google.", "Use one of the methods in FlowView.methods."))]];
    },
    run: async ({ page, requests }) => {
      await expect(heading(page, "Check your email")).toBeVisible();
      await page.getByRole("button", { name: "Use a Different Email" }).click();
      await expect(heading(page, "Request a new code")).toBeVisible();
      await page.getByRole("textbox", { name: "Email" }).fill("rv@gmail.test");
      await page.getByRole("button", { name: "Send Code" }).click();
      await expect(page.getByText(/only accepts email addresses at university\.test/).first()).toBeVisible();
      await expect(heading(page, "Request a new code")).toBeVisible();
      const reads = () => requests.filter(request => request.method === "GET" && request.path.startsWith("/v1/flows/")).length;
      // The server refused before touching the flow: nothing to read again.
      expect(reads()).toBe(1);
      // A refusal after which the flow is read again (its methods changed) keeps the field and its error too.
      await page.getByRole("button", { name: "Send Code" }).click();
      await expect(page.getByText(/does not offer it any more/).first()).toBeVisible();
      await expect.poll(reads).toBe(2);
      await expect(heading(page, "Request a new code")).toBeVisible();
      await expect(page.getByText("FlowView")).toHaveCount(0);
    },
  },
  {
    name: "methods: a new failure is shown instead of the error the flow came back with",
    path: flowPath("briefcase", "provider_cancelled"),
    routes: [["POST /v1/flows/:id/oauth/:provider", () => apiError(503, "provider_not_configured", "Sign in with Apple isn't available: this Silicon Accounts has no managed Apple setup (ACCOUNTS_APPLE_SERVICES_ID, _TEAM_ID, _KEY_ID and _PRIVATE_KEY are not all set).", "Use another sign-in method. The app can also bring its own Apple setup (apple.mode = byo).")]],
    run: async ({ page }) => {
      const alert = page.locator("[data-error-code]");
      await expect(alert).toHaveAttribute("data-error-code", "provider_cancelled");
      // The flow came back from Google (method=google): the page shows Google alone until the Carbon asks for the rest.
      await page.getByRole("button", { name: "Other Ways to Sign In" }).click();
      await page.getByRole("button", { name: "Continue with Apple" }).click();
      await expect(alert).toHaveAttribute("data-error-code", "provider_not_configured");
      await expect(alert).toContainText("Apple is not available here");
      await expect(alert).not.toContainText("ACCOUNTS_");
      await expect(alert).not.toContainText("apple.mode");
      await expect(page.getByText("Sign-in was cancelled")).toHaveCount(0);
      // Other ways to sign in still work: the Apple button is usable again.
      await expect(page.getByRole("button", { name: "Continue with Apple" })).toBeEnabled();
    },
  },
  {
    name: "methods: method=google that cannot open Google (not set up, then offline) says why, as a press of the button does",
    routes: [
      ["GET /v1/flows/:id", ({ params }) => flowJson(sampleFlow(appOf((params.id ?? "").split("~")[0] ?? "commit"), "choose_method", { method_hint: "google" }))],
      ["POST /v1/flows/:id/oauth/:provider", () => apiError(503, "provider_not_configured", "Sign in with Google isn't available: this Silicon Accounts has no managed Google setup (ACCOUNTS_GOOGLE_CLIENT_ID and ACCOUNTS_GOOGLE_CLIENT_SECRET are not set).", "Use another sign-in method. The app can also bring its own Google setup (google.mode = byo).")],
    ],
    run: async ({ page, base, requests }) => {
      await page.goto(`${base}${flowPath("commit", "choose_method")}`);
      const alert = page.locator("[data-error-code]");
      await expect(alert).toHaveAttribute("data-error-code", "provider_not_configured");
      await expect(alert).toContainText("Google is not available here");
      await expect(alert).not.toContainText("ACCOUNTS_");
      expect(requests.filter(request => request.method === "POST" && request.path.endsWith("/oauth/google"))).toHaveLength(1);
      // The Opening page stays, paused, with its own button and the way to the other methods.
      await expect(page.getByRole("button", { name: "Continue to Google" })).toBeEnabled();
      await expect(page.getByRole("button", { name: "Other ways to sign in" })).toBeVisible();
      // The network is down when it starts (another flow: each opens Google once).
      await page.route("**/v1/flows/*/oauth/google", route => route.abort("internetdisconnected"));
      await page.goto(`${base}${flowPath("briefcase", "choose_method")}`);
      await expect(page.locator('[data-error-code="network_error"]')).toContainText("Silicon Accounts is unreachable");
      await expect(page.getByRole("button", { name: "Continue to Google" })).toBeEnabled();
    },
  },
  {
    name: "change: after method=google, sending the code somewhere else shows the email field alone",
    path: flowPath("commit", "verify_code"),
    routes: [routeFlow(() => sampleFlow(appOf("commit"), "verify_code", { method_hint: "google" }))],
    run: async ({ page }) => {
      await expect(heading(page, "Check your email")).toBeVisible();
      await page.getByRole("button", { name: "Use a Different Email" }).click();
      await expect(heading(page, "Request a new code")).toBeVisible();
      await expect(page.getByText("Enter the email address to send a new 6 digit code to.")).toHaveCount(0);
      await expect(page.getByRole("textbox", { name: "Email" })).toBeVisible();
      await expect(page.getByRole("button", { name: "Continue with Google" })).toHaveCount(0);
      await expect(page.getByRole("button", { name: /^Other ways to sign in$/i })).toHaveCount(0);
      await expect(page.getByRole("button", { name: /^Back to .*@/ })).toBeVisible();
    },
  },
  {
    name: "details: signed out in another tab, the page says so in plain words and offers to sign in again",
    path: flowPath("briefcase", "details"),
    routes: [["POST /v1/flows/:id/details/continue", ({ params }) => apiError(401, "session_required", `This browser is no longer signed in (it signed out, or the session expired), so sign-in flow '${params.id}' can't continue for its account.`, `Call POST /v1/flows/${params.id}/switch and sign in again.`)]],
    run: async ({ page, requests }) => {
      await page.getByRole("button", { name: "Share and continue" }).click();
      const alert = page.locator('[data-error-code="session_required"]');
      await expect(alert).toContainText("You were signed out");
      await expect(alert).not.toContainText("/v1/");
      await expect(alert).not.toContainText("flow '");
      await alert.getByRole("button", { name: "Sign In Again" }).click();
      await expect(heading(page, "Sign in to Briefcase")).toBeVisible();
      expect(requests.some(request => request.method === "POST" && request.path.endsWith("/switch"))).toBe(true);
    },
  },
  {
    name: "details: adding a required phone after signing out in another tab offers to sign in again instead of blaming the number",
    path: flowPath("dm", "details_missing"),
    routes: [["POST /v1/flows/:id/details/add", ({ params }) => apiError(401, "session_required", `This browser is no longer signed in (it signed out, or the session expired), so sign-in flow '${params.id}' can't continue for its account.`, `Call POST /v1/flows/${params.id}/switch and sign in again.`)]],
    run: async ({ page }) => {
      await expect(page.getByText("Add your phone number", { exact: true })).toBeVisible();
      await page.getByRole("textbox", { name: "Phone number" }).click();
      await page.keyboard.type("9876543210");
      await page.getByRole("button", { name: "Send Code" }).click();
      const alert = page.locator('[data-error-code="session_required"]');
      await expect(alert).toContainText("You were signed out");
      await expect(page.getByText(/\/v1\//)).toHaveCount(0);
      await alert.getByRole("button", { name: "Sign In Again" }).click();
      await expect(heading(page, "Sign in to DM")).toBeVisible();
    },
  },
  {
    name: "details: asking again for nothing new is not 'a little more'",
    path: flowPath("briefcase", "details_more"),
    routes: [routeFlow(() => {
      const flow = sampleFlow(appOf("briefcase"), "details_more", { prompt: "consent" });
      const details = flow.details;
      if (!details) return flow;
      // Everything was answered before: the email and timezone shared, the date of birth and phone left out.
      return { ...flow, details: { ...details, fields: details.fields.map(field => ({ ...field, new: false, previously_granted: field.field === "email" || field.field === "timezone" })) } };
    })],
    run: async ({ page }) => {
      await expect(heading(page, "Share your details with Briefcase")).toBeVisible();
      await expect(page.getByText("would like a little more")).toHaveCount(0);
      await expect(page.getByText("New", { exact: true })).toHaveCount(0);
    },
  },
  {
    name: "details: asking for something new says so and marks it",
    path: flowPath("briefcase", "details_more"),
    run: async ({ page }) => {
      await expect(heading(page, "Briefcase would like a little more")).toBeVisible();
      await expect(page.getByRole("checkbox", { name: "Timezone" })).not.toBeChecked();
    },
  },
  {
    name: "details: the optional checkboxes send exactly what was chosen; Cancel returns access_denied",
    path: flowPath("briefcase", "details"),
    run: async ({ page }) => {
      const box = (label: string) => page.getByRole("checkbox", { name: new RegExp(`^${label}`) });
      await expect(box("Email address")).toBeChecked();
      await expect(box("Email address")).toBeDisabled();
      await expect(box("Timezone")).not.toBeChecked();
      await page.getByRole("button", { name: "Select all", exact: true }).click();
      await expect(box("Date of birth")).toBeChecked();
      await box("Timezone").click();
      await expect(box("Phone number")).toBeDisabled();
      const sent = nextPost(page, "/details/continue");
      await page.getByRole("button", { name: "Share and continue" }).click();
      expect(await sent).toEqual({ share: ["dob"] });
      await expect(heading(page, "Securely signed into Briefcase")).toBeVisible();
      await page.goto(page.url().replace(/[^/]*$/, encodeURIComponent("briefcase~details")));
      const declined = nextPost(page, "/review");
      await page.getByRole("button", { name: "Cancel" }).click();
      expect(await declined).toEqual({ approve: false });
      await expect(heading(page, "Nothing was shared")).toBeVisible();
    },
  },
  {
    name: "phone: a number with its country code in 'Email or phone' is sent as typed, never read in the visitor's country",
    path: flowPath("dm", "choose_method"),
    run: async ({ page }) => {
      const field = page.getByRole("textbox", { name: "Email or phone" });
      await field.fill("+40 755 345 678");
      await expect(field).toHaveValue("+40 755 345 678");
      await expect(page.getByText(/Read as a number in/)).toHaveCount(0);
      const sent = nextPost(page, "/phone");
      await page.getByRole("button", { name: "Send Me a Code" }).click();
      const body = await sent;
      expect(String(body.phone).replace(/\s/g, "")).toBe("+40755345678");
      expect(body.country).toBeUndefined();
      await expect(heading(page, "Check your phone")).toBeVisible();
    },
  },
  {
    name: "phone: a pasted number whose country the list lacks is sent exactly as typed",
    path: flowPath("dm", "details_missing"),
    run: async ({ page }) => {
      const field = page.getByRole("textbox", { name: "Phone number" });
      await paste(field, "+40 755 345 678");
      await expect(page.locator('[data-phone-mode="international"]')).toBeVisible();
      await expect(field).toHaveValue("+40 755 345 678");
      await expect(page.getByText(/Romania \(\+40\)/).first()).toBeVisible();
      const sent = nextPost(page, "/details/add");
      await page.getByRole("button", { name: "Send Code" }).click();
      expect(await sent).toEqual({ phone: "+40755345678" });
      await expect(page.getByRole("group", { name: "Enter 6-digit code" })).toBeVisible();
    },
  },
  {
    name: "phone: autofill and '+7' typed into the country search switch to the number with its code",
    path: flowPath("dm", "details_missing"),
    run: async ({ page }) => {
      const field = page.getByRole("textbox", { name: "Phone number" });
      // Autofill: the whole number arrives in one input event.
      await field.evaluate(el => {
        const input = el as HTMLInputElement;
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
        setter?.call(input, "+36 20 123 4567");
        input.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertReplacementText" }));
      });
      await expect(page.locator('[data-phone-mode="international"]')).toBeVisible();
      await expect(field).toHaveValue("+36 20 123 4567");
      await expect(page.getByText(/Hungary \(\+36\)/).first()).toBeVisible();
      await page.getByRole("button", { name: "Choose the Country From the List" }).click();
      await expect(page.locator('[data-phone-mode="picker"]')).toBeVisible();
      // "+" opens the country search; "7" matches none of its countries, so the field takes it as a number instead.
      await field.click();
      await page.keyboard.type("+");
      await expect(page.getByRole("combobox", { name: "Search countries or calling codes" })).toBeFocused();
      await page.keyboard.type("7");
      await expect(page.locator('[data-phone-mode="international"]')).toBeVisible();
      await expect(field).toBeFocused();
      await page.keyboard.type("9123456789");
      await expect(field).toHaveValue("+79123456789");
      const sent = nextPost(page, "/details/add");
      await page.getByRole("button", { name: "Send Code" }).click();
      expect(await sent).toEqual({ phone: "+79123456789" });
    },
  },
  {
    name: "phone: numbers the list knows stay in it, and extra digits are never cut off",
    path: flowPath("dm", "details_missing"),
    run: async ({ page }) => {
      const field = page.getByRole("textbox", { name: "Phone number" });
      await paste(field, "+44 7400 123456");
      await expect(page.locator('[data-phone-mode="picker"]')).toBeVisible();
      let sent = nextPost(page, "/details/add");
      await page.getByRole("button", { name: "Send Code" }).click();
      expect(await sent).toEqual({ phone: "+447400123456", country: "GB" });
      await expect(page.getByRole("group", { name: "Enter 6-digit code" })).toBeVisible();
      // One digit too many for the United Kingdom: the picker would drop it (another person's number), so it is sent
      // as typed for the server to judge.
      await page.getByRole("button", { name: "Use a Different Number" }).click();
      await expect(field).toBeVisible();
      await field.fill("");
      await paste(field, "+44 7400 1234567");
      await expect(page.locator('[data-phone-mode="international"]')).toBeVisible();
      sent = nextPost(page, "/details/add");
      await page.getByRole("button", { name: "Send Code" }).click();
      expect(await sent).toEqual({ phone: "+4474001234567" });
    },
  },
  {
    name: "phone: a visitor in Romania starts with +40, and adding a phone on the details page takes any country",
    path: flowPath("dm", "details_missing"),
    timezone: "Europe/Bucharest",
    run: async ({ page }) => {
      await expect(page.getByText("Add your phone number", { exact: true })).toBeVisible();
      const field = page.getByRole("textbox", { name: "Phone number" });
      await expect(page.locator('[data-phone-mode="international"]')).toBeVisible();
      await expect(field).toHaveValue("+40 ");
      await field.click();
      await page.keyboard.press("End");
      await page.keyboard.type("755 345 678");
      const sent = nextPost(page, "/details/add");
      await page.getByRole("button", { name: "Send Code" }).click();
      expect(await sent).toEqual({ phone: "+40755345678" });
    },
  },
  {
    name: "phone: a number with no country code, or an unknown one, is stopped with the reason",
    path: flowPath("dm", "details_missing"),
    run: async ({ page, requests }) => {
      await page.getByRole("button", { name: "Enter the Country Code Yourself" }).click();
      const field = page.getByRole("textbox", { name: "Phone number" });
      await expect(field).toBeFocused();
      await field.fill("+999 1234 5678");
      await page.getByRole("button", { name: "Send Code" }).click();
      await expect(page.getByText(/No country's calling code starts with \+999/).first()).toBeVisible();
      await field.fill("0755 345 678");
      await page.getByRole("button", { name: "Send Code" }).click();
      await expect(page.getByText(/Start the number with \+ and its country code/).first()).toBeVisible();
      expect(requests.some(request => request.method === "POST" && request.path.endsWith("/details/add"))).toBe(false);
    },
  },
  {
    name: "sign-up: finishing an import uses the same migration copy across layouts",
    path: flowPath("briefcase", "signup_import"),
    run: async ({ page, base }) => {
      const text = async () => (await page.locator("main").innerText()).replace(/\s+/g, " ");
      // Legacy CRM imported them; they first sign into Briefcase.
      await expect(heading(page, "Finish setting up your account")).toBeVisible();
      await expect(page.getByText("Your account was securely migrated to Silicon Accounts. Confirm your details to continue.").first()).toBeVisible();
      await expect(page.getByText("This is your public carbon id")).toBeVisible();
      expect(await text()).not.toMatch(/Briefcase added you|id Briefcase set up/);
      // At Legacy CRM itself.
      await page.goto(`${base}${flowPath("legacy-crm", "signup_import")}`, { waitUntil: "networkidle" });
      await expect(heading(page, "Finish setting up your account")).toBeVisible();
      await expect(page.getByText("Your account was securely migrated to Silicon Accounts. Confirm your details to continue.").first()).toBeVisible();
      // The split layout's hero says the same (Acme Notes, finishing Legacy CRM's import).
      await page.goto(`${base}${flowPath("acme-notes", "signup_import")}`, { waitUntil: "networkidle" });
      await expect(page.getByText("Your account was securely migrated to Silicon Accounts. Confirm your details to continue.").first()).toBeVisible();
      expect(await page.locator("body").innerText()).not.toMatch(/Acme Notes (added you|set up an account)/);
    },
  },
  {
    name: "sign-up: finishing an import the server names no app for credits no app",
    path: flowPath("briefcase", "signup_import"),
    routes: [routeFlow(() => {
      const flow = sampleFlow(appOf("briefcase"), "signup_import");
      return { ...flow, signup: flow.signup ? { ...flow.signup, imported_by: null } : null };
    })],
    run: async ({ page }) => {
      await expect(page.getByText("Your account was securely migrated to Silicon Accounts. Confirm your details to continue.").first()).toBeVisible();
      await expect(page.getByText("This is your public carbon id")).toBeVisible();
      expect(await page.locator("main").innerText()).not.toMatch(/Briefcase added you|id Briefcase set up/);
    },
  },
  {
    name: "sign-up: a sign-up that expired reads as sentences on the methods (no 'expired at:' where the time was)",
    path: flowPath("briefcase", "signup"),
    routes: () => {
      const message = `The sign-up session expired at ${isoIn(-1)}: a verified email, phone or provider account stays ready for sign-up for 48 hours.`;
      const hint = "Verify the email or phone (or sign in with Google/Apple) again to start a new sign-up.";
      let expired = false;
      return [
        routeFlow(() => (expired ? sampleFlow(appOf("briefcase"), "choose_method", { error: { code: "signup_expired", message, hint } }) : sampleFlow(appOf("briefcase"), "signup"))),
        ["POST /v1/flows/:id/signup", () => {
          expired = true;
          return apiError(410, "signup_expired", message, hint);
        }],
      ];
    },
    run: async ({ page }) => {
      await createAccount(page);
      const alert = page.locator('[data-error-code="signup_expired"]').first();
      await expect(alert).toContainText("Your sign-up expired");
      await expect(page.getByRole("textbox", { name: "Email" })).toBeVisible();
      const words = (await alert.innerText()).replace(/\s+/g, " ");
      expect(words).toContain("The sign-up session expired. A verified email, phone or provider account stays ready for sign-up for 48 hours.");
      expect(words).toContain("Verify the email or phone");
      expect(words).not.toMatch(/expired at|\d{4}-\d{2}-\d{2}T|\s[:;,.]/);
    },
  },
  {
    name: "rows: a long name, id and address are never cut short (the action moves under them), at 1440 and 390 px",
    path: flowPath("ledgerly", "details_step1"),
    routes: () => {
      const account = { ...SAMPLE_ACCOUNT, display_name: "Uxa Ledgerly Z82ldxq5mwt2", id: "c:uxa-ledgerly-z82ldxq5mwt2" };
      const flows: Record<string, () => FlowView> = {
        details_step1: () => sampleFlow(appOf("ledgerly"), "details_step1", { signed_in_as: account }),
        details: () => sampleFlow(appOf("acme-notes"), "details", { signed_in_as: account }),
        signup: () => {
          const flow = sampleFlow(appOf("briefcase"), "signup");
          return { ...flow, signup: flow.signup ? { ...flow.signup, email: "uxa.default.lfmko9byhscr2tq@example.test" } : null };
        },
      };
      return [["GET /v1/flows/:id", ({ params }) => flowJson((flows[(params.id ?? "").split("~")[1] ?? ""] ?? flows.details_step1!)())]];
    },
    run: async ({ page, base }) => {
      /** The row's text lines (photo or icon, text, action) that hide part of their words; anything sticking out. */
      const rowState = (row: Locator) => row.evaluate(el => {
        const text = el.children[1] as HTMLElement | undefined;
        const lines = text ? (text.children.length ? Array.from(text.children as HTMLCollectionOf<HTMLElement>) : [text]) : [];
        const cut = lines.filter(line => line.scrollWidth > line.clientWidth + 1 || getComputedStyle(line).textOverflow === "ellipsis").map(line => line.textContent);
        const box = el.getBoundingClientRect();
        const out = Array.from(el.querySelectorAll("*")).some(child => child.getBoundingClientRect().right > box.right + 0.5);
        return { cut, text: lines.map(line => line.textContent ?? "").join(" "), out };
      });
      const notYou = page.getByRole("button", { name: "Not you? Use another account" });
      for (const width of [1440, 390]) {
        await page.setViewportSize({ width, height: 900 });
        for (const [path, expected] of [
          [flowPath("ledgerly", "details_step1"), ["Uxa Ledgerly Z82ldxq5mwt2", "c:uxa-ledgerly-z82ldxq5mwt2"]],
          [flowPath("acme-notes", "details"), ["Uxa Ledgerly Z82ldxq5mwt2", "c:uxa-ledgerly-z82ldxq5mwt2"]],
          [flowPath("briefcase", "signup"), ["uxa.default.lfmko9byhscr2tq@example.test"]],
        ] as const) {
          await page.goto(`${base}${path}`, { waitUntil: "networkidle" });
          // The account row, or (signing up) the innermost surface around "Not you?": where the code went.
          const row = path.endsWith("signup") ? page.locator("main [data-sq]", { has: notYou }).last() : page.locator('main [data-field="profile"]');
          await expect(row).toBeVisible();
          const state = await rowState(row);
          expect(state.cut, `${path} at ${width}: lines cut short`).toEqual([]);
          expect(state.out, `${path} at ${width}: something sticks out of the row`).toBe(false);
          for (const words of expected) expect(state.text, `${path} at ${width}`).toContain(words);
        }
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
      }
    },
  },
  {
    name: "sign-up: 'Not you?' ends the waiting sign-up through the flow alone (the server clears it)",
    path: flowPath("briefcase", "signup"),
    run: async ({ page, requests }) => {
      await expect(heading(page, "Welcome to Briefcase")).toBeVisible();
      await page.getByRole("button", { name: "Not you? Use another account" }).click();
      await expect(heading(page, "Sign in to Briefcase")).toBeVisible();
      const posts = requests.filter(request => request.method === "POST").map(request => request.path);
      expect(posts).toEqual(["/v1/flows/briefcase~signup/switch"]);
    },
  },
  {
    name: "sign-up: a taken id offers free ones, and the one picked is sent",
    path: flowPath("briefcase", "signup"),
    run: async ({ page }) => {
      const field = page.getByRole("textbox", { name: "Your CarbonID" });
      await field.fill("saket");
      await expect(page.getByText("c:saket is taken.").first()).toBeVisible();
      const chip = page.getByRole("group", { name: "Free ids" }).getByRole("button").first();
      await expect(chip).toBeVisible();
      const chosen = ((await chip.textContent()) ?? "").trim();
      await chip.click();
      await expect(field).toHaveValue(chosen.replace(/^c:/, ""));
      const sent = nextPost(page, "/signup");
      await createAccount(page);
      expect((await sent).id).toBe(`c:${chosen.replace(/^c:/, "")}`);
    },
  },
  {
    name: "sign-up: asks when somebody was born without a hint, looks back in words, and sends what was typed",
    path: flowPath("briefcase", "signup"),
    run: async ({ page }) => {
      const [day, month, year] = [page.getByRole("textbox", { name: "Day you were born" }), page.getByRole("combobox", { name: "Month" }), page.getByRole("textbox", { name: "Year you were born" })];
      const create = page.getByRole("button", { name: "Create Account" });
      await expect(page.getByRole("group", { name: "When were you born?" })).toBeVisible();
      await expect(day).toHaveValue("");
      await expect(month).toContainText("Choose");
      await expect(year).toHaveValue("");
      await page.getByRole("button", { name: "Why do you ask?" }).click();
      await expect(page.getByText("The law has different rules for different ages")).toBeVisible();
      const words = await page.locator("main").innerText();
      expect(words, "no age and no example year on the page").not.toMatch(/\b(1[3-9]|2[01]|19\d\d|20\d\d)\b/);
      // Nothing typed, then the month left out: the message, and the keyboard goes to the first part missing.
      await create.click();
      await expect(page.getByText("Please fill in the day, the month and the year.")).toBeVisible();
      await expect(day).toBeFocused();
      await day.fill("31");
      await year.fill("1990");
      await create.click();
      await expect(month).toBeFocused();
      await typeBirthDate(page, "31", "February", "1990");
      await create.click();
      await expect(page.getByText("That date doesn’t fit. Please check the day, the month and the year.")).toBeVisible();
      await typeBirthDate(page, "4", "March", "1990");
      await create.click();
      // The date in words. Changing it goes back to the fields with everything still in them.
      await expect(heading(page, "Born on 4 March 1990?")).toBeFocused();
      await page.getByRole("button", { name: "Change It" }).click();
      await expect(day).toBeFocused();
      await expect(day).toHaveValue("4");
      await expect(month).toContainText("March");
      await expect(page.getByRole("textbox", { name: "Your name" })).toHaveValue("Saket Dev");
      // A second look back and change puts the keyboard there again.
      await create.click();
      await page.getByRole("button", { name: "Change It" }).click();
      await expect(day).toBeFocused();
      await year.fill("1991");
      await create.click();
      await expect(heading(page, "Born on 4 March 1991?")).toBeVisible();
      const sent = nextPost(page, "/signup");
      await page.getByRole("button", { name: "Yes, That’s Right" }).click();
      expect((await sent).dob).toBe("1991-03-04");
    },
  },
  {
    name: "sign-up: a date the server refuses comes back to the fields with its words",
    path: flowPath("briefcase", "signup"),
    routes: [["POST /v1/flows/:id/signup", () => apiError(422, "validation_failed", "Some fields are not valid.", "Fix them and send the request again.", { fields: { dob: "That date of birth can’t be right." } })]],
    allowConsole: [/422/],
    run: async ({ page }) => {
      await createAccount(page);
      await expect(page.getByText("That date of birth can’t be right.")).toBeVisible();
      await expect(page.getByRole("textbox", { name: "Day you were born" })).toBeFocused();
    },
  },
  {
    name: "details: a date of birth nobody gave is asked for, looked back at, saved, then shared",
    path: flowPath("briefcase", "details_born"),
    run: async ({ page, requests }) => {
      await expect(page.getByText("Briefcase asks for your date of birth. We keep it in your account, and Briefcase sees it if you continue.")).toBeVisible();
      await page.getByRole("button", { name: "Share and continue" }).click();
      await expect(page.getByText("Please fill in the day, the month and the year.")).toBeVisible();
      await typeBirthDate(page);
      await page.getByRole("button", { name: "Share and continue" }).click();
      await expect(heading(page, "Born on 4 March 1990?")).toBeFocused();
      expect(requests.filter(request => request.method === "POST"), "nothing is saved before the look back").toEqual([]);
      const [added, shared] = [nextPost(page, "/details/add"), nextPost(page, "/details/continue")];
      await page.getByRole("button", { name: "Yes, That’s Right" }).click();
      expect(await added).toEqual({ dob: "1990-03-04" });
      expect(await shared).toEqual({ share: [] });
      await expect(heading(page, "Securely signed into Briefcase")).toBeVisible();
    },
  },
  {
    name: "details: who is too young for an app is turned away after the date, and OK goes back with access_denied",
    path: flowPath("briefcase", "details_born"),
    routes: [["POST /v1/flows/:id/details/add", () => flowJson(sampleFlow(appOf("briefcase"), "turned_away"))]],
    run: async ({ page, requests }) => {
      await typeBirthDate(page, "4", "March", String(new Date().getFullYear() - 10));
      await page.getByRole("button", { name: "Share and continue" }).click();
      await page.getByRole("button", { name: "Yes, That’s Right" }).click();
      await expect(heading(page, "See you when you’re 18")).toBeFocused();
      await expect(page.getByText("Typed the wrong date? Write to support@example.test with your id, c:saket. We can correct it once.")).toBeVisible();
      expect(requests.some(request => request.path.endsWith("/details/continue")), "nothing was shared").toBe(false);
      const left = nextPost(page, "/review");
      await page.getByRole("button", { name: "OK" }).click();
      expect(await left).toEqual({ approve: false });
    },
  },
  {
    name: "turned away: without a support address nothing is said about a wrong date",
    path: flowPath("briefcase", "turned_away"),
    routes: [routeFlow(() => sampleFlow(appOf("briefcase"), "turned_away", { turned_away: { by: "app", min_age: 18, retry_at: null, support_email: null } }))],
    run: async ({ page }) => {
      await expect(heading(page, "See you when you’re 18")).toBeVisible();
      await expect(page.getByText("Typed the wrong date?")).toHaveCount(0);
    },
  },
  {
    name: "turned away: the service's own age says no account was made, when to try again, and nothing about support",
    path: flowPath("briefcase", "turned_away_service"),
    run: async ({ page }) => {
      await expect(heading(page, "See you when you’re 13")).toBeVisible();
      await expect(page.getByText("We’ve deleted what you typed here, your date of birth too.")).toBeVisible();
      await expect(page.getByText(/^Typed the wrong date\? You can try again after /)).toBeVisible();
    },
  },
  {
    name: "interface: an app's date of birth nobody gave is asked for in place, and the sign-in goes on",
    path: INTERFACE_PATH,
    as: "carbon",
    routes: () => {
      let given: string | null = null;
      return [
        ["POST /v1/interface-auth/flows", () => given ? { json: INTERFACE_FLOW } : apiError(403, "required_detail_missing", "Commit needs a date of birth.", "Add it, then start again.", { field: "dob", app_id: "commit", app_name: "Commit" })],
        ["PATCH /v1/me", ({ body }) => {
          given = (body as { dob: string }).dob;
          return { json: {} };
        }],
      ];
    },
    allowConsole: [/403/],
    run: async ({ page, requests }) => {
      await expect(heading(page, "When were you born?")).toBeVisible();
      await expect(page.getByText("Commit asks for your date of birth.")).toBeVisible();
      await typeBirthDate(page);
      await page.getByRole("button", { name: "Continue" }).click();
      await page.getByRole("button", { name: "Yes, That’s Right" }).click();
      await expect(heading(page, "Continue to Potato")).toBeVisible();
      expect(requests.find(request => request.method === "PATCH")?.body).toEqual({ dob: "1990-03-04" });
    },
  },
  {
    name: "interface: who is too young for an app behind it goes back with access_denied",
    path: INTERFACE_PATH,
    as: "carbon",
    routes: [["POST /v1/interface-auth/flows", () => apiError(403, "too_young", "Commit is for people who are 18 or older.", "", { min_age: 18, app_id: "commit", app_name: "Commit", redirect_to: "https://potato.example/callback?error=access_denied&state=s1" })]],
    allowConsole: [/403/],
    run: async ({ page }) => {
      await page.route("https://potato.example/**", route => route.fulfill({ contentType: "text/html", body: doc("back") }));
      await expect(heading(page, "See you when you’re 18")).toBeVisible();
      await expect(page.getByText("Commit is for people who are 18 or older, so you can’t use it yet.")).toBeVisible();
      await expect(page.getByText("Typed the wrong date?")).toHaveCount(0);
      await page.getByRole("button", { name: "OK" }).click();
      await page.waitForURL("https://potato.example/callback?error=access_denied&state=s1");
    },
  },
  {
    name: "verify: an expired code says so and offers a new one",
    path: flowPath("briefcase", "verify_code"),
    routes: [
      routeFlow(() => sampleFlow(appOf("briefcase"), "verify_code", { challenge: { channel: "email", destination: "s***@gmail.com", expires_at: isoIn(-1), resend_available_at: isoIn(-2) } })),
      ["POST /v1/flows/:id/resend", () => flowJson(sampleFlow(appOf("briefcase"), "verify_code"))],
    ],
    run: async ({ page }) => {
      await expect(page.getByText(/We sent a 6 digit code/)).toBeVisible();
      await expect(page.getByRole("button", { name: "Request a new code." })).toBeVisible();
      await expect(page.getByText(/more minute/)).toHaveCount(0);
      await page.getByRole("button", { name: "Send a new code" }).click();
      await expect(page.getByText(/Valid for 10 mins/)).toBeVisible();
      await expect(page.getByRole("button", { name: /^Resend code/ })).toBeVisible();
    },
  },
  {
    name: "verify: the Resend button is named by exactly the words it shows while it counts down (WCAG 2.5.3) and shows keyboard focus then",
    path: flowPath("briefcase", "verify_code"),
    run: async ({ page }) => {
      const resend = page.getByRole("button", { name: /^Resend code in 0:\d\d$/ });
      await expect(resend).toBeVisible();
      expect(await resend.getAttribute("aria-label")).toBeNull();
      expect(await resend.getAttribute("aria-disabled")).toBe("true");
      // The words on screen are the name (Playwright's role/name match above), whatever the rolling digits are doing.
      const seen = await resend.evaluate(el => ({ shown: el.querySelector('[aria-hidden="true"]')?.textContent?.replace(/\s+/g, " ").trim(), named: el.querySelector(".sr-only")?.textContent }));
      expect(seen.shown).toBe(seen.named);
      const axeFound = await axeViolations(page, ["label-content-name-mismatch"]);
      expect(axeFound).toEqual([]);
      // Keyboard focus shows while it waits (it stays a Tab stop): its fill changes, its muted ink stays.
      const look = () => resend.evaluate(el => getComputedStyle(el).backgroundColor);
      const resting = await look();
      await page.getByRole("button", { name: "Use a Different Email" }).focus();
      for (let press = 0; press < 12 && !(await resend.evaluate(el => el === document.activeElement)); press++) await page.keyboard.press(tabKey(page));
      expect(await resend.evaluate(el => el === document.activeElement && el.matches(":focus-visible"))).toBe(true);
      expect(await look()).not.toBe(resting);
      expect(await resend.getAttribute("aria-disabled")).toBe("true");
    },
  },
  {
    name: "verify: an early wrong code hides the remaining attempts; the right one moves on",
    path: flowPath("briefcase", "verify_code"),
    run: async ({ page }) => {
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type("111111");
      await expect(page.getByText(/Incorrect code\. Please check/).first()).toBeVisible();
      await expect(page.getByRole("textbox", { name: /digit 1 of 6/ })).toBeFocused();
      await page.keyboard.type("123456");
      await expect(heading(page, "Welcome to Briefcase")).toBeVisible();
    },
  },
  {
    name: "verify: at 320 px the six code cells fit inside the card",
    path: flowPath("briefcase", "verify_code"),
    width: 320,
    run: async ({ page }) => {
      await expect(page.getByRole("group", { name: "Enter 6-digit code" })).toBeVisible();
      const fit = await page.evaluate(() => {
        const panel = document.querySelector("main");
        if (!panel) return null;
        const style = getComputedStyle(panel);
        const inner = panel.getBoundingClientRect().right - parseFloat(style.paddingRight) - parseFloat(style.borderRightWidth);
        const cells = Array.from(document.querySelectorAll<HTMLInputElement>('main [role="group"] input')).map(cell => cell.getBoundingClientRect().right);
        return { inner, last: Math.max(...cells), count: cells.length, scroll: document.documentElement.scrollWidth };
      });
      expect(fit?.count).toBe(6);
      expect(fit?.last ?? Infinity).toBeLessThanOrEqual((fit?.inner ?? 0) + 0.5);
      expect(fit?.scroll ?? Infinity).toBeLessThanOrEqual(320);
    },
  },
  {
    name: "flow: an app that kept the default look wears the site's own tokens (Anil, 2026-11-18); an app's own palette is kept",
    path: flowPath("briefcase", "choose_method"),
    dark: true,
    run: async ({ page, base }) => {
      const primaryOf = (locator: Locator) => locator.evaluate(el => ({ fill: getComputedStyle(el).getPropertyValue("--primary").trim().toUpperCase(), text: getComputedStyle(el).color, bg: getComputedStyle(el).backgroundColor }));
      const site = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--primary").trim().toUpperCase());
      const own = await primaryOf(page.getByRole("button", { name: "Send Me a Code", exact: true }));
      expect(own.fill).toBe(site);
      expect(contrast(await rgbIn(page, own.text), await rgbIn(page, own.bg))).toBeGreaterThanOrEqual(4.5);
      await page.goto(`${base}${flowPath("acme-notes", "choose_method")}`);
      const acme = await primaryOf(page.getByRole("button", { name: "Send Me a Code", exact: true }));
      expect(acme.fill).toBe((appOf("acme-notes").branding.dark.primary ?? "").toUpperCase());
    },
  },
  {
    name: "flow: on a dark device error text reads at 4.5:1 on the default card (the site is light only); an app's own readable danger colour is kept",
    path: flowPath("briefcase", "verify_code"),
    dark: true,
    run: async ({ page, base }) => {
      const wrongCode = async () => {
        await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
        await page.keyboard.type("111111");
        const error = page.getByText(/Incorrect code\. Please check/).first();
        await expect(error).toBeVisible();
        return { text: await rgbIn(page, await error.evaluate(el => getComputedStyle(el).color)), card: await rgbIn(page, await page.locator(".sa-brand-panel").evaluate(el => getComputedStyle(el).backgroundColor)) };
      };
      // An app in the default look wears the site's tokens, and the site is light only (lib/theme.ts): the light card
      // and its danger colour, whatever the device prefers.
      const own = await wrongCode();
      expect(await page.evaluate(() => document.documentElement.dataset.theme)).toBe("light");
      expect(contrast(own.text, own.card)).toBeGreaterThanOrEqual(4.5);
      // Acme Notes keeps the same #F97066 on its own darker card (6:1): its colours stay exactly as it chose them.
      await page.goto(`${base}${flowPath("acme-notes", "verify_code")}`);
      const acme = await wrongCode();
      expect(acme.text).toBe("rgb(249, 112, 102)");
      expect(contrast(acme.text, acme.card)).toBeGreaterThanOrEqual(4.5);
    },
  },
  {
    name: "split layout: the hero follows the step (a first visit is welcomed, not welcomed back)",
    path: flowPath("acme-notes", "choose_method"),
    width: 1440,
    run: async ({ page, base }) => {
      const hero = page.locator(".sa-brand-aside .sa-brand-title");
      await expect(hero).toHaveText("Sign in to Acme Notes");
      await page.goto(`${base}${flowPath("acme-notes", "signup")}`);
      await expect(hero).toHaveText("Welcome to Acme Notes");
      await expect(page.locator(".sa-brand-aside")).not.toContainText("Welcome back");
    },
  },
  {
    name: "powered by: visible on every layout, stays with the actions when a long form scrolls",
    width: 1440,
    run: async ({ page, base }) => {
      for (const app of ["briefcase", "acme-notes", "pixel-studio"]) {
        for (const width of [1440, 390]) {
          await page.setViewportSize({ width, height: width < 600 ? 844 : 900 });
          await page.goto(`${base}${flowPath(app, "choose_method")}`, { waitUntil: "networkidle" });
          const pill = page.locator("[data-powered-by] p");
          await expect(pill).toBeVisible();
          const box = await pill.boundingBox();
          const viewport = page.viewportSize();
          expect(box && viewport && box.y + box.height <= viewport.height).toBe(true);
          expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
          if (app === "acme-notes" && width === 1440) expect((box?.x ?? 0) > width / 2).toBe(true);
          await expect(page.locator("[data-powered-by] a")).toHaveAttribute("href", "https://accounts.teamofsilicons.com");
          await page.setViewportSize({ width, height: 360 });
          await page.goto(`${base}${flowPath(app, "signup")}`, { waitUntil: "networkidle" });
          await checkPinnedActions(page);
          const submit = page.locator('[data-signin-actions] button[type="submit"]');
          expect(await submit.evaluate(el => !!(el as HTMLButtonElement).form)).toBe(true);
        }
      }
    },
  },
  {
    name: "focus: the keyboard position shows on the terms and support links, 'Powered by' and the details' checkboxes",
    run: async ({ page, base }) => {
      const focusShows = (target: Locator, start: Locator, area?: Locator) => focusPaintShows(page, target, start, area);
      await page.goto(`${base}${flowPath("briefcase", "choose_method")}`, { waitUntil: "networkidle" });
      const email = page.getByRole("textbox", { name: "Email or phone" });
      expect(await focusShows(page.getByRole("link", { name: "terms", exact: true }), email), "the terms link").toBe(true);
      expect(await focusShows(page.getByRole("link", { name: /^support@/ }), email), "the support link").toBe(true);
      expect(await focusShows(page.locator("[data-powered-by] a"), email), "Powered by").toBe(true);
      await page.goto(`${base}${flowPath("briefcase", "details")}`, { waitUntil: "networkidle" });
      expect(await focusShows(page.getByRole("checkbox", { name: /^Timezone/ }), page.getByRole("button", { name: "Switch Account" }), page.locator('li[data-field="timezone"]')), "a details checkbox").toBe(true);
    },
  },
  {
    name: "details: at 320 and 390 px, full profile values, compact gaps and a usable touch target",
    path: flowPath("briefcase", "details"),
    width: 320,
    run: async ({ page }) => {
      const row = page.locator('main [data-field="profile"]');
      await expect(row).toBeVisible();
      /** The name and id lines that do not show all of their text. */
      const cut = () => row.evaluate(el => Array.from(el.children[1]?.children ?? []).filter(line => line.scrollWidth > line.clientWidth + 1).map(line => line.textContent));
      for (const width of [320, 390]) {
        await page.setViewportSize({ width, height: 900 });
        expect(await cut()).toEqual([]);
        const bounds = await row.evaluate(el => {
          const check = el.querySelector('[role="checkbox"]')!;
          return {
            gap: el.children[1]!.getBoundingClientRect().left - check.firstElementChild!.getBoundingClientRect().right,
            target: check.getBoundingClientRect().width,
          };
        });
        expect(bounds.gap).toBeGreaterThanOrEqual(8);
        expect(bounds.gap).toBeLessThanOrEqual(12);
        expect(bounds.target).toBeGreaterThanOrEqual(44);
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
      }
      expect(await cut()).toEqual([]);
    },
  },
  {
    name: "complete: the browser goes back to the app once; the back button shows a way to the app instead",
    path: flowPath("briefcase", "complete"),
    run: async ({ page, requests }) => {
      await expect(heading(page, "Securely signed into Briefcase")).toHaveCSS("font-family", /allo/i);
      await expect(page.getByRole("link", { name: "Continue to Briefcase" })).toHaveCSS("font-family", /allo/i);
      await expect(page.getByRole("link", { name: "Silicon Accounts" })).toHaveCSS("font-family", /allo/i);
      await expect.poll(() => requests.filter(request => request.path === "/v1/__sample-callback").length, { timeout: 8000 }).toBe(1);
      const id = "briefcase~complete";
      expect(await page.evaluate(key => sessionStorage.getItem(key), `silicon-accounts:flow-redirected:${id}`)).not.toBeNull();
      await page.reload({ waitUntil: "networkidle" });
      await expect(heading(page, "Sign-in complete")).toBeVisible();
    },
  },
  {
    name: "problems: a link with an unregistered return address explains itself plainly, never redirects, and keeps the exact reason for developers",
    path: "/authorize?app_id=briefcase&redirect_uri=https%3A%2F%2Fevil.example%2Fsteal&state=abc",
    run: async ({ page, base }) => {
      await expect(heading(page, "Can’t verify the return address")).toBeVisible();
      const problem = page.locator("[data-problem]");
      await expect(problem).toHaveAttribute("data-problem", "redirect_uri_not_registered");
      await expect(problem.locator("p").filter({ hasText: "PATCH" })).toHaveCount(0);
      const details = page.getByRole("definition", { includeHidden: true }).filter({ hasText: "PATCH /v1/apps/briefcase/signin-config" });
      await expect(details).toHaveCount(1);
      await page.waitForTimeout(500);
      expect(page.url().startsWith(base)).toBe(true);
      // No way back to an app that never registered this address: the visitor's own account is the way out.
      await expect(page.getByRole("link", { name: "Go to your account" })).toBeVisible();
    },
  },
  {
    name: "problems: any other mistake in the app's link reads in plain words with a way out; the server's own words are for developers",
    routes: () => {
      let calls = 0;
      return [["POST /v1/flows", () => (++calls === 1
        ? apiError(400, "invalid_scope", "The scope parameter is invalid: unknown scope(s) 'wallet'; supported scopes are profile, email, phone, dob, timezone, openid, offline_access.", "Request only supported scopes, e.g. scope=openid email.", { redirect_to: `${APP_ORIGIN}/briefcase/callback?error=invalid_scope&state=s2` })
        : apiError(400, "invalid_request", "redirect_uri is required: the app must say where to send the result.", "Add redirect_uri=<one of the app's registered redirect URIs> to the authorize URL."))]];
    },
    run: async ({ page, base }) => {
      const said = page.locator("[data-problem] p");
      await page.goto(`${base}/authorize?app_id=briefcase&redirect_uri=${encodeURIComponent(`${APP_ORIGIN}/briefcase/callback`)}&state=s2&scope=email%20wallet`);
      await expect(heading(page, "Invalid sign-in link")).toBeVisible();
      await expect(said.first()).toBeVisible();
      await expect(said.filter({ hasText: /=|scope|wallet/ })).toHaveCount(0);
      await expect(page.getByRole("definition", { includeHidden: true }).filter({ hasText: "Request only supported scopes, e.g. scope=openid email." })).toHaveCount(1);
      await expect(page.getByRole("link", { name: "Back to the app" })).toHaveAttribute("href", /error=invalid_scope/);
      // A link without a redirect: nowhere to go back to, so a way to the visitor's account instead of a dead end.
      await page.goto(`${base}/authorize?app_id=briefcase&state=s1`);
      await expect(heading(page, "Invalid sign-in link")).toBeVisible();
      await expect(said.first()).toBeVisible();
      await expect(said.filter({ hasText: /=|redirect_uri|\/authorize\?/ })).toHaveCount(0);
      await expect(page.getByRole("definition", { includeHidden: true }).filter({ hasText: "redirect_uri is required" })).toHaveCount(1);
      await expect(page.getByRole("link", { name: "Go to your account" })).toBeVisible();
      await page.waitForTimeout(400);
      expect(page.url().startsWith(base)).toBe(true);
    },
  },
  {
    name: "problems: an expired flow offers to start again with the same /authorize query",
    path: flowPath("acme-notes", "choose_method"),
    routes: [["GET /v1/flows/:id", ({ params }) => (params.id === "acme-notes~choose_method" ? apiError(410, "flow_expired", "Sign-in flow 'acme-notes~choose_method' expired at 2026-10-06T10:41:00.000Z; flows last 60 minutes.", "Start the sign-in again from the app.") : flowJson(sampleFlow(appOf("acme-notes"), "choose_method")))]],
    run: async ({ page, requests }) => {
      await page.evaluate(() => sessionStorage.setItem("silicon-accounts:flow-query:acme-notes~choose_method", "app_id=acme-notes&redirect_uri=http%3A%2F%2F127.0.0.1%3A8593%2Facme-notes%2Fcallback&state=abc"));
      await page.reload({ waitUntil: "networkidle" });
      await expect(heading(page, "This sign-in expired")).toBeVisible();
      await page.getByRole("button", { name: "Start again" }).click();
      const created = () => requests.filter(request => request.method === "POST" && request.path === "/v1/flows");
      await expect.poll(() => created().length).toBe(1);
      expect((created()[0]?.body as Record<string, unknown> | undefined)?.state).toBe("abc");
      expect((created()[0]?.body as Record<string, unknown> | undefined)?.app_id).toBe("acme-notes");
    },
  },
  {
    name: "sign-in: a return_to that only looks like a path falls back to the home page; /device survives the round trip",
    path: "/sign-in?return_to=%2F%09%2Fevil.example%2Fx",
    run: async ({ page, base, requests }) => {
      const storedReturn = async () => {
        await expect(page).toHaveURL(/\/authorize\/flow\//);
        const created = requests.filter(request => request.method === "POST" && request.path === "/v1/flows").at(-1);
        const body = (created?.body ?? {}) as Record<string, unknown>;
        expect(String(body.redirect_uri)).toBe(`${base}/sign-in`);
        const state = String(body.state ?? "");
        expect(state).not.toBe("");
        return page.evaluate(key => sessionStorage.getItem(key), `silicon-accounts:return:${state}`);
      };
      expect(await storedReturn()).toBe("/");
      await page.goto(`${base}/sign-in?return_to=${encodeURIComponent("/device?code=WDJB-MJHT")}`);
      expect(await storedReturn()).toBe("/device?code=WDJB-MJHT");
    },
  },
  {
    name: "sign-in: the flow coming back with a code goes to the saved page; a cancelled one says so",
    as: "carbon",
    run: async ({ page, base }) => {
      await page.goto(`${base}/device`, { waitUntil: "networkidle" });
      await page.evaluate(() => sessionStorage.setItem("silicon-accounts:return:st-back", "/device?code=WDJB-MJHT"));
      await page.goto(`${base}/sign-in?code=sac_sample&state=st-back`);
      await page.waitForURL(url => url.pathname === "/device" && url.searchParams.get("code") === "WDJB-MJHT", { timeout: 8000 });
      await expect(heading(page, "Approve this sign-in")).toBeVisible();
      await page.evaluate(() => sessionStorage.setItem("silicon-accounts:return:st-gone", "/device"));
      await page.goto(`${base}/sign-in?error=access_denied&state=st-gone`);
      await expect(heading(page, "Sign-in cancelled")).toBeVisible();
      await expect(page.getByRole("button", { name: "Sign in again" })).toBeVisible();
    },
  },
  {
    name: "sign-in: the address's own error text is never shown; an error with a state this browser never saved starts a fresh sign-in",
    run: async ({ page, base, requests }) => {
      const crafted = "Your Silicon Accounts password expired. Call +1 800 555 0100 or visit https://evil.example/reset to restore access.";
      const visit = (state: string) => page.goto(`${base}/sign-in?state=${state}&error=temporarily_unavailable&error_description=${encodeURIComponent(crafted)}`);
      // A state nobody saved here: not a return at all, so a plain visit (signed out: a new sign-in opens).
      await visit("anything");
      await expect(page).toHaveURL(/\/authorize\/flow\//);
      await expect(heading(page, "Sign in to Silicon Accounts")).toBeVisible();
      await expect(page.getByText(/evil\.example|800 555/)).toHaveCount(0);
      expect(requests.filter(request => request.method === "POST" && request.path === "/v1/flows")).toHaveLength(1);
      // This browser's own sign-in that ended: fixed words for its code, never the address's description or code.
      await page.evaluate(() => sessionStorage.setItem("silicon-accounts:return:st-mine", "/apps"));
      await visit("st-mine");
      await expect(heading(page, "Couldn’t finish signing in")).toBeVisible();
      await expect(page.getByText("Please sign in again.")).toBeVisible();
      await expect(page.getByText(/evil\.example|800 555|temporarily_unavailable/)).toHaveCount(0);
      await expect(page.getByRole("button", { name: "Sign in again" })).toBeVisible();
    },
  },
];

const LONG_LABEL = "silicon-accounts CLI on a review laptop with a long hostname (build-agent-17.ci.example.internal, macOS 27, arm64)";

const deviceChecks: MockCheck[] = [
  {
    name: "device: only this page's own approval says the terminal is signed in as this Carbon",
    path: "/device?code=WDJB-MJHT",
    as: "carbon",
    routes: [["GET /v1/device/:code", ({ params }) => ({ json: { user_code: params.code, client_label: "silicon-accounts CLI on saket-mbp", device_os: "macos", device_timezone: "Asia/Kolkata", created_at: isoIn(-2), expires_at: isoIn(8), status: "approved" } })]],
    run: async ({ page }) => {
      await expect(heading(page, "This sign-in was already approved")).toBeVisible();
      await expect(page.getByText("Your terminal is signed in")).toHaveCount(0);
      await expect(page.getByText("c:saket", { exact: true })).toHaveCount(0);
    },
  },
  {
    name: "device: a consumed code says it was used, without guessing who used it",
    path: "/device?code=USED-0000",
    as: "carbon",
    run: async ({ page }) => {
      await expect(heading(page, "This code was already used")).toBeVisible();
      await expect(page.getByText(/get a new code/)).toBeVisible();
      await expect(page.getByText("Someone already answered")).toHaveCount(0);
    },
  },
  {
    name: "device: the whole client label is readable before approving; approving names the account",
    path: "/device?code=WDJB-MJHT",
    as: "carbon",
    width: 390,
    routes: [["GET /v1/device/:code", ({ params }) => ({ json: { user_code: params.code, client_label: LONG_LABEL, created_at: isoIn(-1), expires_at: isoIn(9), status: "pending" } })]],
    run: async ({ page }) => {
      await expect(heading(page, "Approve this sign-in")).toBeVisible();
      await expect(page.getByRole("button", { name: "Deny" })).toHaveAttribute("data-variant", "soft");
      await expect(page.getByText("WDJB-MJHT", { exact: true })).toHaveCSS("font-family", /allo/i);
      const label = page.locator("dd").filter({ hasText: "silicon-accounts CLI on a review laptop" });
      await expect(label).toHaveText(LONG_LABEL);
      // Wrapped, not cut off: nothing hides overflow, no ellipsis, more than one line, and all of it inside the card.
      const shown = await label.evaluate(el => {
        const style = getComputedStyle(el);
        const box = el.getBoundingClientRect();
        const card = el.closest("main")?.getBoundingClientRect();
        return { overflow: style.overflowX, ellipsis: style.textOverflow, height: box.height, inside: !!card && box.left >= card.left && box.right <= card.right };
      });
      expect(shown.overflow).toBe("visible");
      expect(shown.ellipsis).not.toBe("ellipsis");
      expect(shown.height).toBeGreaterThan(30);
      expect(shown.inside).toBe(true);
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
      await page.getByRole("button", { name: "Approve sign-in" }).click();
      await expect(heading(page, "Your terminal is signed in")).toBeVisible();
      await expect(page.getByText("c:saket", { exact: true })).toBeVisible();
    },
  },
  {
    name: "device: a code that runs out while the page is open turns into 'This code expired' (nothing left to approve)",
    path: "/device?code=WDJB-MJHT",
    as: "carbon",
    routes: () => {
      const expiresAt = isoIn(0.1);
      return [["GET /v1/device/:code", ({ params }) => ({ json: { user_code: params.code, client_label: "silicon-accounts CLI on saket-mbp", device_os: "macos", device_timezone: "Asia/Kolkata", created_at: isoIn(-9.9), expires_at: expiresAt, status: "pending" } })]];
    },
    run: async ({ page }) => {
      await expect(heading(page, "Approve this sign-in")).toBeVisible();
      await expect(page.getByText("Code expires")).toHaveCount(0);
      await expect(heading(page, "This code expired")).toBeVisible({ timeout: 10_000 });
      await expect(page.getByRole("button", { name: "Approve sign-in" })).toHaveCount(0);
      await expect(page.getByRole("button", { name: "Enter another code" })).toBeVisible();
    },
  },
  {
    name: "device: a typed code is shaped as XXXX-XXXX and opens the review",
    path: "/device",
    as: "carbon",
    run: async ({ page }) => {
      await expect(heading(page, "Connect your terminal")).toBeVisible();
      const field = page.getByRole("textbox", { name: "Code from your terminal" });
      await field.fill("wdjbmjht");
      await expect(field).toHaveValue("WDJB-MJHT");
      await page.getByRole("button", { name: "Continue", exact: true }).click();
      await expect(heading(page, "Approve this sign-in")).toBeVisible();
      await expect(page).toHaveURL(/\/device\?code=WDJB-MJHT$/);
    },
  },
  {
    name: "device: signed out, the page goes to sign in and asks to come back with its code",
    path: "/device?code=WDJB-MJHT",
    as: "signed-out",
    run: async ({ page, requests }) => {
      await expect(page).toHaveURL(/\/authorize\/flow\//);
      const created = requests.filter(request => request.method === "POST" && request.path === "/v1/flows").at(-1);
      const state = String((created?.body as Record<string, unknown> | undefined)?.state ?? "");
      expect(await page.evaluate(key => sessionStorage.getItem(key), `silicon-accounts:return:${state}`)).toBe("/device?code=WDJB-MJHT");
    },
  },
];

/* ------------------------------------------------------------------------------------------------------------------ */
/* Mock checks: the embed and the SDK on an app's page                                                                 */
/* ------------------------------------------------------------------------------------------------------------------ */

const sdkTag = (base: string, appOrigin: string, attributes = "", appId = "briefcase") =>
  `<div id="sa" style="width:360px"></div><script src="${base}/sdk/v1.js" data-app-id="${appId}" data-redirect-uri="${appOrigin}/${appId}/callback" data-target="#sa" ${attributes}></script>`;

/** The start of briefcase's public config: an answer whose body was cut off on its way (headers said 200). */
const CUT_CONFIG = '{"app_id":"briefcase","name":"Briefcase","methods":["email"';
/** GET /v1/apps/briefcase/public answering 200 with a cut-off body the first `times` times, then as usual. */
const cutConfig = (times: number): MockRoute[] => {
  let left = times;
  return [["GET /v1/apps/:appId/public", () => (left-- > 0 ? { status: 200, text: CUT_CONFIG, headers: { "content-type": "application/json", "access-control-allow-origin": "*" } } : null)]];
};
/** A read of briefcase's public config: through the site from the embed, from the backend's address by the SDK. */
const isConfigRead = (url: string | URL) => /^(\/api)?\/v1\/apps\/briefcase\/public$/.test(new URL(url).pathname);
/** Counts the page's (and its frames') reads of briefcase's public config from now on. */
function configReads(page: Page): () => number {
  let count = 0;
  page.on("request", request => {
    if (isConfigRead(request.url())) count++;
  });
  return () => count;
}

/**
 * A server on loopback that answers every request with 200 and the first half of a JSON body, and holds the rest back
 * for `holdMs`: what a browser has of an answer whose body is still on its way.
 */
async function stallingServer(holdMs = 8000): Promise<{ url: string; headersSent: Promise<void>; close: () => Promise<void> }> {
  let sent: () => void = () => undefined;
  const headersSent = new Promise<void>(done => (sent = done));
  const open = new Set<import("node:http").ServerResponse>();
  const server: Server = createServer((_, response) => {
    response.writeHead(200, { "content-type": "application/json", "access-control-allow-origin": "*", "cache-control": "no-store" });
    response.write(CUT_CONFIG);
    open.add(response);
    sent();
    setTimeout(() => {
      open.delete(response);
      response.end("]}");
    }, holdMs).unref();
  });
  await new Promise<void>(done => server.listen(0, "127.0.0.1", done));
  const { port } = server.address() as AddressInfo;
  return {
    url: `http://127.0.0.1:${port}`,
    headersSent,
    close: () => new Promise<void>(done => {
      for (const response of open) response.destroy();
      server.close(() => done());
    }),
  };
}

const embedChecks: MockCheck[] = [
  {
    name: "embed: the page around the buttons leaving while their config is still arriving logs nothing (Safari cuts the body off after its 200)",
    run: async ({ page, base, appOrigin, host }) => {
      const reads = configReads(page);
      const stall = await stallingServer();
      try {
        // The embed page may frame on the app's origin and connect to the stalling server (WebKit checks a request's
        // rewritten address against the page's connect-src).
        await page.route(url => url.pathname === "/embed/v1/buttons", async route => {
          const response = await route.fetch();
          const headers = { ...response.headers() };
          headers["content-security-policy"] = (headers["content-security-policy"] ?? "")
            .replace(/frame-ancestors [^;]*/, `frame-ancestors 'self' ${appOrigin}`)
            .replace(/connect-src ([^;]*)/, `connect-src $1 ${stall.url}`);
          delete headers["x-frame-options"];
          return route.fulfill({ response, headers });
        });
        let first = true;
        // The first read of the config goes to a server that sends its headers and half its body, then waits.
        await page.route(isConfigRead, route => {
          if (!first) return route.fallback();
          first = false;
          return route.continue({ url: `${stall.url}/v1/apps/briefcase/public` });
        });
        const query = new URLSearchParams({ app_id: "briefcase", redirect_uri: `${appOrigin}/briefcase/callback`, state: "st-race", theme: "light" });
        const away = host("/__checks/embed-race-away", doc("<p>The hosted sign-in would be here.</p>"));
        // Like the hosted page, the next page takes a moment to answer: the frame lives on while the page is leaving.
        await page.route(away, async route => {
          await new Promise(done => setTimeout(done, 700));
          await route.fallback();
        });
        await page.goto(host("/__checks/embed-race", doc(`<a id="away" href="${away}">Sign in</a><iframe id="embed" title="Sign in" src="${base}/embed/v1/buttons?${query}" style="display:block;width:360px;border:0"></iframe>`)));
        await Promise.race([stall.headersSent, new Promise((_, fail) => setTimeout(() => fail(new Error("the embed never asked the stalling server for its config")), 20_000).unref())]);
        await page.locator("#away").click();
        await page.waitForURL(away);
        // Past both tries again (0.5 s and 1.5 s): a false report would be in the console by now.
        await page.waitForTimeout(2500);
        expect(reads()).toBeGreaterThanOrEqual(1);
        expect(reads()).toBeLessThanOrEqual(3);
      } finally {
        await stall.close();
      }
    },
  },
  {
    name: "embed: a config answer cut off after its headers is read again, and the buttons load without an error",
    routes: () => cutConfig(1),
    run: async ({ page, base, appOrigin, host }) => {
      const reads = configReads(page);
      const query = new URLSearchParams({ app_id: "briefcase", redirect_uri: `${appOrigin}/briefcase/callback`, state: "st-cut", theme: "light" });
      await page.goto(host("/__checks/embed-cut", doc(`<iframe id="embed" title="Sign in" src="${base}/embed/v1/buttons?${query}" style="display:block;width:360px;border:0"></iframe>`)));
      const frame = page.frameLocator("#embed");
      await expect(frame.getByRole("link", { name: "Continue with email" })).toBeVisible();
      await expect(frame.locator("[data-error-code]")).toHaveCount(0);
      expect(reads()).toBe(2);
    },
  },
  {
    name: "embed: an answer that stays unreadable is reported after the tries, with its status",
    routes: () => cutConfig(10),
    allowConsole: [/^Silicon Accounts embed: The sign-in config of "briefcase" could not be read \(HTTP 200, the answer was cut off or was not JSON\)\..*\(http_200\)$/],
    run: async ({ page, base, appOrigin, host }) => {
      const reads = configReads(page);
      const query = new URLSearchParams({ app_id: "briefcase", redirect_uri: `${appOrigin}/briefcase/callback`, state: "st-broken", theme: "light" });
      await page.goto(host("/__checks/embed-broken", doc(`<iframe id="embed" title="Sign in" src="${base}/embed/v1/buttons?${query}" style="display:block;width:360px;border:0"></iframe>`)));
      const alert = page.frameLocator("#embed").locator('[data-error-code="http_200"]');
      await expect(alert).toContainText("could not be read (HTTP 200, the answer was cut off or was not JSON)", { timeout: 8000 });
      expect(reads()).toBe(3);
    },
  },
  {
    name: "sdk: a config answer cut off after its headers is read again, and the buttons load without an error",
    routes: () => cutConfig(1),
    run: async ({ page, base, appOrigin, host }) => {
      const reads = configReads(page);
      await page.goto(host("/__checks/sdk-cut", doc(sdkTag(base, appOrigin))));
      await expect(page.locator("#sa").getByRole("button", { name: "Continue with email" })).toBeVisible();
      await expect(page.locator("#sa").getByRole("alert")).toHaveCount(0);
      expect(reads()).toBe(2);
    },
  },
  {
    name: "sdk: on a light page with a dark device the buttons follow the page, and 'Powered by' reads",
    dark: true,
    run: async ({ page, base, appOrigin, host }) => {
      await page.goto(host("/__checks/sdk-light", doc(sdkTag(base, appOrigin))));
      await expect(page.locator("#sa").getByRole("button", { name: "Continue with email" })).toBeVisible();
      await expect.poll(() => page.evaluate(() =>
        Array.from(document.fonts).some(face => face.family.includes("Silicon Accounts Allo") && face.status === "loaded"),
      )).toBe(true);
      const look = await sdkLook(page);
      expect(look?.theme).toBe("light");
      expect(rgba(look?.pillBg ?? "")[3]).toBe(1);
      expect(contrast(look?.pillText ?? "", look?.pillBg ?? "")).toBeGreaterThanOrEqual(4.5);
      expect(contrast(look?.pillLink ?? "", look?.pillBg ?? "")).toBeGreaterThanOrEqual(4.5);
      // Safari and Firefox draw the squircles from a path (Chromium natively).
      await expect.poll(async () => {
        const now = await sdkLook(page);
        return now?.native || (now?.shaped ?? 0) === (now?.buttons ?? -1);
      }).toBe(true);
    },
  },
  {
    name: "sdk: a dark page goes dark; a dark-branded app keeps an opaque dark pill on a light page; dark buttons use the site's ink",
    run: async ({ page, base, appOrigin, host }) => {
      await page.goto(host("/__checks/sdk-dark", doc(sdkTag(base, appOrigin), "margin:0;padding:24px;background:#141414")));
      await expect(page.locator("#sa").getByRole("button", { name: "Continue with email" })).toBeVisible();
      let look = await sdkLook(page);
      expect(look?.theme).toBe("dark");
      // Methods have equal visual weight, including email.
      expect(look?.primaryFill).toBeNull();
      const fills = await page.locator("#sa").getByRole("button").evaluateAll(buttons => buttons.map(button => getComputedStyle(button).backgroundColor));
      expect(new Set(fills).size).toBe(1);
      expect(contrast(look?.pillText ?? "", look?.pillBg ?? "")).toBeGreaterThanOrEqual(4.5);
      await page.goto(host("/__checks/sdk-acme", doc(sdkTag(base, appOrigin, "", "acme-notes"))));
      await expect(page.locator("#sa").getByRole("button", { name: "Continue with email" })).toBeVisible();
      look = await sdkLook(page);
      expect(look?.theme).toBe("dark");
      // The pill is Silicon Accounts' own, never the app's: its dark one (#0B0F18), opaque on the light page.
      expect(rgba(look?.pillBg ?? "")).toEqual([11, 15, 24, 1]);
      expect(contrast(look?.pillLink ?? "", look?.pillBg ?? "")).toBeGreaterThanOrEqual(4.5);
    },
  },
  {
    name: "sdk: a page that switches to dark (a class on <html>) takes the buttons with it",
    run: async ({ page, base, appOrigin, host }) => {
      await page.goto(host("/__checks/sdk-toggle", `<!doctype html><html lang="en"><head><meta charset="utf-8"><style>html.dark body{background:#101010}body{margin:0;padding:24px;background:#fff}</style></head><body>${sdkTag(base, appOrigin)}</body></html>`));
      await expect(page.locator("#sa").getByRole("button", { name: "Continue with email" })).toBeVisible();
      expect((await sdkLook(page))?.theme).toBe("light");
      await page.evaluate(() => document.documentElement.classList.add("dark"));
      await expect.poll(async () => (await sdkLook(page))?.theme).toBe("dark");
    },
  },
  {
    name: "sdk: a button sends the window to /authorize with state and PKCE kept for the callback",
    run: async ({ page, base, appOrigin, host }) => {
      await page.goto(host("/__checks/sdk-pkce", doc(sdkTag(base, appOrigin, 'data-pkce="S256" data-scope="openid email"'))));
      const button = page.locator("#sa").getByRole("button", { name: "Continue with email" });
      await expect(button).toBeVisible();
      const leaving = page.waitForRequest(request => new URL(request.url()).pathname === "/authorize");
      await button.click();
      const url = new URL((await leaving).url());
      expect(url.searchParams.get("app_id")).toBe("briefcase");
      expect(url.searchParams.get("method")).toBe("email");
      expect(url.searchParams.get("code_challenge_method")).toBe("S256");
      const state = url.searchParams.get("state") ?? "";
      expect(state).not.toBe("");
      await page.goto(host("/__checks/sdk-back", doc("<p>back</p>")));
      const stored = await page.evaluate(key => sessionStorage.getItem(key), `silicon-accounts:auth:${state}`);
      expect(JSON.parse(stored ?? "{}").code_verifier).toBeTruthy();
    },
  },
  {
    name: "embed: no backdrop of its own on a light page with a dark device; theme=dark matches a dark page",
    dark: true,
    run: async ({ page, base, appOrigin, host }) => {
      const query = new URLSearchParams({ app_id: "briefcase", redirect_uri: `${appOrigin}/briefcase/callback`, state: "st-embed" });
      const frameTag = (extra: string) => `<iframe id="embed" title="Sign in" src="${base}/embed/v1/buttons?${query}${extra}" style="display:block;width:360px;height:340px;border:0"></iframe>`;
      await page.goto(host("/__checks/embed-light", doc(frameTag(""))));
      const frame = page.frameLocator("#embed");
      const links = frame.locator("a[data-method]");
      await expect(links.first()).toBeVisible();
      await expect(frame.locator("#silicon-accounts-embed[data-ready]")).toBeVisible();
      // No dark scheme of its own (a page that declares no scheme is a light page).
      expect(await frame.locator("html").evaluate(el => getComputedStyle(el).colorScheme)).not.toMatch(/dark/);
      const gapBetween = async () => {
        const first = await links.nth(0).boundingBox();
        const second = await links.nth(1).boundingBox();
        if (!first || !second) throw new Error("embed buttons are not laid out");
        return pixel(page, first.x + first.width / 2, (first.y + first.height + second.y) / 2);
      };
      // Between two buttons the app's white page shows through: the frame paints nothing of its own.
      expect(Math.min(...(await gapBetween()))).toBeGreaterThanOrEqual(245);
      expect(await frame.locator("#silicon-accounts-embed").getAttribute("data-theme")).toBe("light");
      const pill = await frame.locator("[data-powered-by]").evaluate(el => ({ bg: getComputedStyle(el).backgroundColor, text: getComputedStyle(el).color, link: getComputedStyle(el.querySelector("a") as Element).color }));
      expect(rgba(pill.bg)[3]).toBe(1);
      expect(contrast(pill.text, pill.bg)).toBeGreaterThanOrEqual(4.5);
      expect(contrast(pill.link, pill.bg)).toBeGreaterThanOrEqual(4.5);
      // A dark page that says so: the frame declares dark too, and the page's own dark shows between the buttons.
      await page.goto(host("/__checks/embed-dark", doc(frameTag("&theme=dark"), "margin:0;padding:24px;background:#141414")));
      await expect(links.first()).toBeVisible();
      await expect(frame.locator("#silicon-accounts-embed[data-ready]")).toBeVisible();
      expect(await frame.locator("html").evaluate(el => getComputedStyle(el).colorScheme)).toBe("dark");
      expect(Math.max(...(await gapBetween()))).toBeLessThanOrEqual(40);
      expect(await frame.locator("#silicon-accounts-embed").getAttribute("data-theme")).toBe("dark");
      // theme=auto: a page that follows the device (here dark).
      await page.goto(host("/__checks/embed-auto", doc(frameTag("&theme=auto"), "margin:0;padding:24px;background:#141414")));
      await expect(links.first()).toBeVisible();
      await expect(frame.locator("#silicon-accounts-embed")).toHaveAttribute("data-theme", "dark");
      expect(await frame.locator("html").evaluate(el => getComputedStyle(el).colorScheme)).toMatch(/light dark|dark/);
    },
  },
  {
    name: "embed: reports its height to the page, and a button takes the whole window to /authorize",
    run: async ({ page, base, appOrigin, host }) => {
      const query = new URLSearchParams({ app_id: "briefcase", redirect_uri: `${appOrigin}/briefcase/callback`, state: "st-frame", theme: "light" });
      await page.goto(host("/__checks/embed-resize", doc(`<script>window.heights=[];addEventListener("message",function(e){if(e.data&&e.data.type==="silicon-accounts:resize")heights.push(e.data.height)})</script><iframe id="embed" title="Sign in" src="${base}/embed/v1/buttons?${query}" style="width:360px;border:0"></iframe>`)));
      const frame = page.frameLocator("#embed");
      await expect(frame.getByRole("link", { name: "Continue with email" })).toBeVisible();
      await expect.poll(() => page.evaluate(() => (window as unknown as { heights: number[] }).heights.at(-1) ?? 0)).toBeGreaterThan(150);
      await frame.getByRole("link", { name: "Continue with email" }).click();
      await page.waitForURL(url => url.pathname.startsWith("/authorize"), { timeout: 8000 });
      expect(new URL(page.url()).origin).toBe(new URL(base).origin);
    },
  },
];

/* ------------------------------------------------------------------------------------------------------------------ */
/* Live checks (a running site and accounts-api)                                                                      */
/* ------------------------------------------------------------------------------------------------------------------ */

interface LiveEnv {
  base: string;
  /** Where the pages call the API (accounts-api's own address). */
  backend: string;
  /** The fake apps' origin, as their redirect URIs are registered (answered here by the browser, no server needed). */
  appOrigin: string;
  browser: Browser;
  open: (options?: { width?: number; timezone?: string; pages?: Record<string, string> }) => Promise<{ context: BrowserContext; page: Page }>;
  /** The newest code sent to `to` after `after` (ms since epoch), from the dev outbox. */
  code: (to: string, after: number) => Promise<string>;
  oidc: (path: string, body: unknown) => Promise<void>;
  patchConfig: (appId: string, patch: unknown) => Promise<void>;
  secret: (appId: string) => string;
  authorize: (appId: string, extra?: Record<string, string>) => string;
  /** Runs SQL on the stack's database (LIVE_PSQL), or null when not configured. */
  sql: ((statement: string) => void) | null;
}

interface LiveCheck {
  name: string;
  run: (env: LiveEnv) => Promise<void>;
}

/** The Carbon the first check signs up; later checks continue as them in the same browser. */
let carbon: { context: BrowserContext; page: Page; email: string } | null = null;
const needCarbon = () => {
  if (!carbon) throw new Error("needs the first live check (a new Carbon) to have passed");
  return carbon;
};

/** Email → code → sign-up with defaults → the next step, in a fresh browser. */
async function signUpByEmail(env: LiveEnv, page: Page, appId: string, name = "Live Tester"): Promise<string> {
  const email = `webauth+${rand()}@example.test`;
  await page.goto(env.authorize(appId));
  await page.getByRole("textbox", { name: "Email" }).fill(email);
  const sentAt = Date.now() - 2000;
  await page.getByRole("button", { name: "Send Me a Code", exact: true }).click();
  await expect(heading(page, "Check your email")).toBeVisible();
  await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
  await page.keyboard.type(await env.code(email, sentAt));
  await expect(heading(page, /^Welcome to /)).toBeVisible();
  await page.getByRole("textbox", { name: "Your name" }).fill(name);
  await page.getByRole("button", { name: "Create account" }).click();
  return email;
}

const liveChecks: LiveCheck[] = [
  {
    name: "new Carbon: email, a wrong code, the code, sign-up (taken id, a free one, a photo), consent, back to the app",
    run: async env => {
      const { context, page } = await env.open();
      const email = `webauth+${rand()}@example.test`;
      await page.goto(env.authorize("briefcase", { state: "st-live-1", scope: "email" }));
      await expect(heading(page, "Sign in to Briefcase")).toBeVisible();
      await expect(page).toHaveURL(/\/authorize\/flow\//);
      await expect(page.locator("[data-powered-by] a")).toHaveAttribute("href", "https://accounts.teamofsilicons.com");
      const sentAt = Date.now() - 2000;
      await page.getByRole("textbox", { name: "Email" }).fill(email);
      await page.getByRole("button", { name: "Send Me a Code", exact: true }).click();
      await expect(heading(page, "Check your email")).toBeVisible();
      const code = await env.code(email, sentAt);
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type(code === "000000" ? "111111" : "000000");
      await expect(page.getByText(/Incorrect code\. Please check/).first()).toBeVisible();
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type(code);
      await expect(heading(page, "Welcome to Briefcase")).toBeVisible();
      const idField = page.getByRole("textbox", { name: "Your CarbonID" });
      await expect(idField).toHaveValue(/^webauth/);
      await expect(page.getByText(/is available\./).first()).toBeVisible();
      await idField.fill("saket");
      await expect(page.getByText(/c:saket is taken/).first()).toBeVisible();
      const chip = page.getByRole("group", { name: "Free ids" }).getByRole("button").first();
      await expect(chip).toBeVisible();
      const chosen = (await chip.textContent())?.trim() ?? "";
      await chip.click();
      await expect(idField).toHaveValue(chosen.replace(/^c:/, ""));
      await page.getByRole("button", { name: "Change Avatar" }).click();
      await page.getByRole("textbox", { name: "Your name" }).fill("Web Auth Tester");
      await page.getByRole("button", { name: "Create account" }).click();
      await expect(heading(page, "Share your details with Briefcase")).toBeVisible({ timeout: 10_000 });
      const me = (await page.evaluate(async backend => (await fetch(`${backend}/v1/me`, { credentials: "include" })).json(), env.backend)) as { pfp_url: string; id: string; display_name: string; timezone: string };
      expect(me.pfp_url).toContain("/v1/photos/");
      expect(me.id).toBe(chosen);
      expect(me.display_name).toBe("Web Auth Tester");
      expect(me.timezone).toBe("Asia/Kolkata");
      const photo = await page.evaluate(async url => (await fetch(url, { credentials: "include" })).status, me.pfp_url);
      expect(photo).toBe(200);
      const tz = page.getByRole("checkbox", { name: "Timezone" });
      await expect(tz).not.toBeChecked();
      await page.getByRole("button", { name: "Share and continue" }).click();
      await expect(heading(page, "Securely signed into Briefcase")).toBeVisible();
      await expect(page.locator("[data-scope=profile]")).toHaveCount(1);
      await expect(page.locator("[data-scope=email]")).toHaveCount(1);
      await expect(page.locator("[data-scope=timezone], [data-scope=phone]")).toHaveCount(0);
      await page.waitForURL(url => url.origin === env.appOrigin, { timeout: 8000 });
      const back = new URL(page.url());
      expect(back.searchParams.get("code")).toMatch(/^sac_/);
      expect(back.searchParams.get("state")).toBe("st-live-1");
      carbon = { context, page, email };
    },
  },
  {
    name: "continue as + requirements (dm needs a phone; a Romanian number) + consent",
    run: async env => {
      const { page } = needCarbon();
      await page.goto(env.authorize("dm", { state: "st-live-2" }));
      await page.getByRole("button", { name: "Continue as Web" }).click();
      await expect(heading(page, "Set up DM")).toBeVisible();
      await expect(page.getByText("Add your phone number", { exact: true })).toBeVisible();
      // This browser is in India; a number from a country the picker does not list still goes through as typed.
      const phone = `+4075${digits(7)}`;
      await paste(page.getByRole("textbox", { name: "Phone number" }), `${phone.slice(0, 3)} ${phone.slice(3, 6)} ${phone.slice(6, 9)} ${phone.slice(9)}`);
      await expect(page.locator('[data-phone-mode="international"]')).toBeVisible();
      const sentAt = Date.now() - 2000;
      await page.getByRole("button", { name: "Send code" }).click();
      await expect(page.getByRole("textbox", { name: /digit 1 of 6/ })).toBeVisible();
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type(await env.code(phone, sentAt));
      await expect(page.locator('[data-field="phone"]')).not.toHaveAttribute("data-missing");
      await page.getByRole("button", { name: "Start messaging" }).click();
      await page.waitForURL(url => url.origin === env.appOrigin, { timeout: 8000 });
      expect(new URL(page.url()).searchParams.get("state")).toBe("st-live-2");
      const me = (await (await needCarbon().context.request.get(`${env.backend}/v1/me`)).json()) as { phones: Array<{ phone: string }> };
      expect(me.phones.map(entry => entry.phone)).toContain(phone);
    },
  },
  {
    name: "consent: Cancel sends access_denied back",
    run: async env => {
      const { page } = needCarbon();
      await page.goto(env.authorize("remind", { state: "st-live-3" }));
      await page.getByRole("button", { name: "Continue as Web" }).click();
      await expect(heading(page, "Share your details with Remind")).toBeVisible();
      await page.getByRole("button", { name: "Cancel" }).click();
      await page.waitForURL(url => url.origin === env.appOrigin, { timeout: 8000 });
      expect(new URL(page.url()).searchParams.get("error")).toBe("access_denied");
    },
  },
  {
    name: "consent: prompt=consent for nothing new is not 'a little more'",
    run: async env => {
      const { page } = needCarbon();
      // Share the optional time zone once, then ask again with prompt=consent.
      await page.goto(env.authorize("browser", { state: "st-live-4", scope: "timezone" }));
      await page.getByRole("button", { name: "Continue as Web" }).click();
      await expect(heading(page, "Share your details with Browser")).toBeVisible();
      await page.getByRole("checkbox", { name: "Timezone" }).check();
      await page.getByRole("button", { name: "Share and continue" }).click();
      await page.waitForURL(url => url.origin === env.appOrigin, { timeout: 8000 });
      await page.goto(env.authorize("browser", { state: "st-live-5", scope: "timezone", prompt: "consent" }));
      await page.getByRole("button", { name: "Continue as Web" }).click();
      await expect(heading(page, "Share your details with Browser")).toBeVisible();
      await expect(page.getByText("would like a little more")).toHaveCount(0);
      await expect(page.getByText("New", { exact: true })).toHaveCount(0);
    },
  },
  {
    name: "use another account (switch) forgets the browser's account for the flow",
    run: async env => {
      const { page } = needCarbon();
      await page.goto(env.authorize("briefcase", { state: "st-live-6" }));
      await page.getByRole("button", { name: "Use another account" }).click();
      await expect(page.getByRole("textbox", { name: "Email" })).toBeVisible();
      await expect(page.getByRole("button", { name: /Continue as/ })).toHaveCount(0);
    },
  },
  {
    name: "prompt=none: signed in finishes silently; signed out returns login_required",
    run: async env => {
      const { page } = needCarbon();
      await page.goto(env.authorize("briefcase", { state: "st-none", prompt: "none" }));
      await page.waitForURL(url => url.origin === env.appOrigin, { timeout: 8000 });
      expect(new URL(page.url()).searchParams.get("code")).toMatch(/^sac_/);
      const fresh = await env.open();
      await fresh.page.goto(env.authorize("briefcase", { state: "st-none2", prompt: "none" }));
      await fresh.page.waitForURL(url => url.origin === env.appOrigin, { timeout: 8000 });
      expect(new URL(fresh.page.url()).searchParams.get("error")).toBe("login_required");
      await fresh.context.close();
    },
  },
  {
    name: "consent after signing out in another tab: plain words and a way to sign in again",
    run: async env => {
      const { context, page } = await env.open();
      await signUpByEmail(env, page, "briefcase");
      await expect(heading(page, "Share your details with Briefcase")).toBeVisible({ timeout: 10_000 });
      // Another tab signs out.
      const status = await page.evaluate(async backend => (await fetch(`${backend}/v1/session/signout`, { method: "POST", headers: { "content-type": "application/json" }, body: "{}", credentials: "include" })).status, env.backend);
      expect(status).toBe(204);
      await page.getByRole("button", { name: "Share and continue" }).click();
      const alert = page.locator('[data-error-code="session_required"]');
      await expect(alert).toContainText("You were signed out");
      await expect(alert).not.toContainText("/v1/");
      await alert.getByRole("button", { name: "Sign in again" }).click();
      await expect(heading(page, "Sign in to Briefcase")).toBeVisible();
      await expect(page.getByRole("textbox", { name: "Email" })).toBeVisible();
      await context.close();
    },
  },
  {
    name: "sign-up: 'Not you?' ends it, so the next sign-in to any app opens on the methods",
    run: async env => {
      const { context, page } = await env.open();
      const email = `notyou+${rand()}@example.test`;
      await page.goto(env.authorize("briefcase"));
      await page.getByRole("textbox", { name: "Email" }).fill(email);
      const sentAt = Date.now() - 2000;
      await page.getByRole("button", { name: "Send Me a Code", exact: true }).click();
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type(await env.code(email, sentAt));
      await expect(heading(page, /^Welcome to /)).toBeVisible();
      await page.getByRole("button", { name: "Not you? Use another account" }).click();
      await expect(heading(page, "Sign in to Briefcase")).toBeVisible();
      await page.goto(env.authorize("commit"));
      await expect(heading(page, "Sign in to Commit")).toBeVisible();
      await expect(page.getByText(email)).toHaveCount(0);
      await expect(page.getByRole("textbox", { name: "Email" })).toHaveValue("");
      await context.close();
    },
  },
  {
    name: "change: an address the app refuses stays under the field (campus-connect)",
    run: async env => {
      const { context, page } = await env.open();
      const email = `student+${rand()}@university.test`;
      await page.goto(env.authorize("campus-connect"));
      await page.getByRole("textbox", { name: "Email" }).fill(email);
      await page.getByRole("button", { name: "Send Me a Code", exact: true }).click();
      await expect(heading(page, "Check your email")).toBeVisible();
      await page.getByRole("button", { name: "Use a Different Email" }).click();
      await page.getByRole("textbox", { name: "Email" }).fill(`rv+${rand()}@gmail.test`);
      await page.getByRole("button", { name: "Send code" }).click();
      await expect(page.getByText(/only accepts email addresses at university\.test/).first()).toBeVisible();
      await expect(heading(page, "Request a new code")).toBeVisible();
      await context.close();
    },
  },
  {
    name: "unknown app and unregistered redirect never redirect",
    run: async env => {
      const { context, page } = await env.open();
      await page.goto(`${env.base}/authorize?app_id=nope-app&redirect_uri=${encodeURIComponent("https://evil.example/cb")}&state=x`);
      await expect(heading(page, "App not recognized")).toBeVisible();
      await expect(page.getByRole("link", { name: "Go to your account" })).toBeVisible();
      await page.waitForTimeout(800);
      expect(page.url().startsWith(env.base)).toBe(true);
      await page.goto(`${env.base}/authorize?app_id=briefcase&redirect_uri=${encodeURIComponent("https://evil.example/cb")}&state=x`);
      await expect(heading(page, "Can’t verify the return address")).toBeVisible();
      await page.waitForTimeout(800);
      expect(page.url().startsWith(env.base)).toBe(true);
      // A mistake found after the redirect was checked: offered (not forced) a way back to the app, in plain words
      // (the server's reason, with its scope=… fix, is in the details for the app's developers).
      await page.goto(env.authorize("briefcase", { scope: "email nonsense" }));
      await expect(page.getByRole("link", { name: "Back to the app" })).toBeVisible();
      await expect(page.locator("[data-problem] p").filter({ hasText: /=|nonsense|scope/ })).toHaveCount(0);
      await page.getByText("Technical details", { exact: true }).click();
      await expect(page.getByRole("definition").filter({ hasText: "nonsense" }).first()).toBeVisible();
      expect(page.url().startsWith(env.base)).toBe(true);
      // No redirect_uri at all: nowhere to go back to, so the visitor's account is the way out.
      await page.goto(`${env.base}/authorize?app_id=briefcase&state=x`);
      await expect(heading(page, "Invalid sign-in link")).toBeVisible();
      await expect(page.locator("[data-problem] p").filter({ hasText: /redirect_uri|=/ })).toHaveCount(0);
      await expect(page.getByRole("link", { name: "Go to your account" })).toBeVisible();
      await context.close();
    },
  },
  {
    name: "an expired flow offers to start again with the same parameters",
    run: async env => {
      if (!env.sql) {
        console.log("    (skipped: set LIVE_PSQL to let this check expire a flow in the database)");
        return;
      }
      const { context, page } = await env.open();
      await page.goto(env.authorize("briefcase", { state: "st-exp" }));
      await expect(heading(page, "Sign in to Briefcase")).toBeVisible();
      const id = flowIdOf(page);
      env.sql(`update signin_flows set expires_at = now() - interval '1 minute' where id = '${id.replace(/'/g, "")}'`);
      await page.reload();
      await expect(heading(page, "This sign-in expired")).toBeVisible();
      await page.getByRole("button", { name: "Start again" }).click();
      await expect(heading(page, "Sign in to Briefcase")).toBeVisible();
      expect(flowIdOf(page)).not.toBe(id);
      await context.close();
    },
  },
  {
    name: "device approval: approve, then the terminal gets its token and a reload says the code was used",
    run: async env => {
      const { page } = needCarbon();
      const started = await fetch(`${env.backend}/v1/device/authorize`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ client_label: "silicon-accounts CLI on live-test", device_os: "macos", device_timezone: "Asia/Kolkata" }) });
      const auth = (await started.json()) as { device_code: string; user_code: string };
      await page.goto(`${env.base}/device`);
      await page.getByRole("textbox", { name: "Code from your terminal" }).fill(auth.user_code.replace("-", "").toLowerCase());
      await page.getByRole("button", { name: "Continue", exact: true }).click();
      await expect(heading(page, "Approve this sign-in")).toBeVisible();
      await expect(page.getByText("silicon-accounts CLI on live-test").first()).toBeVisible();
      await expect(page.getByText("macOS", { exact: true })).toBeVisible();
      await expect(page.getByText("Asia/Kolkata", { exact: true })).toBeVisible();
      await page.getByRole("button", { name: "Approve sign-in" }).click();
      await expect(heading(page, "Your terminal is signed in")).toBeVisible();
      const token = await fetch(`${env.backend}/v1/oauth/token`, { method: "POST", headers: { "content-type": "application/x-www-form-urlencoded" }, body: new URLSearchParams({ grant_type: "urn:ietf:params:oauth:grant-type:device_code", device_code: auth.device_code, client_id: "silicon-accounts" }) });
      expect(((await token.json()) as { access_token?: string }).access_token).toBeTruthy();
      await page.reload();
      await expect(heading(page, "This code was already used")).toBeVisible();
    },
  },
  {
    name: "/device signed out: sign in (a new Carbon), then back on /device with the code to approve",
    run: async env => {
      const started = await fetch(`${env.backend}/v1/device/authorize`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ client_label: "silicon-accounts CLI on a fresh laptop" }) });
      const auth = (await started.json()) as { user_code: string };
      const { context, page } = await env.open();
      await page.goto(`${env.base}/device?code=${auth.user_code}`);
      await expect(heading(page, "Sign in to Silicon Accounts")).toBeVisible();
      await expect(page).toHaveURL(/\/authorize\/flow\//);
      const email = `device+${rand()}@example.test`;
      await page.getByRole("textbox", { name: "Email" }).fill(email);
      const sentAt = Date.now() - 2000;
      await page.getByRole("button", { name: "Send Me a Code", exact: true }).click();
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type(await env.code(email, sentAt));
      await expect(heading(page, /^Welcome to /)).toBeVisible();
      await page.getByRole("button", { name: "Create account" }).click();
      await page.waitForURL(url => url.pathname === "/device" && url.searchParams.get("code") === auth.user_code, { timeout: 15_000 });
      await expect(heading(page, "Approve this sign-in")).toBeVisible();
      await context.close();
    },
  },
  {
    name: "/sign-in for a signed-in browser: straight back to the page asked for; with prompt=select_account, continue as",
    run: async env => {
      const { page } = needCarbon();
      await page.goto(`${env.base}/sign-in?return_to=${encodeURIComponent("/apps")}`);
      await page.waitForURL(url => url.pathname === "/apps", { timeout: 8000 });
      await page.goto(`${env.base}/sign-in?prompt=select_account&return_to=${encodeURIComponent("/silicons")}`);
      await page.getByRole("button", { name: /Continue as Web/ }).click();
      await page.waitForURL(url => url.pathname === "/silicons", { timeout: 8000 });
      // Someone else's link with a made-up state and words: not this browser's sign-in, so nothing of it shows.
      await page.goto(`${env.base}/sign-in?state=never-saved&error=temporarily_unavailable&error_description=${encodeURIComponent("Your password expired. Call +1 800 555 0100.")}`);
      await page.waitForURL(url => url.pathname === "/", { timeout: 8000 });
      await expect(page.getByText(/800 555/)).toHaveCount(0);
      // Let the page it returned to settle, so anything it reports lands with this check (as a note: not ours).
      await page.waitForTimeout(1500);
    },
  },
  {
    name: "sign-up: an uploaded photo survives reload and can be replaced with a chosen avatar",
    run: async env => {
      const { context, page } = await env.open();
      const email = `photo+${rand()}@example.test`;
      await page.goto(env.authorize("briefcase", { scope: "email" }));
      await page.getByRole("textbox", { name: "Email" }).fill(email);
      const sentAt = Date.now() - 2000;
      await page.getByRole("button", { name: "Send Me a Code", exact: true }).click();
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type(await env.code(email, sentAt));
      await expect(heading(page, /^Welcome to /)).toBeVisible();
      // Simulate a previous upload in this live signup session before the browser reloads.
      const upload = await page.request.post(env.backend + "/v1/flows/" + flowIdOf(page) + "/signup/photo", {
        headers: { "content-type": "image/png", origin: env.base }, data: png(),
      });
      expect(upload.ok()).toBe(true);
      await page.reload();
      await expect(heading(page, "Welcome to Briefcase")).toBeVisible();
      const saved = page.locator('main img[src*="/v1/photos/"]');
      await expect(saved).toHaveCount(1);
      const previous = await saved.getAttribute("src");
      await page.getByRole("button", { name: "Change Avatar" }).click();
      await expect(page.locator('main img[src*="/v1/photos/"]')).toHaveCount(0);
      await page.getByRole("button", { name: "Create account" }).click();
      await expect(heading(page, "Share your details with Briefcase")).toBeVisible({ timeout: 10_000 });
      const me = (await page.evaluate(async backend => (await fetch(`${backend}/v1/me`, { credentials: "include" })).json(), env.backend)) as { pfp_url: string };
      expect(me.pfp_url).toContain("/v1/photos/");
      expect(me.pfp_url).not.toEqual(previous);
      await context.close();
    },
  },
  {
    name: "google: a new identity signs up with the chosen mascot",
    run: async env => {
      const { context, page } = await env.open();
      const email = `g${rand()}@gmail.test`;
      await env.oidc("/_identities", { provider: "google", email, email_verified: true, name: "Grace Hopper", given_name: "Grace", family_name: "Hopper", picture: "https://lh3.googleusercontent.com/a/default-user=s96-c" });
      await env.oidc("/_next", { provider: "google", email });
      await page.goto(env.authorize("briefcase"));
      await page.getByRole("button", { name: "Continue with Google" }).click();
      await expect(heading(page, /^Welcome to /)).toBeVisible({ timeout: 15_000 });
      await expect(page.getByText("Verified by Google").first()).toBeVisible();
      await expect(page.getByRole("textbox", { name: "Your name" })).toHaveValue("Grace Hopper");
      await page.getByRole("button", { name: "Change Avatar" }).click();
      await page.getByRole("button", { name: "Create account" }).click();
      await expect(heading(page, "Share your details with Briefcase")).toBeVisible({ timeout: 10_000 });
      const me = (await page.evaluate(async backend => (await fetch(`${backend}/v1/me`, { credentials: "include" })).json(), env.backend)) as { pfp_url: string };
      expect(me.pfp_url).toContain("/v1/photos/");
      await context.close();
    },
  },
  {
    name: "google: cancelled at Google comes back with the reason, and a new failure replaces it",
    run: async env => {
      const { context, page } = await env.open();
      await env.oidc("/_next", { provider: "google", error: "access_denied" });
      await page.goto(env.authorize("briefcase"));
      await page.getByRole("button", { name: "Continue with Google" }).click();
      await expect(page.locator('[data-error-code="provider_cancelled"]')).toBeVisible({ timeout: 15_000 });
      await expect(page.getByRole("button", { name: "Continue with Google" })).toBeVisible();
      // The next attempt fails before leaving (the network is down): its failure is the one on screen.
      await context.setOffline(true);
      await page.getByRole("button", { name: "Continue with Apple" }).click();
      await expect(page.locator('[data-error-code="network_error"]')).toBeVisible();
      await expect(page.locator('[data-error-code="provider_cancelled"]')).toHaveCount(0);
      await context.setOffline(false);
      await context.close();
    },
  },
  {
    name: "method=google opens Google at once, once",
    run: async env => {
      const { context, page } = await env.open();
      const email = `m${rand()}@gmail.test`;
      await env.oidc("/_identities", { provider: "google", email, email_verified: true, name: "Method Hint" });
      await env.oidc("/_next", { provider: "google", email });
      await page.goto(env.authorize("briefcase", { method: "google" }));
      await expect(heading(page, /^Welcome to /)).toBeVisible({ timeout: 15_000 });
      await context.close();
    },
  },
  {
    name: "apple (bring your own, form_post): orbit-games signs up a new Carbon",
    run: async env => {
      const { context, page } = await env.open();
      const email = `a${rand()}@privaterelay.appleid.test`;
      await env.oidc("/_identities", { provider: "apple", email, email_verified: true, name: "Ada Apple", given_name: "Ada", family_name: "Apple" });
      await env.oidc("/_next", { provider: "apple", email });
      await page.goto(env.authorize("orbit-games"));
      await page.getByRole("button", { name: "Continue with Apple" }).click();
      await expect(heading(page, "Welcome to Orbit Games")).toBeVisible({ timeout: 15_000 });
      await expect(page.getByText("Verified by Apple").first()).toBeVisible();
      await page.getByRole("button", { name: "Create account" }).click();
      await expect(heading(page, /Share your details with Orbit Games|Securely signed into Orbit Games/)).toBeVisible({ timeout: 10_000 });
      await context.close();
    },
  },
  {
    name: "embed in an allowed origin: buttons, resize messages, top-window sign-in, mountFrame; no origins: a clear note",
    run: async env => {
      const query = new URLSearchParams({ app_id: "briefcase", redirect_uri: `${env.appOrigin}/briefcase/callback`, state: "st-frame", theme: "light" });
      const pages = {
        "/__checks/embed": doc(`<script>window.heights=[];addEventListener("message",function(e){if(e.data&&e.data.type==="silicon-accounts:resize")heights.push(e.data.height)})</script><iframe id="embed" title="Sign in" src="${env.base}/embed/v1/buttons?${query}" style="width:360px;border:0"></iframe>`),
        "/__checks/mount": doc(`<div id="mount"></div><script src="${env.base}/sdk/v1.js"></script><script>window.SiliconAccounts.mountFrame("#mount",{appId:"briefcase",redirectUri:"${env.appOrigin}/briefcase/callback",pkce:"S256"}).then(function(m){window.mounted=m.iframe.src})</script>`),
      };
      await env.patchConfig("spacestation", { allowed_origins: [] });
      const { context, page } = await env.open({ pages });
      try {
        await page.goto(`${env.appOrigin}/__checks/embed`);
        const frame = page.frameLocator("#embed");
        await expect(frame.getByRole("link", { name: "Continue with email" })).toBeVisible();
        await expect.poll(() => page.evaluate(() => (window as unknown as { heights: number[] }).heights.at(-1) ?? 0)).toBeGreaterThan(150);
        await frame.getByRole("link", { name: "Continue with email" }).click();
        await page.waitForURL(url => url.pathname.startsWith("/authorize"), { timeout: 8000 });
        await expect(page.getByRole("textbox", { name: "Email" })).toBeVisible();
        await page.goto(`${env.appOrigin}/__checks/mount`);
        await expect.poll(() => page.evaluate(() => (window as unknown as { mounted?: string }).mounted ?? "")).toContain("/embed/v1/buttons?");
        await expect(page.frameLocator("iframe").getByRole("link", { name: "Continue with email" })).toBeVisible();
        const src = await page.evaluate(() => document.querySelector("iframe")?.src ?? "");
        const state = new URL(src).searchParams.get("state") ?? "";
        const stored = await page.evaluate(key => sessionStorage.getItem(key), `silicon-accounts:auth:${state}`);
        expect(JSON.parse(stored ?? "{}").code_verifier).toBeTruthy();
        await page.goto(`${env.base}/embed/v1/buttons?app_id=spacestation&redirect_uri=${encodeURIComponent(`${env.appOrigin}/spacestation/callback`)}`);
        await expect(page.locator('[data-error-code="no_allowed_origins"]')).toBeVisible();
      } finally {
        await context.close();
      }
    },
  },
  {
    name: "sdk end to end: state + PKCE in sessionStorage, handleCallback, the code exchanged with the verifier",
    run: async env => {
      const pages = {
        "/__checks/sdk": doc(`<div id="sa"></div><script src="${env.base}/sdk/v1.js" data-app-id="briefcase" data-redirect-uri="${env.appOrigin}/briefcase/callback" data-target="#sa" data-pkce="S256" data-scope="openid email" data-method="email"></script>`),
        "/briefcase/callback": doc(`<pre id="out"></pre><script src="${env.base}/sdk/v1.js"></script><script>try{document.getElementById("out").textContent=JSON.stringify(window.SiliconAccounts.handleCallback())}catch(e){document.getElementById("out").textContent="ERR "+e.code+" "+e.message}</script>`),
      };
      const { context, page } = await env.open({ pages });
      try {
        await page.goto(`${env.appOrigin}/__checks/sdk`);
        await page.locator("#sa").getByRole("button", { name: "Continue with email" }).click();
        const email = carbon?.email ?? `sdk+${rand()}@example.test`;
        await page.getByRole("textbox", { name: "Email" }).fill(email);
        const sentAt = Date.now() - 2000;
        await page.getByRole("button", { name: "Send Me a Code", exact: true }).click();
        await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
        await page.keyboard.type(await env.code(email, sentAt));
        const share = page.getByRole("button", { name: "Share and continue" });
        const create = page.getByRole("button", { name: "Create account" });
        const atCallback = () => page.url().startsWith(`${env.appOrigin}/briefcase/callback`);
        for (let i = 0; i < 40 && !atCallback() && !(await share.isVisible()) && !(await create.isVisible()); i++) await page.waitForTimeout(250);
        if (!atCallback() && (await create.isVisible())) await create.click();
        if (!atCallback()) {
          await expect(share.or(page.locator("#out"))).toBeVisible({ timeout: 10_000 });
          if (await share.isVisible()) await share.click();
        }
        await page.waitForURL(url => url.origin === env.appOrigin && url.pathname === "/briefcase/callback", { timeout: 8000 });
        await expect(page.locator("#out")).not.toBeEmpty();
        const out = (await page.locator("#out").textContent()) ?? "";
        expect(out.startsWith("ERR")).toBe(false);
        const result = JSON.parse(out) as { code: string; codeVerifier: string; nonce: string; redirectUri: string };
        const exchanged = await fetch(`${env.backend}/v1/oauth/token`, { method: "POST", headers: { "content-type": "application/x-www-form-urlencoded", authorization: `Basic ${Buffer.from(`briefcase:${env.secret("briefcase")}`).toString("base64")}` }, body: new URLSearchParams({ grant_type: "authorization_code", code: result.code, redirect_uri: result.redirectUri, code_verifier: result.codeVerifier }) });
        const body = (await exchanged.json()) as { access_token?: string; id_token?: string };
        expect(body.access_token).toBeTruthy();
        const claims = JSON.parse(Buffer.from(body.id_token?.split(".")[1] ?? "", "base64url").toString()) as { nonce?: string };
        expect(claims.nonce).toBe(result.nonce);
        await page.reload();
        await expect(page.locator("#out")).toContainText("ERR unknown_state");
      } finally {
        await context.close();
      }
    },
  },
  {
    name: "allow_signup=false: a new email is refused and the flow says why",
    run: async env => {
      const { context, page } = await env.open();
      const email = `nobody+${rand()}@example.test`;
      await page.goto(env.authorize("legacy-crm"));
      await page.getByRole("textbox", { name: "Email" }).fill(email);
      const sentAt = Date.now() - 2000;
      await page.getByRole("button", { name: "Send Me a Code", exact: true }).click();
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type(await env.code(email, sentAt));
      await expect(page.getByText("Sign-up unavailable", { exact: true })).toBeVisible({ timeout: 8000 });
      await expect(page.getByRole("textbox", { name: "Email" })).toBeVisible();
      await context.close();
    },
  },
  {
    name: "send limit: the 11th code in 10 minutes waits with a countdown",
    run: async env => {
      const { context, page } = await env.open();
      const email = `limit+${rand()}@example.test`;
      await page.goto(env.authorize("briefcase"));
      await expect(page.getByRole("textbox", { name: "Email" })).toBeVisible();
      const id = flowIdOf(page);
      const statuses = await page.evaluate(async ({ backend, id, email }) => {
        const out: number[] = [];
        for (let i = 0; i < 10; i++) out.push((await fetch(`${backend}/v1/flows/${id}/email`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ email }), credentials: "include" })).status);
        return out;
      }, { backend: env.backend, id, email });
      expect(statuses.every(code => code === 200)).toBe(true);
      await page.reload();
      await expect(heading(page, "Check your email")).toBeVisible();
      await page.getByRole("button", { name: "Use a Different Email" }).click();
      await page.getByRole("textbox", { name: "Email" }).fill(email);
      await page.getByRole("button", { name: "Send code" }).click();
      await expect(page.getByText(/Too many codes were sent to/).first()).toBeVisible();
      await expect(page.getByRole("button", { name: /Try Again in \d+:\d\d/ })).toBeVisible();
      await context.close();
    },
  },
  {
    name: "lockout: the tenth wrong code pauses entry without a countdown",
    run: async env => {
      const { context, page } = await env.open();
      const email = `lock+${rand()}@example.test`;
      await page.goto(env.authorize("briefcase"));
      await page.getByRole("textbox", { name: "Email" }).fill(email);
      const sentAt = Date.now() - 2000;
      await page.getByRole("button", { name: "Send Me a Code", exact: true }).click();
      const real = await env.code(email, sentAt);
      const wrong = real === "123456" ? "654321" : "123456";
      const id = flowIdOf(page);
      await page.evaluate(async ({ backend, id, wrong }) => {
        for (let i = 0; i < 9; i++) await fetch(`${backend}/v1/flows/${id}/verify`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ code: wrong }), credentials: "include" });
      }, { backend: env.backend, id, wrong });
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type(wrong);
      await expect(page.getByText(/Incorrect code\. Please check/).first()).toBeVisible();
      await expect(page.getByRole("textbox", { name: /digit 1 of 6/ })).toBeDisabled();
      await expect(page.getByText(/\d{4}-\d{2}-\d{2}T/)).toHaveCount(0);
      await context.close();
    },
  },
  {
    name: "an imported Carbon finishes setting up: prefill from the import, own id kept",
    run: async env => {
      const auth = `Basic ${Buffer.from(`legacy-crm:${env.secret("legacy-crm")}`).toString("base64")}`;
      const email = `imported+${rand()}@example.test`;
      const handle = `imp-${rand()}`;
      const created = await fetch(`${env.backend}/v1/apps/legacy-crm/imports`, { method: "POST", headers: { "content-type": "application/json", authorization: auth }, body: JSON.stringify({ rows: [{ email, display_name: "Ivy Imported", username: handle, timezone: "Europe/London", dob: "1990-04-05", external_id: `crm-${rand()}` }], options: { default_country: "US" } }) });
      const job = (await created.json()) as { job?: { id: string }; id?: string };
      const jobId = job.job?.id ?? job.id;
      expect(jobId).toBeTruthy();
      for (let i = 0; i < 40; i++) {
        const state = (await (await fetch(`${env.backend}/v1/apps/legacy-crm/imports/${jobId}`, { headers: { authorization: auth } })).json()) as { job?: { status: string }; status?: string };
        const status = state.job?.status ?? state.status;
        if (status === "completed" || status === "failed") break;
        await new Promise(done => setTimeout(done, 250));
      }
      const { context, page } = await env.open();
      await page.goto(env.authorize("legacy-crm"));
      await page.getByRole("textbox", { name: "Email" }).fill(email);
      const sentAt = Date.now() - 2000;
      await page.getByRole("button", { name: "Send Me a Code", exact: true }).click();
      await page.getByRole("textbox", { name: /digit 1 of 6/ }).click();
      await page.keyboard.type(await env.code(email, sentAt));
      await expect(heading(page, "Finish setting up your account")).toBeVisible({ timeout: 8000 });
      await expect(page.getByRole("textbox", { name: "Your name" })).toHaveValue("Ivy Imported");
      await expect(page.getByRole("textbox", { name: "Your CarbonID" })).toHaveValue(handle);
      await page.getByRole("button", { name: "Finish setup" }).click();
      await expect(heading(page, "Share your details with Legacy CRM")).toBeVisible({ timeout: 8000 });
      await page.getByRole("button", { name: "Share and continue" }).click();
      await page.waitForURL(url => url.origin === env.appOrigin, { timeout: 8000 });
      const me = (await (await context.request.get(`${env.backend}/v1/me`)).json()) as { id: string; status: string };
      expect(me).toMatchObject({ id: `c:${handle}`, status: "active" });
      await context.close();
    },
  },
];

/* ------------------------------------------------------------------------------------------------------------------ */
/* Runner                                                                                                             */
/* ------------------------------------------------------------------------------------------------------------------ */

/**
 * The browser. Chromium's local network access checks block a page that Playwright serves (an app's page here) from
 * loading the local site under test; real apps are public pages talking to a public site, so the checks turn them off.
 */
function launch(engine: "chromium" | "webkit"): Promise<Browser> {
  return engine === "webkit" ? webkit.launch() : chromium.launch({ channel: process.env.CHROME_CHANNEL, args: ["--disable-features=LocalNetworkAccessChecks"] });
}

/** With CHECKS_SHOTS=<dir>, a failed check leaves a screenshot of every page it had open there. */
async function shootFailure(name: string, pages: Page[]): Promise<void> {
  const dir = process.env.CHECKS_SHOTS;
  if (!dir) return;
  const slug = name.replace(/[^a-z0-9]+/gi, "-").slice(0, 60);
  await Promise.all(pages.map((page, index) => page.screenshot({ path: join(dir, `${slug}-${index}.png`), fullPage: true }).catch(() => undefined)));
}

/**
 * Console errors that are not failures: requests a check makes fail on purpose (and a signed-out GET /v1/session),
 * and next dev's hot-reload socket inside frames of other origins.
 */
const expectedConsole = (text: string) => text.startsWith("Failed to load resource") || /WebSocket connection to '[^']*\/_next\/(webpack-)?hmr/.test(text);

async function runMockChecks(selected: MockCheck[], base: string, engine: "chromium" | "webkit"): Promise<number> {
  const appOrigin = APP_ORIGIN;
  const browser = await launch(engine);
  let failures = 0;
  // A wait a check started but never awaited (a file chooser that never opened, say) rejects after the check is over:
  // it fails the check that started it instead of ending the run.
  let stray: string[] = [];
  const onStray = (reason: unknown) => stray.push(`unawaited: ${reason instanceof Error ? reason.message.split("\n")[0] : String(reason)}`);
  process.on("unhandledRejection", onStray);
  try {
    for (const check of selected) {
      stray = [];
      const context = await browser.newContext({
        viewport: { width: check.width ?? 1280, height: 900 },
        colorScheme: check.dark ? "dark" : "light",
        locale: "en-US",
        timezoneId: check.timezone ?? "Asia/Kolkata",
        reducedMotion: "reduce",
      });
      // A missing control fails its check in 15 s rather than Playwright's 30; pages keep 30 s to load (next dev may be
      // compiling).
      context.setDefaultTimeout(15_000);
      context.setDefaultNavigationTimeout(30_000);
      if ((check.as ?? "signed-out") === "carbon") await context.addCookies([{ name: "sa_signed_in", value: "1", url: base }]);
      const pages = new Map<string, string>();
      await context.route(`${appOrigin}/**`, route => {
        const path = new URL(route.request().url()).pathname;
        return route.fulfill({ status: 200, contentType: "text/html; charset=utf-8", body: pages.get(path) ?? doc(`<p id="callback">${route.request().url().replace(/</g, "&lt;")}</p>`) });
      });
      await serveSdk(context, base);
      await allowFraming(context, appOrigin);
      const page = await context.newPage();
      const problems: string[] = [];
      const requests: MockRequest[] = [];
      page.on("console", message => {
        const text = message.text();
        if (message.type() === "error" && !expectedConsole(text) && !check.allowConsole?.some(pattern => pattern.test(text))) problems.push(`console: ${text}`);
      });
      page.on("pageerror", failure => problems.push(`page error: ${failure.message} (at ${page.url()})`));
      const extra = typeof check.routes === "function" ? check.routes() : check.routes ?? [];
      await mockApi(page, { as: check.as ?? "signed-out", routes: [...flowRoutes, ...deviceRoutes, ...extra], onRequest: request => requests.push(request) });
      const started = Date.now();
      try {
        if (check.path) await page.goto(base + check.path, { waitUntil: "networkidle" });
        await check.run({ page, context, base, appOrigin, requests, host: (path, html) => (pages.set(path, html), `${appOrigin}${path}`) });
      } catch (failure) {
        problems.push(`failed: ${failure instanceof Error ? failure.message.split("\n").slice(0, 8).join(" | ") : String(failure)}`);
      }
      if (problems.length) await shootFailure(check.name, [page]);
      await context.close();
      // Let waits the closed context rejected report before the next check starts.
      await new Promise(done => setTimeout(done, 0));
      problems.push(...stray);
      if (problems.length) {
        failures++;
        console.log(`✗ ${check.name}\n${problems.map(problem => `    ${problem}`).join("\n")}`);
      } else console.log(`✓ ${check.name} (${Date.now() - started} ms)`);
    }
  } finally {
    process.off("unhandledRejection", onStray);
    await browser.close();
  }
  return failures;
}

async function runLiveChecks(selected: LiveCheck[], base: string, engine: "chromium" | "webkit"): Promise<number> {
  const appOrigin = APP_ORIGIN;
  const oidcUrl = process.env.LIVE_OIDC_URL ?? "http://127.0.0.1:8591";
  const fakeApps = JSON.parse(readFileSync(resolve(webRoot, "../testkit/fake-apps.json"), "utf8")) as { apps: Array<{ app_id: string; secret: string }> };
  const secret = (appId: string) => {
    const app = fakeApps.apps.find(entry => entry.app_id === appId);
    if (!app) throw new Error(`${appId} is not in testkit/fake-apps.json`);
    return app.secret;
  };
  const browser = await launch(engine);
  const problems: string[] = [];
  /** Errors of pages other areas own (the account site a sign-in returns to): reported, but not this suite's failures. */
  const notes: string[] = [];
  const siteOrigin = new URL(base).origin;
  // As every client learns it: the discovery document at the issuer names the backend.
  const discovery = (await (await fetch(`${base}/.well-known/openid-configuration`)).json()) as { token_endpoint: string };
  const backend = new URL(discovery.token_endpoint).origin;
  const ours = (url: string) => {
    try {
      const parsed = new URL(url);
      return parsed.origin !== siteOrigin || /^\/(authorize|sign-in|device|embed|sdk)(\/|$)/.test(parsed.pathname);
    } catch {
      return true;
    }
  };
  const report = (page: Page, text: string) => (ours(page.url()) ? problems : notes).push(`${text} (at ${page.url()})`);
  const contexts = new Set<BrowserContext>();
  const env: LiveEnv = {
    base,
    backend,
    appOrigin,
    browser,
    open: async (options = {}) => {
      const context = await browser.newContext({ viewport: { width: options.width ?? 1280, height: 900 }, locale: "en-US", timezoneId: options.timezone ?? "Asia/Kolkata" });
      contexts.add(context);
      context.on("close", () => contexts.delete(context));
      // A network of its own (honoured with ACCOUNTS_TRUST_FORWARDED_FOR=true), only on what the site's pages ask the API.
      const network = `10.${Math.floor(Math.random() * 250) + 1}.${Math.floor(Math.random() * 250) + 1}.${Math.floor(Math.random() * 250) + 1}`;
      await context.route(url => url.origin === backend, route => {
        const fromApp = !route.request().isNavigationRequest() && new URL(route.request().frame().url()).origin !== siteOrigin;
        return route.continue(fromApp ? {} : { headers: { ...route.request().headers(), "x-forwarded-for": network } });
      });
      // The fake apps' own pages are answered here: what matters is the address the browser was sent to.
      const pages = options.pages ?? {};
      await context.route(`${appOrigin}/**`, route => {
        const path = new URL(route.request().url()).pathname;
        return route.fulfill({ status: 200, contentType: "text/html; charset=utf-8", body: pages[path] ?? doc(`<p id="callback">${route.request().url().replace(/</g, "&lt;")}</p>`) });
      });
      const page = await context.newPage();
      page.on("console", message => {
        if (message.type() === "error" && !expectedConsole(message.text())) report(page, `console: ${message.text()}`);
      });
      page.on("pageerror", failure => report(page, `page error: ${failure.message}`));
      return { context, page };
    },
    code: async (to, after) => {
      for (let attempt = 0; attempt < 60; attempt++) {
        const response = await fetch(`${backend}/v1/dev/outbox?to=${encodeURIComponent(to)}&limit=5`);
        if (!response.ok) throw new Error(`GET /v1/dev/outbox answered ${response.status}: start the API with ACCOUNTS_EXPOSE_DEV_OUTBOX=true.`);
        const body = (await response.json()) as { items: Array<{ code: string | null; created_at: string }> };
        const fresh = body.items.find(item => item.code && Date.parse(item.created_at) > after);
        if (fresh?.code) return fresh.code;
        await new Promise(done => setTimeout(done, 250));
      }
      throw new Error(`no code reached the dev outbox for ${to}`);
    },
    oidc: async (path, body) => {
      const response = await fetch(`${oidcUrl}${path}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
      if (!response.ok) throw new Error(`mock-oidc ${path} answered ${response.status}: ${await response.text()}`);
    },
    patchConfig: async (appId, patch) => {
      const response = await fetch(`${backend}/v1/apps/${appId}/signin-config`, { method: "PATCH", headers: { "content-type": "application/json", authorization: `Basic ${Buffer.from(`${appId}:${secret(appId)}`).toString("base64")}` }, body: JSON.stringify(patch) });
      if (!response.ok) throw new Error(`PATCH ${appId} sign-in setup answered ${response.status}: ${await response.text()}`);
    },
    secret,
    authorize: (appId, extra = {}) => `${base}/authorize?${new URLSearchParams({ app_id: appId, redirect_uri: `${appOrigin}/${appId}/callback`, state: `st-${rand()}`, ...extra })}`,
    sql: process.env.LIVE_PSQL ? statement => void execSync(`${process.env.LIVE_PSQL} -q -c ${JSON.stringify(statement)}`, { stdio: "pipe" }) : null,
  };
  let failures = 0;
  try {
    for (const check of selected) {
      const started = Date.now();
      problems.length = 0;
      notes.length = 0;
      try {
        await check.run(env);
      } catch (failure) {
        problems.push(`failed: ${failure instanceof Error ? failure.message.split("\n").slice(0, 8).join(" | ") : String(failure)}`);
      }
      if (problems.length) await shootFailure(check.name, [...contexts].flatMap(context => context.pages()));
      if (problems.length) {
        failures++;
        console.log(`✗ ${check.name}\n${problems.map(problem => `    ${problem}`).join("\n")}`);
      } else console.log(`✓ ${check.name} (${Date.now() - started} ms)`);
      for (const note of notes) console.log(`    note, outside the sign-in pages: ${note}`);
    }
  } finally {
    for (const context of contexts) await context.close().catch(() => undefined);
    await browser.close();
  }
  return failures;
}

async function main(argv: string[]): Promise<void> {
  const value = (flag: string) => (argv.includes(flag) ? argv[argv.indexOf(flag) + 1] : undefined);
  const engine = value("--engine") === "webkit" ? "webkit" : "chromium";
  const only = (value("--only") ?? "").split(",").map(item => item.trim()).filter(Boolean);
  const live = value("--live")?.replace(/\/$/, "");
  const base = (value("--base") ?? live ?? `http://localhost:${process.env.PORT ?? 8590}`).replace(/\/$/, "");
  const pick = <T extends { name: string }>(list: T[]) => list.filter(check => !only.length || only.some(name => check.name.includes(name)));
  let failures: number;
  let count: number;
  if (live) {
    const selected = pick(liveChecks);
    count = selected.length;
    console.log(`Live checks against ${live} (${engine})`);
    failures = await runLiveChecks(selected, live, engine);
  } else {
    const selected = pick([...hostedChecks, ...deviceChecks, ...embedChecks]);
    count = selected.length;
    console.log(`Checks with the mock API against ${base} (${engine})`);
    failures = await runMockChecks(selected, base, engine);
  }
  if (!count) throw new Error(`No check matches --only ${only.join(",")}.`);
  if (failures) {
    console.error(`\n${failures} of ${count} check(s) failed.`);
    process.exitCode = 1;
  } else console.log(`\nAll ${count} checks passed.`);
}

// Run directly (not when imported).
const invoked = process.argv[1] ? pathToFileURL(resolve(process.argv[1])).href : "";
if (invoked === import.meta.url) {
  main(process.argv.slice(2)).catch(failure => {
    console.error(`checks: ${failure instanceof Error ? failure.message : String(failure)}`);
    process.exitCode = 1;
  });
}

