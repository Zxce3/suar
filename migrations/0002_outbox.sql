-- Notifications waiting to be delivered. A row is deleted once its channel accepts it.
CREATE TABLE outbox (
    id       INTEGER PRIMARY KEY,
    channel  INTEGER NOT NULL DEFAULT 0,
    title    TEXT NOT NULL,
    body     TEXT NOT NULL,
    created  INTEGER NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_try INTEGER NOT NULL DEFAULT 0,
    error    TEXT NOT NULL DEFAULT ''
);
