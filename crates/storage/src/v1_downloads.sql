CREATE TABLE download_tasks (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    game TEXT NOT NULL,
    global INTEGER NOT NULL,
    audio INTEGER NOT NULL,
    path TEXT NOT NULL,
    fresh INTEGER NOT NULL,
    op TEXT NOT NULL CHECK (op IN ('install','update','pre','hot')),
    target TEXT NOT NULL,
    step TEXT,
    percent REAL,
    finished INTEGER,
    total INTEGER
) STRICT;
