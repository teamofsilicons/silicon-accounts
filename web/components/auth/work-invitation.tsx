"use client";

/**
 * An org's invitation to a work account (/invite/…, from main's work accounts, 2026-11-03; on the hosted flow's design
 * 2026-11-13). In the hosted frame like every sign-in page, with the flow's heading, alert and form spacing:
 *
 * - An invitation for an existing Carbon: what the work id will be, and "Sign In and Review Invitation" in Silicon
 *   Organizations.
 * - A new work account: its work id, "Send Verification Code" to the invited email, then the code (the flow's code
 *   boxes), name, date of birth (the sign-up page's question) and timezone (the timezone search Personal Info uses), and
 *   "Verify Email and Accept Work Account", which looks back at the date first and then hands the proof to Silicon
 *   Organizations in a POST. Who is too young for an account at all gets the page that says so.
 *
 * The words and behaviour are main's; only the look moved onto the redesign.
 */
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { useRouter } from "next/navigation";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Combobox } from "@teamofsilicons/silicon-ui/combobox";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { OtpInput } from "@teamofsilicons/silicon-ui/otp-input";
import { Alert } from "@teamofsilicons/silicon-ui/alert";
import { ButtonLink } from "@/components/foundation/button-link";
import type { BirthDateFieldHandle } from "@/components/foundation/birth-date/birth-date-field";
import { BirthDateCheck, BirthDateQuestion, TooYoung } from "./flow/birth-date";
import { HostedFrame, StepActions } from "./flow/hosted-frame";
import { FlowAlert, StepHeading } from "./flow/parts";
import { SILICON_ACCOUNTS } from "./flow/model";
import { ADDRESSES } from "@/lib/endpoints";
import { useWorkInvitation, useWorkInvitationAction } from "@/lib/query/work-invitations";
import { useMeta } from "@/lib/query/session";
import { ApiError } from "@/lib/api/errors";
import { birthDateOf, birthDateProblem, NO_BIRTH_DATE } from "@/lib/birth-date";
import { paths } from "@/lib/navigation";
import { timezoneOptions } from "@/lib/timezones";
import styles from "./flow/flow.module.css";

export function WorkInvitationPage({ ticket }: { ticket: string }) {
  const router = useRouter();
  const invite = useWorkInvitation(ticket);
  const meta = useMeta();
  const send = useWorkInvitationAction<{ challenge_id: string }, Record<string, never>>(ticket, "email-code");
  const verify = useWorkInvitationAction<
    { invitation_proof: string; invitation_id: string; return_to: string },
    { challenge_id: string; code: string; display_name: string; dob: string; timezone: string }
  >(ticket, "verify");
  const formId = useId();
  const [challenge, setChallenge] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  const [born, setBorn] = useState(NO_BIRTH_DATE);
  const [bornError, setBornError] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  /** Looked back at already: a wrong code doesn't ask about the same date again. */
  const [confirmed, setConfirmed] = useState<string | null>(null);
  const bornField = useRef<BirthDateFieldHandle>(null);
  const [returning, setReturning] = useState(false);
  useEffect(() => {
    if (returning) bornField.current?.focus();
  }, [returning]);
  const [timezone, setTimezone] = useState(() => Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC");
  const zones = useMemo(() => timezoneOptions(undefined, [timezone]), [timezone]);
  const [error, setError] = useState<ApiError | null>(null);
  const [verified, setVerified] = useState<{ invitation_proof: string; invitation_id: string; return_to: string } | null>(null);
  useEffect(() => {
    const blocked = (event: SecurityPolicyViolationEvent) => {
      if (event.effectiveDirective === "form-action")
        setError(new ApiError({
          status: 0,
          code: "handoff_blocked",
          message: "Your email was verified, but the browser blocked the handoff to your organization.",
          hint: "The site administrator must allow the configured Organizations origin. Your proof remains ready while this page is open.",
        }));
    };
    window.addEventListener("securitypolicyviolation", blocked);
    return () => window.removeEventListener("securitypolicyviolation", blocked);
  }, []);
  const data = invite.data;
  const orgsUrl = meta.data?.organizations_url ?? ADDRESSES.organizations;
  const reviewUrl = new URL("/auth/start", orgsUrl);
  reviewUrl.searchParams.set("switch", "1");
  reviewUrl.searchParams.set("return_to", `/invites/${encodeURIComponent(data?.invitation_id ?? "")}`);
  const handoff = (result: { invitation_proof: string; invitation_id: string }) => {
    const target = new URL("/auth/work-invite", new URL(orgsUrl));
    const form = document.createElement("form");
    form.method = "POST";
    form.action = target.toString();
    for (const [key, value] of Object.entries({ invitation_id: result.invitation_id, invitation_proof: result.invitation_proof })) {
      const input = document.createElement("input");
      input.type = "hidden";
      input.name = key;
      input.value = value;
      form.appendChild(input);
    }
    document.body.appendChild(form);
    form.submit();
  };
  const sendCode = () => void send.mutateAsync({}).then(result => setChallenge(result.challenge_id)).catch(() => {});
  const submit = () => {
    const wrong = birthDateProblem(born);
    setBornError(wrong);
    const dob = birthDateOf(born);
    if (!dob) bornField.current?.focus();
    else if (dob === confirmed) void accept(dob);
    else {
      setReturning(false);
      setChecking(true);
    }
  };
  const back = () => {
    setChecking(false);
    setReturning(true);
  };
  const accept = async (dob: string) => {
    if (!challenge) return;
    setError(null);
    try {
      const result = await verify.mutateAsync({ challenge_id: challenge, code, display_name: name, dob, timezone });
      setVerified(result);
      verify.reset();
      handoff(result);
    } catch (failure) {
      setChecking(false);
      setError(ApiError.from(failure));
    }
  };
  const problem = error ?? invite.error ?? send.error ?? verify.error;
  const tooYoung = problem?.code === "too_young" ? problem : null;
  const bornOn = checking ? birthDateOf(born) : null;
  const workId = data ? <span className={styles.identifier}>c:{data.handle}.{data.org.org_id}</span> : null;
  return (
    <HostedFrame app={SILICON_ACCOUNTS} site title="Your work account">
      {tooYoung ? (
        <div className={styles.stack}>
          <TooYoung minAge={Number(tooYoung.details.min_age)} retryAt={typeof tooYoung.details.retry_at === "string" ? tooYoung.details.retry_at : null} onLeave={() => router.push(paths.home)} />
        </div>
      ) : bornOn ? (
        <div className={styles.stack}>
          <BirthDateCheck dob={bornOn} pending={verify.isPending} onConfirm={() => { setConfirmed(bornOn); void accept(bornOn); }} onChange={back} />
        </div>
      ) : <div className={styles.stack}>
        <StepHeading
          noFocus={returning}
          title={data ? `Join ${data.org.name}` : "Organization invitation"}
          description={
            data?.needs_link
              ? "Sign in with the invited Carbon account, then review the new work account and its linking notice."
              : data
                ? "Create only the work account your organization invited you to. You can add a personal account later."
                : "Review your invitation to a separate organization work account."
          }
        />
        <FlowAlert error={problem ?? null} title="This could not be completed" app={SILICON_ACCOUNTS.name} />
        {!data && !invite.error ? (
          <p className={styles.note} role="status">Loading your invitation…</p>
        ) : data?.needs_link ? (
          <>
            <p className={styles.invitationText}>This invitation is for an existing Carbon account. Sign in with the account that was invited, even if you are currently using a different account.</p>
            <p className={styles.invitationText}>Your work ID will be {workId}. Before accepting, you will review how it links to your invited account. Their apps and history stay separate. Your date of birth goes along into your work account. Nobody at {data.org.name} can see it.</p>
            <StepActions>
              <ButtonLink href={reviewUrl.toString()} external className={styles.wide}>Sign In and Review Invitation</ButtonLink>
            </StepActions>
          </>
        ) : data ? (
          <>
            <p className={styles.invitationText}>Your work ID: {workId}</p>
            {verified ? (
              <>
                <Alert tone="success" title="Email verified">Your work account is ready to be accepted.</Alert>
                <StepActions>
                  <Button className={styles.wide} onClick={() => handoff(verified)}>Continue to Your Organization</Button>
                </StepActions>
              </>
            ) : !challenge ? (
              <>
                <p className={styles.invitationText}>We will send a verification code to {data.email ?? "the invited email"}.</p>
                <StepActions>
                  <Button className={styles.wide} loading={send.isPending} onClick={sendCode}>Send Verification Code</Button>
                </StepActions>
              </>
            ) : (
              <form id={formId} className={styles.form} onSubmit={event => { event.preventDefault(); submit(); }}>
                <OtpInput label="Enter 6-digit code" length={6} value={code} onChange={setCode} autoFocus />
                <Input label="Display name" autoComplete="name" value={name} onChange={event => setName(event.target.value)} required maxLength={100} />
                <BirthDateQuestion ref={bornField} value={born} error={bornError} help={`It goes into your work account. Nobody at ${data.org.name} can see it.`} onChange={next => { setBorn(next); setBornError(null); setReturning(false); }} />
                <Combobox label="Timezone" options={zones} value={timezone} onValueChange={setTimezone} placeholder="Search a city or an offset" />
                <StepActions>
                  <Button type="submit" form={formId} className={styles.wide} loading={verify.isPending} disabled={code.length !== 6 || !name.trim() || !timezone}>Verify Email and Accept Work Account</Button>
                </StepActions>
                <Button type="button" variant="ghost" loading={send.isPending} onClick={sendCode}>Resend Code</Button>
              </form>
            )}
          </>
        ) : null}
      </div>}
    </HostedFrame>
  );
}
