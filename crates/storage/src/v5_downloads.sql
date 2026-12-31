CREATE TABLE download_tasks (
    path_key TEXT PRIMARY KEY,
    game TEXT NOT NULL,
    global INTEGER NOT NULL,
    audio INTEGER NOT NULL,
    path TEXT NOT NULL,
    fresh INTEGER NOT NULL,
    op TEXT NOT NULL CHECK (op IN ('install','update','pre','hot','repair','plugin','voiceadd','voiceremove')),
    target TEXT NOT NULL,
    step TEXT,
    percent REAL,
    finished INTEGER,
    total INTEGER
) STRICT;
