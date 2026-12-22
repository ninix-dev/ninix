//! 游玩时间按记录里的本地时间切分。只为最近十二个自然月分配日期格，旧库累计值不参与分摊。
use chrono::{Datelike, Duration, Months, NaiveDate, NaiveDateTime};
use ninix_storage::PlaySession;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Range {
    Days,
    Weeks,
    Months,
}

#[derive(Clone)]
pub(crate) struct History {
    pub today: NaiveDate,
    pub hour: u8,
    first: NaiveDate,
    days: Vec<u64>,
}

pub(crate) struct Slot {
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub seconds: u64,
    pub active: usize,
}

pub(crate) fn day(now: NaiveDateTime, hour: u8) -> NaiveDate {
    (now - Duration::hours(i64::from(hour))).date()
}

impl History {
    pub fn build(
        now: NaiveDateTime,
        hour: u8,
        records: Vec<PlaySession>,
        live: Option<&str>,
    ) -> Self {
        let today = day(now, hour);
        let first = today.with_day(1).unwrap() - Months::new(11);
        let mut data = Self {
            today,
            hour,
            first,
            days: vec![0; (today - first).num_days() as usize + 1],
        };
        for record in records {
            // 正在计时的会话可能已经保存过多次。只叠加内存中的最新记录。
            if Some(record.id.as_str()) != live {
                data.add(&record, now);
            }
        }
        data
    }

    pub fn add(&mut self, record: &PlaySession, now: NaiveDateTime) {
        let Ok(start) = NaiveDateTime::parse_from_str(&record.started_at, "%Y-%m-%d %H:%M:%S")
        else {
            return;
        };
        let zero = self.first.and_hms_opt(self.hour.into(), 0, 0).unwrap();
        let offset = (start - zero).num_seconds();
        let mut cursor = offset.max(0);
        let end = offset
            .saturating_add_unsigned(record.seconds)
            .min((now - zero).num_seconds());
        while cursor < end {
            let index = (cursor / 86400) as usize;
            let Some(seconds) = self.days.get_mut(index) else {
                break;
            };
            let next = end.min((index as i64 + 1) * 86400);
            *seconds = seconds.saturating_add((next - cursor) as u64);
            cursor = next;
        }
    }

    pub fn slots(&self, range: Range) -> Vec<Slot> {
        let mut start = match range {
            Range::Days => self.today - Duration::days(14),
            Range::Weeks => {
                self.today
                    - Duration::days(77 + i64::from(self.today.weekday().num_days_from_monday()))
            }
            Range::Months => self.first,
        };
        let mut slots = Vec::new();
        while start <= self.today {
            let next = match range {
                Range::Days => start + Duration::days(1),
                Range::Weeks => start + Duration::weeks(1),
                Range::Months => start + Months::new(1),
            };
            let end = self.today.min(next - Duration::days(1));
            let days = &self.days
                [(start - self.first).num_days() as usize..=(end - self.first).num_days() as usize];
            slots.push(Slot {
                start,
                end,
                seconds: days.iter().copied().sum(),
                active: days.iter().filter(|s| **s > 0).count(),
            });
            start = next;
        }
        slots
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn record(s: &str, seconds: u64) -> PlaySession {
        PlaySession {
            id: s.into(),
            path: "fixture".into(),
            started_at: s.into(),
            seconds,
            finished: false,
        }
    }
    fn time(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }
    #[test]
    fn split_at_monday_and_new_year_and_respect_day_start() {
        let now = time("2024-01-01 05:00:00");
        for hour in [0, 4] {
            let history =
                History::build(now, hour, vec![record("2023-12-31 23:30:00", 7200)], None);
            for (range, len) in [(Range::Days, 15), (Range::Weeks, 12), (Range::Months, 12)] {
                let slots = history.slots(range);
                assert_eq!(slots.len(), len);
                let pair = [slots[len - 2].seconds, slots[len - 1].seconds];
                assert_eq!(pair, if hour == 0 { [1800, 5400] } else { [7200, 0] });
            }
        }
    }
    #[test]
    fn leap_day_live_checkpoint_and_undated_totals() {
        let now = time("2024-03-01 03:00:00");
        let id = "2024-02-29 04:00:00";
        let mut h = History::build(
            now,
            4,
            vec![
                record(id, 10),
                record("旧记录", 50),
                record("2024-03-02 00:00:00", 500),
            ],
            Some(id),
        );
        assert_eq!(h.today.to_string(), "2024-02-29");
        assert_eq!(
            h.slots(Range::Months)
                .iter()
                .map(|s| s.seconds)
                .sum::<u64>(),
            0
        );
        h.add(&record(id, 320), now);
        h.add(&record("2024-02-29 11:00:00", 40), now);
        let slots = h.slots(Range::Months);
        assert_eq!(slots[11].seconds, 360);
        assert_eq!(slots[11].active, 1);
    }
    #[test]
    fn clip_old_and_future_portions_at_both_edges() {
        let now = time("2026-12-15 12:00:00");
        let h = History::build(
            now,
            0,
            vec![
                record("2025-12-31 23:59:00", 120),
                record("2026-12-15 11:59:10", u64::MAX),
            ],
            None,
        );
        assert_eq!(h.slots(Range::Days)[14].seconds, 50);
        assert_eq!(h.slots(Range::Months)[0].seconds, 60);
    }
}
