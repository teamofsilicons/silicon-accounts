-- Optional, reported by the requesting terminal. Never inferred from the approving browser.
alter table device_authorizations
    add column device_os text,
    add column device_timezone text;
