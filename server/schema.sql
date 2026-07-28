CREATE TABLE auth_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    lock_unlocked INTEGER NOT NULL CHECK (lock_unlocked IN (0,1)),
    wrong_pin INTEGER NOT NULL CHECK (wrong_pin IN (0,1)),
    wrong_rhythm INTEGER NOT NULL CHECK (wrong_rhythm IN (0,1)),
    reconstruction_error REAL,
    retry_count INTEGER NOT NULL DEFAULT 0
);
