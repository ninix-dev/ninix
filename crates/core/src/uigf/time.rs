// UIGF 按账号保存本地时间和固定的整小时 UTC 偏移量。
// 合并时将新记录换算到原账号的时区，便于整批记录按同一时区导出。

fn month_days(year: i32, month: i32) -> i32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn parse(value: &str) -> Option<[i32; 6]> {
    let pattern = b"0000-00-00 00:00:00";
    if value.len() != pattern.len()
        || !value.bytes().zip(pattern).all(|(b, &p)| {
            if p == b'0' {
                b.is_ascii_digit()
            } else {
                b == p
            }
        })
    {
        return None;
    }
    let year = value[..4].parse().ok()?;
    let month = value[5..7].parse().ok()?;
    let day = value[8..10].parse().ok()?;
    let hour = value[11..13].parse().ok()?;
    let minute = value[14..16].parse().ok()?;
    let second = value[17..].parse().ok()?;
    (year > 0
        && (1..=12).contains(&month)
        && (1..=month_days(year, month)).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60)
        .then_some([year, month, day, hour, minute, second])
}

pub(super) fn valid(value: &str) -> bool {
    parse(value).is_some()
}

pub(super) fn rebase(value: &str, from: i32, to: i32) -> Option<String> {
    if !(-12..=14).contains(&from) || !(-12..=14).contains(&to) {
        return None;
    }
    let [mut year, mut month, mut day, hour, minute, second] = parse(value)?;
    let adjusted = hour + to - from;
    let hour = adjusted.rem_euclid(24);
    day += adjusted.div_euclid(24);
    if day < 1 {
        month -= 1;
        if month < 1 {
            month = 12;
            year -= 1;
        }
        day += month_days(year, month);
    } else if day > month_days(year, month) {
        day -= month_days(year, month);
        month += 1;
        if month > 12 {
            month = 1;
            year += 1;
        }
    }
    (1..=9999)
        .contains(&year)
        .then(|| format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"))
}
