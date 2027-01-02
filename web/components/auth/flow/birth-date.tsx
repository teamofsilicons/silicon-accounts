"use client";

/**
 * What the hosted pages say about a date of birth: the question, the look back before it is saved (it can't always be
 * changed afterwards) and the page for who is too young. The words are agreed (docs/learn/accounts.md, "Date of
 * birth"): nothing before the answer names an age or a right answer.
 */
import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode, type Ref } from "react";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { BirthDateField, type BirthDateFieldHandle } from "@/components/foundation/birth-date/birth-date-field";
import type { ApiError } from "@/lib/api/errors";
import type { DateString } from "@/lib/api/types";
import { birthDateInWords, birthDateOf, birthDateProblem, NO_BIRTH_DATE, type BirthDateParts } from "@/lib/birth-date";
import { formatDateTime } from "@/lib/format";
import { StepActions } from "./hosted-frame";
import { FieldNote, FlowAlert, StepHeading } from "./parts";
import styles from "./flow.module.css";

export const BIRTH_DATE_QUESTION = "When were you born?";

export interface BirthDateQuestionProps {
  value: BirthDateParts;
  onChange: (value: BirthDateParts) => void;
  error?: string | null;
  disabled?: boolean;
  /** The app that asks; without one, the account itself (sign-up). */
  app?: string;
  /** The page's title already asks. */
  quietLegend?: boolean;
  /** Said instead of why it is asked (an organization's invitation). */
  help?: ReactNode;
  ref?: Ref<BirthDateFieldHandle>;
}

/** The three fields with why they are asked. */
export function BirthDateQuestion({ app, help, ...field }: BirthDateQuestionProps) {
  const [open, setOpen] = useState(false);
  const whyId = useId();
  const reason = help ?? (app
    ? `${app} asks for your date of birth. We keep it in your account, and ${app} sees it if you continue. No other app does, unless you say yes there too.`
    : "Some apps have to check your age, and some wish you a happy birthday. The date stays in your account, and an app sees it only after you’ve said yes to that.");
  return (
    <div className={styles.birthDate}>
      <BirthDateField {...field} legend={BIRTH_DATE_QUESTION} help={reason} />
      {help ? null : (
        <div>
          <Button type="button" variant="link" size="sm" aria-expanded={open} aria-controls={open ? whyId : undefined} onClick={() => setOpen(!open)}>Why do you ask?</Button>
          <FieldNote id={whyId} text={open ? "The law has different rules for different ages, so many apps have to ask. With the date in your account, you don’t have to type it in each of them. You’ll find it under Personal Info, and Connected Apps shows which apps may see it." : null} />
        </div>
      )}
    </div>
  );
}

/** The look back: the date in words, whatever was typed, before anything is saved. */
export function BirthDateCheck({ dob, pending, error, app, onConfirm, onChange }: { dob: DateString; pending?: boolean; error?: ApiError | null; app?: string; onConfirm: () => void; onChange: () => void }) {
  return (
    <>
      <StepHeading title={`Born on ${birthDateInWords(dob)}?`} description="Please check it. You can’t always change it afterwards." readDescription />
      <FlowAlert error={error} app={app} />
      <StepActions>
        <Button className={styles.wide} loading={pending} onClick={onConfirm}>Yes, That’s Right</Button>
        <Button variant="secondary" className={styles.wide} disabled={pending} onClick={onChange}>Change It</Button>
      </StepActions>
    </>
  );
}

/**
 * The question and the look back as a page of their own, where one app's sign-in only waits for the date (an app behind
 * an Interface, a terminal). `onGive` saves it and goes on; what it returns is why that failed.
 */
export function BirthDateStep({ app, onGive, onCancel, cancelLabel = "Cancel" }: { app: string; onGive: (dob: DateString) => Promise<ApiError | null>; onCancel: () => void; cancelLabel?: string }) {
  const formId = useId();
  const field = useRef<BirthDateFieldHandle>(null);
  const [born, setBorn] = useState(NO_BIRTH_DATE);
  const [error, setError] = useState<string | null>(null);
  const [problem, setProblem] = useState<ApiError | null>(null);
  const [checking, setChecking] = useState(false);
  const [returning, setReturning] = useState(false);
  const [pending, setPending] = useState(false);
  useEffect(() => {
    if (returning) field.current?.focus();
  }, [returning]);
  const back = () => {
    setChecking(false);
    setReturning(true);
  };
  const give = async (dob: DateString) => {
    setPending(true);
    setProblem(null);
    const failure = await onGive(dob);
    setPending(false);
    if (!failure) return;
    if (failure.fields.dob) setError(failure.fields.dob);
    else setProblem(failure);
    back();
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const wrong = birthDateProblem(born);
    setError(wrong);
    setReturning(false);
    if (wrong) field.current?.focus();
    else setChecking(true);
  };
  const dob = checking ? birthDateOf(born) : null;
  if (dob) return <div className={styles.step}><BirthDateCheck dob={dob} pending={pending} onConfirm={() => void give(dob)} onChange={back} /></div>;
  return (
    <form id={formId} className={styles.step} noValidate onSubmit={submit}>
      <StepHeading title={BIRTH_DATE_QUESTION} noFocus={returning} />
      <FlowAlert error={problem} app={app} />
      <BirthDateQuestion ref={field} app={app} value={born} error={error} quietLegend onChange={next => { setBorn(next); setError(null); setReturning(false); }} />
      <StepActions>
        <Button type="submit" form={formId} className={styles.wide}>Continue</Button>
        <Button type="button" variant="secondary" className={styles.wide} onClick={onCancel}>{cancelLabel}</Button>
      </StepActions>
    </form>
  );
}

export interface TooYoungProps {
  minAge: number;
  /** The app or Interface with this age; without one, Silicon Accounts itself (no account was made). */
  app?: string;
  /** Where to write about a wrong date, and the id to name there. Nothing is said about it while there is no address. */
  support?: string | null;
  id?: string | null;
  /** When somebody refused an account can try again. */
  retryAt?: string | null;
  pending?: boolean;
  error?: ApiError | null;
  onLeave: () => void;
}

/** Who is too young: what happened to the date, what to do when it was typed wrong, and one way on. */
export function TooYoung({ minAge, app, support, id, retryAt, pending, error, onLeave }: TooYoungProps) {
  return (
    <>
      <StepHeading
        title={`See you when you’re ${minAge}`}
        readDescription
        description={app
          ? `${app} is for people who are ${minAge} or older, so you can’t use it yet. Your account stays yours, with your date of birth in it. We haven’t told ${app} the date.`
          : `Silicon Accounts is for people who are ${minAge} or older, so we can’t make you an account yet. We’ve deleted what you typed here, your date of birth too.`}
      />
      {app && support ? (
        <p className={styles.note}>Typed the wrong date? Write to <a href={`mailto:${support}`}>{support}</a>{id ? <> with your id, <span className={styles.identifier}>{id}</span></> : null}. We can correct it once.</p>
      ) : !app && retryAt ? (
        <p className={styles.note}>Typed the wrong date? You can try again after {formatDateTime(retryAt)}.</p>
      ) : null}
      <FlowAlert error={error} app={app} />
      <StepActions>
        <Button className={styles.wide} loading={pending} onClick={onLeave}>OK</Button>
      </StepActions>
    </>
  );
}
