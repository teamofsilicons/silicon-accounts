import Image from "next/image";
import { useId, type CSSProperties } from "react";
import { squirclePath } from "@/lib/squircle/core";
import styles from "./portal-hero.module.css";

// Stroke one smoothed contour outwards so every band stays the same width through a bend.
const bands = 8;
const inset = 180;
const opening = squirclePath({ x: inset, y: inset, width: 1000 - 2 * inset, height: 1000 - 2 * inset, radius: 90, smoothing: 1 });

export function PortalHero() {
  const frame = useId();
  return (
    <div data-portal="" className={styles.track}>
      <div className={styles.stage} style={{ "--opening": .5 - inset / 1000 } as CSSProperties}>
        <svg className={styles.portal} width="1000" height="1000" viewBox="0 0 1000 1000" aria-hidden="true">
          <defs>
            <path id={frame} d={opening} />
            <clipPath id={`${frame}-rim`}>
              <path clipRule="evenodd" d={`M0 0H1000V1000H0Z${opening}`} />
            </clipPath>
          </defs>
          <g clipPath={`url(#${frame}-rim)`} fill="none">
            {Array.from({ length: bands }, (_, i) => (
              <use key={i} href={`#${frame}`} strokeWidth={2 * inset * (1 - i / bands)} style={{ "--i": i } as CSSProperties} />
            ))}
          </g>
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
