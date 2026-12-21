import Image from "next/image";
import type { CSSProperties } from "react";
import styles from "./portal-hero.module.css";

export function PortalHero() {
  return (
    <div data-portal="" className={styles.track}>
      <div className={styles.stage}>
        <svg className={styles.portal} width="100%" height="100%" aria-hidden="true">
          {Array.from({ length: 8 }, (_, i) => (
            <path key={i} style={{ "--i": i } as CSSProperties} />
          ))}
        </svg>
        <section className={styles.hero}>
          <div className={styles.content}>
            <div className={styles.copy}>
              <h1><span>Extensible auth infra for</span>{" "}<span><span>human-agent</span> collaboration</span></h1>
              <p>Start selling to individuals, enterprises and their agents with Silicon’s open and extensible identity layer.</p>
            </div>
            <div className={styles.duet} data-duet="">
              <picture>
                <source
                  sizes="(height < 23rem) 75svh, (height < 36rem) min(107.5vw, 95svh), min(115vw, 120svh)"
                  srcSet="/reading/duet-small.webp 1200w, /reading/duet.webp 2400w, /reading/duet-large.webp 4800w"
                />
                <Image
                  src="/reading/duet.webp" width={2400} height={960} loading="eager" fetchPriority="low"
                  alt="Two hummingbirds, one drawn in coral dots and the other in blue squares, share a fuchsia."
                />
              </picture>
              <div data-bloom="" className={styles.bloom} aria-hidden="true"><div /></div>
              <canvas data-ink="" width={1200} height={480} aria-hidden="true" />
              <canvas data-letters="" width={1200} height={480} aria-hidden="true" />
            </div>
          </div>
        </section>
      </div>
    </div>
  );
}
