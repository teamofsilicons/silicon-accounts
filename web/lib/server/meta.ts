/**
 * What the server side of the site needs from the API's GET /v1/meta: where the developer site is (`developer_url`),
 * and the Organizations origin a local invitation may post to (`organizations_url`).
 * Shared by proxy.ts (the /developer and /docs redirects, the invitation pages' CSP) and the server-rendered public
 * pages, each cached for a minute (a fallback only for five seconds, so the real answer is picked up soon).
 */
import { accountsBackendUrl, cleanUrl, developersUrl, organizationsUrl } from "@/lib/endpoints";

const META_TTL_MS = 60_000;
const FALLBACK_TTL_MS = 5_000;
let developerCache: { url: string; until: number } | null = null;
let organizationsCache: { origin: string; until: number } | null = null;

/** GET /v1/meta, or null when the API cannot say. */
async function readMeta(): Promise<{ developer_url?: unknown; organizations_url?: unknown } | null> {
  try {
    const response = await fetch(`${accountsBackendUrl()}/v1/meta`, { headers: { Accept: "application/json" }, cache: "no-store", signal: AbortSignal.timeout(2500) });
    return response.ok ? ((await response.json()) as { developer_url?: unknown; organizations_url?: unknown }) : null;
  } catch {
    return null;
  }
}

/** The developer site: GET /v1/meta `developer_url`, else SILICON_DEVELOPERS_URL, else production. */
export async function developerUrl(): Promise<string> {
  if (developerCache && developerCache.until > Date.now()) return developerCache.url;
  const url = cleanUrl((await readMeta())?.developer_url);
  const resolved = url ?? developersUrl();
  developerCache = { url: resolved, until: Date.now() + (url ? META_TTL_MS : FALLBACK_TTL_MS) };
  return resolved;
}

/** Tests only: forget the cached answers. */
export function resetMetaCache(): void {
  developerCache = null;
  organizationsCache = null;
}

/** Only the explicitly configured Organizations origin may receive a local invitation POST. */
export async function organizationsFormOrigin(): Promise<string> {
  if (organizationsCache && organizationsCache.until > Date.now()) return organizationsCache.origin;
  const meta = await readMeta();
  let origin = "";
  // Production's is https, which the policy allows already: only a loopback http origin is ever added.
  const configured = cleanUrl(meta?.organizations_url ?? organizationsUrl());
  if (configured) {
    const url = new URL(configured);
    if (url.protocol === "http:" && ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname) && !url.username && !url.password) origin = ` ${url.origin}`;
  }
  organizationsCache = { origin, until: Date.now() + (meta ? META_TTL_MS : FALLBACK_TTL_MS) };
  return origin;
}
