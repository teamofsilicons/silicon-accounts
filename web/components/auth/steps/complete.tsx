"use client";

/**
 * complete (and failed): the flow is done and `redirect_to` says where the browser goes: back to the app with a code,
 * or with `error=access_denied` after Cancel, or with `error=login_required` for a `prompt=none` that could not sign
 * in silently. A successful handoff holds for 1.5 seconds after the last lock closes.
 *
 * A code works once, so the page goes there once: coming back to a finished flow (the back button) shows a link to
 * the app instead of sending the spent code again. Only addresses that are safe to open (http(s), or a native app's
 * reverse-domain scheme) are ever followed.
 */
import { useCallback, useEffect, useRef, useState, type MouseEvent } from "react";
import { useReducedMotion } from "motion/react";
import { ArrowRight } from "lucide-react";
import { Handoff, prepareHandoff } from "./handoff";
import { ButtonLink } from "@/components/foundation/button-link";
import { appHome, destinationName, type FrameApp, markRedirected, redirectError, safeRedirect, wasRedirected, type HostedFlow } from "../flow/model";
import { StepHeading } from "../flow/parts";
import { StepActions } from "../flow/hosted-frame";
import styles from "../flow/flow.module.css";

export type Completion = Pick<HostedFlow, "id" | "prompt" | "step" | "redirect_to" | "shared_scopes"> & {
  app: FrameApp & { homepage_url?: string | null };
  recipients?: readonly FrameApp[];
};

export interface CompleteProps {
  flow: Completion;
  /** An address that goes on to `redirect_to` itself, for a sign-in the backend finished (sessionReturnUrl). */
  through?: string;
}

export function Complete({ flow, through }: CompleteProps) {
  const reduce = !!useReducedMotion();
  const redirectTo = safeRedirect(flow.redirect_to);
  const leaveTo = redirectTo && (through ?? redirectTo);
  const failure = redirectError(redirectTo);
  const appName = destinationName(flow.app);
  // Decided once: a flow this browser already left for shows the way back instead of a second redirect.
  const [spent] = useState(() => wasRedirected(flow.id));
  const leaving = useRef(false);
  const redirectTimer = useRef<number | null>(null);
  // Clicking Continue and the timer share one claim. The document stays alive while the app loads,
  // so simply marking sessionStorage on click does not stop the scheduled second navigation.
  const claimRedirect = useCallback(() => {
    if (leaving.current || wasRedirected(flow.id)) return false;
    leaving.current = true;
    markRedirected(flow.id);
    if (redirectTimer.current !== null) window.clearTimeout(redirectTimer.current);
    return true;
  }, [flow.id]);
  const continueOnce = (event: MouseEvent<HTMLAnchorElement>) => {
    if (!claimRedirect()) event.preventDefault();
  };
  // prompt=none asked for no page at all, and a failed flow has nothing to show: go at once.
  // The interface proof still needs the user's app decision. Only the final decision shows success.
  const silent = flow.app.app_id.startsWith("interface:") || flow.step === "failed" || /(^|\s)none(\s|$)/.test(flow.prompt ?? "");

  const [count, setCount] = useState(0);
  const instant = silent || !!failure;
  const timeline = prepareHandoff(flow.shared_scopes ?? [], flow.recipients?.length);
  const { redirectAfter } = timeline;
  useEffect(() => {
    if (spent || !leaveTo) return;
    const countdown = instant || reduce ? [] : [3, 2, 1].map(n =>
      window.setTimeout(() => setCount(n), redirectAfter - n * 1000));
    redirectTimer.current = window.setTimeout(() => {
      if (claimRedirect()) window.location.replace(leaveTo);
    }, instant ? 0 : reduce ? 600 : redirectAfter);
    return () => {
      countdown.forEach(timer => window.clearTimeout(timer));
      if (redirectTimer.current !== null) window.clearTimeout(redirectTimer.current);
    };
  }, [spent, leaveTo, instant, reduce, redirectAfter, claimRedirect]);

  if (!leaveTo) {
    return <StepHeading title="Can’t return to the app" description="Check the sign-in link with the app’s support team." />;
  }

  if (spent) {
    const home = appHome(flow);
    return (
      <>
        <StepHeading title="Sign-in complete" description="This link has already been used." />
        {home ? (
          <StepActions>
            <ButtonLink href={home} external className={styles.wide}>
              <span className={styles.providerLabel}>Go to {appName} <ArrowRight size={16} strokeWidth={2} aria-hidden="true" /></span>
            </ButtonLink>
          </StepActions>
        ) : null}
      </>
    );
  }

  if (failure) {
    const declined = failure.error === "access_denied";
    return (
      <>
        <StepHeading
          title={declined ? "Nothing was shared" : `Returning to ${appName}`}
          description={declined ? `Returning to ${appName}.` : undefined}
          noFocus
        />
        <StepActions>
          <ButtonLink href={leaveTo} external variant="secondary" className={styles.wide} onClick={continueOnce}>{`Back to ${appName}`}</ButtonLink>
        </StepActions>
      </>
    );
  }

  if (silent) return <p className={styles.description} role="status">Continuing…</p>;
  return (
    <div className={styles.complete}>
      <Handoff reduce={reduce} app={flow.app} recipients={flow.recipients} timeline={timeline} />
      <StepHeading
        title={`Securely signed into ${flow.app.name}`}
        description={<>Taking you to {appName}{count ? ` in ${count}` : ""}</>}
        noFocus
      />
      <StepActions>
        <ButtonLink href={leaveTo} external variant="secondary" className={styles.wide} onClick={continueOnce}>
          {`Continue to ${appName}`}
        </ButtonLink>
      </StepActions>
    </div>
  );
}
