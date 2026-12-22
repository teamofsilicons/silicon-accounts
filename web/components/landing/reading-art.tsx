import { ArrowUpRight } from "lucide-react";
import Image from "next/image";
import type { CSSProperties } from "react";
import styles from "./reading.module.css";

function Spark({ x, y, size, color }: { x: number; y: number; size: number; color: string }) {
  return <path transform={`translate(${x} ${y}) scale(${size / 10})`} fill={color} d="M0-10C1-3 3-1 10 0C3 1 1 3 0 10C-1 3-3 1-10 0C-3-1-1-3 0-10Z" />;
}

/** Each meridian is the front half of a great circle, projected along the globe's tilted axis. */
export function Globe() {
  return (
    <span className={`${styles.art} ${styles.globe}`} data-reaction="orbit" aria-hidden="true">
      <svg data-picture="" viewBox="0 0 64 64" fill="none">
        <defs>
          <radialGradient id="globe-ocean" cx="30%" cy="18%" r="85%">
            <stop stopColor="#70ddff" />
            <stop offset=".44" stopColor="#368bff" />
            <stop offset=".8" stopColor="#1e55ed" />
            <stop offset="1" stopColor="#1737ce" />
          </radialGradient>
          <linearGradient id="globe-wire" x1="22" y1="3" x2="44" y2="63" gradientUnits="userSpaceOnUse">
            <stop stopColor="white" />
            <stop offset=".5" stopColor="#ceefff" />
            <stop offset="1" stopColor="#89baff" />
          </linearGradient>
          <radialGradient id="globe-rim" cx=".5" cy=".5" r=".5">
            <stop offset=".78" stopColor="white" stopOpacity="0" />
            <stop offset=".96" stopColor="#91caff" stopOpacity=".36" />
            <stop offset="1" stopColor="white" stopOpacity="0" />
          </radialGradient>
          <linearGradient id="globe-shine" x1="22" y1="1" x2="30" y2="26" gradientUnits="userSpaceOnUse">
            <stop stopColor="white" stopOpacity=".85" />
            <stop offset="1" stopColor="white" stopOpacity="0" />
          </linearGradient>
        </defs>
        <circle cx="32" cy="32" r="31" fill="url(#globe-ocean)" />
        <g stroke="url(#globe-wire)" transform="rotate(23 32 32)">
          <path d="M5.8 16.3Q32 29 58.2 16.3M1.7 31.8Q32 41.4 62.3 31.8M6.1 48Q32 55.8 57.9 48M13 8.3q19 9.5 38 0" strokeWidth="1.7" />
          {/* A fraction of a degree keeps the central stroke visible at rest (scaleX(0) hides it). */}
          {[-60, -30, .1, 30, 60].map(longitude => (
            <path
              key={longitude}
              className={styles.meridian}
              style={{ "--longitude": `${longitude}deg` } as CSSProperties}
              d="M32 1.6a30.4 30.4 0 0 1 0 60.8"
              vectorEffect="non-scaling-stroke"
            />
          ))}
        </g>
        <circle cx="32" cy="32" r="31" fill="url(#globe-rim)" />
        <ellipse cx="29" cy="17" rx="22" ry="13" fill="url(#globe-shine)" transform="rotate(-14 29 17)" />
      </svg>
      <svg className={styles.effect} viewBox="0 0 100 100">
        <linearGradient id="orbit-gold" x2=".5" y2="1">
          <stop stopColor="#ffeb8b" /><stop offset="1" stopColor="#ff9e13" />
        </linearGradient>
        <path data-trail="" stroke="#ffc34b" strokeWidth="2" strokeLinecap="round" fill="none" />
        <g data-comet="">
          <Spark x={0} y={0} size={9} color="url(#orbit-gold)" />
          <Spark x={6} y={-10} size={3} color="#ffbe36" />
          <Spark x={-5} y={7} size={2} color="#fff1a4" />
        </g>
      </svg>
    </span>
  );
}

export function Cursors() {
  return (
    <span className={`${styles.art} ${styles.cursors}`} data-reaction="high-five" aria-hidden="true">
      <svg data-picture="" viewBox="0 0 88 60" fill="none">
        <defs>
          <linearGradient id="cursor-blue" x2=".2" y2="1">
            <stop stopColor="#6ebcff" /><stop offset="1" stopColor="#2841ed" />
          </linearGradient>
          <linearGradient id="cursor-orange" x2=".65" y2="1">
            <stop stopColor="#ffb052" /><stop offset="1" stopColor="#ff562f" />
          </linearGradient>
        </defs>
        <g stroke="white" strokeLinejoin="round" strokeWidth="3.5">
          <path className={styles.orange} d="M42 6 5 23Q1 25 6 27L19 31 10 42 17 48 28 37 33 49Q35 53 36 48L45 9Q46 5 42 6Z" fill="url(#cursor-orange)" />
          <path className={styles.blueCursor} d="M46 16 83 29Q87 31 82 33L70 38 80 48 73 55 62 44 57 56Q55 60 54 55L43 19Q42 15 46 16Z" fill="url(#cursor-blue)" />
        </g>
      </svg>
      <svg className={styles.effect} viewBox="0 0 100 100">
        <g data-rays="" strokeWidth="2.5" strokeLinecap="round">
          {["#4470ff", "#ff924b", "#6fcaff", "#ffbd39", "#9475ff"].map((color, i) => (
            <path key={color} transform={`rotate(${(i - 2) * 38} 50 33)`} d={i % 2 ? "M50 22v-6" : "M50 18v-7"} stroke={color} />
          ))}
        </g>
        <g data-flash=""><Spark x={50} y={32} size={6.4} color="#ffb428" /></g>
      </svg>
    </span>
  );
}

export function IdentityCard() {
  return (
    <span className={`${styles.art} ${styles.identity}`} data-reaction="fan" aria-hidden="true">
      <svg className={styles.effect} viewBox="0 0 100 100">
        {["#ffc577", "#9ab4ff"].map(color => (
          <g key={color} data-card="">
            <rect x="-29" y="-21" width="58" height="42" rx="6" fill={color} stroke="white" strokeWidth="1.5" />
            <path d="M-20-13h10" stroke="white" strokeWidth="3" strokeLinecap="round" />
            <circle cx="19" cy="-12" r="3" fill="white" />
          </g>
        ))}
      </svg>
      <Image data-picture="" src="/reading/identity.svg" width={80} height={58} alt="" loading="eager" draggable={false} />
    </span>
  );
}

const marks = {
  cloudflare: { src: "/brand/cloudflare.svg", width: 256, height: 117, alt: "Cloudflare" },
  tos: { src: "/brand/tos-mark.svg", width: 284, height: 284, alt: "Team of Silicons" },
};

export function SourceLink({ mark, href, label }: { mark: keyof typeof marks; href: string; label: string }) {
  const { alt, ...image } = marks[mark];
  return (
    <a
      className={mark === "tos" ? `${styles.source} ${styles.tos}` : styles.source}
      href={href}
      target="_blank"
      rel="noopener noreferrer"
      aria-label={`${label} (opens in a new tab)`}
      data-reaction="lift-off"
    >
      <span className={styles.tile} data-picture="" data-sq="surface">
        <Image {...image} alt={alt} loading="eager" draggable={false} />
      </span>
      <svg aria-hidden="true" className={styles.effect} viewBox="0 0 100 100" strokeLinecap="round">
        <path stroke="var(--flare-soft)" strokeWidth="2" d="M70 28l10-10M78 36l10-10" />
        <path stroke="var(--flare)" strokeWidth="2" d="M74 32l10-10" />
        <Spark x={67} y={17} size={4} color="var(--flare-soft)" />
        <Spark x={89} y={34} size={4} color="var(--flare)" />
      </svg>
      <span className={styles.arrow} data-sq="surface" aria-hidden="true">
        <ArrowUpRight size="100%" strokeWidth={2.8} />
      </span>
    </a>
  );
}
