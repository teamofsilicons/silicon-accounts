"use client";

import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { Mail, Shuffle, Smartphone } from "lucide-react";
import { ReadyImage } from "@/components/foundation/ready-image";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { PixelAvatar } from "@/components/foundation/avatar/pixel-avatar";
import { avatarPng, choiceFromSeed } from "@/lib/pixel-avatar";
import type { BirthDateFieldHandle } from "@/components/foundation/birth-date/birth-date-field";
import { birthDateOf, birthDateProblem, NO_BIRTH_DATE } from "@/lib/birth-date";
import { ApiError } from "@/lib/api/errors";
import type { FlowSignup, SignupSubmit } from "@/lib/api/types";
import { isValidTimezone, modernTimezone } from "@/lib/timezones";
import { BirthDateCheck, BirthDateQuestion } from "../flow/birth-date";
import type { FlowController } from "../flow/controller";
import { cleanHandle, handleProblem, useIdCheck } from "../flow/id-check";
import { IdField } from "../flow/id-field";
import { IMPORT_COPY, destinationName, type HostedFlow } from "../flow/model";
import { AppleMark, DestinationRow, FlowAlert, GoogleMark, StepHeading, useStepErrors } from "../flow/parts";
import { StepActions } from "../flow/hosted-frame";
import styles from "../flow/flow.module.css";

export interface SignupProps {
  flow: HostedFlow;
  ctl: FlowController;
  notice: ApiError | null;
}

export function Signup(props: SignupProps) {
  const signup = props.flow.signup;
  // A new sign-up (another address after "Not you?") starts the form afresh.
  return signup ? <SignupForm key={`${signup.email ?? ""}|${signup.phone ?? ""}|${signup.provider ?? ""}`} {...props} prefill={signup} /> : null;
}

function SignupForm({ flow, ctl, notice, prefill }: SignupProps & { prefill: FlowSignup }) {
  const app = flow.app;
  const destination = destinationName(app);
  const formId = useId();
  const [variation, setVariation] = useState(0);
  const avatar = choiceFromSeed(`${flow.id}-${variation}`);
  const useAvatar = variation > 0 || !prefill.pfp_url || prefill.pfp_url.includes("/pfp/carbon?");
  const [savedVariation, setSavedVariation] = useState<number | null>(null);
  const [name, setName] = useState(prefill.display_name);
  const [handle, setHandle] = useState(cleanHandle(prefill.id));
  // Some browsers report legacy zone names (Asia/Calcutta): the account gets the name people know (Asia/Kolkata).
  const [timezone] = useState(() => (isValidTimezone(modernTimezone(prefill.timezone)) ? modernTimezone(prefill.timezone) : prefill.timezone));
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  /** Why "Create Account" did not work (shown by the button); the flow's own error and "Not you?" show at the top. */
  const [problem, setProblem] = useState<ApiError | null>(null);
  const errors = useStepErrors(flow.error ?? notice);
  const [pending, setPending] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [attempted, setAttempted] = useState(false);
  // Always asked, also of an account an app imported, and never filled in: only the Carbon knows it.
  const [born, setBorn] = useState(NO_BIRTH_DATE);
  /** The date in words, before the account is made; `confirmed` so a date isn't looked back at twice. */
  const [checking, setChecking] = useState(false);
  const [confirmed, setConfirmed] = useState<string | null>(null);
  const bornField = useRef<BirthDateFieldHandle>(null);
  const [returning, setReturning] = useState(false);
  useEffect(() => {
    if (returning) bornField.current?.focus();
  }, [returning]);

  const ownHandle = prefill.finishing_import ? cleanHandle(prefill.id) : null;
  const ids = useIdCheck({ handle, own: ownHandle, displayName: name });

  const fieldError = (key: string) => fieldErrors[key] ?? null;
  const clearField = (key: string) => {
    if (!(key in fieldErrors)) return;
    const next = { ...fieldErrors };
    delete next[key];
    setFieldErrors(next);
  };
  const nameProblem = (() => {
    const value = name.trim();
    if (!value) return "Enter the name people see, like Saket or Saket Dev.";
    if (value.length > 100) return `Use at most 100 characters (this is ${value.length}).`;
    return null;
  })();
  const idError = (() => {
    const server = fieldError("id");
    if (server) return server;
    if (ids.status === "unavailable") return ids.message;
    // Too short is normal while typing: say so only once it is long enough to judge, or on submit.
    if (ids.status === "invalid" && (attempted || handle.length >= 3 || /[^a-z0-9_-]/.test(handle))) return ids.message;
    return null;
  })();
  const idDescription = (() => {
    switch (ids.status) {
      case "own":
        return "This is your public carbon id";
      case "checking":
        return `Checking c:${handle}\u2026`;
      case "available":
        return <><span className={styles.ok}>{`c:${handle} is available.`}</span><br />This is your public carbon id</>;
      default:
        return "This is your public carbon id";
    }
  })();

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (pending || leaving) return;
    setAttempted(true);
    setProblem(null);
    errors.begin();
    const local: Record<string, string> = {};
    if (nameProblem) local.display_name = nameProblem;
    const handleIssue = handleProblem(handle);
    if (handleIssue) local.id = handleIssue;
    else if (ids.status === "unavailable" && ids.message) local.id = ids.message;
    const wrongDate = birthDateProblem(born);
    if (wrongDate) local.dob = wrongDate;
    setFieldErrors(local);
    if (Object.keys(local).length) {
      if (wrongDate && Object.keys(local).length === 1) bornField.current?.focus();
      return;
    }
    const dob = birthDateOf(born);
    if (!dob) return;
    setReturning(false);
    if (confirmed === dob) void create(dob);
    else setChecking(true);
  };

  const create = async (dob: string) => {
    const body: SignupSubmit = { display_name: name.trim(), id: `c:${handle}`, dob };
    if (timezone && isValidTimezone(timezone)) body.timezone = timezone;

    setPending(true);
    // Persist the exact mascot the user saw. Reuse a successful upload on validation retries.
    if (useAvatar && (variation > 0 || !prefill.finishing_import) && savedVariation !== variation) {
      try {
        const result = await ctl.uploadSignupPhoto(await avatarPng(avatar, 12));
        if (result instanceof ApiError) throw result;
        setSavedVariation(variation);
      } catch (reason) {
        // A failed default image must not prevent account creation. Keep an explicit choice for retry.
        if (variation > 0) {
          setProblem(ApiError.from(reason));
          setPending(false);
          setChecking(false);
          return;
        }
      }
    }
    const failure = await ctl.signup(body);
    setPending(false);
    if (!failure) return;
    setChecking(false);
    if (failure.code === "id_taken" || failure.code === "id_reserved" || failure.code === "invalid_id") {
      setFieldErrors({ id: failure.message });
      if (failure.suggestions.length) ids.setSuggestions(failure.suggestions.map(cleanHandle).filter(value => !handleProblem(value)));
      return;
    }
    const fields = failure.fields;
    if (Object.keys(fields).length) {
      setFieldErrors(fields);
      if (fields.dob) setReturning(true);
      return;
    }
    setProblem(failure);
  };

  /**
   * "Not you?": this verified email, phone or provider account is not the visitor's. The server ends the waiting
   * sign-up in this browser (its cookie too) and the flow goes back to the methods, so the next person never finds
   * someone else's verified address filled in.
   */
  const notYou = async () => {
    if (leaving || pending) return;
    setLeaving(true);
    errors.begin();
    const failure = await ctl.switchAccount();
    setLeaving(false);
    if (failure) errors.fail(failure);
  };

  const bornOn = checking ? birthDateOf(born) : null;
  if (bornOn) {
    return (
      <BirthDateCheck
        dob={bornOn}
        pending={pending}
        onConfirm={() => {
          setConfirmed(bornOn);
          void create(bornOn);
        }}
        onChange={() => {
          setChecking(false);
          setReturning(true);
        }}
      />
    );
  }

  const provenIcon = prefill.provider === "google" ? <GoogleMark /> : prefill.provider === "apple" ? <AppleMark /> : prefill.email ? <Mail size={16} strokeWidth={2} /> : <Smartphone size={16} strokeWidth={2} />;
  const proven = prefill.email ?? prefill.phone ?? (prefill.provider === "apple" ? "your Apple account" : "your Google account");
  const providerName = prefill.provider === "apple" ? "Apple" : "Google";

  return (
    <>
      <div className={styles.avatarChoice}>
        <span className={styles.welcomeRing}>
          <ReadyImage key={useAvatar ? "avatar" : prefill.pfp_url} className={styles.signupPhoto}
            src={useAvatar ? null : prefill.pfp_url} fallback={<PixelAvatar choice={avatar} animate={useAvatar} size={88} label="Your avatar" />} />
        </span>
        <Button size="sm" variant="link" disabled={pending || leaving} onClick={() => setVariation(value => value + 1)}>
          <Shuffle size={14} aria-hidden="true" /> Change Avatar
        </Button>
      </div>
      <StepHeading
        title={prefill.finishing_import ? IMPORT_COPY.title : `Welcome to ${destination}`}
        description={prefill.finishing_import ? IMPORT_COPY.subtitle : undefined}
        noFocus={returning}
      />
      <FlowAlert error={errors.current} app={app.name} onSwitch={() => ctl.switchAccount()} />
      <DestinationRow
        channel={prefill.email ? "email" : "phone"}
        icon={provenIcon}
        destination={proven}
        note={prefill.provider ? `Verified by ${providerName}` : "Verified with a code"}
        action={<Button variant="ghost" size="sm" loading={leaving} disabled={pending} onClick={() => void notYou()} aria-label="Not you? Use another account">Not You?</Button>}
      />
      <form id={formId} className={styles.form} noValidate onSubmit={event => void submit(event)}>
        <Input
          label="Your name"
          autoComplete="name"
          maxLength={100}
          value={name}
          onChange={event => {
            setName(event.currentTarget.value);
            clearField("display_name");
          }}
          error={fieldError("display_name") ?? (attempted ? nameProblem ?? undefined : undefined)}
        />

        <IdField
          label="Your CarbonID"
          value={handle}
          onChange={value => {
            setHandle(cleanHandle(value));
            clearField("id");
          }}
          status={ids.status}
          error={idError}
          description={idError ? null : idDescription}
          suggestions={ids.suggestions.length && (ids.status === "unavailable" || fieldError("id")) ? ids.suggestions : []}
          onPick={value => {
            setHandle(value);
            clearField("id");
          }}
        />

        <BirthDateQuestion
          ref={bornField}
          value={born}
          error={fieldError("dob")}
          onChange={next => {
            setBorn(next);
            setReturning(false);
            clearField("dob");
          }}
        />

        <FlowAlert error={problem} title="Your account was not created" app={app.name} onSwitch={() => ctl.switchAccount()} />

        <StepActions>
          <Button type="submit" form={formId} className={styles.wide} loading={pending} disabled={leaving}>
            {prefill.finishing_import ? "Finish Setup" : "Create Account"}
          </Button>
        </StepActions>
      </form>
    </>
  );
}
