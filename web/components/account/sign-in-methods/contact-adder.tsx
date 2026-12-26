"use client";

/**
 * Adding an email or a phone number: type it, get a 6-digit code (valid 10 minutes), type the code. The same checks
 * the server makes run first (shape, already on the account), and every refusal is explained where it happened: a
 * taken address, a wrong code with the tries left, a cooldown with its countdown, an expired code with a way to get
 * another one.
 */
import { useRef, useState, type FormEvent } from "react";
import { Plus } from "lucide-react";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { CodeSent, ExpiredCode, incorrectCode } from "@/components/auth/flow/code-copy";
import { OtpInput } from "@teamofsilicons/silicon-ui/otp-input";
import { PhoneField, type PhoneFieldValue } from "@/components/foundation/phone-field/phone-field";
import { ApiError } from "@/lib/api/errors";
import type { ContactChallenge } from "@/lib/api/types";
import { formatCountdown, formatPhone } from "@/lib/format";
import { useAddEmail, useAddPhone } from "@/lib/query/account";
import { describeError, reportFailure, useNow } from "../parts/common";
import { HeightFrame } from "../parts/height-frame";
import { useVerifyContact } from "../parts/queries";
import styles from "./sign-in-methods.module.css";

type Channel = "email" | "phone";
type Step = { kind: "closed" } | { kind: "enter" } | { kind: "code"; challenge: ContactChallenge; value: string };

export interface ContactAdderProps {
  channel: Channel;
  /** What the account has now (to refuse duplicates before asking the server). */
  existing: string[];
  /** ISO country for local phone numbers. */
  defaultCountry?: string;
  /** Open on the form instead of the Add button (a list with nothing in it yet: adding is why it was opened). */
  startOpen?: boolean;
}

const EMAIL_SHAPE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

export function ContactAdder({ channel, existing, defaultCountry = "US", startOpen = false }: ContactAdderProps) {
  const now = useNow(1000);
  const [step, setStep] = useState<Step>(startOpen ? { kind: "enter" } : { kind: "closed" });
  const [value, setValue] = useState("");
  /** Why the typed phone number cannot be sent yet (PhoneField's own words), or null. */
  const [phoneProblem, setPhoneProblem] = useState<string | null>("Enter the phone number to add.");
  const phoneBox = useRef<HTMLDivElement>(null);
  const [code, setCode] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [lockedUntil, setLockedUntil] = useState(0);
  const [expired, setExpired] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const codeBox = useRef<HTMLDivElement>(null);
  const addEmail = useAddEmail();
  const addPhone = useAddPhone();
  const verify = useVerifyContact(channel);
  const sending = addEmail.isPending || addPhone.isPending;

  const noun = channel === "email" ? "email" : "phone number";
  const shown = (raw: string) => (channel === "phone" ? formatPhone(raw) : raw);
  const normalized = channel === "email" ? value.trim().toLowerCase() : value;
  /** The field to type in: the email input, or the phone field's number input (whichever mode it is in). */
  const fieldElement = (): HTMLInputElement | null => (channel === "phone" ? phoneBox.current?.querySelector<HTMLInputElement>('input[type="tel"]') ?? null : field.current);
  const focusField = () => requestAnimationFrame(() => requestAnimationFrame(() => fieldElement()?.focus()));

  const localProblem = (): string | null => {
    if (!normalized) return channel === "email" ? "Enter the email address to add." : "Enter the phone number to add.";
    if (channel === "email" && !EMAIL_SHAPE.test(normalized)) return `Enter an email like name@example.com; “${normalized}” is missing ${normalized.includes("@") ? "a domain such as example.com" : "an @"}.`;
    if (channel === "phone" && phoneProblem) return phoneProblem;
    if (existing.some(item => item.toLowerCase() === normalized)) return `${shown(normalized)} is already on your account.`;
    return null;
  };

  const open = () => {
    setError(null);
    setStep({ kind: "enter" });
    focusField();
  };
  const close = () => {
    setStep({ kind: "closed" });
    setValue("");
    setCode("");
    setError(null);
    setExpired(false);
    setLockedUntil(0);
    requestAnimationFrame(() => requestAnimationFrame(() => opener.current?.focus()));
  };

  const send = async () => {
    const problem = localProblem();
    if (problem) {
      setError(problem);
      fieldElement()?.focus();
      return;
    }
    setError(null);
    try {
      const target = normalized;
      // The add hooks toast a refusal with the server's words; the same words show beside the field.
      const challenge = channel === "email" ? await addEmail.mutateAsync(target) : await addPhone.mutateAsync({ phone: target });
      setCode("");
      setExpired(false);
      setLockedUntil(0);
      setStep({ kind: "code", challenge, value: target });
    } catch (raw) {
      setError(describeError(raw));
      if (step.kind === "enter") fieldElement()?.focus();
    }
  };

  const check = async (entered: string) => {
    if (step.kind !== "code" || verify.isPending || Date.now() < lockedUntil) return;
    setError(null);
    try {
      await verify.mutateAsync({ challengeId: step.challenge.challenge_id, code: entered });
      close();
    } catch (raw) {
      const failure = ApiError.from(raw);
      setCode("");
      if (failure.code === "verification_locked" || failure.status === 423 || (failure.code === "invalid_code" && failure.remainingAttempts === 0)) {
        const until = failure.lockedUntil ? Date.parse(failure.lockedUntil) : Number.NaN;
        setLockedUntil(Number.isFinite(until) ? until : Date.now() + (failure.retryAfter ?? 60) * 1000);
      }
      if (failure.code === "code_expired" || failure.code === "code_already_used") setExpired(true);
      if (failure.code === "challenge_not_found" || failure.code === `${channel}_in_use`) {
        setStep({ kind: "enter" });
        focusField();
      }
      // A wrong code is answered next to the code; everything else (a cooldown, a taken address) is also toasted.
      setError(failure.code === "invalid_code" || failure.code === "verification_locked" ? incorrectCode(step.challenge.destination || shown(step.value), failure.remainingAttempts)
        : failure.code === "code_expired" ? null : reportFailure(failure, `The ${noun} was not added`));
      // The code was cleared: the next try starts in the first slot.
      if (failure.code === "invalid_code" && failure.remainingAttempts !== 0) requestAnimationFrame(() => codeBox.current?.querySelector<HTMLInputElement>("input")?.focus());
    }
  };

  const resendIn = step.kind === "code" && step.challenge.resend_available_at ? Math.max(0, (Date.parse(step.challenge.resend_available_at) - now) / 1000) : 0;
  const lockLeft = Math.max(0, (lockedUntil - now) / 1000);
  const expiresIn = step.kind === "code" ? Math.max(0, (Date.parse(step.challenge.expires_at) - now) / 1000) : 0;
  const stale = expired || expiresIn <= 0;
  const codeError = error ?? undefined;

  return (
    <HeightFrame morphKey={step.kind} className={styles.adderFrame}>
      {step.kind === "closed" ? (
        <Button ref={opener} type="button" variant="secondary" size="sm" className={styles.addButton} onClick={open}>
          <Plus size={16} strokeWidth={2} aria-hidden="true" />
          {`Add ${channel === "email" ? "an Email" : "a Phone Number"}`}
        </Button>
      ) : step.kind === "enter" ? (
        <form className={styles.adder} onSubmit={(event: FormEvent) => { event.preventDefault(); void send(); }} noValidate>
          {channel === "phone" ? (
            // Any country: Arc's picker formats the 49 it lists, and every other number is typed with its country code
            // (the foundation's PhoneField never sends a number the Carbon did not type).
            <div ref={phoneBox}>
              <PhoneField
                label="Phone number"
                initial={value || undefined}
                defaultCountry={defaultCountry}
                onChange={(next: PhoneFieldValue) => { setValue(next.phone); setPhoneProblem(next.problem); setError(null); }}
                error={error}
                description="The code has 6 digits and works for 10 minutes."
              />
            </div>
          ) : (
            <Input
              ref={field}
              label="Email address"
              type="email"
              autoComplete="email"
              inputMode="email"
              placeholder="name@example.com"
              value={value}
              onChange={event => { setValue(event.target.value); setError(null); }}
              error={error ?? undefined}
              description="We send a 6-digit code to verify this email address."
            />
          )}
          <div className={styles.adderActions}>
            <Button type="button" variant="ghost" onClick={close} disabled={sending}>Cancel</Button>
            <Button type="submit" loading={sending}>Send Code</Button>
          </div>
        </form>
      ) : (
        <div className={styles.adder}>
          <p className={styles.sentTo}>
            <CodeSent destination={step.challenge.destination || shown(step.value)} />
          </p>
          <div ref={codeBox}>
          <OtpInput
            label="Enter 6-digit code"
            value={code}
            onChange={next => {
              setCode(next);
              if (error && !lockLeft) setError(null);
              if (next.length === 6) void check(next);
            }}
            autoFocus
            disabled={lockLeft > 0 || stale || sending}
            error={stale ? undefined : codeError}
          />
          </div>
          {stale ? <ExpiredCode sending={sending} onRequest={send} /> : null}
          <div className={styles.codeActions}>
            <Button type="button" variant="link" size="sm" onClick={() => { setStep({ kind: "enter" }); setError(null); focusField(); }}>
              {`Use a Different ${noun === "email" ? "Email" : "Number"}`}
            </Button>
            <span className={styles.codeRight}>
              {resendIn > 0 && !stale ? <span className={styles.resendNote}>New code in {formatCountdown(resendIn)}</span> : null}
              <Button type="button" variant="ghost" size="sm" onClick={close}>Cancel</Button>
              <Button type="button" variant="secondary" size="sm" onClick={() => void send()} loading={sending} disabled={resendIn > 0 && !stale}>Send a New Code</Button>
            </span>
          </div>
          <span className="sr-only" role="status">{verify.isPending ? "Checking the code" : ""}</span>
        </div>
      )}
    </HeightFrame>
  );
}
