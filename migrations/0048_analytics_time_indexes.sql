-- `GET /v1/internal/analytics` counts the last days of histories that are only added to and never
-- deleted. A BRIN index keeps the lowest and highest time of each run of pages, so the count skips the
-- old ones; it is a few kilobytes and costs an insert next to nothing.
create index signin_history_time_idx on signin_history using brin (at) with (autosummarize = on);
create index refresh_tokens_time_idx on refresh_tokens using brin (created_at) with (autosummarize = on);
create index interface_refresh_tokens_time_idx on interface_refresh_tokens using brin (created_at) with (autosummarize = on);
create index proof_tokens_time_idx on proof_tokens using brin (created_at) with (autosummarize = on);
create index webhook_deliveries_time_idx on webhook_deliveries using brin (created_at) with (autosummarize = on);
create index outbound_messages_time_idx on outbound_messages using brin (created_at) with (autosummarize = on);
