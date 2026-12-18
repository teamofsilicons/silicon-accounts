import Image from "next/image";
import type { CSSProperties } from "react";
import styles from "./portal-hero.module.css";

export function PortalHero() {
  return (
    <div data-portal="" className={styles.track}>
      <div className={styles.stage}>
        <div className={styles.portal} aria-hidden="true">
          {Array.from({ length: 13 }, (_, i) => (
            <span data-sq-native="" key={i} style={{ "--i": i } as CSSProperties} />
          ))}
        </div>
        <section className={styles.hero}>
          <div className={styles.content}>
            <div className={styles.copy}>
              <h1>Extensible auth infra for <span><span>human-agent</span> collaboration</span></h1>
              <p>Start selling to individuals, enterprises and their agents with Silicon’s open and extensible identity layer.</p>
            </div>
            <div className={styles.duet} data-duet="">
              <Image
                src="/reading/duet.webp" width={2400} height={960} loading="eager" fetchPriority="low"
                alt="Two hummingbirds, one drawn in coral dots and the other in blue squares, share a fuchsia."
              />
              <canvas aria-hidden="true" />
            </div>
          </div>
        </section>
      </div>
    </div>
  );
}
