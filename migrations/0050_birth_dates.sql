-- Birth dates: which ones somebody really gave (accounts_core::birth_date).
--
-- Every account has a date. Before this, sign-up set one 18 years back without asking, so nobody could
-- tell a real date from a made-up one. An account without a row here is from before, or was made by the
-- version before this one while it still ran: the date itself tells which it is.
--
-- These facts have a table of their own so that `accounts` stays as it is. The version before this one reads
-- whole rows of it (`select a.*`) at sign-in, and Postgres refuses a prepared statement whose columns
-- changed: a new column would fail those sign-ins until the last old server is gone.
create table account_birth_dates (
    account_uuid text collate "C" primary key,
    -- When somebody gave the date: the Carbon, or the app or organization that sent it.
    given_at     timestamptz,
    -- The date the account was set up with because nobody gave one. While accounts.dob still is this date
    -- and given_at is null, the date is made up.
    made_up      date,
    -- When support corrected the date. It can do that once.
    corrected_at timestamptz
);

-- A linked account took its date over from the account it was made from. Where that one was made up, this
-- one is too, and only the other account's age shows it. Few rows: only linked accounts are looked at.
insert into account_birth_dates (account_uuid, made_up)
    select a.uuid, a.dob from account_links mine join accounts a on a.uuid = mine.account_uuid
    where a.kind = 'carbon' and exists (
        select 1 from account_links other join accounts o on o.uuid = other.account_uuid
        where other.main_uuid = mine.main_uuid and o.uuid <> a.uuid and o.kind = 'carbon' and o.dob = a.dob
          and abs(o.dob - ((o.created_at at time zone 'UTC')::date - interval '18 years')::date) <= 1)
    on conflict do nothing;

-- Who was too young for an account at all (ACCOUNTS_MIN_AGE): only a keyed hash of the email, phone or
-- provider identity they proved, so a second try right away isn't asked for a date again. Swept when it ends.
create table signup_refusals (
    key_hash bytea primary key,
    until    timestamptz not null
);
create index signup_refusals_until_idx on signup_refusals (until);

-- Last, because it holds back writes to `accounts` until this migration is committed.
alter table account_birth_dates add constraint account_birth_dates_account_uuid_fkey
    foreign key (account_uuid) references accounts (uuid) on delete cascade;
