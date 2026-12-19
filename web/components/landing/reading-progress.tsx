"use client";

import { useEffect, useRef, type ReactNode } from "react";
import { bindDuet } from "./duet";
import { bindReadingReactions, smooth } from "./reading-reactions";

const clamp = (value: number) => Math.max(0, Math.min(1, value));

export function ReadingProgress({ children }: { children: ReactNode }) {
  const page = useRef<HTMLElement>(null);
  useEffect(() => {
    const section = page.current!;
    const words = section.querySelectorAll<HTMLElement>("[data-word]");
    const portal = section.querySelector<HTMLElement>("[data-portal]")!;
    const rim = portal.querySelector("svg")!;
    const hero = portal.querySelector("section")!;
    const content = hero.firstElementChild as HTMLElement;
    const art = hero.querySelector<HTMLElement>("[data-duet]")!;
    const [first, second, caption] = hero.querySelectorAll<HTMLElement>("h1 > span, p");
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const unbindReactions = bindReadingReactions(section, motion);
    const controller = new AbortController();
    const animateDuet = bindDuet(art, controller.signal);
    const blend = 4;
    let frame = 0;
    let lastCursor = 0;
    let lastEntry = -1;
    let lift = 0;

    function reveal(entry: number, viewport: number) {
      // Scale a fixed SVG instead of laying out its bands on every scroll.
      const start = Math.min(window.innerWidth * .58, viewport * .5);
      const end = Math.max(window.innerWidth, viewport) * 2.05;
      const size = start + (end - start) * Math.min(1, entry * 1.2) ** 2;
      rim.style.scale = String(size / 1000);
      hero.style.clipPath = entry < .834 ? `inset(calc(50% - ${size}px * var(--opening) - var(--space-hair)))` : "";
      const raised = 1 - smooth(entry, .375, .818);
      art.style.transform = raised ? `translateY(${-lift * raised}px) scale(${1 + .19 * raised})` : "";
      first.style.setProperty("--show", String(smooth(entry, .561, .813)));
      second.style.setProperty("--show", String(smooth(entry, .605, .853)));
      caption.style.setProperty("--show", String(smooth(entry, .78, .95)));
      const cover = 1 - smooth(entry, .834, .974);
      hero.style.backgroundColor = cover < 1 && cover > 0
        ? `color-mix(in srgb, var(--surface) ${cover * 100}%, transparent)` : "";
      portal.toggleAttribute("data-open", entry >= .974);
    }

    function paint() {
      frame = 0;
      const { top, height } = portal.getBoundingClientRect();
      const viewport = window.innerHeight;
      const entry = motion.matches ? 1 : clamp(-top / Math.max(1, height - viewport));
      if (entry !== lastEntry) reveal(entry, viewport);
      lastEntry = entry;
      animateDuet(motion.matches || document.hidden || top + height <= 0 ? -1 : entry);

      // Revisit only words crossed since the last frame, including the four fading in.
      const distance = top + window.scrollY - viewport * .62;
      const progress = motion.matches || distance <= 0 ? 1 : clamp(window.scrollY / distance);
      const cursor = progress * (words.length + blend);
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
