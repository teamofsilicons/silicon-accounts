-- Birth dates: which ones somebody really gave (accounts_core::birth_date).
--
-- Every account has a date. Before this, sign-up set one 18 years back without asking, so nobody could
-- tell a real date from a made-up one. This only adds: the version before this one neither reads nor
-- writes these columns, and an account it makes meanwhile is told apart by the made-up date itself.

alter table accounts
    -- When somebody gave the date (the Carbon, or the app or organization that sent it). null = never,
    -- or before this migration.
    add column dob_given_at timestamptz,
    -- The date the account was set up with because nobody gave one. While `dob` still is this date and
    -- dob_given_at is null, the date is made up.
    add column dob_made_up date,
    -- When support corrected the date. It can do that once.
    add column dob_corrected_at timestamptz;

-- A linked account took its date over from the account it was made from. Where that one was made up, this
-- one is too, and only the other account's age shows it. Few rows: only linked accounts are looked at.
update accounts a set dob_made_up = a.dob
    from account_links mine
    where mine.account_uuid = a.uuid and a.kind = 'carbon' and exists (
        select 1 from account_links other join accounts o on o.uuid = other.account_uuid
        where other.main_uuid = mine.main_uuid and o.uuid <> a.uuid and o.kind = 'carbon' and o.dob = a.dob
          and abs(o.dob - ((o.created_at at time zone 'UTC')::date - interval '18 years')::date) <= 1);

-- Who was too young for an account at all (ACCOUNTS_MIN_AGE): only a keyed hash of the email, phone or
-- provider identity they proved, so a second try right away isn't asked for a date again. Swept when it ends.
create table signup_refusals (
    key_hash bytea primary key,
    until    timestamptz not null
);
create index signup_refusals_until_idx on signup_refusals (until);
