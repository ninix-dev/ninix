//! 将 SDK 分页返回的历史记录转换为本地导入所用的账号格式。
use super::archive::{Archive, language};
use crate::hoyo;
use anyhow::{Context as _, Result, ensure};
use ninix_core::{GachaAccount, rules, uigf};
use ninix_hoyo_sdk::gacha::{Account, Grant, History, Pager};
use serde_json::{Value, json};

pub(super) enum Batch {
    Regular(Vec<GachaAccount>),
    Beyond(Vec<Archive>),
}

pub(super) fn prepare(
    grant: Grant,
    history: History,
    uid: Option<&str>,
    accounts: &[GachaAccount],
) -> Result<Pager> {
    ensure!(
        grant.history() == history,
        "链接与当前游戏或历史类型不符，请选择对应的记录页"
    );
    let region = grant.region();
    let account = |uid| Account {
        history,
        region,
        uid,
    };
    let mut pager = match uid {
        Some(uid) => {
            let id = uid
                .parse()
                .ok()
                .filter(|id: &u64| id.to_string() == uid)
                .context("当前 UID 无效")?;
            Pager::incremental(grant, account(id), [])?
        }
        None => Pager::new(grant),
    };
    if history != History::Beyond {
        let game = hoyo::game_id(history.game());
        // 新授权的记录页可能属于任一已有账号。SDK 核实响应中的 UID 后，才按该账号的记录决定何时停止翻页。
        for a in accounts
            .iter()
            .filter(|a| a.game == game && uid.is_none_or(|id| id == a.uid))
        {
            remember(
                &mut pager,
                &a.uid,
                a.records.iter().map(|r| (&*r.pool, &*r.id)),
            )?;
        }
    }
    Ok(pager)
}

fn remember<'a>(
    pager: &mut Pager,
    uid: &str,
    known: impl Iterator<Item = (&'a str, &'a str)>,
) -> Result<()> {
    let Ok(id) = uid.parse::<u64>() else {
        return Ok(());
    };
    if id == 0 || id.to_string() != uid {
        return Ok(());
    }
    let history = pager.grant().history();
    let game = hoyo::game_id(history.game());
    let account = Account {
        history,
        region: pager.grant().region(),
        uid: id,
    };
    let ids = known.filter_map(|(pool, id)| {
        let pool = rules::rule_for(game, pool)?.code.parse().ok()?;
        Some((pool, id.parse().ok()?))
    });
    pager.remember(account, ids)?;
    Ok(())
}

pub(super) fn remember_game(pager: &mut Pager, db: &ninix_storage::Database) -> Result<()> {
    let game = hoyo::game_id(pager.grant().history().game());
    for a in db.accounts()?.into_iter().filter(|a| a.game == game) {
        let known = db.pull_ids(&a.id)?;
        remember(
            pager,
            &a.uid,
            known.iter().map(|(pool, id)| (&**pool, &**id)),
        )?;
    }
    Ok(())
}

pub(super) fn progress(pager: &Pager) -> String {
    if pager.retries() > 0 {
        return format!("重试中 {}/2", pager.retries());
    }
    match pager.progress() {
        Some((pool, total, page)) => format!("池 {pool}/{total} · 第 {page} 页"),
        None => "整理记录".into(),
    }
}

pub(super) fn finish(pager: Pager) -> Result<Batch> {
    let fallback = language(pager.grant().language());
    let log = pager.finish()?;
    let history = log.account.history;
    let uid = log.account.uid.to_string();
    let timezone = log.timezone.unwrap_or_else(|| match uid.as_bytes()[0] {
        b'6' => -5,
        b'7' => 1,
        _ => 8,
    });
    let lang = log
        .draws
        .iter()
        .rev()
        .find_map(|d| language(d.lang.as_deref()?))
        .or(fallback)
        .unwrap_or_else(|| "zh-cn".into());
    let rows: Vec<_> = log
        .draws
        .into_iter()
        .map(|draw| {
            let mut row = draw.raw;
            // 绝区零的独家重映和音擎回响各自计算保底，即使接口返回的频段编号仍是 2 或 3。
            if history != History::Beyond
                && (row["gacha_type"].is_null()
                    || (history == History::Zenless && matches!(draw.pool, 102 | 103)))
            {
                row["gacha_type"] = draw.pool.to_string().into();
            }
            row
        })
        .collect();
    let mut entry = json!({"uid":uid,"timezone":timezone,"lang":lang});
    entry["list"] = Value::Array(rows);
    if history == History::Beyond {
        Ok(Batch::Beyond(vec![Archive::parse(&entry)?]))
    } else {
        let game = hoyo::game_id(history.game());
        Ok(Batch::Regular(vec![uigf::parse_account(game, &entry)?]))
    }
}
