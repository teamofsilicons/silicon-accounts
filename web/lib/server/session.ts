/**
 * Whether this browser says it is signed in: the backend's `sa_signed_in` cookie, which it sets and clears together with
 * the session on its own address (crates/core/src/http/cookies.rs). The session cookie itself never comes to this site.
 * The hint holds no secret and proves nothing: it only decides what to render first (the landing page or the account
 * pages' loading state). It may be wrong either way, and only the API can tell: GET /v1/session from the browser.
 */
const SIGNED_IN_COOKIE = "sa_signed_in";

export const seemsSignedIn = (cookies: { get(name: string): { value: string } | undefined }): boolean => cookies.get(SIGNED_IN_COOKIE)?.value === "1";

/**
 * Cookies the backend set on this site's address while the site still passed its answers on (until 2027-01). Nothing
 * here reads them; proxy.ts clears them, so an old session's secret does not keep coming to a site that has no use for it.
 */
export const isOldBackendCookie = (name: string): boolean => /^__Host-sa_(session|flow|signup|profile_[a-zA-Z0-9_-]+)$/.test(name);
