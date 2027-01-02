"use client";

import { useEffect, useEffectEvent, useId, useRef, useState } from "react";
import { useRouter } from "next/navigation";
import { ChevronDown } from "lucide-react";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Checkbox } from "@teamofsilicons/silicon-ui/checkbox";
import { AppMark } from "@/components/account/parts/app-mark";
import { DecodedImageProvider } from "@/components/foundation/ready-image";
import { Complete, type Completion } from "./steps/complete";
import { ApiError } from "@/lib/api/errors";
import { useUpdateProfile } from "@/lib/query/account";
import { useSession } from "@/lib/query/session";
import { useInterfaceAuth, type InterfaceFlow } from "@/lib/query/interface-auth";
import { BirthDateStep, TooYoung } from "./flow/birth-date";
import { HostedFrame, StepActions } from "./flow/hosted-frame";
import { safeRedirect } from "./flow/model";
import { AccountRow, StepHeading } from "./flow/parts";
import { LoadingCard } from "./flow/problem";
import flowStyles from "./flow/flow.module.css";

const REQUIRED = ["interface_id", "redirect_uri", "state", "code_challenge", "code_challenge_method"] as const;

type App = InterfaceFlow["apps"][number];
// A missing key excludes an app. An empty array grants its required fields only.
type Selection = Record<string, string[]>;
const selectAll = (apps: App[]): Selection => Object.fromEntries(apps.map(app => [app.app_id, app.optional_scopes]));
const ACTION: Record<string, string> = {
  "account_profile.write": "Edit your account profile",
  "silicons.manage": "Create and manage your Silicons",
};
const FIELD: Record<string, string> = {
  profile: "Name, Carbon ID and photo", dob: "Date of birth", email: "Email", phone: "Phone number", timezone: "Time zone",
};

function AppPermissions({ app, selected, change, pending }: {
  app: App; selected?: string[]; change: (values?: string[]) => void; pending: boolean;
}) {
  const checkId = useId();
  const nameId = useId();
  const permissionsId = useId();
  const [open, setOpen] = useState(false);
  const enabled = selected !== undefined;
  const all = selected?.length === app.optional_scopes.length;
  const scopes = [...app.scopes, ...app.optional_scopes];
  const visibleScopes = open ? scopes : scopes.filter(scope => ACTION[scope]);
  const description = app.description?.trim();
  const summary = enabled ? [...app.scopes, ...selected]
    .filter(key => !ACTION[key])
    .map(key => key === "profile" ? "Name, ID, photo" : key === "phone" ? "phone" : FIELD[key]?.toLowerCase() ?? key)
    .join(", ") : "";
  const permission = (scope: string) => {
    const locked = app.scopes.includes(scope);
    const label = ACTION[scope] ?? FIELD[scope] ?? scope;
    return (
      <label className={flowStyles.permission} key={scope}>
        <Checkbox checked={enabled && (locked || selected.includes(scope))} disabled={pending || locked}
          aria-label={label + " · " + app.name} onCheckedChange={on => change(on ? [...(selected ?? []), scope] : selected?.filter(item => item !== scope))} />
        <span>{label}</span>
      </label>
    );
  };
  return (
    <li className={flowStyles.appItem}>
      <div className={flowStyles.shareRow}>
        <Checkbox id={checkId} checked={!enabled ? false : all ? true : "indeterminate"} aria-label={app.name} disabled={pending}
          onCheckedChange={() => change(enabled ? undefined : app.optional_scopes)} />
        <label className={flowStyles.appIdentity} htmlFor={checkId}>
          <AppMark app={app} size={44} decorative />
          <span className={flowStyles.shareText}>
            <span className={flowStyles.shareLabel} id={nameId} title={app.name}>{app.name}</span>
            {description && description !== app.name ? <span className={flowStyles.shareValue} title={description}>{description}</span> : null}
            {summary ? <span className={flowStyles.shareValue} title={summary}>{summary}</span> : null}
          </span>
        </label>
        <Button variant="ghost" size="sm" aria-expanded={open} aria-controls={visibleScopes.length ? permissionsId : undefined}
          aria-label={"Permissions for " + app.name} onClick={() => setOpen(!open)}>
          <ChevronDown size={16} className={flowStyles.chevron} />
        </Button>
      </div>
      {visibleScopes.length ? (
        <div className={flowStyles.permissions} id={permissionsId} role="group" aria-labelledby={nameId}>
          {open && app.optional_scopes.length ? (
            <label className={flowStyles.permission}>
              <Checkbox aria-label={"Select all for " + app.name} checked={all ? true : selected?.length ? "indeterminate" : false}
                disabled={pending} onCheckedChange={on => change(on ? app.optional_scopes : [])} />
              <span>Select all</span>
            </label>
          ) : null}
          {visibleScopes.map(permission)}
        </div>
      ) : null}
    </li>
  );
}

export function InterfaceAuthorize({ query }: { query: Record<string, string> }) {
  const router = useRouter();
  const { status, session } = useSession();
  const { start, decide } = useInterfaceAuth();
  const profile = useUpdateProfile();
  const [flow, setFlow] = useState<InterfaceFlow | null>(null);
  const [actionError, setError] = useState<ApiError | null>(null);
  const initialError = query.proof_error === "storage"
    ? new ApiError({ status: 0, code: "storage_unavailable", message: "Allow site storage in your browser and try again." })
    : status === "error"
    ? new ApiError({ status: 0, code: "session_error", message: "Reload this page to try again." })
    : REQUIRED.some(key => !query[key]) || (!!query.method && !["google", "apple"].includes(query.method))
      ? new ApiError({ status: 400, code: "invalid_request", message: "This link is incomplete. Start again from the app." })
      : null;
  const error = actionError ?? initialError;
  const [selected, setSelected] = useState<Selection>({});
  const [completion, setCompletion] = useState<Completion | null>(null);
  const [pending, setPending] = useState(false);
  const started = useRef(false);
  const target = query.redirect_uri ?? "";
  const proofKey = `silicon-accounts:interface-proof:${query.interface_id}:${query.state}`;
  const returnTo = `/interface-authorize?${new URLSearchParams(Object.fromEntries(REQUIRED.map(key => [key, query[key] ?? ""]))).toString()}`;
  const signInPath = (force: boolean) => {
    const binding = JSON.stringify({ interface_id: query.interface_id, redirect_uri: query.redirect_uri, state: query.state, code_challenge: query.code_challenge });
    const params = new URLSearchParams({ return_to: returnTo, interface_id: query.interface_id, interface_request: binding });
    if (query.method) { params.set("method", query.method); params.set("prompt", "login"); }
    else if (force) params.set("prompt", "select_account");
    return `/sign-in?${params.toString()}`;
  };

  const finish = async (current: InterfaceFlow, approve: boolean) => {
    try {
      const manual = approve && current.consent_required;
      const result = await decide.mutateAsync({
        id: current.flow_id, approve, approved_app_ids: manual ? Object.keys(selected) : undefined,
        optional_scopes: manual ? selected : {},
      });
      const registered = new URL(target);
      const redirect = new URL(result.redirect_to);
      if (registered.origin !== redirect.origin || registered.pathname !== redirect.pathname || registered.protocol !== redirect.protocol) throw new Error("The return address did not match this sign-in.");
      if (!approve) { window.location.replace(redirect.toString()); return; }
      const apps = current.apps.filter(app => !manual || Object.hasOwn(selected, app.app_id));
      const scopes = apps.flatMap(app => [...app.scopes, ...(manual ? selected[app.app_id] ?? [] : [])]);
      setCompletion({
        id: current.flow_id, step: "complete", prompt: null, redirect_to: redirect.toString(),
        app: { ...current.interface, app_id: current.interface.interface_id },
        recipients: apps,
        shared_scopes: [...new Set([...(current.interface_scopes ?? []), ...scopes])],
      });
      setPending(false);
    } catch (reason) {
      setError(ApiError.from(reason));
      setPending(false);
    }
  };
  const choose = (approve: boolean) => {
    if (!flow) return;
    setPending(true);
    setError(null);
    void finish(flow, approve);
  };
  const begin = async () => {
    try {
      const body = Object.fromEntries(REQUIRED.map(key => [key, query[key]]));
      const proof = sessionStorage.getItem(proofKey);
      if (proof) body.signin_proof = proof;
      const current = await start.mutateAsync(body);
      if (proof) sessionStorage.removeItem(proofKey);
      setFlow(current);
      if (current.consent_required) setSelected(selectAll(current.apps));
      else { setPending(true); await finish(current, true); }
    } catch (reason) {
      const failure = ApiError.from(reason);
      if (failure.code === "interface_signin_required") { router.replace(signInPath(true)); return; }
      setError(failure);
    }
  };
  /** An app needs a date of birth nobody gave: it is asked for here, kept in the account, and the sign-in goes on. */
  const giveBorn = async (dob: string) => {
    try {
      await profile.mutateAsync({ dob });
    } catch (reason) {
      return ApiError.from(reason);
    }
    setError(null);
    setFlow(null);
    await begin();
    return null;
  };
  /** Too young: back to the Interface, which hears that the sign-in was declined. */
  const leave = (failure: ApiError) => {
    const back = safeRedirect(typeof failure.details.redirect_to === "string" ? failure.details.redirect_to : null);
    if (back) window.location.replace(back);
    else if (flow) choose(false);
    else router.replace("/");
  };
  const arrive = useEffectEvent(() => {
    if (started.current || status === "loading") return;
    if (query.proof_error === "storage" || status === "error" || REQUIRED.some(key => !query[key]) || (!!query.method && !["google", "apple"].includes(query.method))) return;
    started.current = true;
    if (status === "signed_out" || query.method) {
      router.replace(signInPath(false));
      return;
    }
    void begin();
  });
  // Start the server flow when the session loads; state changes only after network replies.
  // eslint-disable-next-line react-hooks/set-state-in-effect
  useEffect(() => { arrive(); }, [status]);

  const count = Object.keys(selected).length;
  const all = flow?.apps.every(app => Object.hasOwn(selected, app.app_id) && selected[app.app_id]?.length === app.optional_scopes.length);
  const frame = flow ? { app_id: flow.interface.interface_id, name: flow.interface.name, logo_url: flow.interface.logo_url, branding: flow.interface.branding } : null;
  const asking = typeof error?.details.app_name === "string" ? error.details.app_name : "This app";
  const title = flow ? `Sign in to ${flow.interface.name}` : "Sign in to an Interface";
  return (
    <HostedFrame app={frame} title={title} step={completion ? "complete" : error ? "error" : "review"} busy={pending || (!flow && !error)}>
      <DecodedImageProvider>
        {completion ? <Complete flow={completion} /> : !error && !flow?.consent_required ? <LoadingCard shape="interface" /> : error?.code === "required_detail_missing" && error.details.field === "dob" ? (
          <BirthDateStep key="born" app={asking} onGive={giveBorn} onCancel={() => leave(error)} />
        ) : error?.code === "too_young" ? (
          <div className={flowStyles.step}>
            <TooYoung minAge={Number(error.details.min_age)} app={asking} support={typeof error.details.support_email === "string" ? error.details.support_email : null}
              id={session?.account.id} pending={pending} onLeave={() => leave(error)} />
          </div>
        ) : error ? (
          <div className={flowStyles.step} role="alert">
            <StepHeading title="Couldn’t sign in" description={error.code === "invalid_signin_proof" ? "Please sign in again." : error.message} noFocus />
            <StepActions>
              {error.code === "required_detail_missing" ? (
                <Button className={flowStyles.wide} onClick={() => router.push(`/sign-in-methods?${new URLSearchParams({ return_to: returnTo }).toString()}`)}>Add the Required Detail</Button>
              ) : error.code === "invalid_signin_proof" ? (
                <Button className={flowStyles.wide} onClick={() => { sessionStorage.removeItem(proofKey); router.replace(signInPath(true)); }}>Start Sign-In Again</Button>
              ) : (
                <Button variant="secondary" className={flowStyles.wide} onClick={() => window.location.reload()}>Try Again</Button>
              )}
            </StepActions>
          </div>
        ) : flow ? (
          <div className={flowStyles.step}>
            <StepHeading title={`Continue to ${flow.interface.name}`} />
            {session ? <AccountRow account={session.account} size="sm" action={<Button variant="link" size="sm" disabled={pending} onClick={() => router.push(signInPath(true))}>Switch Account</Button>} /> : null}
            {flow.apps.length ? (
              <div className={flowStyles.appList}>
                <label className={flowStyles.permission}>
                  <Checkbox aria-label="Select all apps" checked={all ? true : count ? "indeterminate" : false}
                    disabled={pending} onCheckedChange={on => setSelected(on ? selectAll(flow.apps) : {})} />
                  <span>Select all apps</span>
                </label>
                <ul data-sq="surface" className={flowStyles.shareList} aria-label="Apps">
                  {flow.apps.map(app => (
                    <AppPermissions key={app.app_id} app={app} pending={pending}
                      selected={Object.hasOwn(selected, app.app_id) ? selected[app.app_id] : undefined}
                      change={values => setSelected(previous => {
                        const next = { ...previous };
                        if (values) next[app.app_id] = values;
                        else delete next[app.app_id];
                        return next;
                      })} />
                  ))}
                </ul>
              </div>
            ) : null}
            <StepActions>
              <Button className={flowStyles.wide} loading={pending} disabled={!count && !!flow.apps.length} onClick={() => choose(true)}>Continue</Button>
              <Button variant="soft" className={flowStyles.wide} disabled={pending} onClick={() => choose(false)}>Deny</Button>
            </StepActions>
          </div>
        ) : null}
      </DecodedImageProvider>
    </HostedFrame>
  );
}
