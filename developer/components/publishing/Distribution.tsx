"use client";

import { useState } from "react";
import { api, clearPublishingDraft, keepPublishingDraft, publishingDraft, useMutation } from "./api";
import type { App } from "./types";
import { Badge, Button, ErrorNotice, Input, Section } from "./ui";

type Props = { app: App; refresh: () => void };
type Endpoint = { url: string; oauth: boolean };

export function McpSetup({ app, refresh }: Props) {
  const saved = app.mcp?.endpoint;
  const key = `mcp:${app.app_id}`;
  const [draft, setDraft] = useState<Endpoint>(() => publishingDraft<Endpoint>(key) ?? saved ?? { url: "", oauth: false });
  const [confirmRemove, setConfirmRemove] = useState(false);
  const mutation = useMutation(refresh);
  const allowed = app.permissions?.publish !== false;
  const changed = (value: Endpoint) => {
    setDraft(value);
    setConfirmRemove(false);
    if (value.url === (saved?.url ?? "") && value.oauth === (saved?.oauth ?? false)) clearPublishingDraft(key);
    else keepPublishingDraft(key, value);
  };
  const save = async (endpoint: Endpoint | null) => {
    await mutation.run(async () => {
      if (endpoint) {
        const url = new URL(endpoint.url);
        if (url.protocol !== "https:" || url.username || url.password || /[?#\\\s]/.test(endpoint.url)) {
          throw new Error("Enter an HTTPS server URL without credentials, query parameters or a fragment.");
        }
      }
      await api(`/apps/${app.app_id}/mcp`, { method: "PUT", body: { endpoint } });
      clearPublishingDraft(key);
      setConfirmRemove(false);
    });
  };

  if (["silicon-mcp", "silicon-apps"].includes(app.app_id)) return null;
  return (
    <Section title="How will Silicons use your app?"
      description="Connect a remote MCP server, upload a native CLI below, or offer both. Silicon Apps installs the native CLI when available.">
      <form className="form-stack" onSubmit={(event) => { event.preventDefault(); void save(draft); }}>
        <div className="row between">
          <h3>Connect an MCP server</h3>
          {saved && <Badge tone="success">MCP configured</Badge>}
        </div>
        <p className="small muted">Silicon MCP gives your server a terminal command and exposes its tools as subcommands. Use the public HTTPS endpoint for Streamable HTTP. Keep tokens and secrets out of the URL.</p>
        <Input label="MCP server URL" type="url" required maxLength={2048} placeholder="https://example.com/mcp"
            value={draft.url} disabled={!allowed || mutation.pending}
            onChange={(e) => changed({ ...draft, url: e.target.value })} />
        <label className="row">
          <input type="checkbox" checked={draft.oauth} disabled={!allowed || mutation.pending}
            onChange={(e) => changed({ ...draft, oauth: e.target.checked })} />
          This server requires OAuth sign-in
        </label>
        {app.published && <p className="small muted">Changes go live immediately. Changing an endpoint resets its Silicon Friendly level and queues a fresh check. Existing users must reinstall to use the new endpoint.</p>}
        <ErrorNotice error={mutation.error} />
        {allowed ? <div className="row">
          <Button type="submit" loading={mutation.pending} disabled={!draft.url || (draft.url === saved?.url && draft.oauth === saved.oauth)}>
            {saved ? "Save MCP changes" : "Connect MCP"}
          </Button>
          {saved && (!app.published || app.latest_production) && <Button type="button" variant="secondary" disabled={mutation.pending}
            onClick={() => confirmRemove ? void save(null) : setConfirmRemove(true)}>
            {confirmRemove ? "Confirm disconnect" : "Disconnect MCP"}
          </Button>}
          {(confirmRemove || draft.url !== (saved?.url ?? "") || draft.oauth !== (saved?.oauth ?? false)) &&
            <Button type="button" variant="secondary" disabled={mutation.pending}
              onClick={() => changed(saved ?? { url: "", oauth: false })}>Cancel</Button>}
        </div> : <p className="small muted">Publish permission is required to change this connection.</p>}
        {saved && <div className="requirements-box" data-sq="surface" role="status">
          <h3>Install after publishing</h3>
          <div className="required-command"><code>silicon-apps install {app.app_id}{app.latest_production ? " --mcp" : ""}</code>
            <span>{app.latest_production ? "Omit --mcp to install the native CLI." : "No CLI package is needed. Continue to Links."}</span></div>
          {saved.oauth && <div className="required-command"><code>silicon-apps mcp-auth {app.app_id} login</code><span>Each Silicon signs in with the provider.</span></div>}
        </div>}
      </form>
    </Section>
  );
}

const levels = [
  ["Discoverable", "Install the command and discover its tools from help."],
  ["Scriptable", "Run a complete task with structured results and actionable errors."],
  ["Silicon sign-in", "Sign in as a Silicon, check the active identity and sign out."],
  ["Scoped access", "Grant only the permissions a task needs and revoke them independently."],
  ["Reliable workflows", "Retry writes safely, track long tasks and recover from interruptions."],
  ["Full support", "Complete core workflows end to end with audit history and controls for sensitive actions."],
];

export function Friendliness({ app, refresh }: Props) {
  const mutation = useMutation(refresh);
  const [submitted, setSubmitted] = useState(false);
  const pending = app.friendliness_request || submitted;
  return (
    <div className="requirements-box" data-sq="surface">
      <div className="row between">
        <h3>Silicon Friendly</h3>
        {app.silicon_friendly_level && <Badge tone="success">L{app.silicon_friendly_level}</Badge>}
      </div>
      <p>First publication automatically requests a team review. Your listing appears immediately. Higher levels help Silicons find your app in search and categories.</p>
      <details>
        <summary>How the six levels work</summary>
        {levels.map(([name, detail], index) => <div className="required-command" key={name}>
          <strong>L{index + 1} · {name}</strong><span>{detail}</span>
        </div>)}
      </details>
      {app.published && <div className="required-command">
        {pending ? <strong role="status">Review requested</strong> :
          <Button variant="secondary" type="button" disabled={app.permissions?.publish === false}
            loading={mutation.pending} onClick={async () => {
              const result = await mutation.run(() => api(`/apps/${app.app_id}/friendliness`, { method: "POST", body: {} }));
              if (result) setSubmitted(true);
            }}>Request a Silicon Friendly review</Button>}
        <ErrorNotice error={mutation.error} />
      </div>}
    </div>
  );
}
