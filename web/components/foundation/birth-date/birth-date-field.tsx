"use client";

/**
 * A date of birth in three parts: day and year typed (the phone's number keys), the month picked by name, so nobody
 * has to know which of two numbers comes first. It starts empty, never near a guess: no year is chosen beforehand, and
 * nothing says which ages pass. A browser that knows the birthday can fill it in.
 *
 * One message speaks for the three (`birthDateProblem` in lib/birth-date.ts). `focus()` on the ref goes to the part to
 * fix. Silicon UI's Select takes no error of its own yet, so the month only has the message.
 */
import { useEffect, useId, useImperativeHandle, useRef, type ReactNode, type Ref } from "react";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { Select } from "@teamofsilicons/silicon-ui/select";
import { MONTHS, partToFix, type BirthDatePart, type BirthDateParts } from "@/lib/birth-date";
import styles from "./birth-date-field.module.css";

const MONTH_OPTIONS = MONTHS.map((label, index) => ({ value: String(index + 1), label }));

export interface BirthDateFieldHandle {
  focus: () => void;
}

export interface BirthDateFieldProps {
  value: BirthDateParts;
  onChange: (value: BirthDateParts) => void;
  legend: string;
  /** The title above already says the legend's words: keep them for screen readers only. */
  quietLegend?: boolean;
  /** Why it is asked, or what comes of it. */
  help?: ReactNode;
  error?: string | null;
  disabled?: boolean;
  ref?: Ref<BirthDateFieldHandle>;
}

export function BirthDateField({ value, onChange, legend, quietLegend, help, error, disabled, ref }: BirthDateFieldProps) {
  const id = useId();
  const day = useRef<HTMLInputElement>(null);
  const month = useRef<HTMLButtonElement>(null);
  const year = useRef<HTMLInputElement>(null);
  const message = useRef<HTMLParagraphElement>(null);
  const helpId = help ? `${id}-help` : undefined;
  const errorId = error ? `${id}-error` : undefined;
  useImperativeHandle(ref, () => ({ focus: () => ({ day, month, year })[partToFix(value)].current?.focus() }), [value]);
  // Going to the part to fix shows the field; the message under it must not stay below the edge (a fixed button row).
  useEffect(() => {
    if (error) message.current?.scrollIntoView({ block: "nearest" });
  }, [error]);
  const set = (part: BirthDatePart, next: string) => onChange({ ...value, [part]: next });
  const typed = (part: "day" | "year", label: string, digits: number, input: Ref<HTMLInputElement>) => (
    <Input
      ref={input}
      label={label}
      aria-label={`${label} you were born`}
      aria-invalid={error ? true : undefined}
      aria-describedby={errorId}
      inputMode="numeric"
      autoComplete={`bday-${part}`}
      maxLength={digits}
      required
      disabled={disabled}
      value={value[part]}
      onChange={event => set(part, event.currentTarget.value.replace(/\D/g, ""))}
    />
  );
  return (
    <fieldset className={styles.field} aria-describedby={helpId} data-birth-date="">
      <legend className={quietLegend ? styles.quiet : styles.legend}>{legend}</legend>
      {help ? <div id={helpId} className={styles.help}>{help}</div> : null}
      <div className={styles.parts}>
        {typed("day", "Day", 2, day)}
        <Select ref={month} label="Month" placeholder="Choose" options={MONTH_OPTIONS} autoComplete="bday-month" required disabled={disabled} value={value.month} onValueChange={next => set("month", next)} />
        {typed("year", "Year", 4, year)}
      </div>
      {error ? <p ref={message} id={errorId} className={styles.error} role="alert">{error}</p> : null}
    </fieldset>
  );
}
