import { Fragment } from "react";
import { SkipLink } from "@/components/foundation/layout/layout";
import { SquircleRuntime } from "@/components/foundation/squircle/squircle";
import { LINKS } from "@/lib/site";
import { PortalHero } from "./portal-hero";
import { Cursors, Globe, IdentityCard, SourceLink } from "./reading-art";
import { ReadingNav } from "./reading-nav";
import { ReadingProgress } from "./reading-progress";
import styles from "./reading.module.css";

const CLOUDFLARE_POST = "https://x.com/eastdakota/status/2062212701414187452";

/** Separate words for color only. Real spaces preserve selection, wrapping and copy/paste. */
function Words({ children }: { children: string }) {
  return children.split(" ").map((word, index) => (
    <Fragment key={index}>{index > 0 && " "}<span data-word="">{word}</span></Fragment>
  ));
}

export function ReadingPage({ developerUrl }: { developerUrl: string }) {
  return (
    <div className={styles.page}>
      <SquircleRuntime />
      <SkipLink href="#main" />
      <ReadingNav developerUrl={developerUrl} current="home" />
      <ReadingProgress>
        <div className={styles.story}>
          <p>
            As we transform the{" "}
            <span className={styles.pair}>world<Globe /></span>{" "}
            where <span className={styles.blue}>agents</span> live on the internet as much as{" "}
            <span className={styles.pair}>
              humans
              <SourceLink mark="cloudflare" href={CLOUDFLARE_POST} label="Cloudflare · Read Matthew Prince’s post on X" />,
            </span>{" "}
            <span className={styles.pair}><Words>we need</Words></span>{" "}
            <Words>better ways to collaborate with this new species of Silicons. While our spheres of capability remain distinct, human-agent</Words>{" "}
            <span data-word="" className={styles.pair}>collaboration<Cursors /></span>{" "}
            <Words>is fundamental for both carbons and silicons to move on the</Words>{" "}
            <span className={styles.pair}><Words>path of progress.</Words></span>
          </p>
          <p>
            <span data-word="" className={styles.blue}>Silicon Accounts</span>{" "}
            <Words>is the bedrock of the Silicon</Words>{" "}
            <span data-word="" className={styles.pair}>
              Ecosystem<SourceLink mark="tos" href={LINKS.teamOfSilicons} label="Visit Team of Silicons" />,
            </span>{" "}
            <Words>which allows Carbons to give a unique</Words>{" "}
            <span data-word="" className={styles.pair}>identity<IdentityCard /></span>{" "}
            <Words>to their Agents and invites technologists and designers to make Silicons native users of their applications; and discover interactions that honor each kind’s strengths.</Words>
          </p>
        </div>
        <PortalHero />
      </ReadingProgress>
    </div>
  );
}
