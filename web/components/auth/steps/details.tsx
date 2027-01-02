"use client";

import { useEffect, useId, useRef, useState } from "react";
import { CodeSent } from "../flow/code-copy";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Checkbox } from "@teamofsilicons/silicon-ui/checkbox";
import type { ApiError } from "@/lib/api/errors";
import type { ContactField, FlowChallenge, FlowDetailField, FlowDetails } from "@/lib/api/types";
import type { BirthDateFieldHandle } from "@/components/foundation/birth-date/birth-date-field";
import { birthDateInWords, birthDateOf, birthDateProblem, NO_BIRTH_DATE } from "@/lib/birth-date";
import { isValidTimezone, timezoneLabel } from "@/lib/timezones";
import { BirthDateCheck, BirthDateQuestion } from "../flow/birth-date";
import type { ActionResult, FlowController } from "../flow/controller";
import { useFinePointer } from "../flow/hooks";
import type { HostedFlow } from "../flow/model";
import { StepMorph } from "../flow/morph";
import { CodeEntry, ContactForm, FieldNote, FlowAlert, StepHeading, useStepErrors, type ContactKind } from "../flow/parts";
import { StepActions } from "../flow/hosted-frame";
import styles from "../flow/flow.module.css";

export interface DetailsProps {
  flow: HostedFlow;
  ctl: FlowController;
  notice: ApiError | null;
}

/** Labels when the server sends none. */
export const DETAIL_LABEL: Record<ContactField | "profile", string> = {
  profile: "Name, Carbon ID and photo",
  email: "Email address",
  phone: "Phone number",
  dob: "Date of birth",
  timezone: "Timezone",
};

/** Lower-case names for sentences ("Add your phone number"). */
const DETAIL_NAME: Record<ContactField, string> = { email: "email address", phone: "phone number", dob: "date of birth", timezone: "timezone" };

/** The same with its article ("Add an email address", "needs a phone number"). */
const A_DETAIL: Record<ContactField, string> = { email: "an email address", phone: "a phone number", dob: "a date of birth", timezone: "a timezone" };

/**
 * The first field in `root` the Carbon can type in. PhoneField's country search comes first in the DOM but sits in an
 * inert row while its list is closed, where focus() does nothing; a leaving morph step is inert too.
 */
function firstField(root: HTMLElement | null): HTMLInputElement | null {
  const inputs = root ? Array.from(root.querySelectorAll<HTMLInputElement>("input:not(:disabled)")) : [];
  return inputs.find(input => !input.closest("[inert], [aria-hidden='true']")) ?? null;
}

/** Values as people read them: "14 March 1998", "Kolkata, Asia (UTC+05:30)"; contact values come masked. */
export function detailValue(field: string, value: string | null): string | null {
  if (value === null) return null;
  if (field === "dob") return birthDateInWords(value);
  if (field === "timezone" && isValidTimezone(value)) return timezoneLabel(value);
  return value;
}

const isContact = (field: string): field is ContactKind => field === "email" || field === "phone";

/** Failures about the account rather than a detail: they belong in the step's alert, with its "Sign in again". */
const ACCOUNT_GONE = new Set(["session_required", "account_changed"]);

/** "your phone number", "your email address and phone number". */
function listOf(fields: ContactField[]): string {
  const names = fields.map(field => DETAIL_NAME[field]);
  if (names.length <= 1) return `your ${names[0] ?? "details"}`;
  return `your ${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** The page's own title, unless the app gave it one. */
function defaultTitle(details: FlowDetails, fields: FlowDetailField[], app: string, asksAgain: boolean): string {
  if (details.count <= 1) return asksAgain ? `${app} would like a little more` : `Share your details with ${app}`;
  if (fields.length && fields.every(field => isContact(field.field))) return `How ${app} can reach you`;
  if (fields.length && fields.every(field => !isContact(field.field))) return "A little about you";
  return `Share your details with ${app}`;
}

export function Details(props: DetailsProps) {
  const details = props.flow.details;
  // Each page starts from what the server says it shares (choices made earlier come back with Back).
  return details ? <DetailsPage key={`${details.id}:${details.index}`} {...props} details={details} /> : null;
}

function DetailsPage({ flow, ctl, notice, details }: DetailsProps & { details: FlowDetails }) {
  const app = flow.app.name;
  const account = flow.signed_in_as;
  const fine = useFinePointer();
  // The server may list the profile itself; the page draws it (first page only), so it is left out here.
  const fields = details.fields.filter(field => (field.field as string) !== "profile");
  const [ticked, setTicked] = useState<Set<ContactField>>(() => new Set(fields.filter(field => field.mode === "optional" && field.shared && !field.missing).map(field => field.field)));
  /** The missing detail the Carbon chose to add (a required one opens by itself). */
  const [adding, setAdding] = useState<ContactKind | null>(null);
  /** The Carbon asked to send the code somewhere else. */
  const [changing, setChanging] = useState(false);
  const [lastValue, setLastValue] = useState<{ kind: ContactKind; value: string } | null>(null);
  const [pending, setPending] = useState<"continue" | "back" | "cancel" | "switch" | null>(null);
  /** Why Continue, Back or Cancel did not go through (shown by the buttons). */
  const [problem, setProblem] = useState<ApiError | null>(null);
  const [blocked, setBlocked] = useState<string | null>(null);
  const errors = useStepErrors(flow.error ?? notice);
  const adder = useRef<HTMLDivElement>(null);
  /** A required date of birth nobody gave is asked for here, looked back at, and saved when the page continues. */
  const [born, setBorn] = useState(NO_BIRTH_DATE);
  const [bornError, setBornError] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const bornField = useRef<BirthDateFieldHandle>(null);
  const [returning, setReturning] = useState(false);
  useEffect(() => {
    if (returning) bornField.current?.focus();
  }, [returning]);
  // A detail added on this page (or meanwhile, elsewhere) takes the server's answer: an optional email or phone the
  // Carbon just added starts ticked.
  const presentKey = fields.filter(field => !field.missing).map(field => field.field).join(",");
  const [seenPresent, setSeenPresent] = useState(presentKey);
  if (seenPresent !== presentKey) {
    const before = new Set(seenPresent.split(",").filter(Boolean));
    const arrived = fields.filter(field => field.mode === "optional" && !field.missing && !before.has(field.field));
    setSeenPresent(presentKey);
    if (arrived.length) {
      setTicked(current => {
        const next = new Set(current);
        for (const field of arrived) {
          if (field.shared) next.add(field.field);
          else next.delete(field.field);
        }
        return next;
      });
    }
  }

  const asksBorn = fields.some(field => field.field === "dob" && field.mode === "required" && field.missing);
  const missingRequired = fields.filter(field => field.mode === "required" && field.missing && isContact(field.field)).map(field => field.field as ContactKind);
  const challenge: FlowChallenge | null = details.challenge;
  // A detail is still being added when it is still missing: a code that went to a detail which is now there is done.
  const challengeFor = challenge && fields.some(field => field.field === challenge.channel && field.missing) ? challenge.channel : null;
  const addKind: ContactKind | null = challengeFor ?? (adding && fields.some(field => field.field === adding && field.missing) ? adding : missingRequired[0] ?? null);
  const codeMode = !!challenge && !changing && challengeFor === addKind && !!addKind;
  const addingRequired = !!addKind && missingRequired.includes(addKind);
  // A request for additional information gets its own heading.
  const asksAgain = fields.some(field => field.new) && fields.some(field => !field.new);
  const first = details.index === 0;
  const last = details.index >= details.count - 1;
  const title = details.title?.trim() || defaultTitle(details, fields, app, asksAgain);
  const options = fields.filter(field => field.mode === "optional" && !field.missing);
  const all = options.every(field => ticked.has(field.field));
  const description = details.subtitle?.trim() || (options.some(field => field.previously_granted)
    ? "Select the details you want to keep sharing." : undefined);
  // The last page of a flow with a review page goes there first: nothing is shared until the Carbon approves it.
  const continueLabel = details.continue_label?.trim() || (details.review_next ? "Review" : last ? "Share and continue" : "Continue");
  const locked = !!pending;

  const toggle = (field: ContactField, on: boolean) => {
    setBlocked(null);
    setTicked(current => {
      const next = new Set(current);
      if (on) next.add(field);
      else next.delete(field);
      return next;
    });
  };

  /** A failure about the account goes to the alert (with its fix); anything else stays by the field that caused it. */
  const routed = (failure: ActionResult): ActionResult => {
    if (failure && ACCOUNT_GONE.has(failure.code)) {
      errors.fail(failure);
      return null;
    }
    return failure;
  };
  const send = async (kind: ContactKind, value: string, country?: string) => {
    errors.begin();
    setBlocked(null);
    const failure = kind === "email" ? await ctl.detailsAddEmail(value) : await ctl.detailsAddPhone(value, country);
    if (!failure) {
      setLastValue({ kind, value });
      setChanging(false);
    }
    return routed(failure);
  };
  const verify = async (code: string) => {
    errors.begin();
    const failure = routed(await ctl.detailsVerify(code));
    if (!failure) {
      setAdding(null);
      setChanging(false);
    }
    return failure;
  };
  const resend = async () => {
    errors.begin();
    return routed(await ctl.resend());
  };

  const act = async (kind: "continue" | "back" | "cancel" | "switch", call: () => Promise<ActionResult>) => {
    setProblem(null);
    setBlocked(null);
    errors.begin();
    setPending(kind);
    const failure = await call();
    // On success the card moves on; the buttons stay busy until it does.
    if (!failure) return;
    setPending(null);
    if (ACCOUNT_GONE.has(failure.code)) errors.fail(failure);
    else setProblem(failure);
  };

  const shared = () => fields.filter(field => field.mode === "optional" && !field.missing && ticked.has(field.field)).map(field => field.field);

  const proceed = () => {
    if (missingRequired.length) {
      // Nothing to ask the server yet: say what is missing and take the Carbon to it.
      setBlocked(`${app} needs ${listOf(missingRequired)} on your account to continue. Add it above.`);
      firstField(adder.current)?.focus();
      return;
    }
    if (asksBorn) {
      const wrong = birthDateProblem(born);
      setBornError(wrong);
      setReturning(false);
      if (wrong) bornField.current?.focus();
      else setChecking(true);
      return;
    }
    void act("continue", () => ctl.detailsContinue(shared()));
  };
  const back = () => {
    setChecking(false);
    setReturning(true);
  };
  const giveBorn = async (dob: string) => {
    setProblem(null);
    setBlocked(null);
    errors.begin();
    setPending("continue");
    const failure = await ctl.detailsGiveDob(dob, shared());
    if (!failure) return;
    setPending(null);
    back();
    if (ACCOUNT_GONE.has(failure.code)) errors.fail(failure);
    else if (failure.fields.dob) setBornError(failure.fields.dob);
    else setProblem(failure);
  };

  const bornOn = checking ? birthDateOf(born) : null;
  if (bornOn) return <BirthDateCheck dob={bornOn} pending={pending === "continue"} onConfirm={() => void giveBorn(bornOn)} onChange={back} />;

  const profileValue = account ? `${account.display_name}${account.id ? `, ${account.id}` : ""}` : null;

  return (
    <>
      {details.count > 1 ? <PageProgress index={details.index} count={details.count} /> : null}
      <StepHeading title={title} description={description} noFocus={returning || (codeMode && fine)} />
      <FlowAlert error={errors.current} app={app} onSwitch={() => ctl.switchAccount()} />
      {(first && account) || options.length ? (
        <div className={styles.shareToolbar}>
          {first && account ? (
            <Button variant="link" size="sm" loading={pending === "switch"} disabled={locked && pending !== "switch"} onClick={() => void act("switch", () => ctl.switchAccount())}>Switch Account</Button>
          ) : null}
          {options.length ? (
            <Button variant="link" size="sm" disabled={locked} onClick={() => setTicked(new Set(all ? [] : options.map(item => item.field)))}>
              {all ? "Deselect all" : "Select all"}
            </Button>
          ) : null}
        </div>
      ) : null}
      <ul data-sq="surface" className={styles.shareList} aria-label={`Details shared with ${app}`}>
        {first && profileValue ? (
          <li className={styles.shareRow} data-field="profile" data-required="">
            <Checkbox checked disabled aria-label={DETAIL_LABEL.profile} />
            <span className={styles.shareText}>
              <span className={styles.shareLabel}>{profileValue}</span>
              <span className={styles.shareValue}>{DETAIL_LABEL.profile}</span>
            </span>
          </li>
        ) : null}
        {fields.map(field => (
          <DetailRow
            key={field.field}
            field={field}
            ticked={ticked.has(field.field)}
            onToggle={on => toggle(field.field, on)}
            disabled={locked}
            adding={addKind === field.field || (field.field === "dob" && asksBorn)}
            onAdd={isContact(field.field) && field.missing ? () => { setAdding(field.field as ContactKind); setChanging(false); setBlocked(null); } : undefined}
          />
        ))}
      </ul>
      {addKind ? (
        <div ref={adder} className={styles.adder} data-adding={addKind}>
          <div className={styles.adderHead}>
            <p className={styles.adderTitle}>{changing ? "Request a new code" : addingRequired ? `Add your ${DETAIL_NAME[addKind]}` : `Add ${A_DETAIL[addKind]}`}</p>
            {codeMode ? <p className={styles.adderText}><CodeSent destination={challenge.destination} /></p> : null}
          </div>
          {/* The field and the code morph into each other, like the sign-in steps. */}
          <StepMorph view={codeMode ? `code:${addKind}` : `form:${addKind}`} order={["form", "code"]}>
            {view =>
              view.startsWith("code") && challenge ? (
                <div className={styles.stack}>
                  <CodeEntry
                    challenge={challenge}
                    verify={verify}
                    resend={resend}
                    aside={<Button variant="link" size="sm" onClick={() => setChanging(true)}>{challenge.channel === "email" ? "Use a Different Email" : "Use a Different Number"}</Button>}
                    submitLabel={challenge.channel === "email" ? "Add email" : "Add phone number"}
                  />
                </div>
              ) : (
                <div className={styles.stack}>
                  <ContactForm
                    kinds={[view.endsWith("phone") ? "phone" : "email"]}
                    initialEmail={lastValue?.kind === "email" ? lastValue.value : ""}
                    initialPhone={lastValue?.kind === "phone" ? lastValue.value : ""}
                    submitLabel="Send Code"
                    onSubmit={send}
                    autoFocus={fine && first && !challenge}
                    errorContext={{ app }}
                    kindsLabel="Add"
                  />
                  {changing && challenge ? <button type="button" className={styles.textButton} onClick={() => setChanging(false)}>Back to {challenge.destination}</button> : null}
                  {!addingRequired && !challengeFor ? <button type="button" className={styles.textButton} onClick={() => setAdding(null)}>Not now</button> : null}
                </div>
              )
            }
          </StepMorph>
        </div>
      ) : null}
      {asksBorn ? (
        <BirthDateQuestion ref={bornField} app={app} value={born} error={bornError} disabled={locked} onChange={next => { setBorn(next); setBornError(null); setReturning(false); }} />
      ) : null}
      <FieldNote text={blocked} tone="error" alert />
      <FlowAlert error={problem} app={app} onSwitch={() => ctl.switchAccount()} />
      <StepActions>
        {/* One primary action per page: while a detail is being added, adding it is the primary one. */}
        <Button variant={addKind ? "secondary" : "primary"} className={styles.wide} loading={pending === "continue"} disabled={locked && pending !== "continue"} onClick={proceed}>
          {continueLabel}
        </Button>
        {first ? (
          <Button variant="secondary" className={styles.wide} loading={pending === "cancel"} disabled={locked && pending !== "cancel"} onClick={() => void act("cancel", () => ctl.review(false))}>
            Cancel
          </Button>
        ) : (
          <>
            <Button variant="secondary" className={styles.wide} loading={pending === "back"} disabled={locked && pending !== "back"} onClick={() => void act("back", () => ctl.detailsBack())}>
              Back
            </Button>
            <button type="button" className={styles.textButton} disabled={locked} onClick={() => void act("cancel", () => ctl.review(false))}>
              {pending === "cancel" ? "Cancelling…" : "Cancel signing in"}
            </button>
          </>
        )}
      </StepActions>
    </>
  );
}

/** "Step 1 of 3" with a dot per page: done, current, still to come. */
export function PageProgress({ index, count }: { index: number; count: number }) {
  return (
    <div className={styles.pageProgress}>
      <span className={styles.pageDots} aria-hidden="true">
        {Array.from({ length: count }, (_, position) => (
          <span key={position} data-state={position < index ? "done" : position === index ? "current" : "next"} />
        ))}
      </span>
      <span className={styles.pageCount}>{`Step ${Math.min(index + 1, count)} of ${count}`}</span>
    </div>
  );
}

interface DetailRowProps {
  field: FlowDetailField;
  ticked: boolean;
  onToggle: (on: boolean) => void;
  disabled: boolean;
  /** This row's detail is being added below the list. */
  adding: boolean;
  /** Opens the adder for this missing email or phone. */
  onAdd?: () => void;
}

function DetailRow({ field, ticked, onToggle, disabled, adding, onAdd }: DetailRowProps) {
  const id = useId();
  const label = field.label?.trim() || DETAIL_LABEL[field.field];
  const required = field.mode === "required";
  const unavailable = field.missing || disabled || required;
  return (
    <li className={styles.shareRow} data-field={field.field} data-required={required ? "" : undefined}
      data-optional={required ? undefined : ""} data-missing={field.missing || undefined}>
      <span className={styles.shareCheck}>
        <Checkbox id={id} checked={required || ticked} disabled={unavailable}
          aria-label={label} onCheckedChange={next => onToggle(next === true)} />
      </span>
      <label htmlFor={id} className={styles.shareText} data-disabled={unavailable || undefined}>
        <span className={styles.shareLabel}>{detailValue(field.field, field.value) ?? label}</span>
        <span className={styles.shareValue}>{field.missing ? (adding ? "Add below" : "Not added") : label}</span>
      </label>
      {onAdd && !adding ? <Button variant="ghost" size="sm" onClick={onAdd} disabled={disabled} aria-label={`Add ${A_DETAIL[field.field]}`}>Add</Button> : null}
    </li>
  );
}
