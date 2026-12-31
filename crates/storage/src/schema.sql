PRAGMA application_id = 0x4e494e58;
PRAGMA user_version = 6;

CREATE TABLE games (
    path_key TEXT PRIMARY KEY,
    path TEXT NOT NULL,
    name TEXT NOT NULL,
    position INTEGER NOT NULL CHECK (position >= 0),
    cover TEXT,
    seconds INTEGER NOT NULL CHECK (seconds >= 0),
    last_played TEXT
) STRICT;

CREATE TABLE library_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    selected INTEGER NOT NULL CHECK (selected >= 0),
    wallpaper TEXT
) STRICT;
INSERT INTO library_state VALUES (1, 0, NULL);

CREATE TABLE play_sessions (
    id TEXT PRIMARY KEY,
    path_key TEXT NOT NULL REFERENCES games ON DELETE CASCADE,
    started_at TEXT NOT NULL,
    seconds INTEGER NOT NULL CHECK (seconds >= 0),
    finished INTEGER NOT NULL CHECK (finished IN (0, 1))
) STRICT;
CREATE INDEX sessions_by_game ON play_sessions(path_key, started_at);

CREATE TABLE gacha_accounts (
    id TEXT PRIMARY KEY,
    game TEXT NOT NULL CHECK (game IN ('genshin','star_rail','zenless')),
    uid TEXT NOT NULL,
    uid_is_number INTEGER NOT NULL,
    timezone INTEGER,
    lang TEXT,
    UNIQUE (game, uid)
) STRICT;

CREATE TABLE gacha_records (
    account_id TEXT NOT NULL REFERENCES gacha_accounts ON DELETE CASCADE,
    id TEXT NOT NULL,
    pool TEXT NOT NULL,
    name TEXT NOT NULL,
    rank INTEGER NOT NULL,
    time TEXT NOT NULL,
    item_type TEXT,
    raw_pool TEXT,
    item_id TEXT,
    gacha_id TEXT,
    count TEXT,
    raw_rank TEXT,
    name_is_fallback INTEGER NOT NULL,
    PRIMARY KEY (account_id, id)
) STRICT;
CREATE INDEX pulls_by_pool ON gacha_records(account_id, pool, time);

CREATE TABLE beyond_accounts (
    uid TEXT PRIMARY KEY,
    timezone INTEGER NOT NULL,
    lang TEXT
) STRICT;

CREATE TABLE beyond_records (
    uid TEXT NOT NULL REFERENCES beyond_accounts ON DELETE CASCADE,
    id TEXT NOT NULL,
    time TEXT NOT NULL,
    schedule_id TEXT NOT NULL,
    item_id TEXT NOT NULL,
    item_name TEXT NOT NULL,
    item_type TEXT NOT NULL,
    rank_type TEXT NOT NULL CHECK (rank_type IN ('2','3','4','5')),
    op_gacha_type TEXT NOT NULL,
    is_up TEXT,
    region TEXT,
    PRIMARY KEY (uid, id)
) STRICT;
CREATE INDEX odes_by_time ON beyond_records(uid, time, length(id), id);

-- 以规范化的安装目录区分任务，保留原始路径用于显示和启动。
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
    total INTEGER,
    position INTEGER NOT NULL DEFAULT 0 CHECK (position >= 0),
    queued INTEGER NOT NULL DEFAULT 0 CHECK (queued IN (0,1)),
    disk_bytes INTEGER CHECK (disk_bytes >= 0)
) STRICT;
