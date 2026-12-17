import type { Viewport } from "next";
import { SkipLink } from "@/components/foundation/layout/layout";
import { SquircleRuntime } from "@/components/foundation/squircle/squircle";
import { ReadingNav } from "@/components/landing/reading-nav";
import styles from "@/components/landing/reading.module.css";
import { paths } from "@/lib/navigation";
import { pageMetadata } from "@/lib/seo";
import { developerUrl } from "@/lib/server/meta";
import { SITE_NAME } from "@/lib/site";

export const viewport: Viewport = { themeColor: "white" };
export const metadata = pageMetadata({
  title: "Pricing",
  description: `${SITE_NAME} is free to use.`,
  path: paths.pricing,
});

export default async function PricingPage() {
  return (
    <div className={`${styles.page} ${styles.pricing}`}>
      <SquircleRuntime />
      <SkipLink href="#main" />
      <ReadingNav developerUrl={await developerUrl()} current="pricing" />
      <main id="main" className={styles.story} tabIndex={-1}>
        <h1>{SITE_NAME} is <span className={`${styles.blue} ${styles.pair}`}>free to use.</span></h1>
      </main>
    </div>
  );
}
