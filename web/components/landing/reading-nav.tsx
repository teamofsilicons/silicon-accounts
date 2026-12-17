"use client";

import { ButtonLink } from "@teamofsilicons/silicon-ui/button-link";
import { FluidHoverHighlight, useFluidHover } from "@teamofsilicons/silicon-ui/lib/fluid-hover";
import { NavItem, NavList } from "@teamofsilicons/silicon-ui/nav-list";
import { Popover, PopoverContent, PopoverTrigger } from "@teamofsilicons/silicon-ui/popover";
import { Tooltip } from "@teamofsilicons/silicon-ui/tooltip";
import { ArrowUpRight, Menu } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { AccountsGlyph } from "@/components/foundation/shell/brand-mark";
import { GitHubMark } from "@/components/marketing/github-mark";
import { AUDIENCES, type Audience } from "@/lib/audiences";
import { paths } from "@/lib/navigation";
import { LINKS, SITE_NAME } from "@/lib/site";
import styles from "./reading-nav.module.css";

type Page = Audience | "pricing" | "guides";

// Tabs' own pointer tracking, spring and exit. Links keep their native keyboard and click behavior.
function LinkGroup({ children }: { children: ReactNode }) {
  const group = useRef<HTMLDivElement>(null);
  const hover = useFluidHover(group, { items: "a", axis: "x", gapClick: false, followFocus: false });
  return (
    <div ref={group} className={styles.group} data-sq="surface" {...hover.handlers}>
      <FluidHoverHighlight hover={hover} className={styles.highlight} />
      {children}
    </div>
  );
}

function AccountActions({ inMenu = false }: { inMenu?: boolean }) {
  return (
    <div className={inMenu ? styles.menuActions : styles.actions}>
      <ButtonLink size="sm" variant="primary" href={`${paths.signIn}?intent=signup`}>Create an account</ButtonLink>
      <ButtonLink size="sm" variant="secondary" href={paths.signIn}>Log in</ButtonLink>
    </div>
  );
}

const repository = {
  href: LINKS.accountsGithub,
  target: "_blank",
  rel: "noopener noreferrer",
  "aria-label": "GitHub repository (opens in a new tab)",
};

// Radix skips links during autofocus. Account actions move here only on phones.
function focusFirstLink(event: Event) {
  if (!(event.target instanceof HTMLElement)) return;
  const first = Array.from(event.target.querySelectorAll("a")).find(link => link.getClientRects().length);
  if (!first) return;
  event.preventDefault();
  first.focus({ preventScroll: true });
}

export function ReadingNav({ developerUrl, current = "home" }: { developerUrl: string; current?: Page }) {
  const [menuOpen, setMenuOpen] = useState(false);
  // The popover lives outside the header. Close it when its links move between layouts.
  useEffect(() => {
    if (!menuOpen) return;
    const layouts = [window.matchMedia("(width < 52rem)"), window.matchMedia("(width < 38rem)")];
    const close = () => setMenuOpen(false);
    for (const layout of layouts) layout.addEventListener("change", close);
    return () => {
      for (const layout of layouts) layout.removeEventListener("change", close);
    };
  }, [menuOpen]);

  const links = [
    AUDIENCES.poweruser,
    AUDIENCES.enterprise,
    { label: "Developers", path: `${developerUrl}/docs/accounts` },
    { label: "Pricing", path: paths.pricing },
  ];
  const active = current === "pricing" ? paths.pricing : current === "guides" ? undefined : AUDIENCES[current].path;
  const Brand = current === "home" ? "h1" : "div";

  return (
    <header className={styles.header}>
      <nav className={styles.bar} aria-label={SITE_NAME}>
        <Brand className={styles.title}>
          <a className={styles.wordmark} href={paths.home} aria-label={SITE_NAME}>
            <AccountsGlyph className={styles.mark} />
            <span className={styles.name}>{SITE_NAME}</span>
          </a>
        </Brand>
        <div className={styles.center}>
          <LinkGroup>
            {links.map(({ path, label }) => (
              <a key={path} href={path} className={styles.item} data-sq="surface" aria-current={active === path ? "page" : undefined}>
                {label}
              </a>
            ))}
          </LinkGroup>
          <LinkGroup>
            <Tooltip side="bottom" content="View on GitHub ↗">
              <a {...repository} className={`${styles.item} ${styles.github}`} data-sq="surface">
                <GitHubMark />
              </a>
            </Tooltip>
          </LinkGroup>
        </div>
        <AccountActions />
        <Popover open={menuOpen} onOpenChange={setMenuOpen}>
          <PopoverTrigger className={styles.toggle} data-sq="surface" aria-label="Menu">
            <Menu aria-hidden size={20} />
          </PopoverTrigger>
          <PopoverContent align="end" aria-label="Menu" className={styles.menu} onOpenAutoFocus={focusFirstLink}>
            <AccountActions inMenu />
            <NavList label="Explore" className={styles.links}>
              {links.map(({ path, label }) => (
                <NavItem key={path} href={path} active={active === path}>
                  {active === path ? <span className={styles.current}>{label}</span> : label}
                </NavItem>
              ))}
            </NavList>
            <ButtonLink {...repository} size="sm" variant="ghost">
              <GitHubMark /> GitHub <ArrowUpRight size={14} aria-hidden />
            </ButtonLink>
          </PopoverContent>
        </Popover>
      </nav>
    </header>
  );
}
