"use client";

/**
 * "/" for a browser that says it is signed in: Home (the column the page draws, redesign/decisions.md 2026-10-30).
 * Everybody else gets the landing page there (proxy.ts). When the session has ended, the account shell sends the
 * visitor to sign in, as on every account page.
 */
import { Page as Column } from "@/components/foundation/layout/layout";
import { HomeCards } from "./home-cards";
import { HomeIdentity } from "./home-identity";
import { HomeNeeds } from "./home-needs";
import { HomeSilicons } from "./home-sections";

export function Home() {
  return (
    <Column>
      <HomeIdentity />
      <HomeNeeds />
      <HomeCards />
      <HomeSilicons />
    </Column>
  );
}
