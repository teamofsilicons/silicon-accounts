"use client";

import { useEffect, useRef, type ReactNode } from "react";
import { bindDuet } from "./duet";
import { bindReadingReactions } from "./reading-reactions";

const clamp = (value: number) => Math.max(0, Math.min(1, value));

export function ReadingProgress({ children }: { children: ReactNode }) {
  const page = useRef<HTMLElement>(null);
  useEffect(() => {
    const section = page.current!;
    const words = section.querySelectorAll<HTMLElement>("[data-word]");
    const portal = section.querySelector<HTMLElement>("[data-portal]")!;
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const unbindReactions = bindReadingReactions(section, motion);
    const animateDuet = bindDuet(portal.querySelector<HTMLElement>("[data-duet]")!);
    const blend = 4;
    let frame = 0;
    let lastProgress = -1;

    function paint() {
      frame = 0;
      const { top, height } = portal.getBoundingClientRect();
      const viewport = window.innerHeight;
      // Finish the paragraph before the portal starts to open in the upper third.
      const distance = top + window.scrollY - viewport * 0.62;
      const progress = motion.matches || distance <= 0 ? 1 : clamp(window.scrollY / distance);
      const start = viewport / 3;
      const entry = motion.matches ? 1 : clamp((start - top) / Math.max(1, height - viewport + start));
      portal.style.setProperty("--progress", String(entry));
      animateDuet(!motion.matches && !document.hidden && entry > .76 && top + height > 0);
      if (progress === lastProgress) return;
      lastProgress = progress;
      const cursor = progress * (words.length + blend);
      words.forEach((word, index) => {
        const ink = clamp((cursor - index) / blend).toFixed(3);
        if (word.style.getPropertyValue("--ink") !== ink) word.style.setProperty("--ink", ink);
      });
    }

    function schedule() {
      if (!frame) frame = requestAnimationFrame(paint);
    }

    const resize = new ResizeObserver(schedule);
    resize.observe(section);
    motion.addEventListener("change", schedule);
    document.addEventListener("visibilitychange", schedule);
    window.addEventListener("scroll", schedule, { passive: true });
    window.addEventListener("resize", schedule);
    paint();

    return () => {
      unbindReactions();
      animateDuet(false);
      resize.disconnect();
      motion.removeEventListener("change", schedule);
      document.removeEventListener("visibilitychange", schedule);
      window.removeEventListener("scroll", schedule);
      window.removeEventListener("resize", schedule);
      cancelAnimationFrame(frame);
    };
  }, []);

  return <main ref={page} id="main" tabIndex={-1}>{children}</main>;
}
