-- Event feeds survive a move of the data to another Postgres.
--
-- A feed is read in the order of webhook_events.tx_id, Postgres' own transaction number. A dump that
-- is restored elsewhere keeps the stored numbers, but the new Postgres counts from a low number
-- again: new events would sort before the old ones, and the old ones would look unfinished. An era
-- says which counting a row belongs to: feeds are read in (feed_era, tx_id, event_id) order, rows of
-- earlier eras are all finished, and only the current era is compared with running transactions.
--
-- `migrate` and `serve` notice a new counting by themselves (accounts_core::repo::feed). They add one
-- to the era and make it the column's default, so an older version of the server, which doesn't know
-- the column, writes the right era too.
create table webhook_feed (
    only_row boolean primary key default true check (only_row),
    era      integer not null
);
insert into webhook_feed (era) values (0);

-- A constant default: no row is rewritten.
alter table webhook_events add column feed_era integer not null default 0;

-- The two indexes from 0013 stay for as long as an older version may read with them.
create index webhook_events_subscription_era_idx on webhook_events (subscription_id, feed_era, tx_id, event_id)
    where subscription_id is not null;
create index webhook_events_silicon_era_idx on webhook_events (target_id, feed_era, tx_id, event_id)
    where target_kind = 'silicon';
-- For the check at every start: the highest number of an era.
create index webhook_events_era_idx on webhook_events (feed_era, tx_id);
