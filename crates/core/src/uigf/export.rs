use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use serde_json::{Number, Value, json};

use super::{GachaAccount, GameId, PullRecord, game_key, normalize_pool, time};

const LANGUAGES: &[&str] = &[
    "de-de", "en-us", "es-es", "fr-fr", "id-id", "it-it", "ja-jp", "ko-kr", "pt-pt", "ru-ru",
    "th-th", "tr-tr", "vi-vn", "zh-cn", "zh-tw",
];

/// 将单个账号导出为 UIGF v4.2。旧文件即使缺少无损导出所需的字段，仍可用于分析。
pub fn export_v4(account: &GachaAccount) -> Result<Value> {
    ensure!(
        !account.uid.trim().is_empty(),
        "无法导出 UIGF v4.2，缺少 uid"
    );
    let timezone = account
        .timezone
        .context("缺少 timezone，请重新导入带时区的完整记录后再导出")?;
    ensure!(
        (-12..=14).contains(&timezone),
        "无法导出，timezone 超出有效时区范围"
    );
    let uid = if account.uid_is_number {
        let number = account
            .uid
            .parse::<Number>()
            .context("无法导出，uid 不是有效整数")?;
        ensure!(number.is_i64() || number.is_u64(), "无法导出，uid 不是整数");
        Value::Number(number)
    } else {
        Value::String(account.uid.clone())
    };
    let mut entry = json!({"uid": uid, "timezone": timezone});
    if let Some(lang) = &account.lang {
        let lang = lang.to_ascii_lowercase();
        ensure!(
            LANGUAGES.contains(&lang.as_str()),
            "UIGF v4.2 不支持该 lang 语言代码"
        );
        entry["lang"] = Value::String(lang);
    }
    let mut list = Vec::with_capacity(account.records.len());
    for (i, record) in account.records.iter().enumerate() {
        list.push(export_record(account.game, record, i + 1)?);
    }
    entry["list"] = Value::Array(list);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("系统时间早于 Unix 纪元")?;
    let mut document = json!({"info": {
        "export_timestamp": timestamp.as_secs(),
        "export_app": "Ninix",
        "export_app_version": env!("CARGO_PKG_VERSION"),
        "version": "v4.2"
    }});
    document[game_key(account.game)] = Value::Array(vec![entry]);
    Ok(document)
}

fn export_record(game: GameId, record: &PullRecord, index: usize) -> Result<Value> {
    ensure!(
        (1..=19).contains(&record.id.len()) && record.id.bytes().all(|b| b.is_ascii_digit()),
        "第 {index} 条记录的 id 应为 1 到 19 位数字"
    );
    ensure!(
        time::valid(&record.time),
        "第 {index} 条记录的 time 应为有效的 YYYY-MM-DD HH:MM:SS 时间"
    );
    let pool = record
        .raw_pool
        .as_deref()
        .with_context(|| format!("第 {index} 条记录缺少原始 gacha_type，请重新导入完整记录"))?;
    // 分析功能已支持部分新卡池，但 UIGF v4.2 尚未收录，导出时需单独校验。
    let supported = match game {
        GameId::Genshin => matches!(pool, "100" | "200" | "301" | "302" | "400" | "500"),
        GameId::StarRail => matches!(pool, "1" | "2" | "11" | "12" | "21" | "22"),
        GameId::Zenless => matches!(pool, "1" | "2" | "3" | "5"),
    };
    ensure!(
        supported,
        "第 {index} 条记录的 gacha_type {pool} 不在 UIGF v4.2 支持范围内"
    );
    let item_id = record
        .item_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())
        .with_context(|| format!("第 {index} 条记录缺少 item_id，请重新导入完整记录"))?;
    if game == GameId::StarRail {
        ensure!(
            record
                .gacha_id
                .as_ref()
                .is_some_and(|id| !id.trim().is_empty()),
            "第 {index} 条星穹铁道记录缺少 gacha_id，请重新导入完整记录"
        );
    }
    let mut row =
        json!({"id": record.id, "time": record.time, "item_id": item_id, "gacha_type": pool});
    if game == GameId::Genshin {
        row["uigf_gacha_type"] = normalize_pool(game, pool).into();
    }
    if !record.name_is_fallback {
        row["name"] = Value::String(record.name.clone());
    }
    for (key, value) in [
        ("gacha_id", &record.gacha_id),
        ("count", &record.count),
        ("item_type", &record.item_type),
        ("rank_type", &record.raw_rank),
    ] {
        if let Some(value) = value {
            row[key] = Value::String(value.clone());
        }
    }
    Ok(row)
}
