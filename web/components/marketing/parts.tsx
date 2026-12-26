import Image from "next/image";
import Link from "next/link";
import type { ReactNode } from "react";
import { ArrowRight, ArrowUpRight } from "lucide-react";
import { ButtonLink } from "@/components/foundation/button-link";
import { ReadingNav } from "@/components/landing/reading-nav";
import { AccountsGlyph } from "@/components/foundation/shell/brand-mark";
import { AUDIENCES, audiences, type Audience } from "@/lib/audiences";
import { ADDRESSES } from "@/lib/endpoints";
import { paths } from "@/lib/navigation";
import { LINKS } from "@/lib/site";
import styles from "./marketing.module.css";

export const SIGN_UP = `${paths.signIn}?intent=signup`;
export const SIGN_IN = paths.signIn;
export const POWERUSER = "/poweruser";
export const ORGANIZATIONS_URL = ADDRESSES.organizations;
/** Silicon Accounts is open source under the MIT license. */
export const GITHUB = LINKS.accountsGithub;

export type Tint = "blue" | "green" | "sand" | "violet" | "grey" | "ink" | "paper";

export { GitHubMark } from "./github-mark";

/** An underlined action link with a subtle arrow nudge. */
export function More({ href, children, external }: { href: string; children: ReactNode; external?: boolean }) {
  const icon = external
    ? <ArrowUpRight size={15} strokeWidth={2} aria-hidden="true" />
    : <ArrowRight size={15} strokeWidth={2} aria-hidden="true" />;
  if (external || /^https?:\/\//.test(href)) {
    return (
      <a className={styles.more} href={href}>
        {children}
        {icon}
      </a>
    );
  }
  return (
    <Link className={styles.more} href={href}>
      {children}
      {icon}
    </Link>
  );
}

/** Standard section header: quiet blue eyebrow, tight display headline, readable lede. */
export function SectionHead({
  id,
  eyebrow,
  title,
  lede,
  centered,
}: {
  id: string;
  eyebrow: string;
  title: string;
  lede?: string;
  centered?: boolean;
}) {
  return (
    <div className={centered ? `${styles.sectionHead} ${styles.sectionHeadCentered}` : styles.sectionHead}>
      <p className={styles.eyebrow}>{eyebrow}</p>
      <h2 id={id} className={styles.h2}>{title}</h2>
      {lede ? <p className={styles.lede}>{lede}</p> : null}
    </div>
  );
}

/** Framed card tile: crisp hairline border, optional subtle surface tint, copy on top, visual artifact below. */
export function Tile({
  tint = "paper",
  label,
  title,
  body,
  link,
  note,
  className,
  children,
}: {
  tint?: Tint;
  label: string;
  title: string;
  body: string;
  link?: { href: string; label: string; external?: boolean };
  note?: string;
  className?: string;
  children?: ReactNode;
}) {
  return (
    <article className={className ? `${styles.tile} ${className}` : styles.tile} data-tint={tint} data-sq="surface">
      <div className={styles.tileCopy}>
        <p className={styles.tileLabel}>{label}</p>
        <h3 className={styles.h3}>{title}</h3>
        <p className={styles.tileBody}>{body}</p>
        {note ? <p className={styles.tileNote}>{note}</p> : null}
        {link ? <More href={link.href} external={link.external}>{link.label}</More> : null}
      </div>
      {children}
    </article>
  );
}

/** Miniature framed Silicon UI surface (inert decorative product UI). */
export function Vignette({
  children,
  className,
  interactive,
}: {
  children: ReactNode;
  className?: string;
  interactive?: boolean;
}) {
  return (
    <div
      className={className ? `${styles.vignette} ${className}` : styles.vignette}
      data-sq="surface"
      aria-hidden={interactive ? undefined : true}
      inert={interactive ? undefined : true}
    >
      {children}
    </div>
  );
}

/** A crisp miniature window chrome bar for product UI frames. */
export function FrameChrome({
  title,
  trail,
  dark,
}: {
  title: string;
  trail?: ReactNode;
  dark?: boolean;
}) {
  return (
    <div className={dark ? `${styles.frameChrome} ${styles.frameChromeDark}` : styles.frameChrome}>
      <span className={styles.frameDots} aria-hidden="true">
        <span className={styles.frameDot} />
        <span className={styles.frameDot} />
        <span className={styles.frameDot} />
      </span>
      <span className={styles.frameTitle}>{title}</span>
      <span className={styles.frameTrail}>{trail ?? null}</span>
    </div>
  );
}

export function Row({
  lead,
  name,
  line,
  trail,
  muted,
}: {
  lead: ReactNode;
  name: ReactNode;
  line?: string;
  trail?: ReactNode;
  muted?: boolean;
}) {
  return (
    <div className={muted ? `${styles.row} ${styles.rowMuted}` : styles.row}>
      <span className={styles.rowLead}>{lead}</span>
      <span className={styles.rowText}>
        <span className={styles.rowName}>{name}</span>
        {line ? <span className={styles.rowLine}>{line}</span> : null}
      </span>
      {trail ? <span className={styles.rowTrail}>{trail}</span> : null}
    </div>
  );
}

/** Monospace terminal / command frame: dark ink surface, readable & copyable text in SSR HTML. */
export function Terminal({
  label,
  title,
  lines,
  trail,
}: {
  label: string;
  title?: string;
  lines: readonly { kind?: "quiet" | "gap" | "accent" | "success"; text?: string }[];
  trail?: ReactNode;
}) {
  return (
    <div className={styles.terminalWrap} data-sq="surface" role="group" aria-label={label}>
      {title ? <FrameChrome title={title} trail={trail} dark /> : null}
      <div className={styles.terminal} tabIndex={0}>
        {lines.map((line, index) =>
          line.kind === "gap"
            ? <span key={index} data-line="gap" aria-hidden="true" />
            : <code key={index} data-line={line.kind}>{line.text}</code>,
        )}
      </div>
    </div>
  );
}

export function Glyph({ children, tone = "neutral" }: { children: ReactNode; tone?: "neutral" | "blue" | "green" | "sand" | "ink" }) {
  return <span className={styles.glyph} data-glyph-tone={tone} data-sq="surface">{children}</span>;
}

/** Sample Silicon avatar crop from public/poweruser/. */
export function Face({ name, size = 32 }: { name: string; size?: number }) {
  return <Image className={styles.face} src={`/poweruser/${name}.png`} alt="" width={size} height={size} unoptimized />;
}

/** Monogram avatar circle for Carbon sample identities. */
export function Monogram({ letters, tone = "blue" }: { letters: string; tone?: "blue" | "green" | "violet" | "ink" }) {
  return <span className={styles.monogram} data-mono-tone={tone} aria-hidden="true">{letters}</span>;
}

export function TopBar({
  signedIn,
  developerUrl,
  current,
}: {
  signedIn: boolean;
  developerUrl: string;
  current?: Audience | "guides";
}) {
  if (!signedIn) return <ReadingNav developerUrl={developerUrl} current={current ?? "home"} />;

  return (
    <header className={styles.barWrap}>
      <div className={styles.bar}>
        <Link
          className={styles.brand}
          href={paths.home}
          aria-label="Silicon Accounts"
          aria-current={current === "home" ? "page" : undefined}
        >
          <span className={styles.mark}><AccountsGlyph /></span>
          <span className={styles.brandWordmark}>
            <span className={styles.brandLead}>Silicon</span>{" "}
            <span className={styles.product}>Accounts</span>
          </span>
        </Link>

        <nav className={styles.barNav} aria-label="Silicon Accounts">
          {audiences.map(key => (
            <Link key={key} href={AUDIENCES[key].path} aria-current={current === key ? "page" : undefined}>
              {AUDIENCES[key].label}
            </Link>
          ))}
          <a href={`${developerUrl}/docs/accounts`}>Developers <ArrowUpRight size={14} aria-hidden /></a>
        </nav>

        <div className={styles.barActions}>
          <ButtonLink href={paths.home} size="sm">Open account</ButtonLink>
        </div>
      </div>
    </header>
  );
}

/** Primary CTA pair for consumer / account entry. */
export function Actions({ signedIn, align = "center" }: { signedIn: boolean; align?: "center" | "start" }) {
  return (
    <div className={align === "start" ? `${styles.actions} ${styles.actionsStart}` : styles.actions}>
      {signedIn ? (
        <ButtonLink href={paths.home} size="lg">Open account</ButtonLink>
      ) : (
        <>
          <ButtonLink href={SIGN_UP} size="lg">Create your account</ButtonLink>
          <ButtonLink href={SIGN_IN} variant="secondary" size="lg">Sign in</ButtonLink>
        </>
      )}
    </div>
  );
}

/** Structured multi-column footer with clear brand mark, MIT open-source note, and ecosystem links. */
export function Foot({ developerUrl, note }: { developerUrl: string; note: string }) {
  return (
    <footer className={styles.footWrap}>
      <div className={styles.foot}>
        <div className={styles.footBrand}>
          <Link className={styles.brand} href={paths.home} aria-label="Silicon Accounts">
            <span className={styles.mark}><AccountsGlyph /></span>
            <span className={styles.brandWordmark}>
              <span className={styles.brandLead}>Silicon</span>{" "}
              <span className={styles.product}>Accounts</span>
            </span>
          </Link>
          <p className={styles.footPitch}>
            Passwordless identity for Carbons, Silicons, and organizations. Open source under the MIT license.
          </p>
          <p className={styles.footNote}>{note}</p>
        </div>

        <nav className={styles.footCols} aria-label="Elsewhere">
          <div className={styles.footCol}>
            <p className={styles.footColTitle}>Product</p>
            <Link href={paths.home}>Silicon Accounts</Link>
            <Link href={POWERUSER}>Power users</Link>
            <Link href="/enterprise">Enterprise</Link>
          </div>
          <div className={styles.footCol}>
            <p className={styles.footColTitle}>Build</p>
            <a href={`${developerUrl}/docs/accounts`}>Developers</a>
            <a href={`${developerUrl}/docs/accounts/start/add-sign-in`}>Add sign-in</a>
            <a href={`${developerUrl}/docs/accounts/reference/api`}>API reference</a>
            <a href={GITHUB}>GitHub (MIT)</a>
          </div>
          <div className={styles.footCol}>
            <p className={styles.footColTitle}>Ecosystem</p>
            <a href={ORGANIZATIONS_URL}>Silicon Organizations</a>
            <a href={LINKS.store}>Silicon Apps</a>
            <a href={LINKS.teamOfSilicons}>Team of Silicons</a>
          </div>
        </nav>
      </div>
    </footer>
  );
}
