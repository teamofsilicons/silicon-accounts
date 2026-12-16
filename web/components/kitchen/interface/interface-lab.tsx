"use client";

import Image from "next/image";
import { type ReactNode, useId, useRef, useState } from "react";
import { Bug, ChevronDown, ChevronUp, CornerDownRight, FilePen, MessageSquare, Phone, Radio, ShieldCheck } from "lucide-react";
import { AccountSelector } from "@/components/foundation/account-selector";
import { Badge } from "@teamofsilicons/silicon-ui/badge";
import {
  DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem,
  DropdownMenuRoot, DropdownMenuTrigger,
} from "@teamofsilicons/silicon-ui/dropdown-menu";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { ButtonLink } from "@teamofsilicons/silicon-ui/button-link";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@teamofsilicons/silicon-ui/popover";
import { ScrollArea } from "@teamofsilicons/silicon-ui/scroll-area";
import { Switch } from "@teamofsilicons/silicon-ui/switch";
import type { CheckboxProps } from "@teamofsilicons/silicon-ui/checkbox";
import { Checkbox } from "@teamofsilicons/silicon-ui/checkbox";
import SegmentedControl from "@teamofsilicons/silicon-ui/segmented-control";
import { AccountsGlyph } from "@/components/foundation/shell/brand-mark";
import { PoweredBy } from "@/components/foundation/branding/branding";
import s from "./interface-lab.module.css";

const layouts = ["Column", "Review", "Compact", "Grid", "Summary", "Split"];
const supportsSamples = (layout: string) => layout === "Column" || layout === "Review";
const apps = [
  { name: "DM", action: "send messages", purpose: "Send messages to your Silicons.", extra: ["email", "time zone"] },
  { name: "Ring", action: "make calls", purpose: "Call your Silicons.", extra: ["time zone"] },
  { name: "Stream", action: "show live streams", purpose: "Watch live streams from your Silicons.", extra: [] },
  { name: "Briefcase", action: "open and share files", purpose: "Open, share and attach your files.", extra: ["email", "time zone"] },
  { name: "Write", action: "edit documents", purpose: "Open and edit your documents.", extra: ["email"] },
];
const permissionLabels = {
  identity: "Name and ID",
  photo: "Profile photo",
  email: "Email address",
  phone: "Phone number",
  dob: "Date of birth",
  editProfile: "Edit your account profile",
  manageSilicons: "Create and manage your Silicons",
};

const all = apps.map(app => app.name);

function Mark({ name, size = 30 }: { name: string; size?: number }) {
  const Icon = name === "Ring" ? Phone : name === "Stream" ? Radio : null;
  return <span aria-hidden="true" data-sq="clip" className={s.icon} data-app={name} style={{ width: size, height: size }}>
    {Icon ? <Icon size={size * .57} /> : <Image src={`/icons/${name.toLowerCase()}/web/icon-192.png`} width={size} height={size} alt="" unoptimized />}
  </span>;
}

function AppChoice({ app, checked, toggle }: { app: typeof apps[number]; checked: boolean; toggle: () => void }) {
  const id = useId();
  return <div className={s.app}>
    <Checkbox id={id} aria-label={`Silicon ${app.name}`} checked={checked} onCheckedChange={toggle} />
    <label htmlFor={id}><Mark name={app.name} />Silicon {app.name}</label>
  </div>;
}

function AccessList({ title, note, minRows, children }: { title: string; note?: string; minRows?: number; children: ReactNode }) {
  const id = useId();
  return <section className={s.permissions}>
    <header className={s.listHeading}>
      <h2 id={id}>{title}</h2>
      {note && <p className={s.note} id={`${id}-note`}>{note}</p>}
    </header>
    <ul role="list" aria-labelledby={id} aria-describedby={note ? `${id}-note` : undefined} className={s.permissionList}
      style={minRows ? { minBlockSize: `calc(${minRows} * var(--control-height-md))` } : undefined}>
      {children}
    </ul>
  </section>;
}

function ConsentBody({ children, scrollable, onContinue, onDeny }: {
  children: ReactNode;
  scrollable: boolean;
  onContinue: () => void;
  onDeny: () => void;
}) {
  const [progress, setProgress] = useState<"pending" | "fits" | "reviewed">("pending");
  const disabled = scrollable && progress === "pending";
  const note = useId();
  const actionProps = { disabled, "aria-describedby": disabled ? note : undefined };
  const proceed = <Button {...actionProps} onClick={onContinue}>Continue</Button>;
  const deny = <Button {...actionProps} variant={scrollable ? "ghost" : "secondary"} onClick={onDeny}>Deny</Button>;
  const message = <p className={s.note} id={note} aria-live="polite">
    {disabled ? "Scroll to the end to continue or deny." : "You can revoke access in Silicon Accounts."}
  </p>;
  return <>
    {scrollable ? <ScrollArea label="Sign-in details" scrollbars="auto" fade={12}
      viewportStyle={{ scrollPaddingBlock: "var(--space-6)" }}
      onEdgeChange={({ top, bottom }) => {
        // A short request can start overflowing after a resize. A completed scroll still counts.
        setProgress(previous => {
          if (previous === "reviewed" || (top && !bottom)) return "reviewed";
          return bottom ? "pending" : "fits";
        });
      }}>
      {children}
    </ScrollArea> : children}
    <footer className={s.actions}>
      {scrollable ? <>{deny}{proceed}{message}</> : <>{message}{proceed}{deny}</>}
    </footer>
  </>;
}

function PermissionDetails({ label, children }: { label: string; children: ReactNode }) {
  const [expanded, setExpanded] = useState(false);
  const Chevron = expanded ? ChevronUp : ChevronDown;
  const title = `${label} details`;
  return <Popover open={expanded} onOpenChange={setExpanded}>
    <PopoverTrigger asChild>
      <Button variant="ghost" size="xs" aria-label={title}>
        <Chevron size={16} aria-hidden="true" />
      </Button>
    </PopoverTrigger>
    <PopoverContent side="top" align="end" aria-label={title}>
      <ul role="list" className={s.detailFields}>{children}</ul>
    </PopoverContent>
  </Popover>;
}

type PermissionRowProps = Pick<CheckboxProps, "checked" | "disabled" | "onCheckedChange" | "children"> & {
  label: string;
  icon?: ReactNode;
};

function PermissionControl({ label, icon, children, ...props }: PermissionRowProps) {
  const id = useId();
  return <div className={s.permissionRow}>
    <label htmlFor={id}>{icon}{label}</label>
    {children}
    <Checkbox id={id} aria-label={label} aria-required={props.disabled || undefined} {...props} />
  </div>;
}

function PermissionRow({ children, ...props }: PermissionRowProps) {
  return <li>
    <PermissionControl {...props}>
      {children && <PermissionDetails label={props.label}>{children}</PermissionDetails>}
    </PermissionControl>
  </li>;
}

function ExpandablePermissionRow({ label, children, checked, onCheckedChange, app = false }: PermissionRowProps & { app?: boolean }) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const [expanded, setExpanded] = useState(false);
  const Chevron = expanded ? ChevronUp : ChevronDown;
  const title = `${label} details`;
  const hasDetails = children && (!app || checked);

  return <li onKeyDown={event => {
    if (expanded && event.key === "Escape") {
      setExpanded(false);
      trigger.current?.focus();
    }
  }}>
    <PermissionControl label={label} icon={app && <Mark name={label} size={20} />} checked={checked}
      onCheckedChange={on => {
        if (app && !on) setExpanded(false);
        onCheckedChange?.(on);
      }}>
      {hasDetails && <Button ref={trigger} variant="ghost" size="xs" aria-label={title}
        aria-expanded={expanded} aria-controls={id} onClick={() => setExpanded(open => !open)}>
        <Chevron size={16} aria-hidden="true" />
      </Button>}
    </PermissionControl>
    {hasDetails && <ul role="list" id={id} aria-label={title} hidden={!expanded}>
      {expanded && children}
    </ul>}
  </li>;
}

type Fields = Record<string, string[]>;
const join = new Intl.ListFormat("en", { type: "conjunction" });
const samples = {
  Interface: { name: "Beetle", Icon: Bug, profile: ["email", "phone", "dob", "photo"], optional: ["editProfile", "manageSilicons"], required: ["identity"], interface: true },
  App: { name: "Silicon Write", Icon: FilePen, profile: ["email"], optional: [], required: ["identity"], interface: false },
  "Sign-in only": { name: "Silicon DM", Icon: MessageSquare, profile: [], optional: [], required: ["identity"], interface: false },
} as const;
type LabProps = { handles: string[]; view: string; initialLayout: string; initialSample: string };

export function InterfaceLab({ handles, view, initialLayout, initialSample }: LabProps) {
  const [selectedLayout, setLayout] = useState(initialLayout);
  const layout = layouts.includes(selectedLayout) ? selectedLayout : "Column";
  const [sample, setSample] = useState<keyof typeof samples>(
    supportsSamples(layout) && Object.hasOwn(samples, initialSample)
      ? initialSample as keyof typeof samples : "Interface"
  );
  const [fields, setFields] = useState<Fields>({});
  const [draft, setDraft] = useState<{ names: string[]; fields: Fields } | null>(null);
  const accountLabel = useId();
  const heading = useRef<HTMLHeadingElement>(null);
  const focusTitle = () => requestAnimationFrame(() => heading.current?.focus());
  const [selected, setSelected] = useState(all);
  const [declined, setDeclined] = useState<string[]>([]);

  const [answer, setAnswer] = useState("");
  const column = layout === "Column";
  const previewTag = !column && <span className={s.preview}><Badge size="sm">Preview</Badge></span>;
  const grid = layout === "Grid";
  const summary = layout === "Summary";
  const toggle = (list: string[], name: string) => list.includes(name) ? list.filter(x => x !== name) : [...list, name];
  const people = handles.map(handle => ({ uuid: handle, display_name: handle[0].toUpperCase() + handle.slice(1), id: "c:" + handle }));
  const state = (list: string[]) => new URLSearchParams({ people: list.join(","), layout, sample }).toString();
  const accountPicker = <div className={s.selector} data-sq="surface">
    <AccountSelector account={people[0]} accounts={people}
      switchHref={id => "?" + state([id, ...handles.filter(handle => handle !== id)])}
      addHref={"?" + state(handles) + "&view=add"} />
  </div>;
  if (!people.length || view === "add") {
    return <main className={s.stage}>
      <article className={s.card} data-sq="surface">
        <header className={s.bar}><AccountsGlyph />Silicon Accounts{previewTag}</header>
        <div className={s.result}>
          <h1>Add another account</h1>
          <form className={s.options} method="get">
            <Input label="Demo account ID" name="add" prefix="c:" autoComplete="off" required
              pattern="[a-zA-Z][a-zA-Z0-9_]{0,23}" maxLength={24} placeholder="maya"
              description="Use a made-up ID for this preview." />
            <Button type="submit" name="state" value={state(handles)}>Continue</Button>
          </form>
          <ButtonLink href={people.length ? "?" + state(handles) : "/__interface"} variant="secondary">
            {people.length ? "Back to preview" : "Reset preview"}
          </ButtonLink>
        </div>
      </article>
    </main>;
  }
  const request = samples[sample];
  const connected = apps.filter(app => selected.includes(app.name));
  const extra = connected.flatMap(({ name }) => {
    const shared = fields[name] ?? [];
    return shared.length ? [`${name} also receives your ${join.format(shared)}.`] : [];
  });
  const manageButton = <Button variant="link" size="sm" onClick={() => {
    setDraft({ names: selected, fields });
    focusTitle();
  }}>Manage access</Button>;
  const accessNote = <div className={s.group}>
    {connected.length ? <p className={s.note}>{request.name} can {join.format(connected.map(a => a.action))}.</p>
      : <p className={s.note}>No apps selected.</p>}
    {extra.length > 0 && <p className={s.note}>{extra.join(" ")}</p>}
  </div>;
  const profile = request.profile;
  const sharedCount = profile.filter(field => !declined.includes(field)).length;
  const permissionNote = profile.length || request.optional.length
    ? `Choose what ${request.name} can see and do.`
    : `${request.name} needs your name and ID to sign you in.`;
  const ProfileRow = column ? ExpandablePermissionRow : PermissionRow;
  const branch = <CornerDownRight size={16} className={s.permissionBranch} aria-hidden="true" />;
  // Reserve space in a short, centered card so opening Profile doesn't move its chevron.
  const minRows = column && !request.interface && profile.length
    ? 1 + profile.length + request.optional.length + request.required.length : undefined;
  const accountAccess = <AccessList title="Permissions" note={column ? permissionNote : undefined} minRows={minRows}>
    {profile.length > 0 &&
      <ProfileRow key={sample} label="Profile" checked={sharedCount === profile.length || (sharedCount ? "indeterminate" : false)}
        onCheckedChange={on => setDeclined(previous => {
          const other = previous.filter(key => !profile.some(field => field === key));
          return on ? other : [...other, ...profile];
        })}>
        {profile.map(field =>
          <PermissionRow key={field} label={permissionLabels[field]} icon={column && branch} checked={!declined.includes(field)}
            onCheckedChange={() => setDeclined(previous => toggle(previous, field))} />)}
      </ProfileRow>}
    {request.optional.map(permission =>
      <PermissionRow key={permission} label={permissionLabels[permission]} checked={!declined.includes(permission)}
        onCheckedChange={() => setDeclined(toggle(declined, permission))} />)}
    {request.required.map(permission =>
      <PermissionRow key={permission} checked disabled label={permissionLabels[permission]} />)}
  </AccessList>;
  const appAccess = request.interface && <AccessList title="Apps" note={`Choose which apps ${request.name} can connect to.`}>
    {apps.map(({ name, extra }) => {
      const checked = selected.includes(name);
      return <ExpandablePermissionRow app key={name} label={name} checked={checked}
        onCheckedChange={on => {
          setSelected(previous => toggle(previous, name));
          if (!on) setFields(previous => ({ ...previous, [name]: [] }));
        }}>
        {extra.length > 0 && extra.map(field =>
          <PermissionRow key={field} label={`Share ${field}`} icon={branch}
            checked={fields[name]?.includes(field) ?? false}
            onCheckedChange={() => setFields(previous => ({ ...previous, [name]: toggle(previous[name] ?? [], field) }))} />)}
      </ExpandablePermissionRow>;
    })}
  </AccessList>;
  const review = <div className={s.overview}>
    <section className={s.identity}>
      <span data-sq="surface" className={s.beetle}><request.Icon size={28} strokeWidth={1.8} /></span>
      <h1 ref={heading} tabIndex={-1}>Continue to {request.name}</h1>
      {accountPicker}
    </section>
    {accountAccess}
    {request.interface && <section className={s.connections}>
      <div className={s.row}>
        <h2>Connected apps</h2>
        {manageButton}
      </div>
      {connected.length > 0 && <div className={s.lineup}>
        {connected.map(app => <span key={app.name}><Mark name={app.name} size={36} />{app.name}</span>)}
      </div>}
      <p className={s.note}>{connected.length
        ? `${request.name} can ${join.format(connected.map(a => a.action))}.`
        : `No apps selected. You’ll only sign in to ${request.name}.`}</p>
      {extra.length > 0 && <p className={s.note}>{extra.join(" ")}</p>}
    </section>}
  </div>;

  const manage = draft && <>
    <section className={s.overview}>
      <div className={s.intro}>
        <h1 ref={heading} tabIndex={-1}>Manage access</h1>
        <p className={s.note}>Choose which apps to use through {request.name}.</p>
      </div>
      {apps.map(app => {
        const on = draft.names.includes(app.name);
        return <div key={app.name} className={s.service}>
          <Mark name={app.name} size={36} />
          <div>
            <label htmlFor={app.name}>Silicon {app.name}</label>
            <p className={s.note}>{app.purpose}</p>
            {on && app.extra.length > 0 && <div className={s.fields}>
              {app.extra.map(field => <Checkbox key={field} label={`Share ${field}`}
                aria-label={`Share ${field} with Silicon ${app.name}`}
                checked={draft.fields[app.name]?.includes(field) ?? false}
                onCheckedChange={() => setDraft({ ...draft, fields: { ...draft.fields,
                  [app.name]: toggle(draft.fields[app.name] ?? [], field) } })} />)}
            </div>}
          </div>
          <Switch id={app.name} aria-label={`Connect Silicon ${app.name}`} checked={on}
            onCheckedChange={() => setDraft({ ...draft, names: toggle(draft.names, app.name) })} />
        </div>;
      })}
    </section>
    <footer className={s.actions}>
      <Button onClick={() => { setSelected(draft.names); setFields(Object.fromEntries(draft.names.map(name => [name, draft.fields[name] ?? []]))); setDraft(null); focusTitle(); }}>Save changes</Button>
      <Button variant="secondary" onClick={() => { setDraft(null); focusTitle(); }}>Cancel</Button>
    </footer>
  </>;

  const identity = <section className={s.identity}>
    <span data-sq="surface" className={s.beetle}><Bug size={29} strokeWidth={1.8} /></span>
    <h1>Continue to Beetle</h1>
    <p className={s.note}>Choose which apps and account details Beetle can use.</p>
    {accountPicker}
  </section>;

  const choices = <section className={s.group}>
    <div className={s.row}><strong>Connected apps · {selected.length} of {all.length}</strong>
      <Checkbox label="Select all" checked={selected.length === all.length || (selected.length ? "indeterminate" : false)}
        onCheckedChange={on => setSelected(on ? all : [])} />
    </div>
    {grid ? <>
      <div className={s.tiles}>{apps.map(({ name }) =>
        <div key={name} data-sq="surface" className={s.tile} data-on={selected.includes(name)}>
          <label htmlFor={name}><Mark name={name} size={38} />{name}</label>
          <Checkbox id={name} aria-label={`Silicon ${name}`} checked={selected.includes(name)} onCheckedChange={() => setSelected(toggle(selected, name))} />
        </div>)}</div>
    </> : <div>{apps.map(app =>
      <AppChoice key={app.name} app={app} checked={selected.includes(app.name)}
        toggle={() => setSelected(toggle(selected, app.name))} />)}</div>}
  </section>;

  const columnDesign = <div className={s.consent}>
    <section className={s.destination}>
      <h1 ref={heading} tabIndex={-1}>Sign in to {request.name}</h1>
      <div className={s.account} role="group" aria-labelledby={accountLabel}>
        <span id={accountLabel}>Account</span>
        {accountPicker}
      </div>
    </section>
    {accountAccess}
    {appAccess}
  </div>;

  return <main className={s.stage} data-layout={layout}>
    <div className={s.controls} data-sq="surface">
      <SegmentedControl size="xs" label="Layout" options={layouts.map(value => ({ value, label: value }))} value={layout} onValueChange={value => {
        if (!supportsSamples(value) && sample !== "Interface") {
          setSample("Interface");
          setDeclined([]);
        }
        setLayout(value); setAnswer(""); setDraft(null);
      }} />
      {supportsSamples(layout) && <DropdownMenuRoot>
        <DropdownMenuTrigger aria-label="Request example">{sample}</DropdownMenuTrigger>
        <DropdownMenuContent><DropdownMenuRadioGroup value={sample} onValueChange={value => {
          if (value === sample) return;
          setSample(value as keyof typeof samples);
          setDraft(null); setAnswer(""); setDeclined([]); setFields({}); setSelected(all);
        }}>
          {Object.keys(samples).map(key => <DropdownMenuRadioItem key={key} value={key}>{key}</DropdownMenuRadioItem>)}
        </DropdownMenuRadioGroup></DropdownMenuContent>
      </DropdownMenuRoot>}
    </div>
    <article className={s.card} data-sq="surface">
      <header className={s.bar}><AccountsGlyph />Sign in with Team of Silicons{previewTag}</header>
      {answer ? <section className={s.result} role="status">
        <ShieldCheck size={36} /><h1>{answer}</h1>
        <p className={s.note}>Preview only. No access was granted.</p>
        <Button variant="secondary" onClick={() => setAnswer("")}>Back to preview</Button>
      </section> : manage ? manage : <ConsentBody key={`${layout}-${sample}-${handles[0]}`} scrollable={column}
        onContinue={() => setAnswer(!request.interface ? `Sign in to ${request.name}` : `${request.name} would connect to ${selected.length} ${selected.length === 1 ? "app" : "apps"}`)}
        onDeny={() => setAnswer("Access denied")}>
        {column ? columnDesign : layout === "Review" ? review : <div className={s.body} key={layout}>
          {identity}
          <div className={s.options}>
            {accountAccess}
            {summary ? <div className={s.review}>
              <div className={s.stack}>{selected.map(name => <Mark key={name} name={name} size={24} />)}
                {selected.length} {selected.length === 1 ? "app" : "apps"} selected
              </div>
              {manageButton}
            </div> : choices}
            {accessNote}
            {!summary && manageButton}
          </div>
        </div>}
      </ConsentBody>}
    </article>
    <PoweredBy theme="light" />
  </main>;
}
