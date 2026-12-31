"""SQLite fixtures for disposable desktop regression profiles only."""
from contextlib import closing
from pathlib import Path
import sqlite3


def data(root):
    folder = root / 'data'
    (folder / 'credentials').mkdir(parents=True, exist_ok=True)
    return folder


def database(root):
    return data(root).resolve() / 'ninix.db'


def gacha_games(root, seconds=0):
    """在独立目录放置三个空的模拟主程序，供抽卡页核对安装路径。"""
    games = []
    clients = [('原神', 'YuanShen.exe'), ('崩坏：星穹铁道', 'StarRail.exe'), ('绝区零', 'ZenlessZoneZero.exe')]
    for i, (name, filename) in enumerate(clients):
        path = root / str(i) / filename
        path.parent.mkdir(parents=True, exist_ok=True)
        path.touch()
        games.append(dict(name=name, path=str(path), seconds=seconds, last_played=None))
    return games


def seed(root, library):
    path = database(root)
    fresh = not path.exists()
    with closing(sqlite3.connect(path)) as db, db:
        if fresh:
            schema = Path(__file__).resolve().parents[1] / 'crates/storage/src/schema.sql'
            db.executescript(schema.read_text(encoding='utf-8'))
        db.execute('PRAGMA foreign_keys=ON')
        db.execute('DELETE FROM games')
        db.execute('DELETE FROM gacha_accounts')
        db.execute('UPDATE library_state SET selected=?,wallpaper=?',
                   (library.get('selected', 0), library.get('wallpaper')))
        for i, game in enumerate(library['games']):
            db.execute('INSERT INTO games VALUES(?,?,?,?,?,?,?)',
                       (game['path'].lower(), game['path'], game['name'], i, game.get('cover'),
                        game.get('seconds', 0), game.get('last_played')))
        for account in library.get('accounts', []):
            db.execute('INSERT INTO gacha_accounts VALUES(:id,:game,:uid,:uid_is_number,:timezone,:lang)', account)
            db.executemany('''INSERT INTO gacha_records VALUES(:account_id,:id,:pool,:name,:rank,:time,
                :item_type,:raw_pool,:item_id,:gacha_id,:count,:raw_rank,:name_is_fallback)''',
                (dict(row, account_id=account['id']) for row in account['records']))


def read(root, *, records=True):
    with closing(sqlite3.connect(database(root).as_uri() + '?mode=ro', uri=True)) as db:
        db.row_factory = sqlite3.Row
        state = dict(db.execute('SELECT selected,wallpaper FROM library_state').fetchone())
        state['games'] = [dict(row) for row in db.execute(
            'SELECT name,path,cover,seconds,last_played FROM games ORDER BY position')]
        if records:
            state['accounts'] = [dict(row) for row in db.execute('SELECT * FROM gacha_accounts ORDER BY id')]
            for account in state['accounts']:
                account['records'] = [dict(row) for row in db.execute(
                    '''SELECT id,pool,name,rank,time,item_type,raw_pool,item_id,gacha_id,count,raw_rank,
                       name_is_fallback FROM gacha_records WHERE account_id=? ORDER BY rowid''', (account['id'],))]
        return state


INSERT_DOWNLOAD = """INSERT INTO download_tasks(
    path_key,game,global,audio,path,fresh,op,target,step,percent,finished,total) VALUES"""


def downloads(root):
    with closing(sqlite3.connect(database(root).as_uri() + '?mode=ro', uri=True)) as db:
        db.row_factory = sqlite3.Row
        return db.execute('SELECT * FROM download_tasks ORDER BY position,rowid').fetchall()


def download(root):
    return next(iter(downloads(root)), None)


def odes(root):
    with closing(sqlite3.connect(database(root).as_uri() + '?mode=ro', uri=True)) as db:
        return db.execute('SELECT count(*) FROM beyond_records').fetchone()[0]
