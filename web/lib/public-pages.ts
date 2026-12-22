import { topicPath } from "./audiences";

/** Old power-user URLs kept for existing bookmarks. Current pages live in lib/audiences.ts. */
export const POWERUSER_PATH = "/poweruser";

/** Ten power-user how-to guides, one per capability area on /poweruser. */
export const GUIDE_SLUGS = [
  "add-sign-in-to-your-app",
  "connect-any-oidc-library",
  "connect-silicons-to-aws-and-cloud",
  "run-silicons-in-ci-without-secrets",
  "let-silicons-sign-in-to-your-app",
  "brand-your-sign-in-pages",
  "verify-apps-and-users-with-proofs",
  "import-users-and-listen-to-webhooks",
  "enforce-company-app-policies",
  "hand-over-and-govern-silicons",
] as const;

export type GuideSlug = (typeof GUIDE_SLUGS)[number];

export function guidePath(slug: GuideSlug): string {
  return `${POWERUSER_PATH}/${slug}`;
}

/** Bookmarks from the original guide collection. Integration tutorials live in the portal. */
export const GUIDE_DESTINATIONS: Record<GuideSlug, string> = {
  "add-sign-in-to-your-app": "/start/add-sign-in",
  "connect-any-oidc-library": "/start/oidc",
  "connect-silicons-to-aws-and-cloud": "/start/ci-and-cloud",
  "run-silicons-in-ci-without-secrets": "/start/ci-and-cloud",
  "let-silicons-sign-in-to-your-app": "/start/silicon-sign-in-to-apps",
  "brand-your-sign-in-pages": "/start/branding",
  "verify-apps-and-users-with-proofs": "/start/verify-a-proof",
  "import-users-and-listen-to-webhooks": "/start/import-users",
  "enforce-company-app-policies": topicPath("app-policy"),
  "hand-over-and-govern-silicons": topicPath("handover"),
};

export function legacyDestination(slug: GuideSlug, portal: string) {
  const target = GUIDE_DESTINATIONS[slug];
  return target.startsWith("/guides/") ? target : `${portal}/docs/accounts${target}`;
}
