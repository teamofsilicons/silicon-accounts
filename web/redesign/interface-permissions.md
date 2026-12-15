# Interface permissions

Design review, 2026-12-15. The nested list is implemented. The access summary and editing flow below are proposals.

## What accepting does today

When you continue to Beetle, Silicon Accounts returns a code. Beetle exchanges it for its own account
details and one access token and account record per approved app. Beetle receives those records directly.
The app names identify where Beetle can use each token. They do not mean each app has already received
a copy or that a field is hidden from Beetle.

- **Beetle itself** gets your name, Carbon ID and account identifiers, plus details approved on its own
  sign-in pages. This is separate from the app list.
- **Each selected app** has a separate set of permissions. It includes your profile, any details the app
  needs and the extras you selected for that app. Turning off email for Silicon DM leaves it out of DM’s
  record for this sign-in. Beetle can still see email if you share it through Silicon Accounts profile
  or directly with Beetle.
- **Silicon Accounts profile** lets Beetle act on your actual account. Editing allows name, photo and
  Carbon ID changes. Editing date of birth or time zone also needs that detail on this same grant.
  It does not allow changing your sign-in email or phone. Managing Silicons includes creating, editing
  and deleting them and replacing their sign-in keys.

The hosted review initially selects every app and optional permission, including both management actions.
The API accepts only the choices offered for each app. Trusted Interfaces can skip this review.

## What you can change today

Under **Connected Apps → Interfaces**, Remove ends the Interface’s sessions and its app tokens. Your direct
sign-ins remain. Removing an app itself is broader and signs you out of that app across connections.
The Interface list exposes sessions and app IDs, with no per-field editor. A new approval can narrow the
new session while an older session still has access.

There is also a separate account-wide record for each app. An Interface sign-in **adds** approved fields
to that record. A direct sign-in with an explicit review can **replace** it. Connected Apps and subscribed
app updates use the app record. Removing Beetle alone does not subtract those fields. Previously delivered
data may still be held by a recipient.

## Proposed experience

1. Keep the compact list grouped by app. Add **Who sees what** above it. Group the same choices by detail,
   list every route through which Beetle can read it, and show actions separately. Use actual values when
   available. Distinguish a missing value from an unchecked permission.
2. When a choice changes, name any remaining route in one line. For example, “Beetle can still see your email
   through Silicon Accounts profile.” A required field stays locked for its app. Let the person deselect that
   app. If two apps need different access, evaluate them independently.
3. Reuse that summary in **Connected Apps → Interfaces → Beetle**. Open **Edit access** with the saved choices.
   Let the person narrow access across Beetle’s sessions. Show which apps would stop working before removal.
   Ask again before adding access. Never silently restore a choice someone switched off.
4. Explain sensitive actions before approval, especially deletion and key replacement. Consider separate opt-in
   for both management permissions. The current selection defaults are unchanged.

## What the service would need

Keep direct app access, direct Interface access and each Interface-to-app grant distinct. Return the source
and effective permissions for each active connection. On an edit, update the relevant sessions, retire
credentials carrying removed permissions and recalculate app updates from remaining grants. A refresh must
respect those edits. Keep unrelated direct sign-ins intact. Do not infer a direct grant by subtracting
Interface scopes from a combined record. A field could have been granted both ways.

An app cannot configure a field as both required and optional. An action that needs another grant must
have both on the same connection. A new requirement needs a fresh decision for a reviewed Interface.
Keep organization restrictions and trusted Interface rules explicit when describing effective access.

### Implementation references

- [Hosted selection and defaults](../components/auth/interface-authorize.tsx) and [Connected Apps](../components/account/apps/interface-access.tsx)
- [Interface approval, exchange, refresh and removal](../../crates/auth/src/interfaces.rs) and [profile editing](../../crates/account/src/interface_profile.rs)
- [Direct sign-in](../../crates/auth/src/flow/next.rs), [app memberships](../../crates/core/src/repo/memberships.rs) and [app updates](../../crates/core/src/events.rs)
- [Configuration validation](../../crates/core/src/models/signin_config.rs) and [Silicon management](../../docs/start/interface-accounts.md)
