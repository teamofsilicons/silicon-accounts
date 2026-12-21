"use client";

import { useEffect, useRef, type ReactNode } from "react";
import { bindDuet } from "./duet";
import { bindReadingReactions, smooth } from "./reading-reactions";
import { silkSplit } from "./silk-split";

const clamp = (value: number) => Math.max(0, Math.min(1, value));

export function ReadingProgress({ children }: { children: ReactNode }) {
  const page = useRef<HTMLElement>(null);
  useEffect(() => {
    const section = page.current!;
    const words = section.querySelectorAll<HTMLElement>("[data-word]");
    const portal = section.querySelector<HTMLElement>("[data-portal]")!;
    const story = portal.previousElementSibling as HTMLElement;
    const stage = portal.firstElementChild as HTMLElement;
    const bands = portal.querySelectorAll<SVGPathElement>("svg path");
    const hero = portal.querySelector("section")!;
    const content = hero.firstElementChild as HTMLElement;
    const art = hero.querySelector<HTMLElement>("[data-duet]")!;
    const [first, second, caption] = hero.querySelectorAll<HTMLElement>("h1 > span, p");
    const motion = window.matchMedia("(prefers-reduced-motion: reduce), print");
    const unbindReactions = bindReadingReactions(section, motion);
    const controller = new AbortController();
    const animateDuet = bindDuet(art, controller.signal);
    const blend = 4;
    let frame = 0;
    let lastCursor = 0;
    let lastEntry = -1;
    let lift = 0;

    function reveal(entry: number, split: number, offset: number) {
      const clear = split >= .84; // Both ribbons are beyond the corners.
      if (!clear) {
        // Match the paragraph's velocity at the sticky boundary, then settle at center.
        const travel = Math.min(1, entry / .2);
        const height = stage.clientHeight;
        const cy = height / 2 + (height * .2 + offset) * (1 - travel) ** 2 * (1 + .2 * travel);
        const opening = silkSplit(bands, stage.clientWidth, height, cy, split);
        hero.style.clipPath = `path("${opening}")`;
      } else {
        hero.style.clipPath = "";
      }
      portal.toggleAttribute("data-split", clear);
      story.style.opacity = entry === 1 ? "" : String(1 - smooth(entry, .157, .306));
      const cover = smooth(entry, .211, .349) - smooth(entry, .822, .968);
      stage.style.backgroundColor = cover ? `color-mix(in srgb, var(--surface) ${cover * 100}%, transparent)` : "";
      portal.toggleAttribute("data-cover", cover >= .5);
      portal.toggleAttribute("data-open", entry >= .968);

      const raised = 1 - smooth(entry, .495, .853);
      art.style.transform = raised ? `translateY(${-lift * raised}px) scale(${1 + .19 * raised})` : "";
      first.style.setProperty("--show", String(smooth(entry, .646, .849)));
      second.style.setProperty("--show", String(smooth(entry, .681, .881)));
      caption.style.setProperty("--show", String(smooth(entry, .822, .96)));
    }

    function paint() {
      frame = 0;
      const { top, height } = portal.getBoundingClientRect();
      const viewport = window.innerHeight;
      // Even on a display tall enough to fit the whole story, start with the closed mark.
      const origin = top + window.scrollY;
      const offset = Math.min(0, origin);
      const entry = motion.matches ? 1 : clamp((offset - top) / Math.max(1, height - viewport + offset));
      const split = clamp((entry - .043) / .784);
      if (entry !== lastEntry) reveal(entry, split, offset);
      lastEntry = entry;
      // Fit the existing bloom frames between the first bend and the departing ribbons.
      const bloom = .04 + .76 * clamp((split - .22) / .61);
      animateDuet(motion.matches || document.hidden || top + height <= 0 ? -1 : bloom);

      // Revisit only words crossed since the last frame, including the four fading in.
      const distance = origin - viewport * .12;
      const reading = motion.matches || distance <= 0 ? 1 : clamp(window.scrollY / distance);
      const cursor = reading * (words.length + blend);
      if (cursor === lastCursor) return;
      const from = Math.max(0, Math.floor(Math.min(cursor, lastCursor)) - blend);
      const to = Math.min(words.length, Math.max(cursor, lastCursor));
      for (let i = from; i < to; i++) {
        words[i].style.setProperty("--ink", smooth(cursor, i, i + blend).toFixed(3));
      }
      lastCursor = cursor;
    }

    function schedule() {
      if (!frame) frame = requestAnimationFrame(paint);
    }

    function visibility() {
      if (document.hidden) animateDuet(-1);
      else schedule();
    }

    // Center the print in the opening. Measure its resting position only on resize.
    const resize = new ResizeObserver(() => {
      lift = (content.offsetHeight - art.offsetHeight) / 2 - parseFloat(getComputedStyle(content).paddingBottom);
      lastEntry = -1;
      schedule();
    });
    resize.observe(section);
    resize.observe(content);
    motion.addEventListener("change", schedule);
    document.addEventListener("visibilitychange", visibility);
    window.addEventListener("scroll", schedule, { passive: true });
    window.addEventListener("resize", schedule);
    paint();

    return () => {
      unbindReactions();
      controller.abort();
      animateDuet(-1);
      resize.disconnect();
      motion.removeEventListener("change", schedule);
      document.removeEventListener("visibilitychange", visibility);
      window.removeEventListener("scroll", schedule);
      window.removeEventListener("resize", schedule);
      cancelAnimationFrame(frame);
    };
  }, []);

  return <main ref={page} id="main" tabIndex={-1}>{children}</main>;
}
