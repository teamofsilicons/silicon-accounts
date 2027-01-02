"use client";

/**
 * /device: approve a terminal sign-in (the device flow). `silicon-accounts login`, or an app's own command-line tool,
 * prints a code and this address; a signed-in Carbon opens it, checks that the code matches the terminal, sees which
 * app is asking and what it will see, and approves or denies. Signed out, the page first sends the visitor to sign in
 * and comes back here with the code. An app's tool is shown in the app's own look (its branding, logo and name, with
 * "Powered by Silicon Accounts"); the silicon-accounts CLI's sign-in in the Silicon Accounts look.
 *
 *   GET  /v1/device/{user_code}           what is asking (client label, the app and its scopes, times, status)
 *   POST /v1/device/{user_code}/approve   the CLI's next poll receives tokens for this Carbon
 *   POST /v1/device/{user_code}/deny      the CLI's next poll gets access_denied
 */
import { useEffect, useId, useState, type FormEvent } from "react";
import { useRouter, useSearchParams } from "next/navigation";
import { Alert } from "@teamofsilicons/silicon-ui/alert";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { ApiError } from "@/lib/api/errors";
import type { AccountSummary, DeviceRequest } from "@/lib/api/types";
import { paths } from "@/lib/navigation";
import { useDecideDevice, useDeviceRequest } from "@/lib/query/auth";
import { useUpdateProfile } from "@/lib/query/account";
import { useSession } from "@/lib/query/session";
import { BirthDateStep, TooYoung } from "./flow/birth-date";
import { describe } from "./flow/errors";
import { useHydrated, useNow } from "./flow/hooks";
import { HostedFrame, StepActions } from "./flow/hosted-frame";
import { SILICON_ACCOUNTS, type FrameApp } from "./flow/model";
import { StepMorph } from "./flow/morph";
import { AccountRow, StepHeading, SuccessMark } from "./flow/parts";
import { ArrivalScope, LoadingCard } from "./flow/problem";
import flow from "./flow/flow.module.css";
import styles from "./device.module.css";

/** `wdjb mjht`, `WDJBMJHT` → `WDJB-MJHT`; null when it cannot be a code (8 letters and digits). */
export function normalizeUserCode(input: string): string | null {
  const raw = input.toUpperCase().replace(/[^A-Z0-9]/g, "");
  return raw.length === 8 ? `${raw.slice(0, 4)}-${raw.slice(4)}` : null;
}

/** What the visitor types, shaped as they type: letters and digits, a dash after four. */
function shapeTyping(input: string): string {
  const raw = input.toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, 8);
  return raw.length > 4 ? `${raw.slice(0, 4)}-${raw.slice(4)}` : raw;
}

/** What each scope an app's tool asks for lets it see, in the Carbon's words (openid comes with the profile). */
const SCOPE_WORDS: Record<string, string> = {
  profile: "Your name, id, uuid and profile photo",
  email: "Your email address",
  phone: "Your phone number",
  dob: "Your date of birth",
  timezone: "Your timezone",
  offline_access: "Staying signed in until you sign it out",
};

/** The lines "What it will see" lists: the profile first, unknown scopes as they are named. */
export function scopeLines(scopes: readonly string[] | undefined): string[] {
  const list = scopes?.length ? scopes : ["profile"];
  const wanted = new Set(list.filter(scope => scope !== "openid"));
  wanted.add("profile");
  const order = ["profile", "email", "phone", "dob", "timezone", "offline_access"];
  const known = order.filter(scope => wanted.has(scope)).map(scope => SCOPE_WORDS[scope]!);
  const unknown = [...wanted].filter(scope => !order.includes(scope)).map(scope => `Its "${scope}" access`);
  return [...known, ...unknown];
}

/** The app an app's own tool signs into (null for the silicon-accounts CLI, whose sign-in is first party). */
export function deviceApp(request: DeviceRequest | null | undefined): FrameApp | null {
  const app = request?.app;
  if (!app || request?.first_party) return null;
  return { app_id: app.app_id, name: app.name, logo_url: app.logo_url ?? null, logo_dark_url: app.logo_dark_url ?? null, branding: app.branding ?? null, copy: app.copy ?? null };
}

/** The app waits for a date of birth and nothing else, so this page can ask for it. */
function needsOnlyBorn(error: ApiError | null): boolean {
  const missing = error?.code === "requirements_missing" ? error.details.missing : null;
  return Array.isArray(missing) && missing.length === 1 && missing[0] === "dob";
}

const supportOf = (error: ApiError | null) => (typeof error?.details.support_email === "string" ? error.details.support_email : null);

const VIEWS = ["loading", "enter", "review", "born", "too-young", "approved", "already-approved", "denied", "expired", "used", "unknown", "failed", "silicon", "offline"] as const;

export function Device() {
  const hydrated = useHydrated();
  if (!hydrated) {
    return (
      <HostedFrame app={SILICON_ACCOUNTS} site title="Approve this sign-in" busy>
        <LoadingCard shape="device" label="Loading the sign-in request" />
      </HostedFrame>
    );
  }
  return (
    <ArrivalScope>
      <DeviceApproval />
    </ArrivalScope>
  );
}

function DeviceApproval() {
  const router = useRouter();
  const search = useSearchParams();
  const { status, session, error: sessionError, refetch } = useSession();
  const account = session?.account ?? null;
  const code = normalizeUserCode(search.get("code") ?? "");
  const formId = useId();
  const [typed, setTyped] = useState(() => shapeTyping(search.get("code") ?? ""));
  const [typedError, setTypedError] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<{ code: string; approved: boolean } | null>(null);
  const [actionError, setActionError] = useState<ApiError | null>(null);
  // Every second: the review turns into "This code expired" the moment the code runs out.
  const now = useNow(1000);
  const request = useDeviceRequest(status === "signed_in" && account?.kind === "carbon" && code ? code : null);
  const decide = useDecideDevice();
  const profile = useUpdateProfile();
  const acting = decide.isPending ? (decide.variables?.approve ? "approve" : "deny") : null;

  useEffect(() => {
    document.title = "Approve this sign-in · Silicon Accounts";
  }, []);

  // Signed out: sign in first, then come back to this exact page (code included).
  useEffect(() => {
    if (status !== "signed_out") return;
    router.replace(`${paths.signIn}?return_to=${encodeURIComponent(window.location.pathname + window.location.search)}`);
  }, [status, router]);

  const submitCode = (event: FormEvent) => {
    event.preventDefault();
    const normalized = normalizeUserCode(typed);
    if (!normalized) {
      setTypedError("Enter the 8 letters and digits your terminal shows, like WDJB-MJHT.");
      return;
    }
    setTypedError(null);
    setActionError(null);
    router.replace(`${paths.device}?code=${encodeURIComponent(normalized)}`);
  };

  const answer = async (approve: boolean) => {
    if (!code || decide.isPending) return;
    setActionError(null);
    try {
      await decide.mutateAsync({ userCode: code, approve });
      setOutcome({ code, approved: approve });
    } catch (raw) {
      // The code changed under us (expired, used elsewhere): the request is read again and shows what it is now.
      setActionError(ApiError.from(raw));
    }
  };

  /** The app needs a date of birth nobody gave: kept in the account, then the sign-in is approved as asked. */
  const giveBorn = async (dob: string) => {
    try {
      await profile.mutateAsync({ dob });
    } catch (raw) {
      return ApiError.from(raw);
    }
    await answer(true);
    return null;
  };

  const enterAnother = () => {
    setTyped("");
    setOutcome(null);
    setActionError(null);
    router.replace(paths.device);
  };

  const switchAccount = () => router.push(`${paths.signIn}?prompt=login&return_to=${encodeURIComponent(window.location.pathname + window.location.search)}`);

  const failure = request.error ? ApiError.from(request.error) : null;
  const req = request.data ?? null;
  const expiresAt = req ? Date.parse(req.expires_at) : NaN;
  /**
   * The code ran out while this page was open. The request still reads "pending" (it is not read again), but approving
   * it can only fail now: the clock says what the server would.
   */
  const ranOut = Number.isFinite(expiresAt) && now > 0 && now >= expiresAt;
  const view: (typeof VIEWS)[number] = (() => {
    if (status === "loading" || status === "signed_out") return "loading";
    if (status === "error") return "offline";
    if (account?.kind === "silicon") return "silicon";
    if (!code) return "enter";
    if (outcome && outcome.code === code) return outcome.approved ? "approved" : "denied";
    if (failure) {
      if (failure.code === "device_code_not_found") return "unknown";
      if (failure.code === "device_code_expired") return "expired";
      if (failure.code === "device_code_used") return "used";
      return "failed";
    }
    switch (request.data?.status) {
      case "pending":
        if (ranOut) return "expired";
        if (actionError?.code === "too_young") return "too-young";
        return needsOnlyBorn(actionError) ? "born" : "review";
      // Answered before this page did anything: say so without claiming it was this Carbon's doing (the code says
      // nothing about who approved it).
      case "approved":
        return "already-approved";
      case "denied":
        return "denied";
      case "consumed":
        return "used";
      case "expired":
        return "expired";
      default:
        return "loading";
    }
  })();

  const signedInAs = account ? <SignedInAs account={account} onSwitch={switchAccount} /> : null;
  // An app's own tool: the page takes the app's look and names it; the silicon-accounts CLI keeps ours.
  const app = deviceApp(req);
  const os = req?.device_os;
  const platform = os === "macos" ? "macOS" : os === "linux" ? "Linux" : os === "windows" ? "Windows" : os;
  const again = "Start sign-in again in your terminal to get a new code.";

  const render = (current: string) => {
    switch (current) {
      case "enter":
        return (
          <>
            <StepHeading title="Connect your terminal" />
            <form id={formId} className={flow.form} noValidate onSubmit={submitCode}>
              <Input
                label="Code from your terminal"
                value={typed}
                placeholder="XXXX-XXXX"
                autoComplete="one-time-code"
                autoCapitalize="characters"
                spellCheck={false}
                maxLength={9}
                className={styles.codeInput}
                onChange={event => {
                  setTyped(shapeTyping(event.currentTarget.value));
                  setTypedError(null);
                }}
                error={typedError ?? undefined}
              />
              <StepActions>
                <Button type="submit" form={formId} className={flow.wide}>Continue</Button>
              </StepActions>
            </form>
            {signedInAs}
          </>
        );
      case "review":
        return req ? (
          <>
            <StepHeading title="Approve this sign-in" />
            <div data-sq="surface" className={styles.codeCard}>
              <span className={styles.codeLabel}>Check that your terminal shows</span>
              <span className={styles.code} aria-label={`Code ${req.user_code.split("").join(" ")}`}>{req.user_code}</span>
            </div>
            <dl className={styles.facts}>
              <div><dt>Device</dt><dd dir="auto">{req.client_label || "Not provided"}</dd></div>
              <div><dt>Operating system</dt><dd dir="auto">{platform || "Not provided"}</dd></div>
              <div><dt>Time zone</dt><dd dir="auto">{req.device_timezone || "Not provided"}</dd></div>
              <div><dt>Signing in to</dt><dd>{app?.name ?? "Silicon Accounts"}</dd></div>
            </dl>
            {app ? (
              <section className={styles.sees} aria-labelledby="device-sees">
                <h2 id="device-sees" className={styles.seesTitle}>{app.name} will see</h2>
                <ul className={styles.seesList}>
                  {scopeLines(req.scopes).map(line => <li key={line}>{line}</li>)}
                </ul>
              </section>
            ) : null}
            {signedInAs}
            {actionError ? <Alert tone="danger" title="That did not go through" data-error-code={actionError.code}>{describe(actionError) ?? ""}</Alert> : null}
            <StepActions>
              <Button className={flow.wide} loading={acting === "approve"} disabled={acting === "deny"} onClick={() => void answer(true)}>Approve Sign-In</Button>
              <Button variant="soft" className={flow.wide} loading={acting === "deny"} disabled={acting === "approve"} onClick={() => void answer(false)}>Deny</Button>
            </StepActions>
          </>
        ) : <LoadingCard shape="device" label="Loading the sign-in request" />;
      case "born":
        return <BirthDateStep app={app?.name ?? "This app"} onGive={giveBorn} onCancel={() => void answer(false)} cancelLabel="Deny" />;
      case "too-young":
        return <TooYoung minAge={Number(actionError?.details.min_age)} app={app?.name ?? "This app"} support={supportOf(actionError)} id={account?.id} pending={acting === "deny"} onLeave={() => void answer(false)} />;
      case "approved":
        // Only after this page's own approval: then the terminal signs in as exactly this account.
        return (
          <div className={flow.complete}>
            {account ? <SuccessMark name={account.display_name} photo={account.pfp_url} /> : null}
            <StepHeading
              title="Your terminal is signed in"
              description={<>Return to your terminal{account?.id ? <> as <span className={flow.identifier}>{account.id}</span></> : null}.</>}
            />
          </div>
        );
      case "already-approved":
        return (
          <>
            <StepHeading
              title="This sign-in was already approved"
              description={again}
            />
            <StepActions>
              <Button variant="secondary" className={flow.wide} onClick={enterAnother}>Enter Another Code</Button>
            </StepActions>
          </>
        );
      case "denied":
        return (
          <>
            <StepHeading title="Sign-in denied" description="This code can no longer be used." />
            <StepActions>
              <Button variant="secondary" className={flow.wide} onClick={enterAnother}>Enter Another Code</Button>
            </StepActions>
          </>
        );
      case "expired":
        return (
          <>
            <StepHeading title="This code expired" description={again} />
            <StepActions>
              <Button variant="secondary" className={flow.wide} onClick={enterAnother}>Enter Another Code</Button>
            </StepActions>
          </>
        );
      case "used":
        return (
          <>
            <StepHeading title="This code was already used" description={again} />
            <StepActions>
              <Button variant="secondary" className={flow.wide} onClick={enterAnother}>Enter Another Code</Button>
            </StepActions>
          </>
        );
      case "unknown":
        return (
          <>
            <StepHeading title={`No sign-in uses ${code ?? "that code"}`} description="Check the code in your terminal and try again." />
            <StepActions>
              <Button variant="secondary" className={flow.wide} onClick={enterAnother}>Enter the Code Again</Button>
            </StepActions>
          </>
        );
      case "silicon":
        return <StepHeading title="Sign in with a personal account" description="To use a Silicon, sign in directly in your terminal." />;
      case "offline":
      case "failed": {
        const problem = current === "offline" ? sessionError : failure;
        return (
          <>
            <StepHeading title={current === "offline" ? "Silicon Accounts is unreachable" : "This sign-in request could not be loaded"} description={describe(problem) ?? "Check your connection, then try again."} />
            <StepActions>
              <Button className={flow.wide} onClick={() => (current === "offline" ? refetch() : void request.refetch())}>Try Again</Button>
            </StepActions>
          </>
        );
      }
      default:
        return <LoadingCard shape="device" label="Loading the sign-in request" />;
    }
  };

  return (
    app ? (
      <HostedFrame app={app} title={`Sign in to ${app.name}`} hideName step={view}>
        <StepMorph view={view} order={VIEWS}>{render}</StepMorph>
      </HostedFrame>
    ) : (
      <HostedFrame app={SILICON_ACCOUNTS} site title="Approve this sign-in" step={view}>
        <StepMorph view={view} order={VIEWS}>{render}</StepMorph>
      </HostedFrame>
    )
  );
}

/** Who approves: the signed-in Carbon, with a way to switch. */
function SignedInAs({ account, onSwitch }: { account: AccountSummary; onSwitch: () => void }) {
  return <AccountRow account={account} size="sm" action={<Button variant="ghost" size="sm" onClick={onSwitch}>Not You?</Button>} />;
}
