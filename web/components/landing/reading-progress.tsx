"use client";

import { useEffect, useRef, type ReactNode } from "react";
import { bindReadingReactions } from "./reading-reactions";
import styles from "./reading.module.css";

/** The reading range ends with this section, even when more sections follow. */
export function ReadingProgress({ children }: { children: ReactNode }) {
  const page = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const section = page.current!;
    const words = section.querySelectorAll<HTMLElement>("[data-word]");
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const unbindReactions = bindReadingReactions(section, motion);
    const blend = 4;
    let frame = 0;

    function paint() {
      frame = 0;
      const { top, height } = section.getBoundingClientRect();
      const distance = height - window.innerHeight;
      const progress = motion.matches || distance <= 0 ? 1 : Math.max(0, Math.min(1, -top / distance));
      const cursor = progress * (words.length + blend);
      words.forEach((word, index) => {
        const ink = Math.min(1, Math.max(0, (cursor - index) / blend)).toFixed(3);
        if (word.style.getPropertyValue("--ink") !== ink) word.style.setProperty("--ink", ink);
      });
    }

    function schedule() {
      if (!frame) frame = requestAnimationFrame(paint);
    }

    const resize = new ResizeObserver(schedule);
    resize.observe(section);
    motion.addEventListener("change", schedule);
    window.addEventListener("scroll", schedule, { passive: true });
    window.addEventListener("resize", schedule);
    paint();

    return () => {
      unbindReactions();
      resize.disconnect();
      motion.removeEventListener("change", schedule);
      window.removeEventListener("scroll", schedule);
      window.removeEventListener("resize", schedule);
      cancelAnimationFrame(frame);
    };
  }, []);

  return <div ref={page} className={styles.page}>{children}</div>;
}
