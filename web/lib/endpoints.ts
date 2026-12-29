/**
 * Every teamofsilicons.com address this site calls or links to. Nothing else in the site spells one out (sample data,
 * tests and written docs aside). Imports nothing, so server code, client code and the SDK can all use it.
 *
 * Every Silicon app has a page address and a backend address:
 *
 *   pages      https://accounts.teamofsilicons.com           the site, for people
 *   backend    https://backend.accounts.teamofsilicons.com   the API, for software
 *
 * ADDRESSES are production's. The functions below give the ones this running site uses: a setting when there is one,
 * read when a request comes in (never while building), else production's. Settings exist only on the server, so call
 * the functions there; client code gets the other sites' addresses from GET /v1/meta and falls back to ADDRESSES.
 */

/** This site in production. On its own for the SDK, which carries nothing it does not use. */
export const ACCOUNTS = "https://accounts.teamofsilicons.com";

export const ADDRESSES = {
  /** This site: canonical links, Open Graph, the agent files and "Powered by Silicon Accounts". */
  accounts: ACCOUNTS,
  /** The API of Silicon Accounts. Pages call it themselves, with the browser's cookies (lib/api/http.ts). */
  accountsBackend: "https://backend.accounts.teamofsilicons.com",
  teamOfSilicons: "https://teamofsilicons.com",
  products: "https://teamofsilicons.com/products",
  developers: "https://developers.teamofsilicons.com",
  organizations: "https://organizations.teamofsilicons.com",
  apps: "https://apps.teamofsilicons.com",
  starter: "https://starter.teamofsilicons.com",
} as const;

/** An address without its scheme, for showing: developers.teamofsilicons.com. */
export const hostOf = (address: string): string => new URL(address).host;

/** Where the API listens on a development machine (scripts/dev.sh). On localhost, like the pages: to a browser 127.0.0.1 is
 *  another site, and it would keep the session cookie from the pages' calls. */
const LOCAL_BACKEND = "http://localhost:8589";

/** A clean http(s) address without a trailing slash, or null. */
export function cleanUrl(value: unknown): string | null {
  if (typeof value !== "string" || !value.trim()) return null;
  try {
    const url = new URL(value.trim());
    return url.protocol === "https:" || url.protocol === "http:" ? url.href.replace(/\/+$/, "") : null;
  } catch {
    return null;
  }
}

/**
 * The API's address (SILICON_ACCOUNTS_BACKEND_URL). A setting that is not an address stops the request instead of
 * quietly sending it to production.
 */
export function accountsBackendUrl(): string {
  const setting = process.env.SILICON_ACCOUNTS_BACKEND_URL?.trim();
  if (!setting) return process.env.NODE_ENV === "production" ? ADDRESSES.accountsBackend : LOCAL_BACKEND;
  const url = cleanUrl(setting);
  if (!url) throw new Error(`SILICON_ACCOUNTS_BACKEND_URL must be a full http(s) address, such as ${ADDRESSES.accountsBackend}; it is "${setting}".`);
  return url;
}

/** This site's own address (SILICON_ACCOUNTS_URL), or null when the request's own address should be used. */
export const accountsUrl = (): string | null => cleanUrl(process.env.SILICON_ACCOUNTS_URL);

/** The other sites, when GET /v1/meta cannot name them. */
export const developersUrl = (): string => cleanUrl(process.env.SILICON_DEVELOPERS_URL) ?? ADDRESSES.developers;
export const organizationsUrl = (): string => cleanUrl(process.env.SILICON_ORGANIZATIONS_URL) ?? ADDRESSES.organizations;

/** The API of Silicon Interfaces, whose uploaded logos a local stack shows (SILICON_INTERFACES_BACKEND_URL), or null. */
export const interfacesBackendUrl = (): string | null => cleanUrl(process.env.SILICON_INTERFACES_BACKEND_URL);
