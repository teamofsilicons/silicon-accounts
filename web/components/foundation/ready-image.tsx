"use client";

import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { preload } from "react-dom";
import styles from "./ready-image.module.css";

/** Only remember decoded artwork for this mounted journey. Never cache profile URLs across sessions. */
const Decoded = createContext<Set<string> | null>(null);
export function DecodedImageProvider({ children }: { children: ReactNode }) {
  const [decoded] = useState(() => new Set<string>());
  return <Decoded.Provider value={decoded}>{children}</Decoded.Provider>;
}

/** Start the request in the same render as the frame. Keep the decoded resource warm for subsequent steps. */
export function useWarmImage(src?: string | null, desktopOnly = false) {
  const [ready, setReady] = useState<string>();
  const media = desktopOnly ? "(min-width: 641px)" : undefined;
  if (src) preload(src, { as: "image", referrerPolicy: "no-referrer", media });
  useEffect(() => {
    if (!src) return;
    const query = media ? window.matchMedia(media) : null;
    let live = true;
    const image = new Image();
    image.referrerPolicy = "no-referrer";
    const load = () => {
      if (image.src || (query && !query.matches)) return;
      image.src = src;
      void image.decode().then(() => { if (live) setReady(src); }, () => {});
    };
    load();
    query?.addEventListener("change", load);
    return () => { live = false; query?.removeEventListener("change", load); };
  }, [src, media]);
  return !!src && ready === src;
}

/** Both layers occupy the same box. A missing or broken asset leaves its fallback intact. */
export function ReadyImage({ src, fallback, className, warm = false }: { warm?: boolean; src?: string | null; fallback: ReactNode; className?: string }) {
  const decoded = useContext(Decoded);
  const [ready, setReady] = useState(() => !!src && !!decoded?.has(src));
  const [failed, setFailed] = useState(false);
  return (
    <span className={[styles.layers, className].filter(Boolean).join(" ")} data-ready={(!failed && (ready || warm)) || undefined}>
      <span>{fallback}</span>
      {src ? (
        // eslint-disable-next-line @next/next/no-img-element -- remote logos and photos can be arbitrary HTTPS or data URLs.
        <img src={src} alt="" referrerPolicy="no-referrer" decoding="async" onError={() => setFailed(true)} onLoad={event => {
          const image = event.currentTarget;
          void image.decode().then(() => {
            if (!image.isConnected) return;
            decoded?.add(src);
            setReady(true);
          }, () => { if (image.isConnected) setFailed(true); });
        }} />
      ) : null}
    </span>
  );
}
