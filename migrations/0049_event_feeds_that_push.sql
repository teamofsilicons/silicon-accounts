-- Event feeds that push: an app keeps one connection open, hears of a change as soon as it is
-- committed, and acknowledges it. What it didn't acknowledge is sent again (accounts_core::repo::feeds).
--
-- Three feeds, all alike: 'account_events' (an app's stream subscription, webhook_events),
-- 'sign_outs' (which accounts' sign-ins at the app ended) and 'work_events' (Silicon Organizations).

-- The order of a feed is the order in which its events were committed. A sequence alone doesn't give
-- that: it hands out a number at the insert, so a transaction that took 9 and committed after the one
-- that took 10 would be skipped by a reader that is past 10. So an event gets its number when its
-- transaction commits, one transaction at a time: whoever sees a number sees every lower one.
-- The lock is the last thing a transaction takes and lasts only for the commit, where the notification
-- makes commits wait for each other anyway.
create function lock_event_numbers() returns void language sql as $$
    select pg_advisory_xact_lock(73004901)
$$;

-- "<feed> <app_id>": there are new events. Sent on commit, and once per transaction. Who listens:
-- accounts_core::signals.
create function notify_feed(feed text, app_id text) returns void language sql as $$
    select pg_notify('accounts_feeds', feed || ' ' || app_id)
$$;

-- Account events -----------------------------------------------------------------------------------
-- Only events of a stream subscription get a number. (feed_era and tx_id, which ordered the feed
-- before, are no longer read. They stay for a server of the version before this one.)
create sequence webhook_events_cursor;
alter table webhook_events add column cursor bigint;
update webhook_events e set cursor = o.n
    from (select e.event_id, row_number() over (order by e.feed_era, e.tx_id, e.event_id) as n
          from webhook_events e join app_event_subscriptions s on s.id = e.subscription_id and s.delivery = 'stream') o
    where o.event_id = e.event_id;
select setval('webhook_events_cursor', greatest(1, (select max(cursor) from webhook_events)));
create unique index webhook_events_cursor_idx on webhook_events (cursor) where cursor is not null;
create index webhook_events_subscription_cursor_idx on webhook_events (subscription_id, cursor) where cursor is not null;

create function number_account_event() returns trigger language plpgsql as $$
declare app text;
begin
    select app_id into app from app_event_subscriptions where id = new.subscription_id and delivery = 'stream';
    if app is not null then
        perform lock_event_numbers();
        update webhook_events set cursor = nextval('webhook_events_cursor') where event_id = new.event_id;
        perform notify_feed('account_events', app);
    end if;
    return null;
end $$;
create constraint trigger number_account_event after insert on webhook_events
    deferrable initially deferred for each row when (new.subscription_id is not null)
    execute function number_account_event();

-- Work events --------------------------------------------------------------------------------------
create function number_work_event() returns trigger language plpgsql as $$
begin
    perform lock_event_numbers();
    update organization_work_events
        set cursor = nextval(pg_get_serial_sequence('organization_work_events', 'cursor'))
        where cursor = new.cursor;
    perform notify_feed('work_events', 'silicon-organizations');
    return null;
end $$;
create constraint trigger number_work_event after insert on organization_work_events
    deferrable initially deferred for each row execute function number_work_event();

-- Sign-outs ----------------------------------------------------------------------------------------
-- "What introspection said about this account at this app may no longer be true." Kept for a little
-- longer than an access token lives, and never with a token. One per transaction, app and account.
create table sign_outs (
    id           bigint generated always as identity primary key,
    cursor       bigint unique,                             -- null until the transaction commits
    app_id       text not null,
    account_uuid text collate "C" not null,
    tx_id        xid8 not null default pg_current_xact_id(),
    ended_at     timestamptz not null default now()
);
create sequence sign_outs_cursor owned by sign_outs.cursor;
create index sign_outs_app_idx on sign_outs (app_id, cursor);
create index sign_outs_ended_idx on sign_outs (ended_at);
create unique index sign_outs_once_idx on sign_outs (tx_id, app_id, account_uuid) where cursor is null;
-- The highest number deleted for each app: who hasn't acknowledged it missed something.
create table sign_out_cuts (
    app_id text primary key,
    cursor bigint not null
);

create function number_sign_out() returns trigger language plpgsql as $$
begin
    perform lock_event_numbers();
    update sign_outs set cursor = nextval('sign_outs_cursor'), ended_at = clock_timestamp() where id = new.id;
    perform notify_feed('sign_outs', new.app_id);
    return null;
end $$;
create constraint trigger number_sign_out after insert on sign_outs
    deferrable initially deferred for each row execute function number_sign_out();

-- Triggers record them, not the code that makes the change, so a new way to end a sign-in can't be
-- forgotten. They cover everything introspection reads: the sign-in, the account, the membership and
-- the organization's rules. (A sign-in that reaches its end needs none: its access tokens end with it.)
create function record_sign_out() returns trigger language plpgsql as $$
begin
    insert into sign_outs (app_id, account_uuid) values (old.app_id, old.account_uuid)
        on conflict (tx_id, app_id, account_uuid) where cursor is null do nothing;
    return null;
end $$;
create trigger sign_in_ended after update of revoked_at, expires_at on token_families
    for each row when (old.revoked_at is null and (new.revoked_at is not null or new.expires_at < old.expires_at))
    execute function record_sign_out();
create trigger sign_in_deleted after delete on token_families
    for each row when (old.revoked_at is null and old.expires_at > now())
    execute function record_sign_out();
create trigger membership_ended after update of status on memberships
    for each row when (old.status = 'active' and new.status <> 'active')
    execute function record_sign_out();
create trigger membership_deleted after delete on memberships
    for each row when (old.status = 'active')
    execute function record_sign_out();

-- The same for every app the account is signed in to. The argument names the column with its uuid.
create function record_account_sign_outs() returns trigger language plpgsql as $$
begin
    insert into sign_outs (app_id, account_uuid)
        select distinct app_id, account_uuid from token_families
        where account_uuid = to_jsonb(old) ->> tg_argv[0] and revoked_at is null and expires_at > now()
        on conflict (tx_id, app_id, account_uuid) where cursor is null do nothing;
    return null;
end $$;
create trigger account_ended after update of status, org_id on accounts
    for each row when ((old.status = 'active' and new.status <> 'active') or old.org_id is distinct from new.org_id)
    execute function record_account_sign_outs('uuid');
create trigger account_policy_changed after update on organization_account_policies
    for each row when ((old.mode, old.apps, old.extra_apps, old.excluded_apps)
                       is distinct from (new.mode, new.apps, new.extra_apps, new.excluded_apps))
    execute function record_account_sign_outs('account_uuid');
create trigger account_policy_deleted after delete on organization_account_policies
    for each row execute function record_account_sign_outs('account_uuid');

-- Receivers ----------------------------------------------------------------------------------------
create table event_receivers (
    app_id     text not null references apps (app_id) on delete cascade,
    feed       text not null,
    receiver   text not null,             -- a name the app picks
    connection uuid not null,             -- the connection that has it now; an older one is closed
    acked      bigint,                    -- everything up to here arrived; null: nothing yet
    seen_at    timestamptz not null default now(),
    primary key (app_id, feed, receiver)
);

-- "<app_id>": the app was switched off, its secret changed or its stream subscription went. Its open
-- connections check whether they may go on.
create function notify_app_changed() returns trigger language plpgsql as $$
begin
    perform pg_notify('accounts_apps', old.app_id);
    return null;
end $$;
create trigger app_changed after update of status, secret_hash on apps
    for each row when (old.status <> new.status or old.secret_hash <> new.secret_hash)
    execute function notify_app_changed();
create trigger stream_subscription_deleted after delete on app_event_subscriptions
    for each row when (old.delivery = 'stream') execute function notify_app_changed();
