import { useId, useLayoutEffect, useRef } from "react";
import { Bot, Cake, Clock, Mail, Pencil, Phone, UserRound } from "lucide-react";
import { ReadyImage } from "@/components/foundation/ready-image";
import { brandLogo } from "@/lib/branding/apply";
import { usePaint, useWarmLogo } from "../flow/hosted-frame";
import type { FrameApp } from "../flow/model";
import { TeamMark } from "../flow/team-mark";
import { FORK, handoffPainter, handoffTiming, logoWidth, MOTION_MS, SENDER, targetsFor } from "./handoff-motion";
import styles from "./handoff.module.css";

const fields = [
  ["profile", UserRound, "#3579e5"], ["email", Mail, "#9258dc"], ["phone", Phone, "#169673"],
  ["dob", Cake, "#ed7934"], ["timezone", Clock, "#1598c6"],
  ["account_profile.write", Pencil, "#c45a8c"], ["silicons.manage", Bot, "#5269d9"],
] as const;

// A continuous corner, with a 44-unit radius. The same outline seats the sender and every receiver.
const outline = "M0-44C40-44 44-40 44 0S40 44 0 44S-44 40-44 0S-40-44 0-44Z";
const bow = "M-18 0V-1a6 6 0 0 1 6-6h1.5v-5a10.5 10.5 0 0 1 21 0v5h1.5a6 6 0 0 1 6 6V0";
const base = "M-18 0v11a7 7 0 0 0 7 7h22a7 7 0 0 0 7-7V0";

export function prepareHandoff(scopes: readonly string[], appCount = 1) {
  const cards = fields.filter(([field]) => scopes.includes(field));
  const targets = targetsFor(appCount);
  return { cards, targets, ...handoffTiming(cards.length, targets.length) };
}

interface HandoffProps {
  app: FrameApp;
  recipients?: readonly FrameApp[];
  timeline: ReturnType<typeof prepareHandoff>;
  reduce: boolean;
}

export function Handoff({ app, recipients, timeline, reduce }: HandoffProps) {
  const id = useId();
  const scene = useRef<HTMLDivElement>(null);
  const warmLogo = useWarmLogo();
  const paint = usePaint(app, false);
  const { cards, targets, startAt } = timeline;
  const apps = recipients?.length ? recipients : [app];
  const count = targets.length;
  const top = count === 3 ? 118 : 124;
  const signature = JSON.stringify([cards.map(([key]) => key), apps.map(item => item.app_id)]);
  const total = apps.length;

  useLayoutEffect(() => {
    const draw = handoffPainter(scene.current!, targetsFor(total));
    if (reduce) {
      draw(MOTION_MS);
      return;
    }
    const start = performance.now();
    let request = 0;
    const tick = (now: number) => {
      const time = startAt + Math.max(0, now - start);
      draw(time);
      if (time < MOTION_MS) request = requestAnimationFrame(tick);
    };
    tick(start);
    return () => cancelAnimationFrame(request);
  }, [reduce, signature, total, startAt]);

  return (
    <div className={styles.scene} aria-hidden="true" ref={scene}>
      <svg viewBox={"0 -" + top + " 464 214"} fill="none" strokeLinecap="round" strokeLinejoin="round">
        <defs>
          <linearGradient id={id} gradientUnits="userSpaceOnUse" x1="-18" x2="18" y1="0" y2="0">
            {cards.map(([field, , tone], i) => (
              <stop key={field} stopColor={tone} offset={i / Math.max(1, cards.length - 1)} />
            ))}
          </linearGradient>
        </defs>
        {cards.map(([field, Icon, tone]) => (
          <g key={field} data-scope={field} opacity={0} color={tone} className={styles.card}>
            <rect x="-18.5" y="-25" width="37" height="50" rx="5.6" strokeWidth=".9" />
            <path d="M8.4-24.45l9.5 9.5h-7.1q-2.4 0-2.4-2.4Z" fill="currentColor" opacity=".24" />
            <Icon x="-10" y="-17.2" size={20} strokeWidth={2.2} />
            <path d="M-9.5 8.7H9.5" stroke="currentColor" strokeWidth="2.35" opacity=".55" />
            <path d="M-9.5 14.8H2" stroke="currentColor" strokeWidth="2.35" opacity=".35" />
          </g>
        ))}
        <path data-part="sender" d={outline} className={styles.badge} />
        {targets.map((_, i) => (
          <g key={i} data-part={"target-" + i}>
            <path d={outline} className={styles.badge} />
            <path data-part="green" d={outline} fill="var(--green)" stroke="var(--green)" />
            <g data-part="seal" color="var(--neutral-0)">
              <path data-part="stroke" stroke="currentColor" pathLength={1} />
              <g data-part="body" fill="currentColor">
                <rect x="-16.2" y="-11.8" width="32.4" height="23.6" rx="5.7" />
                <circle cy="-1.1" r="2.5" fill="var(--green)" />
                <path d="M0-.8V3" stroke="var(--green)" strokeWidth="3" />
              </g>
            </g>
          </g>
        ))}
        <g data-part="thread" stroke="currentColor" strokeWidth={count === 2 ? 3.35 : 3.03}>
          <line data-part="lead" />
          <line data-part="tail" />
          <circle data-part="tip" fill="currentColor" stroke="none" />
          {count > 1 && targets.map(({ x, y, size }, i) => {
            const end = x - size, bend = (end - FORK) * .56;
            return (
              <g key={i}>
                <path data-part={"arm-" + i} d={`M${FORK} 0C${FORK + bend} 0 ${end - bend} ${y} ${end} ${y}`} pathLength={1} />
                <circle data-part={"dot-" + i} cy={y} fill="currentColor" stroke="none" />
              </g>
            );
          })}
          <g data-part="lock">
            <path data-trace="" d={bow} pathLength={1} />
            <path data-trace="" d={base} pathLength={1} />
            <g data-part="shine" stroke={"url(#" + id + ")"}>
              <path data-trace="" d={bow} pathLength={1} />
              <path data-trace="" d={base} pathLength={1} />
            </g>
            <line data-part="seam" y1="-7" y2="-7" />
            <g data-part="slot" fill="currentColor" stroke="none">
              <circle cy="-1.4" r="3.28" />
              <rect x="-1.72" y="-.8" width="3.44" height="8" rx="1.72" />
            </g>
          </g>
        </g>
      </svg>
      <span data-team="" className={styles.mark} style={{ left: SENDER / 464 * 100 + "%", top: top / 214 * 100 + "%", width: 51 / 464 * 100 + "%" }}>
        <TeamMark />
      </span>
      {apps.slice(0, 4).map((item, i) => {
        const index = total >= 4 ? 0 : i;
        const target = targets[index];
        const overflow = i === 3 && total > 4;
        const width = logoWidth(target, count);
        const logo = brandLogo({ logo_url: item.branding?.logo_url ?? null, logo_dark_url: item.branding?.logo_dark_url ?? null },
          { logo_url: item.logo_url ?? null, logo_dark_url: item.logo_dark_url ?? null }, paint);
        const fallback = item.first_party ? <TeamMark /> : item.name.slice(0, 1).toUpperCase();
        return (
          <span key={item.app_id} className={styles.mark} data-sq="clip" data-target={index} data-recipient={overflow ? undefined : item.app_id}
            data-small={total > 1 || undefined} style={{ left: target.x / 464 * 100 + "%", top: (target.y + top) / 214 * 100 + "%", width: width / 464 * 100 + "%" }}>
            {overflow ? "+" + (total - 3) : <ReadyImage key={logo} src={logo} warm={!!logo && logo === warmLogo} fallback={fallback} />}
          </span>
        );
      })}
    </div>
  );
}
