"use client";

import { useId } from "react";
import { UserRoundPlus } from "lucide-react";
import { AccountMenu, AccountMenuAvatar, AccountMenuItem, AccountMenuSeparator } from "@teamofsilicons/silicon-ui/account-menu";

export interface SelectorAccount {
  uuid: string;
  display_name: string;
  id?: string | null;
  src?: string;
  org?: { name: string } | null;
}

export interface AccountSelectorProps {
  account: SelectorAccount;
  accounts: readonly SelectorAccount[];
  switchHref: (uuid: string) => string;
  addHref: string;
}

/** Choose the identity used for consent. */
export function AccountSelector({ account, accounts, switchHref, addHref }: AccountSelectorProps) {
  const id = "accounts" + useId().replace(/[^a-zA-Z0-9-]/g, "");
  const profiles = [account, ...accounts.filter(profile => profile.uuid !== account.uuid)];
  return (
    <AccountMenu id={id} name={account.display_name} avatarSrc={account.src} showIdentity={false}
      label={`Accounts, signed in as ${account.display_name}`}>
      {profiles.map(profile => {
        const handle = profile.id ?? profile.uuid;
        const current = profile.uuid === account.uuid;
        return (
          <AccountMenuItem key={profile.uuid} current={current}
            icon={<AccountMenuAvatar name={profile.display_name} src={profile.src} />}
            description={profile.org ? `${handle} · ${profile.org.name}` : handle}
            {...(current
              ? { popoverTarget: id, popoverTargetAction: "hide" as const }
              : { href: switchHref(profile.uuid) })}>
            {profile.display_name}
          </AccountMenuItem>
        );
      })}
      <AccountMenuSeparator />
      <AccountMenuItem icon={<UserRoundPlus size={16} strokeWidth={2} aria-hidden="true" />} href={addHref}>Add another account</AccountMenuItem>
    </AccountMenu>
  );
}
