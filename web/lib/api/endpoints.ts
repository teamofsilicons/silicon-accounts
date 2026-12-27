/**
 * Every endpoint of the Silicon Accounts HTTP API as a typed function, grouped the way the API is. The account site
 * calls the session and account endpoints; app-authenticated ones take explicit credentials and exist for tools, docs
 * and tests. Shapes are the server's own (see types.ts); a few list endpoints are unwrapped to their items where the
 * server answers `{items}` and has no paging (noted per function).
 *
 * Calls that change state take `CallOptions`: pass `idempotencyKey` (keep one per logical action, see
 * lib/query/idempotency.ts) on endpoints the server makes idempotent, and `signal` to cancel.
 */
import { request, seg, formBody, type RequestOptions } from "./http";
import type {
  AccountSummary, AppDetail, AppProof, AppProofsQuery, AppPublic, AppUser, AppUserDetail, AppUsersQuery, AppVerificationRequest,
  BrowserSession, CliLoginChallenge, ConfigHistoryItem, ContactChallenge, ContactField, CreateSilicon,
  CustodianRequest, CustodianRequestStatus, DeliveriesQuery, DetailsAdd, DeviceAuthorization, DeviceRequest, EmailView, FlowCreate,
  FlowEnvelope, FlowView, HistoryItem, HistoryQuery, IdAvailability, IdentityView, ImportJob, ImportOptions, ImportRow,
  PasskeyCreationOptionsJSON, PasskeyRequestOptionsJSON, PasskeyView,
  ImportRowResult, ImportRowsQuery, Introspection, IssuedProof, Jwks, ManagedSilicon, Me, Meta, MyApp, MyProof,
  UserVerificationRequest, OidcDiscovery, OutboxMessage, OwnedApp, Page, PageQuery, PhoneView, PhotoUploaded, ProfileUpdate,
  ProofRevokeRequest, ProofVerification, ReplayRequest, ReplayResult, ReportReceipt, SessionInfo, ShortLivedToken,
  SigninConfigPatch, SiliconAppsApp, SiliconCreated, SiliconPhotoUploaded, SiliconSelfCreate, SiliconSelfCreated,
  SignupPhoto, SignupSubmit, StkRotated, TokenRequest, TokenResponse,
  TransferRequest, UpdateSilicon, UserInfo, WebhookDelivery, WebhookDeliveryDetail, WebhookTestQueued,
} from "./types";

/** App credentials for app-authenticated endpoints. */
export interface AppCredentials {
  appId: string;
  secret: string;
}

/** Calls that change state accept an Idempotency-Key and an abort signal. */
export interface CallOptions {
  idempotencyKey?: string;
  signal?: AbortSignal;
}

const asApp = (credentials: AppCredentials): RequestOptions["auth"] => ({ basic: { appId: credentials.appId, secret: credentials.secret } });
const pageQuery = (query: PageQuery | undefined) => ({ limit: query?.limit, cursor: query?.cursor ?? undefined });
const items = <T>(page: Page<T> | null): T[] => page?.items ?? [];

/* ------------------------------------------------- discovery ------------------------------------------------- */

export const meta = {
  /** `GET /meta`: name, version, environment, public and Silicon Apps URLs, configured providers. */
  get: (signal?: AbortSignal) => request<Meta>("/meta", { signal }),
  /** `GET /.well-known/openid-configuration`. */
  oidcDiscovery: () => request<OidcDiscovery>("/.well-known/openid-configuration"),
  /** `GET /.well-known/jwks.json`. */
  jwks: () => request<Jwks>("/.well-known/jwks.json"),
};

/* ---------------------------------------------- ids and lookups ---------------------------------------------- */

export const ids = {
  /**
   * `GET /ids/available?id=c:saket`: invalid ids answer 200 with reason "invalid" and a precise message; taken ids
   * carry free `suggestions`. With a session, your own reserved id answers available + reclaimable.
   */
  available: (id: string, signal?: AbortSignal) => request<IdAvailability>("/ids/available", { query: { id }, signal }),
};

export const accounts = {
  /** `GET /accounts/{uuid}` (session or app): AccountSummary, plus custodian for Silicons. 404 once deleted. */
  get: (uuid: string, credentials?: AppCredentials) => request<AccountSummary>(`/accounts/${seg(uuid)}`, { auth: credentials && asApp(credentials) }),
  /** `GET /accounts/by-id/{id}`: current ids only. */
  byId: (id: string, credentials?: AppCredentials) => request<AccountSummary>(`/accounts/by-id/${seg(id)}`, { auth: credentials && asApp(credentials) }),
};

/* ---------------------------------------------- hosted sign-in ---------------------------------------------- */

const flowCall = async (path: string, body?: unknown, signal?: AbortSignal): Promise<FlowView> =>
  (await request<FlowEnvelope>(path, { method: "POST", body: body ?? {}, signal })).flow;

export const flows = {
  /**
   * `POST /flows` (201): validates the app and redirect URI, sets the flow cookie. Before the redirect URI is
   * validated errors are 400 unknown_app / app_disabled / redirect_uri_not_registered with no redirect (show an
   * error page); after it, errors carry `details.redirect_to` (ApiError.redirectTo).
   */
  create: async (body: FlowCreate, signal?: AbortSignal) => (await request<FlowEnvelope>("/flows", { method: "POST", body, signal })).flow,
  /** `GET /flows/{id}` (flow cookie). Also finalizes a Google/Apple leg. Idempotent after completion. */
  get: async (id: string, signal?: AbortSignal) => (await request<FlowEnvelope>(`/flows/${seg(id)}`, { signal, quiet401: true })).flow,
  /** Continue as the browser's signed-in account. */
  continueAs: (id: string) => flowCall(`/flows/${seg(id)}/continue`),
  /** Forget the chosen account for this flow (back to choose_method). */
  switchAccount: (id: string) => flowCall(`/flows/${seg(id)}/switch`),
  selectAccount: (id: string, account_uuid: string) => flowCall(`/flows/${seg(id)}/select-account`, { account_uuid }),
  /** Send a sign-in code to an email. */
  email: (id: string, email: string) => flowCall(`/flows/${seg(id)}/email`, { email }),
  /** Send a sign-in code by SMS; `country` is the default for local-format numbers (omit it for "+CC…" numbers). */
  phone: (id: string, phone: string, country?: string) => flowCall(`/flows/${seg(id)}/phone`, { phone, country }),
  /** Resend the current challenge (counts toward the send limit). */
  resend: (id: string) => flowCall(`/flows/${seg(id)}/resend`),
  /** Verify the 6-digit code. Errors: invalid_code (422, remaining_attempts), code_expired (410), verification_locked (423). */
  verify: (id: string, code: string) => flowCall(`/flows/${seg(id)}/verify`, { code }),
  /**
   * `POST /flows/{id}/passkey/options`: the request options for `navigator.credentials.get()` (lib/passkey.ts).
   * 403 method_not_enabled when the app turned passkeys off.
   */
  passkeyOptions: (id: string) => request<PasskeyRequestOptionsJSON>(`/flows/${seg(id)}/passkey/options`, { method: "POST", body: {} }),
  /**
   * `POST /flows/{id}/passkey`: the browser's answer signs the passkey's account in. 401 passkey_unknown (no account
   * has it) or passkey_invalid; a refusal leaves the flow at choose_method with `error` set.
   */
  passkey: (id: string, credential: unknown) => flowCall(`/flows/${seg(id)}/passkey`, { credential }),
  /** Start Google or Apple: navigate the top-level window to the returned `authorize_url`. */
  oauthStart: (id: string, provider: "google" | "apple") => request<{ authorize_url: string }>(`/flows/${seg(id)}/oauth/${provider}`, { method: "POST", body: {} }),
  /**
   * `POST /flows/{id}/signup/photo` (201, flow and sign-up cookies): the photo picked on the sign-up page (PNG, JPEG,
   * WebP or GIF, ≤ 2 MB). It replaces an earlier one and becomes the prefilled `signup.pfp_url`; the account takes it
   * when it is created (`pfp_url: null` in the sign-up discards it). 403 signup_not_bound, 409 invalid_step, 413/415/422.
   */
  uploadSignupPhoto: (id: string, file: Blob) =>
    request<SignupPhoto>(`/flows/${seg(id)}/signup/photo`, { method: "POST", raw: file, contentType: file.type || "application/octet-stream" }),
  /** Create the account (or finish an imported one). 409 id_taken with details.suggestions. */
  signup: (id: string, body: SignupSubmit) => flowCall(`/flows/${seg(id)}/signup`, body),
  /**
   * `POST /flows/{id}/details/add` (step details): sends a code to a missing email or phone of the current page
   * (`{email}` or `{phone, country?}`). 409 email_in_use / phone_in_use; send limits as for sign-in codes.
   */
  detailsAdd: (id: string, body: DetailsAdd) => flowCall(`/flows/${seg(id)}/details/add`, body),
  /** `POST /flows/{id}/details/verify`: the code; the email or phone joins the account (primary when it has none). */
  detailsVerify: (id: string, code: string) => flowCall(`/flows/${seg(id)}/details/verify`, { code }),
  /**
   * `POST /flows/{id}/details/continue`: `share` = the optional details of this page the Carbon ticked. Moves on to
   * the next page, the review, or completes. 409 requirements_missing (details.missing) while a required one is missing.
   */
  detailsContinue: (id: string, share: ContactField[]) => flowCall(`/flows/${seg(id)}/details/continue`, { share }),
  /** `POST /flows/{id}/details/back`: the previous page (choices kept); from the review, the last page. */
  detailsBack: (id: string) => flowCall(`/flows/${seg(id)}/details/back`),
  /**
   * `POST /flows/{id}/review`: approve completes the sign-in (code); `approve: false` cancels it from any details page
   * or the review (the browser goes back with error=access_denied).
   */
  review: (id: string, approve: boolean) => flowCall(`/flows/${seg(id)}/review`, { approve }),
};

/** The /authorize URL an app sends a browser to (also what /sign-in builds for the account site itself). */
export function authorizeUrl(params: FlowCreate, base = ""): string {
  const query = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) if (value !== undefined && value !== null && value !== "") query.set(key, String(value));
  return `${base}/authorize?${query.toString()}`;
}

/* --------------------------------------- browser session, device, CLI --------------------------------------- */

export const session = {
  /** `GET /session`: resolves null when there is no session (the server answers 401). */
  get: async (signal?: AbortSignal): Promise<BrowserSession | null> => {
    try {
      return await request<BrowserSession>("/session", { signal, quiet401: true });
    } catch (error) {
      if (error instanceof Error && "status" in error && (error as { status: number }).status === 401) return null;
      throw error;
    }
  },
  /** `POST /session/signout` (204): revokes this browser session and clears its cookies (also a waiting sign-up). */
  signOut: () => request<null>("/session/signout", { method: "POST", body: {}, quiet401: true }),
};

export const device = {
  /** `POST /device/authorize` (public): starts the CLI device flow. */
  authorize: (clientLabel?: string) => request<DeviceAuthorization>("/device/authorize", { method: "POST", body: { client_label: clientLabel } }),
  /** `GET /device/{user_code}` (Carbon session; case-insensitive, dash optional). 404/409/410 as documented. */
  get: (userCode: string) => request<DeviceRequest>(`/device/${seg(userCode)}`),
  /** 204. A Silicon session gets 403 carbon_only. */
  approve: (userCode: string) => request<null>(`/device/${seg(userCode)}/approve`, { method: "POST", body: {} }),
  deny: (userCode: string) => request<null>(`/device/${seg(userCode)}/deny`, { method: "POST", body: {} }),
};

export const cliLogin = {
  /** `POST /cli/login/start`: existing active Carbons only (404 account_not_found otherwise). */
  start: (contact: { email: string } | { phone: string; country?: string }) => request<CliLoginChallenge>("/cli/login/start", { method: "POST", body: contact }),
  /** `POST /cli/login/verify`: first-party token response (aud=silicon-accounts). */
  verify: (challengeId: string, code: string, clientLabel?: string) =>
    request<TokenResponse>("/cli/login/verify", { method: "POST", body: { challenge_id: challengeId, code, client_label: clientLabel } }),
};

/* --------------------------------------------- my account --------------------------------------------- */

export const me = {
  /** `GET /me`: the full own view (Carbon or Silicon). */
  get: (signal?: AbortSignal) => request<Me>("/me", { signal }),
  /** `PATCH /me` → Me. Silicons cannot change dob (422 dob_immutable); unknown fields answer 422. */
  update: (patch: ProfileUpdate) => request<Me>("/me", { method: "PATCH", body: patch }),
  /** `POST /me/photo` (201): PNG, JPEG, WebP or GIF, ≤ 2 MB, ≤ 8192 px per side, 20 per hour. */
  uploadPhoto: (file: Blob, options?: CallOptions) =>
    request<PhotoUploaded>("/me/photo", { method: "POST", raw: file, contentType: file.type || "application/octet-stream", idempotencyKey: options?.idempotencyKey, signal: options?.signal }),
  /** `DELETE /me/photo` → Me (back to the default photo). */
  removePhoto: () => request<Me>("/me/photo", { method: "DELETE" }),
  /**
   * `POST /me/id` → Me. 409 id_taken (details.suggestions) / id_reserved (details.reserved_until), 422 invalid_id,
   * 429 rate_limited after 5 changes per rolling 24 h. The old id stays reserved for you for 10 days.
   */
  changeId: (id: string) => request<Me>("/me/id", { method: "POST", body: { id } }),
  /** `DELETE /me` (204). 409 custodian_of_silicons (details.silicons) while you are custodian of any Silicon. */
  deleteAccount: (confirm: string) => request<null>("/me", { method: "DELETE", body: { confirm } }),

  emails: {
    /** `GET /me/emails` (no paging; the items). */
    list: async () => items(await request<Page<EmailView>>("/me/emails")),
    /** Sends a code (409 email_in_use / email_already_added, 422 email_limit_reached at 10). */
    add: (email: string) => request<ContactChallenge>("/me/emails", { method: "POST", body: { email } }),
    /** Adds the verified email; answers the whole list. Wrong codes count per address (422 / 423 like the flow). */
    verify: async (challengeId: string, code: string) => items(await request<Page<EmailView>>("/me/emails/verify", { method: "POST", body: { challenge_id: challengeId, code } })),
    makePrimary: async (email: string) => items(await request<Page<EmailView>>(`/me/emails/${seg(email)}/primary`, { method: "POST", body: {} })),
    /** 409 cannot_remove_primary. */
    remove: async (email: string) => items(await request<Page<EmailView>>(`/me/emails/${seg(email)}`, { method: "DELETE" })),
  },

  phones: {
    list: async () => items(await request<Page<PhoneView>>("/me/phones")),
    /** `country` is the default for local-format numbers; omit it for a number written with its "+CC" calling code. */
    add: (phone: string, country?: string) => request<ContactChallenge>("/me/phones", { method: "POST", body: { phone, country } }),
    verify: async (challengeId: string, code: string) => items(await request<Page<PhoneView>>("/me/phones/verify", { method: "POST", body: { challenge_id: challengeId, code } })),
    makePrimary: async (phone: string) => items(await request<Page<PhoneView>>(`/me/phones/${seg(phone)}/primary`, { method: "POST", body: {} })),
    remove: async (phone: string) => items(await request<Page<PhoneView>>(`/me/phones/${seg(phone)}`, { method: "DELETE" })),
  },

  identities: {
    list: async () => items(await request<Page<IdentityView>>("/me/identities")),
    /** 409 last_sign_in_method when it is the only way left to sign in. */
    remove: (provider: "google" | "apple", subject: string) => request<null>(`/me/identities/${seg(provider)}/${seg(subject)}`, { method: "DELETE" }),
  },

  passkeys: {
    list: async () => items(await request<Page<PasskeyView>>("/me/passkeys")),
    /**
     * `POST /me/passkeys/options`: the creation options for `navigator.credentials.create()`. The account site's
     * session only, signed in within 30 minutes: 403 reauthentication_required otherwise.
     */
    options: () => request<PasskeyCreationOptionsJSON>("/me/passkeys/options", { method: "POST", body: {} }),
    /** `POST /me/passkeys` (201): finishes adding it. 409 passkey_in_use / passkey_registration_expired, 400 passkey_invalid. */
    add: (credential: unknown, name?: string) => request<PasskeyView>("/me/passkeys", { method: "POST", body: { credential, name } }),
    rename: (id: string, name: string) => request<PasskeyView>(`/me/passkeys/${seg(id)}`, { method: "PATCH", body: { name } }),
    /** 409 last_sign_in_method when it is the only way left to sign in. */
    remove: (id: string) => request<null>(`/me/passkeys/${seg(id)}`, { method: "DELETE" }),
  },

  apps: {
    /** Apps I have signed into (the first-party `silicon-accounts` is never listed). */
    list: (query?: PageQuery) => request<Page<MyApp>>("/me/apps", { query: pageQuery(query) }),
    /** Removes an app's access (204): its sessions and User verification proofs about me are revoked and it is told. */
    removeAccess: (appId: string) => request<null>(`/me/apps/${seg(appId)}`, { method: "DELETE" }),
  },

  sessions: {
    /** Browser sessions and first-party (CLI / Silicon) sign-ins. */
    list: (query?: PageQuery) => request<Page<SessionInfo>>("/me/sessions", { query: pageQuery(query) }),
    revoke: (id: string) => request<null>(`/me/sessions/${seg(id)}`, { method: "DELETE" }),
  },

  /** Sign-ins, id changes, custodian changes, proofs, app access and security events, newest first. */
  history: (query?: HistoryQuery) => request<Page<HistoryItem>>("/me/history", { query: { ...pageQuery(query), kind: query?.kind } }),

  proofs: {
    /** User verification proofs issued on my behalf. */
    list: (query?: PageQuery) => request<Page<MyProof>>("/me/proofs", { query: pageQuery(query) }),
    revoke: (proofId: string) => request<null>(`/me/proofs/${seg(proofId)}`, { method: "DELETE" }),
  },

  /** `POST /me/short-lived-tokens`: a 2-minute, single-use token an app exchanges for this account's tokens. */
  shortLivedToken: (appId: string) => request<ShortLivedToken>("/me/short-lived-tokens", { method: "POST", body: { app_id: appId } }),

  /** Apps this Carbon owns (the developer site lists them; kept here for tools and docs). */
  ownedApps: (query?: PageQuery) => request<Page<OwnedApp>>("/me/owned-apps", { query: pageQuery(query) }),

  /** Silicons this Carbon is custodian of. `{uuid}` accepts the si:id too. Unknown body fields answer 422. */
  silicons: {
    list: (query?: PageQuery) => request<Page<ManagedSilicon>>("/me/silicons", { query: pageQuery(query) }),
    /** Creates a Silicon with me as custodian (201). A generated STK is in the answer exactly once. */
    create: (body: CreateSilicon, options?: CallOptions) => request<SiliconCreated>("/me/silicons", { method: "POST", body, idempotencyKey: options?.idempotencyKey, signal: options?.signal }),
    get: (uuid: string) => request<ManagedSilicon>(`/me/silicons/${seg(uuid)}`),
    update: (uuid: string, patch: UpdateSilicon) => request<ManagedSilicon>(`/me/silicons/${seg(uuid)}`, { method: "PATCH", body: patch }),
    /** Shares the 5-changes-per-24-hours limit with the Silicon's own POST /me/id (429). */
    changeId: (uuid: string, id: string) => request<ManagedSilicon>(`/me/silicons/${seg(uuid)}/id`, { method: "POST", body: { id } }),
    /** `POST /me/silicons/{uuid}/photo` (201): the custodian uploads the Silicon's photo (same rules as /me/photo). */
    uploadPhoto: (uuid: string, file: Blob, options?: CallOptions) =>
      request<SiliconPhotoUploaded>(`/me/silicons/${seg(uuid)}/photo`, { method: "POST", raw: file, contentType: file.type || "application/octet-stream", idempotencyKey: options?.idempotencyKey, signal: options?.signal }),
    /** Kills the old STK at once and signs the Silicon out everywhere. Omit `stk` to generate one (shown once). */
    rotateStk: (uuid: string, stk?: string, options?: CallOptions) =>
      request<StkRotated>(`/me/silicons/${seg(uuid)}/stk`, { method: "POST", body: stk ? { stk } : {}, idempotencyKey: options?.idempotencyKey, signal: options?.signal }),
    /**
     * Asks another Carbon (`c:id` or email) to take over (201); they have 14 days to accept. 409 transfer_pending,
     * 422 transfer_to_self, 404 custodian_not_found, 429 after 30 per hour.
     */
    transfer: async (uuid: string, to: string) => (await request<{ request: TransferRequest }>(`/me/silicons/${seg(uuid)}/transfer`, { method: "POST", body: { to } })).request,
    cancelTransfer: (uuid: string) => request<null>(`/me/silicons/${seg(uuid)}/transfer`, { method: "DELETE" }),
    /** Deletes the Silicon account (204); `confirm` must be its si:id. */
    remove: (uuid: string, confirm: string) => request<null>(`/me/silicons/${seg(uuid)}`, { method: "DELETE", body: { confirm } }),
  },

  /** Custodian requests addressed to me (by uuid or any verified email of mine). */
  custodianRequests: {
    list: (query?: PageQuery) => request<Page<CustodianRequest>>("/me/custodian-requests", { query: pageQuery(query) }),
    /** 204. 404 custodian_request_not_found, 409 custodian_request_not_pending, 410 custodian_request_expired… */
    accept: (id: string) => request<null>(`/me/custodian-requests/${seg(id)}/accept`, { method: "POST", body: {} }),
    decline: (id: string) => request<null>(`/me/custodian-requests/${seg(id)}/decline`, { method: "POST", body: {} }),
  },
};

/* ---------------------------------------------- Silicons (public) ---------------------------------------------- */

export const silicons = {
  /** `POST /silicons` (201): a Silicon creates its own account and names a custodian (c:id or email). */
  selfCreate: (body: SiliconSelfCreate, options?: CallOptions) => request<SiliconSelfCreated>("/silicons", { method: "POST", body, idempotencyKey: options?.idempotencyKey, signal: options?.signal }),
  /** `GET /silicons/requests/{id}` with the `sarq_…` request token. */
  requestStatus: (id: string, requestToken: string) => request<CustodianRequestStatus>(`/silicons/requests/${seg(id)}`, { auth: { bearer: requestToken } }),
  /** `POST /silicons/login`: si:id + STK → first-party tokens. 401 invalid_credentials, 403 custodian_pending, 423 login_locked. */
  login: (id: string, stk: string, clientLabel?: string) => request<TokenResponse>("/silicons/login", { method: "POST", body: { id, stk, client_label: clientLabel } }),
};

/* --------------------------------------------------- apps --------------------------------------------------- */

/** For app-or-owner endpoints: the owner's session (default) or the app's own credentials. */
type Owner = AppCredentials | undefined;
const ownerAuth = (credentials: Owner) => (credentials ? asApp(credentials) : undefined);
type OwnerCall = CallOptions & { credentials?: AppCredentials };

export const apps = {
  /** `GET /apps/{app_id}/public` (CORS *). */
  public: (appId: string, signal?: AbortSignal) => request<AppPublic>(`/apps/${seg(appId)}/public`, { signal }),
  /** `GET /apps/{app_id}`: config with secrets masked, webhook, stats. 403 not_app_owner / app_mismatch. */
  get: (appId: string, credentials?: Owner) => request<AppDetail>(`/apps/${seg(appId)}`, { auth: ownerAuth(credentials) }),
  /** `PATCH /apps/{app_id}/signin-config`: deep merge; 422 with details.fields; 409 config_version_conflict. */
  updateSigninConfig: (appId: string, patch: SigninConfigPatch, options?: OwnerCall) =>
    request<AppDetail>(`/apps/${seg(appId)}/signin-config`, { method: "PATCH", body: patch, idempotencyKey: options?.idempotencyKey, auth: ownerAuth(options?.credentials), signal: options?.signal }),
  configHistory: (appId: string, query?: PageQuery, credentials?: Owner) =>
    request<Page<ConfigHistoryItem>>(`/apps/${seg(appId)}/signin-config/history`, { query: pageQuery(query), auth: ownerAuth(credentials) }),

  users: (appId: string, query?: AppUsersQuery, credentials?: Owner) =>
    request<Page<AppUser>>(`/apps/${seg(appId)}/users`, { query: { ...pageQuery(query), q: query?.q, status: query?.status, kind: query?.kind, source: query?.source }, auth: ownerAuth(credentials) }),
  /** One member with its last 20 sign-ins. 404 user_not_found. */
  user: (appId: string, uuid: string, credentials?: Owner) => request<AppUserDetail>(`/apps/${seg(appId)}/users/${seg(uuid)}`, { auth: ownerAuth(credentials) }),

  imports: {
    /** Starts an import from JSON rows (202). 422 unknown_columns unless options.ignore_unknown_columns. */
    startRows: async (appId: string, rows: ImportRow[], options: ImportOptions = {}, call?: OwnerCall) =>
      (await request<{ job: ImportJob }>(`/apps/${seg(appId)}/imports`, { method: "POST", body: { rows, options }, idempotencyKey: call?.idempotencyKey, auth: ownerAuth(call?.credentials), signal: call?.signal })).job,
    /** Starts an import from CSV text or a file (202); options travel as query parameters. */
    startCsv: async (appId: string, csv: string | Blob, options: ImportOptions = {}, call?: OwnerCall) =>
      (await request<{ job: ImportJob }>(`/apps/${seg(appId)}/imports`, {
        method: "POST",
        raw: csv,
        contentType: "text/csv",
        query: { default_country: options.default_country, ignore_unknown_columns: options.ignore_unknown_columns, dry_run: options.dry_run, update_existing: options.update_existing },
        idempotencyKey: call?.idempotencyKey,
        auth: ownerAuth(call?.credentials),
        signal: call?.signal,
      })).job,
    list: (appId: string, query?: PageQuery, credentials?: Owner) => request<Page<ImportJob>>(`/apps/${seg(appId)}/imports`, { query: pageQuery(query), auth: ownerAuth(credentials) }),
    get: async (appId: string, jobId: string, credentials?: Owner) => (await request<{ job: ImportJob }>(`/apps/${seg(appId)}/imports/${seg(jobId)}`, { auth: ownerAuth(credentials) })).job,
    /** Row results, filterable by outcome and by message level and code. */
    rows: (appId: string, jobId: string, query?: ImportRowsQuery, credentials?: Owner) =>
      request<Page<ImportRowResult>>(`/apps/${seg(appId)}/imports/${seg(jobId)}/rows`, { query: { ...pageQuery(query), outcome: query?.outcome, level: query?.level, code: query?.code }, auth: ownerAuth(credentials) }),
  },

  webhook: {
    /**
     * Sets the URL and keeps the stored signing secret (`secret` null) and the update picks (`events`, null = every
     * update). A new `whsec_…` secret comes back (shown once) only when none was stored: the first save, or the first
     * after the webhook was removed. `rotateSecret` replaces it.
     */
    set: (appId: string, url: string, options?: OwnerCall) =>
      request<{ url: string; secret: string | null; events: string[] | null }>(`/apps/${seg(appId)}/webhook`, { method: "PUT", body: { url }, idempotencyKey: options?.idempotencyKey, auth: ownerAuth(options?.credentials), signal: options?.signal }),
    /** 204; pending deliveries become failed. */
    remove: (appId: string, credentials?: Owner) => request<null>(`/apps/${seg(appId)}/webhook`, { method: "DELETE", auth: ownerAuth(credentials) }),
    rotateSecret: (appId: string, options?: OwnerCall) =>
      request<{ secret: string }>(`/apps/${seg(appId)}/webhook/rotate-secret`, { method: "POST", body: {}, idempotencyKey: options?.idempotencyKey, auth: ownerAuth(options?.credentials), signal: options?.signal }),
    /** Enqueues a `ping` event (202). */
    test: (appId: string, options?: OwnerCall) =>
      request<WebhookTestQueued>(`/apps/${seg(appId)}/webhook/test`, { method: "POST", body: {}, idempotencyKey: options?.idempotencyKey, auth: ownerAuth(options?.credentials), signal: options?.signal }),
    deliveries: (appId: string, query?: DeliveriesQuery, credentials?: Owner) =>
      request<Page<WebhookDelivery>>(`/apps/${seg(appId)}/webhook/deliveries`, { query: { ...pageQuery(query), status: query?.status }, auth: ownerAuth(credentials) }),
    /** One delivery with its attempts and payload (redacted when the app lost access to the account). */
    delivery: (appId: string, deliveryId: string, credentials?: Owner) => request<WebhookDeliveryDetail>(`/apps/${seg(appId)}/webhook/deliveries/${seg(deliveryId)}`, { auth: ownerAuth(credentials) }),
    /** Re-queues up to 100 deliveries to the current URL with the current secret; skips accounts that lost access (200 with `skipped`). */
    replay: (appId: string, body: ReplayRequest, options?: OwnerCall) =>
      request<ReplayResult>(`/apps/${seg(appId)}/webhook/replay`, { method: "POST", body, idempotencyKey: options?.idempotencyKey, auth: ownerAuth(options?.credentials), signal: options?.signal }),
  },

  proofs: {
    /** Proofs issued by the app. */
    list: (appId: string, query?: AppProofsQuery, credentials?: Owner) =>
      request<Page<AppProof>>(`/apps/${seg(appId)}/proofs`, { query: { ...pageQuery(query), kind: query?.kind, status: query?.status }, auth: ownerAuth(credentials) }),
    /** Issue an app-to-app proof for exactly one `receiving_app` (201; tokens shown once). The owner's session is enough. */
    createAppVerification: (appId: string, body: AppVerificationRequest, options?: OwnerCall) =>
      request<IssuedProof>(`/apps/${seg(appId)}/proofs/app-verification`, { method: "POST", body, idempotencyKey: options?.idempotencyKey, auth: ownerAuth(options?.credentials), signal: options?.signal }),
    revoke: (appId: string, proofId: string, credentials?: Owner) => request<null>(`/apps/${seg(appId)}/proofs/${seg(proofId)}`, { method: "DELETE", auth: ownerAuth(credentials) }),
  },
};

/* ------------------------------------------- proofs (app credentials) ------------------------------------------- */

export const proofs = {
  issueUserVerification: (credentials: AppCredentials, body: UserVerificationRequest, options?: CallOptions) =>
    request<IssuedProof>("/proofs/user-verification", { method: "POST", body, auth: asApp(credentials), idempotencyKey: options?.idempotencyKey, signal: options?.signal }),
  issueAppVerification: (credentials: AppCredentials, body: AppVerificationRequest, options?: CallOptions) =>
    request<IssuedProof>("/proofs/app-verification", { method: "POST", body, auth: asApp(credentials), idempotencyKey: options?.idempotencyKey, signal: options?.signal }),
  refresh: (credentials: AppCredentials, proofRefreshToken: string, accessTtlSeconds?: number) =>
    request<IssuedProof>("/proofs/refresh", { method: "POST", body: { proof_refresh_token: proofRefreshToken, access_ttl_seconds: accessTtlSeconds }, auth: asApp(credentials) }),
  /** The verifying app must be the proof's receiving app; anything else answers exactly {valid:false, expires_at:null}. */
  verify: (credentials: AppCredentials, proofToken: string) => request<ProofVerification>("/proofs/verify", { method: "POST", body: { proof_token: proofToken }, auth: asApp(credentials) }),
  revoke: (credentials: AppCredentials, body: ProofRevokeRequest) => request<null>("/proofs/revoke", { method: "POST", body, auth: asApp(credentials) }),
};

/* --------------------------------------------- OAuth / OIDC (apps) --------------------------------------------- */

export const oauth = {
  /** `POST /oauth/token` (form-encoded). Errors are RFC 6749 (`invalid_grant`, `authorization_pending`…) mapped to ApiError.code. */
  token: (body: TokenRequest, credentials?: AppCredentials) =>
    request<TokenResponse>("/oauth/token", { method: "POST", raw: formBody(body as unknown as Record<string, string | undefined>), contentType: "application/x-www-form-urlencoded", auth: credentials && asApp(credentials) }),
  /** `POST /oauth/revoke`: always 200 (RFC 7009). */
  revoke: (token: string, credentials?: AppCredentials, clientId?: string) =>
    request<null>("/oauth/revoke", { method: "POST", raw: formBody({ token, client_id: credentials ? undefined : clientId }), contentType: "application/x-www-form-urlencoded", auth: credentials && asApp(credentials) }),
  introspect: (token: string, credentials: AppCredentials) =>
    request<Introspection>("/oauth/introspect", { method: "POST", raw: formBody({ token }), contentType: "application/x-www-form-urlencoded", auth: asApp(credentials) }),
  /** `GET /userinfo` with an app access token. */
  userinfo: (accessToken: string) => request<UserInfo>("/userinfo", { auth: { bearer: accessToken } }),
};

/* ---------------------------------------- reports, dev, internal ---------------------------------------- */

export const reports = {
  /** `POST /reports` (201): mailed to the Silicon Accounts maintainers (5/hour per network). pr_url must be https. */
  create: (message: string, prUrl?: string, options?: CallOptions) =>
    request<ReportReceipt>("/reports", { method: "POST", body: { message, pr_url: prUrl }, idempotencyKey: options?.idempotencyKey, signal: options?.signal, quiet401: true }),
};

export const devOutbox = {
  /** `GET /dev/outbox`: only when the server exposes it (never in production; 404 otherwise). */
  list: (query?: { to?: string; purpose?: string; limit?: number }) => request<Page<OutboxMessage>>("/dev/outbox", { query }),
};

export const internal = {
  /** `POST /internal/apps/sync`: the Silicon Apps stand-in (service token). */
  syncApps: (internalToken: string, appsToSync: SiliconAppsApp[]) => request<unknown>("/internal/apps/sync", { method: "POST", body: { apps: appsToSync }, auth: { bearer: internalToken } }),
};

/** Everything, as one object: `api.me.get()`, `api.flows.verify(id, code)`… */
export const api = { meta, ids, accounts, flows, session, device, cliLogin, me, silicons, apps, proofs, oauth, reports, devOutbox, internal };
export type Api = typeof api;

/** Narrowing helper: the Carbon view of Me (throws a precise error for a Silicon). */
export function carbonOnly(value: Me): Extract<Me, { kind: "carbon" }> {
  if (value.kind !== "carbon") throw new Error(`This page is for Carbons; ${value.id ?? value.uuid} is a Silicon.`);
  return value;
}
