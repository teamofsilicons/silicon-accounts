"use client";

/**
 * Editors for one detail at a time: the timezone (Sky bands over a searchable list of every IANA zone, as Create a
 * Silicon picks one) and a Silicon's photo by link. Each saves with one press; a failure stays in the editor
 * with the server's reason (the save hooks also toast it).
 *
 * On a page they open in a popover from a small "Change" button (TimezoneEditor). Inside a modal drawer they
 * are shown inline instead (InlineEditor with TimezoneForm or PhotoUrlForm): a phone-wide drawer has no room beside the
 * row, and a layer opened from a modal layer is easy to lose. Escape in an open timezone list closes just
 * that list; the next Escape closes the popover (components/silicon-ui/lib/escape.ts).
 */
import { useEffect, useId, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";
import { Avatar } from "@teamofsilicons/silicon-ui/avatar";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Combobox } from "@teamofsilicons/silicon-ui/combobox";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@teamofsilicons/silicon-ui/popover";
import { useMeta } from "@/lib/query/session";
import { timezoneOptions } from "@/lib/timezones";
import { SkyBands } from "../silicons/sky-bands";
import { describeError } from "./common";
import partStyles from "./parts.module.css";
import styles from "./editors.module.css";

/* ------------------------------------------------------------------------------------------------------------------ */
/* Frames                                                                                                              */
/* ------------------------------------------------------------------------------------------------------------------ */

interface EditorShellProps {
  title: string;
  description: ReactNode;
  /** Visible trigger text, for example "Change". */
  trigger: string;
  /** Accessible name of the trigger, for example "Change your timezone". */
  triggerLabel: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  children: ReactNode;
}

function EditorShell({ title, description, trigger, triggerLabel, open, onOpenChange, children }: EditorShellProps) {
  const titleId = useId();
  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      <PopoverTrigger data-sq="surface" className={partStyles.textAction} aria-label={triggerLabel}>{trigger}</PopoverTrigger>
      <PopoverContent
        className={styles.popover}
        side="bottom"
        align="start"
        sideOffset={8}
        aria-labelledby={titleId}
      >
        <p id={titleId} className={styles.title}>{title}</p>
        <p className={styles.description}>{description}</p>
        {children}
      </PopoverContent>
    </Popover>
  );
}

/** An inline editor's frame: a heading, one line of context, and the form. */
export function InlineEditor({ id, title, description, autoFocus, children }: { id?: string; title: string; description: ReactNode; autoFocus?: boolean; children: ReactNode }) {
  const titleId = useId();
  const root = useRef<HTMLElement>(null);
  // Focus moves to the editor (it is announced by its heading); Tab moves into its fields.
  useEffect(() => {
    if (!autoFocus) return;
    const frame = requestAnimationFrame(() => root.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [autoFocus]);
  return (
    <section ref={root} id={id} data-sq="surface" className={styles.inline} aria-labelledby={titleId} tabIndex={-1}>
      <h4 id={titleId} className={styles.title}>{title}</h4>
      <p className={styles.description}>{description}</p>
      {children}
    </section>
  );
}

/* ------------------------------------------------------------------------------------------------------------------ */
/* Timezone                                                                                                            */
/* ------------------------------------------------------------------------------------------------------------------ */

export interface TimezoneFormProps {
  value: string;
  onSave: (timezone: string) => Promise<unknown>;
  /** Saved, or cancelled. */
  onDone: () => void;
  autoFocus?: boolean;
}

/** The timezone search and its actions (in a popover or inline). */
export function TimezoneForm({ value, onSave, onDone, autoFocus }: TimezoneFormProps) {
  const [draft, setDraft] = useState(value);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // The zone picked on the sky stays in the list even when it is not one of the usual ones.
  const options = useMemo(() => timezoneOptions(undefined, [value, draft]), [value, draft]);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!autoFocus) return;
    const frame = requestAnimationFrame(() => root.current?.querySelector<HTMLInputElement>("input")?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [autoFocus]);
  const save = async () => {
    if (!draft || draft === value) return onDone();
    setPending(true);
    setError(null);
    try {
      await onSave(draft);
      onDone();
    } catch (raw) {
      setError(describeError(raw));
    } finally {
      setPending(false);
    }
  };
  return (
    <div ref={root} className={styles.form}>
      <SkyBands value={draft} onChange={next => { setDraft(next); setError(null); }} />
      <Combobox label="Timezone" options={options} value={draft} onValueChange={next => { setDraft(next); setError(null); }} placeholder="Search a city or an offset" />
      {error ? <p className={styles.error} role="alert">{error}</p> : null}
      <div className={styles.actions}>
        <Button variant="ghost" onClick={onDone} disabled={pending}>Cancel</Button>
        <Button onClick={() => void save()} loading={pending} disabled={!draft || draft === value}>Save Timezone</Button>
      </div>
    </div>
  );
}

/** What the timezone sets, for the editor's line of context. */
export function timezoneDescription(owner = "your"): string {
  return owner === "your" ? "Sets your local time here, and apps you let see your timezone get it." : `Sets ${owner}'s local time, and apps it lets see its timezone get it.`;
}

/** The timezone in a popover, for pages (inside a modal drawer use InlineEditor + TimezoneForm). */
export function TimezoneEditor({ value, onSave, owner = "your" }: { value: string; onSave: (timezone: string) => Promise<unknown>; owner?: string }) {
  const [open, setOpen] = useState(false);
  return (
    <EditorShell
      title="Timezone"
      description={timezoneDescription(owner)}
      trigger="Change"
      triggerLabel={owner === "your" ? "Change your timezone" : `Change ${owner}'s timezone`}
      open={open}
      onOpenChange={setOpen}
    >
      {/* The panel's content mounts each time it opens, so the form starts from the current timezone. */}
      <TimezoneForm value={value} onSave={onSave} onDone={() => setOpen(false)} />
    </EditorShell>
  );
}

/* ------------------------------------------------------------------------------------------------------------------ */
/* A photo from a link                                                                                                 */
/* ------------------------------------------------------------------------------------------------------------------ */

/** The longest photo link the service stores (core normalize::MAX_URL_LEN). */
const MAX_PHOTO_URL = 2048;

/**
 * Why `raw` cannot be a profile photo link, before sending it; null when it can. The service takes an https link, or a
 * photo it serves itself (`{backendUrl}/v1/photos/{id}`, which is http in development).
 */
export function photoUrlProblem(raw: string, backendUrl: string | null | undefined): string | null {
  const value = raw.trim();
  if (!value) return "Paste the https link of an image, for example https://example.com/scout.png.";
  if (value.length > MAX_PHOTO_URL) return `A photo link can be at most ${MAX_PHOTO_URL} characters (this one has ${value.length}).`;
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return `“${value}” is not a full link. Start it with https://, for example https://example.com/scout.png.`;
  }
  const ownPhoto = !!backendUrl && url.href.startsWith(`${backendUrl}/v1/photos/`);
  if (url.protocol !== "https:" && !ownPhoto) return `A photo link must start with https:// (this one starts with ${url.protocol}//).`;
  if (url.username || url.password) return "Remove the name and password before the @ from the link; photo links cannot carry credentials.";
  return null;
}

/** What a photo link does, for the editor's line of context. */
export function photoUrlDescription(owner: string): ReactNode {
  return <>An https link to an image. Every app {owner} signs into sees it. To use a file instead, choose <strong>Upload a photo</strong>.</>;
}

export interface PhotoUrlFormProps {
  /** The photo now (null for the default photo: none of its own). */
  value: string | null;
  /** Display name, for the preview's initials. */
  name: string;
  onSave: (url: string) => Promise<unknown>;
  /** Saved, or cancelled. */
  onDone: () => void;
  autoFocus?: boolean;
}

type Probe = { url: string; state: "loading" | "ok" | "failed" };

/** A Silicon's photo from a link (PATCH /v1/me/silicons/{uuid} pfp_url), with a preview that says whether it loads. */
export function PhotoUrlForm({ value, name, onSave, onDone, autoFocus }: PhotoUrlFormProps) {
  const [draft, setDraft] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [probe, setProbe] = useState<Probe | null>(null);
  const backendUrl = useMeta().data?.backend_url;
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!autoFocus) return;
    const frame = requestAnimationFrame(() => input.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [autoFocus]);
  // A preview once typing pauses: one image request per pause, not one per keystroke.
  const url = draft.trim();
  const valid = !!url && !photoUrlProblem(url, backendUrl);
  useEffect(() => {
    if (!valid) return;
    let alive = true;
    const timer = window.setTimeout(() => {
      setProbe({ url, state: "loading" });
      const image = new Image();
      image.referrerPolicy = "no-referrer";
      image.onload = () => { if (alive) setProbe(current => (current?.url === url ? { url, state: "ok" } : current)); };
      image.onerror = () => { if (alive) setProbe(current => (current?.url === url ? { url, state: "failed" } : current)); };
      image.src = url;
    }, 400);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [url, valid]);
  const shown = valid && probe?.url === url ? probe : null;
  const save = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const problem = photoUrlProblem(url, backendUrl);
    if (problem) return setError(problem);
    setPending(true);
    setError(null);
    try {
      await onSave(url);
      onDone();
    } catch (raw) {
      setError(describeError(raw));
    } finally {
      setPending(false);
    }
  };
  return (
    <form className={styles.form} onSubmit={save} noValidate>
      <Input ref={input} label="Image link" type="url" inputMode="url" placeholder="https://example.com/scout.png" value={draft} onChange={event => { setDraft(event.target.value); setError(null); }} error={error ?? undefined} autoComplete="off" spellCheck={false} />
      {shown ? (
        <div className={styles.preview} aria-live="polite">
          <Avatar name={name} src={shown.state === "failed" ? undefined : shown.url} size="md" />
          <span className={styles.previewText} data-tone={shown.state === "failed" ? "warning" : undefined}>
            {shown.state === "loading" ? "Loading the image…"
              : shown.state === "ok" ? "This is how it will look."
                : "That link did not load as an image. Check that it points straight at an image file; apps would show the same broken photo."}
          </span>
        </div>
      ) : null}
      <div className={styles.actions}>
        <Button type="button" variant="ghost" size="sm" onClick={onDone} disabled={pending}>Cancel</Button>
        <Button type="submit" size="sm" loading={pending} disabled={!url || url === value}>Save Photo</Button>
      </div>
    </form>
  );
}
