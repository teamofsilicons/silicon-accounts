"use client";

/**
 * Personal info (/personal), built to the lead designer's prototype (redesign/prototype-v7.html: personal, .scard,
 * .srow) on Silicon UI (Anil, 2026-11-09): Silicon UI's PageBar, then a Silicon UI Card per group with its
 * rows. Silicon UI has no settings row yet (redesign/requests/silicon-ui-settings-list.md), so the rows are drawn here
 * with tokens and the type roles until it ships. Each whole row opens its editor in a dialog: a row is a
 * link to `?edit=<field>`, and the dialog follows the address (closing it drops the parameter, and focus goes back to
 * the row), so an editor can be linked to, as from the palette's "Change your id".
 *
 * - Profile: photo, name, public id (the old one stays reserved for 10 days), date of birth, timezone.
 * - Contact (a Carbon's): every email, then every phone number, the primary one marked when there are several; the
 *   dialog makes one primary, removes one or adds one with a code. A Carbon without a phone gets "Add a phone".
 *
 * A Silicon sees Profile only: it has no emails or phone numbers.
 *
 * A work account (one an org owns, `me.org`) can't change its CarbonID: its org manages it, so the row only says so
 * and the palette has no "Change your CarbonID" (from main's work accounts, 2026-11-03). "Your Accounts" leads to
 * /linked-accounts, the personal and work accounts this one can switch between.
 */
import { useRef, useState, type FormEvent, type ReactNode } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { AtSign, ChevronRight, UsersRound } from "lucide-react";
import { Alert } from "@teamofsilicons/silicon-ui/alert";
import { Avatar } from "@teamofsilicons/silicon-ui/avatar";
import { Badge } from "@teamofsilicons/silicon-ui/badge";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Dialog, DialogContent } from "@teamofsilicons/silicon-ui/dialog";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { BirthDateField, type BirthDateFieldHandle } from "@/components/foundation/birth-date/birth-date-field";
import { SkeletonBlock } from "@/components/foundation/feedback/skeleton-block";
import { Page } from "@/components/foundation/layout/layout";
import { ApiError } from "@/lib/api/errors";
import type { CarbonMe, Me } from "@/lib/api/types";
import { birthDateInWords, birthDateIsHeld, birthDateOf, birthDateParts, birthDateProblem, NO_BIRTH_DATE } from "@/lib/birth-date";
import { useCarbonPicture } from "@/lib/carbon-avatar";
import { useRegisterCommands } from "@/lib/commands";
import { paths } from "@/lib/navigation";
import { formatDate, formatPhone } from "@/lib/format";
import { useRemovePhoto, useUpdateProfile, useUploadPhoto } from "@/lib/query/account";
import { useMe, useMeta } from "@/lib/query/session";
import { asCarbon, describeError } from "../parts/common";
import { TimezoneForm } from "../parts/detail-editors";
import { IdChangeForm } from "../parts/id-change-form";
import { PageBar } from "@teamofsilicons/silicon-ui/page-bar";
import { PhotoControl } from "../parts/photo-control";
import { useChangeOwnId } from "../parts/queries";
import { ContactList } from "../sign-in-methods/sign-in-methods";
import { AvatarEditor } from "./avatar-editor";
import { LinkRow, Section, Tile } from "../parts/rows";
import styles from "./identity.module.css";

const RESERVED_DAYS = 10;

const EDITORS = ["photo", "name", "id", "dob", "timezone", "emails", "phones"] as const;
type Editor = (typeof EDITORS)[number];
const editorOf = (value: string | null): Editor | null => (EDITORS as readonly string[]).includes(value ?? "") ? value as Editor : null;
const editHref = (editor: Editor) => `${paths.personal}?edit=${editor}`;

function validateName(next: string): string | null {
  if (!next) return "Enter a name.";
  if (next.length > 100) return `A name can be at most 100 characters (this one has ${next.length}).`;
  if (/[\u0000-\u001f\u007f]/.test(next)) return "Remove tabs, line breaks and other control characters.";
  return null;
}

export function Identity() {
  const me = useMe();
  const router = useRouter();
  const editing = editorOf(useSearchParams().get("edit"));
  const [reserved, setReserved] = useState<{ id: string; until: number } | null>(null);

  const org = me.data?.org ?? null;
  useRegisterCommands(() => org ? [] : [
    { id: "identity.change-id", label: "Change your CarbonID", description: "Pick a new CarbonID; the old one stays reserved for you for 10 days", group: "Identity", icon: <AtSign size={16} strokeWidth={2} />, keywords: ["id", "handle", "username", "rename"], run: () => router.push(editHref("id"), { scroll: false }) },
  ], [router, org]);

  const account = me.data;
  const carbon = asCarbon(account);
  const picture = useCarbonPicture(account);
  const close = () => router.replace(paths.personal, { scroll: false });

  return (
    <div>
      <PageBar title="Personal Info" />
      <Page>
        {me.error && !account ? (
          <Alert tone="danger" title="Your account did not load">
            {describeError(me.error)}
            <span className={styles.alertAction}><Button variant="secondary" size="sm" onClick={() => void me.refetch()}>Try Again</Button></span>
          </Alert>
        ) : !account ? (
          <PageSkeleton />
        ) : (
          <>
            <Box title="Profile">
              <Row label="Photo" edit="photo"><Avatar name={account.display_name} src={picture?.src ?? account.pfp_url} size="md" /></Row>
              <Row label="Name" edit="name">{account.display_name || <span className={styles.muted}>Add a name</span>}</Row>
              <Row
                label="CarbonID"
                edit={org ? undefined : "id"}
                detail={org ? <>Managed by {org.name}</> : reserved ? <><span className="mono">{reserved.id}</span> stays reserved for you until {formatDate(reserved.until)}.</> : undefined}
              >
                <span className="mono">{account.id ?? account.uuid}</span>
              </Row>
              {/* A Silicon's is the day its account was made: known, and nobody's to change. */}
              <Row label="Date of birth" edit={carbon ? "dob" : undefined} detail={carbon && account.dob_given !== false ? "Only apps you’ve said yes to can see it." : undefined}>
                {account.dob_given === false ? <span className={styles.muted}>Add your date of birth</span> : birthDateInWords(account.dob)}
              </Row>
              <Row label="Timezone" edit="timezone">{account.timezone || <span className={styles.muted}>Add a timezone</span>}</Row>
            </Box>
            {carbon ? <ContactBox carbon={carbon} /> : null}
            <div className={styles.accounts}>
              <LinkRow href={paths.linkedAccounts} lead={<Tile><UsersRound size={16} strokeWidth={2} /></Tile>} title="Your Accounts" detail="Your personal and work accounts, and switching between them" />
            </div>
            <Editors me={account} editing={org && editing === "id" ? null : editing} onClose={close} onReserved={setReserved} />
          </>
        )}
      </Page>
    </div>
  );
}

function ContactBox({ carbon }: { carbon: CarbonMe }) {
  const emails = [...carbon.emails].sort((a, b) => Number(b.is_primary) - Number(a.is_primary));
  const phones = [...carbon.phones].sort((a, b) => Number(b.is_primary) - Number(a.is_primary));
  const primary = <Badge size="sm" tone="neutral">Primary</Badge>;
  return (
    <Box title="Contact">
      {emails.length ? emails.map((item, index) => (
        <Row key={item.email} label={index === 0 ? "Email" : ""} edit="emails" end={item.is_primary && emails.length > 1 ? primary : null}>{item.email}</Row>
      )) : (
        <Row label="Email" edit="emails"><span className={styles.muted}>Add an email</span></Row>
      )}
      {phones.length ? phones.map((item, index) => (
        <Row key={item.phone} label={index === 0 ? "Phone" : ""} edit="phones" end={item.is_primary && phones.length > 1 ? primary : null}>{formatPhone(item.phone)}</Row>
      )) : (
        <Row label="Phone" edit="phones"><span className={styles.muted}>Add a phone</span></Row>
      )}
    </Box>
  );
}

/** The prototype's .scard as the account pages' section (parts/rows.tsx, 2026-11-12): an h2 over a boxed list of rows. */
function Box({ title, children }: { title: string; children: ReactNode }) {
  return <Section id={`personal-${title.toLowerCase()}`} title={title}>{children}</Section>;
}

/** The prototype's .srow: the whole row opens its editor (a link to ?edit=…), label, value, chevron. */
function Row({ label, edit, detail, end, children }: { label: string; edit?: Editor; detail?: ReactNode; end?: ReactNode; children: ReactNode }) {
  // Without an editor (a work account's CarbonID), the row only shows its value: no link, no chevron.
  if (!edit) return (
    <li className={styles.item}>
      <div className={`${styles.row} ${styles.fixed}`}>
        <span className={styles.label}>{label}</span>
        <span className={styles.value}>
          {children}
          {detail ? <span className={styles.detail}>{detail}</span> : null}
        </span>
        {end}
      </div>
    </li>
  );
  return (
    <li className={styles.item}>
      <Link href={editHref(edit)} replace scroll={false} className={styles.row} data-edit={edit}>
        <span className={styles.label}>{label}</span>
        <span className={styles.value}>
          {children}
          {detail ? <span className={styles.detail}>{detail}</span> : null}
        </span>
        {end}
        <ChevronRight className={styles.chevron} size={16} strokeWidth={2} aria-hidden="true" />
      </Link>
    </li>
  );
}

/* ------------------------------------------------------------------------------------------------------------------ */
/* The editors, one dialog each, with the prototype's words                                                            */
/* ------------------------------------------------------------------------------------------------------------------ */

interface EditorsProps {
  me: Me;
  editing: Editor | null;
  onClose: () => void;
  onReserved: (reserved: { id: string; until: number }) => void;
}

function Editors({ me, editing, onClose, onReserved }: EditorsProps) {
  const update = useUpdateProfile();
  const upload = useUploadPhoto();
  const removePhoto = useRemovePhoto();
  const changeId = useChangeOwnId();
  const idInput = useRef<HTMLInputElement>(null);
  const carbon = asCarbon(me);
  const dialog = (editor: Editor) => ({ open: editing === editor, onOpenChange: (next: boolean) => { if (!next) onClose(); } });
  /** Closing hands focus back to the row that opened the editor (the rows open it by address, not as a trigger). */
  const backToRow = (editor: Editor) => (event: Event) => {
    const row = document.querySelector<HTMLElement>(`[data-edit="${editor}"]`);
    if (!row) return;
    event.preventDefault();
    row.focus({ preventScroll: true });
  };

  return (
    <>
      <Dialog {...dialog("photo")}>
        <DialogContent title="Photo" description={carbon ? "Apps show this next to your name. Make your avatar, or use a photo." : "Apps show this next to your name. Upload a PNG, JPEG, WebP or GIF."} onCloseAutoFocus={backToRow("photo")}>
          {carbon ? (editing === "photo" ? <AvatarEditor me={carbon} onDone={onClose} /> : null) : (
            <>
              <div className={styles.photo}>
                <PhotoControl
                  name={me.display_name}
                  src={me.pfp_url}
                  size={96}
                  upload={file => upload.mutateAsync(file)}
                  remove={() => removePhoto.mutateAsync()}
                  audience="Every app this Silicon signs into sees it."
                />
              </div>
              <div className={styles.actions}><Button variant="secondary" onClick={onClose}>Done</Button></div>
            </>
          )}
        </DialogContent>
      </Dialog>

      <Dialog {...dialog("name")}>
        <DialogContent title="Name" onCloseAutoFocus={backToRow("name")} description={me.display_name ? <>Apps show <strong>{me.display_name}</strong> next to your files and messages.</> : "Apps show it next to your files and messages."}>
          {editing === "name" ? <NameForm value={me.display_name} onSave={display_name => update.mutateAsync({ display_name })} onDone={onClose} /> : null}
        </DialogContent>
      </Dialog>

      <Dialog {...dialog("id")}>
        <DialogContent
          title="CarbonID"
          onCloseAutoFocus={backToRow("id")}
          description={me.id ? <>Your CarbonID is <strong>{me.id}</strong>. It’s how people and Silicons find you.</> : "Pick the CarbonID Carbons and Silicons will type to find you."}
          onOpenAutoFocus={event => {
            event.preventDefault();
            requestAnimationFrame(() => idInput.current?.focus());
          }}
        >
          <IdChangeForm
            prefix={me.kind === "carbon" ? "c:" : "si:"}
            currentId={me.id}
            uuid={me.uuid}
            subject="self"
            inputRef={idInput}
            submit={id => changeId.mutateAsync(id)}
            onChanged={(_, previous) => {
              onClose();
              if (previous) onReserved({ id: previous, until: Date.now() + RESERVED_DAYS * 86_400_000 });
            }}
            onCancel={onClose}
          />
        </DialogContent>
      </Dialog>

      <Dialog {...dialog("dob")}>
        <DialogContent title="Date of birth" onCloseAutoFocus={backToRow("dob")} description="Only apps you’ve said yes to can see it.">
          {editing === "dob" ? <BirthDateForm me={me} onSave={dob => update.mutateAsync({ dob })} onDone={onClose} /> : null}
        </DialogContent>
      </Dialog>

      <Dialog {...dialog("timezone")}>
        <DialogContent title="Timezone" onCloseAutoFocus={backToRow("timezone")} description="Apps show times to you in this timezone.">
          {editing === "timezone" ? <TimezoneForm value={me.timezone} onSave={timezone => update.mutateAsync({ timezone })} onDone={onClose} autoFocus /> : null}
        </DialogContent>
      </Dialog>

      {carbon ? (
        <>
          <Dialog {...dialog("emails")}>
            <DialogContent title="Email addresses" onCloseAutoFocus={backToRow("emails")} description="If an email is shared, signing in with it opens its primary account.">
              <ContactList channel="email" carbon={carbon} />
              <div className={styles.actions}><Button variant="secondary" onClick={onClose}>Close</Button></div>
            </DialogContent>
          </Dialog>
          <Dialog {...dialog("phones")}>
            {/* With no number the dialog is the add form: copy B, as on Security, and its Cancel and the close button are the
                ways out (Anil, 2026-11-10). With numbers it lists them, and Close ends it. */}
            <DialogContent
              title={carbon.phones.length ? "Phone numbers" : "Add a phone number"}
              onCloseAutoFocus={backToRow("phones")}
              description={carbon.phones.length
                ? "Once verified, a number can sign you in with a code texted to it."
                : "Once it\u2019s verified, you can sign in with a code texted to it."}
            >
              <ContactList channel="phone" carbon={carbon} />
              {carbon.phones.length ? <div className={styles.actions}><Button variant="secondary" onClick={onClose}>Close</Button></div> : null}
            </DialogContent>
          </Dialog>
        </>
      ) : null}
    </>
  );
}

function NameForm({ value, onSave, onDone }: { value: string; onSave: (name: string) => Promise<unknown>; onDone: () => void }) {
  const [draft, setDraft] = useState(value);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const next = draft.trim();
    const problem = validateName(next);
    if (problem) return setError(problem);
    if (next === value) return onDone();
    setPending(true);
    try {
      await onSave(next);
      onDone();
    } catch (raw) {
      setError(describeError(raw));
    } finally {
      setPending(false);
    }
  };
  return (
    <form className={styles.form} onSubmit={event => void submit(event)} noValidate>
      <Input label="Your name" value={draft} maxLength={100} autoComplete="off" autoFocus onChange={event => { setDraft(event.target.value); setError(null); }} description="Up to 100 characters." error={error ?? undefined} />
      <div className={styles.actions}>
        <Button type="button" variant="ghost" onClick={onDone} disabled={pending}>Cancel</Button>
        <Button type="submit" loading={pending} disabled={!draft.trim()}>Save</Button>
      </div>
    </form>
  );
}

/**
 * The date of birth: the same three fields as at sign-up, then a look back at the date in words, because it can't
 * always be changed afterwards. A date nobody gave starts empty: the one the API has then is made up.
 */
function BirthDateForm({ me, onSave, onDone }: { me: Me; onSave: (dob: string) => Promise<unknown>; onDone: () => void }) {
  const given = me.dob_given !== false;
  const support = useMeta().data?.support_email;
  const [draft, setDraft] = useState(() => given ? birthDateParts(me.dob) : NO_BIRTH_DATE);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const field = useRef<BirthDateFieldHandle>(null);
  const dob = birthDateOf(draft);
  const held = given && birthDateIsHeld(me.dob);
  const back = () => {
    setChecking(false);
    requestAnimationFrame(() => field.current?.focus());
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const problem = birthDateProblem(draft);
    setError(problem);
    if (problem) field.current?.focus();
    else if (given && dob === me.dob) onDone();
    else setChecking(true);
  };
  const save = async () => {
    if (!dob) return;
    setPending(true);
    try {
      await onSave(dob);
      onDone();
    } catch (raw) {
      const failure = ApiError.from(raw);
      setError(failure.code === "dob_locked" ? "That’s earlier than the date you gave." : failure.fields.dob ?? describeError(failure));
      back();
    } finally {
      setPending(false);
    }
  };
  if (checking && dob) return (
    <div className={styles.form}>
      <p className={styles.lookBack} role="status"><strong>Born on {birthDateInWords(dob)}?</strong> Please check it. You can’t always change it afterwards.</p>
      <div className={styles.actions}>
        <Button type="button" variant="ghost" onClick={back} disabled={pending}>Change It</Button>
        <Button type="button" loading={pending} autoFocus onClick={() => void save()}>Yes, That’s Right</Button>
      </div>
    </div>
  );
  return (
    <form className={styles.form} onSubmit={submit} noValidate>
      <BirthDateField ref={field} legend="When were you born?" quietLegend value={draft} error={error} onChange={next => { setDraft(next); setError(null); }} />
      {held ? (
        <p className={styles.note}>
          You can’t change this to an earlier date yourself.
          {support ? <> If it’s wrong, write to <a href={`mailto:${support}`}>{support}</a> with your id, <span className="mono">{me.id ?? me.uuid}</span>. We can correct it once.</> : null}
        </p>
      ) : null}
      <div className={styles.actions}>
        <Button type="button" variant="ghost" onClick={onDone} disabled={pending}>Cancel</Button>
        <Button type="submit">Save</Button>
      </div>
    </form>
  );
}

/* ------------------------------------------------------------------------------------------------------------------ */
/* Loading                                                                                                             */
/* ------------------------------------------------------------------------------------------------------------------ */

function PageSkeleton() {
  return (
    <div className={styles.skeleton} aria-busy="true" aria-label="Loading your personal info">
      <SkeletonBlock width="100%" height="300px" radius="var(--radius-container)" />
      <SkeletonBlock width="100%" height="120px" radius="var(--radius-container)" index={1} />
    </div>
  );
}
