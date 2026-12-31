//! 自动检查按安装保留最新提醒。已读和已完成的版本也参与去重，避免重启后重复通知。
use super::*;
use crate::download::{Info, Job, Op};
use std::borrow::Cow;

pub(crate) const HOURS: [u8; 5] = [0, 1, 3, 6, 12];

// 鸣潮的外壳和客户端共享开关与通知，切换入口或调整排序不会再次提醒。
pub(crate) fn key(exe: &Path) -> Cow<'_, Path> {
    match ninix_kuro_sdk::install::identify(exe) {
        Some(game) => Cow::Owned(game.root.join("Wuthering Waves.exe")),
        None => Cow::Borrowed(exe),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Game,
    Preload,
    Plugin,
    Hot,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Notice {
    pub kind: Kind,
    pub version: String,
    pub global: bool,
    pub at: i64,
    pub unread: bool,
    active: bool,
}

#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Watch {
    disabled: bool,
    notices: Vec<Notice>,
}

impl Watch {
    pub(super) fn resolve(&mut self, kind: Kind) {
        for n in &mut self.notices {
            if n.kind == kind {
                n.active = false;
                n.unread = false;
            }
        }
    }

    fn record(&mut self, kind: Kind, version: Option<&str>, global: bool, automatic: bool) -> bool {
        let Some(version) = version else {
            self.resolve(kind);
            return false;
        };
        if let Some(n) = self.notices.iter_mut().find(|n| n.kind == kind) {
            if n.global == global && n.version == version {
                n.active = true;
                return false;
            }
            self.notices.retain(|n| n.kind != kind);
        }
        self.notices.push(Notice {
            kind,
            version: version.into(),
            global,
            at: chrono::Utc::now().timestamp(),
            unread: automatic,
            active: true,
        });
        automatic
    }

    fn observe(&mut self, job: &Job, info: &Info, automatic: bool) -> bool {
        let current = info.local == info.latest;
        let update = info.update();
        if !current && update.is_none() {
            return false;
        }
        let mut fresh = self.record(Kind::Game, update, job.global, automatic);
        let pre = current && !info.cached && !info.pre.is_empty();
        fresh |= self.record(
            Kind::Preload,
            pre.then_some(info.pre.as_str()),
            job.global,
            automatic,
        );
        let plugin = current && info.plugin_update;
        fresh |= self.record(
            Kind::Plugin,
            plugin.then_some(info.latest.as_str()),
            job.global,
            automatic,
        );
        if !info.hot_check_failed {
            fresh |= self.record(
                Kind::Hot,
                info.hot_available().then_some(info.latest.as_str()),
                job.global,
                automatic,
            );
        }
        fresh
    }
}

impl Media {
    pub(crate) fn game_check_hours(&self) -> u8 {
        self.prefs
            .game_check_hours
            .filter(|h| HOURS.contains(h))
            .unwrap_or(6)
    }

    pub(crate) fn set_game_check_hours(&mut self, dir: &Path, hours: u8) -> Result<()> {
        ensure!(HOURS.contains(&hours), "请选择有效的检查间隔");
        self.save(
            dir,
            Preferences {
                game_check_hours: Some(hours),
                ..self.prefs.clone()
            },
        )
    }

    pub(crate) fn desktop_notifications(&self) -> bool {
        !self.prefs.mute_game_notifications
    }

    pub(crate) fn toggle_desktop_notifications(&mut self, dir: &Path) -> Result<()> {
        self.save(
            dir,
            Preferences {
                mute_game_notifications: self.desktop_notifications(),
                ..self.prefs.clone()
            },
        )
    }

    pub(crate) fn watches(&self, exe: &Path) -> bool {
        self.prefs
            .game_updates
            .get(key(exe).as_ref())
            .is_none_or(|w| !w.disabled)
    }

    pub(crate) fn notices(&self, exe: &Path) -> impl Iterator<Item = &Notice> {
        self.prefs
            .game_updates
            .get(key(exe).as_ref())
            .into_iter()
            .filter(|w| !w.disabled)
            .flat_map(|w| &w.notices)
            .filter(|n| n.active)
    }

    fn edit_watch<T>(
        &mut self,
        dir: &Path,
        exe: &Path,
        edit: impl FnOnce(&mut Watch) -> T,
    ) -> Result<T> {
        let key = key(exe);
        let saved = self.prefs.game_updates.get(key.as_ref());
        let mut watch = saved.cloned().unwrap_or_default();
        let result = edit(&mut watch);
        if saved != Some(&watch) && (saved.is_some() || watch != Watch::default()) {
            let mut next = self.prefs.clone();
            if watch == Watch::default() {
                next.game_updates.remove(key.as_ref());
            } else {
                next.game_updates.insert(key.into_owned(), watch);
            }
            self.save(dir, next)?;
        }
        Ok(result)
    }

    pub(crate) fn toggle_watch(&mut self, dir: &Path, exe: &Path) -> Result<()> {
        self.edit_watch(dir, exe, |w| {
            w.disabled = !w.disabled;
            for n in &mut w.notices {
                n.active = false;
                n.unread = false;
            }
        })
    }

    pub(crate) fn observe_update(
        &mut self,
        dir: &Path,
        exe: &Path,
        job: &Job,
        info: &Info,
        automatic: bool,
    ) -> Result<bool> {
        if !self.watches(exe) || job.fresh {
            return Ok(false);
        }
        let enabled = self.game_check_hours() > 0;
        if !enabled && (automatic || !self.prefs.game_updates.contains_key(key(exe).as_ref())) {
            return Ok(false);
        }
        self.edit_watch(dir, exe, |w| w.observe(job, info, automatic))
    }

    pub(crate) fn complete_update(&mut self, dir: &Path, exe: &Path, op: Op) -> Result<()> {
        self.edit_watch(dir, exe, |w| match op {
            Op::Pre => w.resolve(Kind::Preload),
            Op::Hot => w.resolve(Kind::Hot),
            Op::Plugin => w.resolve(Kind::Plugin),
            Op::Update | Op::Install => {
                for n in &mut w.notices {
                    n.active = false;
                    n.unread = false;
                }
            }
            _ => (),
        })
    }

    pub(crate) fn active_notices(&self) -> impl Iterator<Item = &Notice> {
        self.prefs
            .game_updates
            .values()
            .filter(|w| !w.disabled)
            .flat_map(|w| &w.notices)
            .filter(|n| n.active)
    }

    pub(crate) fn unread_count(&self) -> usize {
        self.active_notices().filter(|n| n.unread).count()
    }

    pub(crate) fn read_notice(
        &mut self,
        dir: &Path,
        exe: &Path,
        kind: Kind,
        at: i64,
    ) -> Result<()> {
        self.edit_watch(dir, exe, |w| {
            if let Some(n) = w.notices.iter_mut().find(|n| n.kind == kind && n.at == at) {
                n.unread = false;
            }
        })
    }

    pub(crate) fn read_notices(&mut self, dir: &Path) -> Result<()> {
        let mut next = self.prefs.clone();
        for watch in next.game_updates.values_mut() {
            for n in &mut watch.notices {
                n.unread = false;
            }
        }
        self.save(dir, next)
    }

    pub(crate) fn remove_watch(&mut self, dir: &Path, exe: &Path) -> Result<()> {
        self.edit_watch(dir, exe, |w| *w = Watch::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Info {
        serde_json::from_value(serde_json::json!({
            "local":"4.0.0","latest":"4.1.0","pre":"4.2.0","cached":false,
            "resume":false,"bytes":10,"disk":8,"free":4096,"audio":1
        }))
        .unwrap()
    }

    #[test]
    fn notices_survive_restart_and_read_or_completed_versions_do_not_repeat() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let mut media = Media::open(dir);
        assert_eq!(media.game_check_hours(), 6);
        let cn = Path::new(r"D:\国服\YuanShen.exe");
        let os = Path::new(r"D:\国际服\GenshinImpact.exe");
        let job = Job {
            fresh: false,
            ..Job::default()
        };
        let mut info = fixture();
        assert!(media.observe_update(dir, cn, &job, &info, true)?);
        assert_eq!(media.unread_count(), 1);
        assert!(!media.observe_update(dir, cn, &job, &info, true)?);
        assert!(media.observe_update(
            dir,
            os,
            &Job {
                global: true,
                ..job.clone()
            },
            &info,
            true
        )?);
        assert_eq!(media.unread_count(), 2);
        media.read_notices(dir)?;
        let mut media = Media::open(dir);
        assert_eq!(media.unread_count(), 0);
        assert!(!media.observe_update(dir, cn, &job, &info, true)?);
        assert_eq!(media.notices(cn).count(), 1);
        media.complete_update(dir, cn, Op::Update)?;
        assert_eq!(media.notices(cn).count(), 0);
        assert!(!media.observe_update(dir, cn, &job, &info, true)?);
        info.latest = "4.1.1".into();
        assert!(media.observe_update(dir, cn, &job, &info, true)?);
        assert_eq!(media.unread_count(), 1);
        media.remove_watch(dir, cn)?;
        assert_eq!(media.unread_count(), 0);
        assert_eq!(media.notices(os).count(), 1);
        Ok(())
    }

    #[test]
    fn preload_and_hot_are_independent_and_only_background_results_notify() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let mut media = Media::open(dir);
        let exe = Path::new("YuanShen.exe");
        let job = Job {
            fresh: false,
            ..Job::default()
        };
        let mut info = fixture();
        info.local.clone_from(&info.latest);
        info.hot_update = true;
        assert!(media.observe_update(dir, exe, &job, &info, true)?);
        assert_eq!(media.unread_count(), 2);
        info.hot_check_failed = true;
        assert!(!media.observe_update(dir, exe, &job, &info, true)?);
        assert_eq!(media.unread_count(), 2);
        media.complete_update(dir, exe, Op::Pre)?;
        assert_eq!(media.unread_count(), 1);
        info.cached = true;
        info.hot_check_failed = false;
        info.plugin_update = true;
        assert!(!media.observe_update(dir, exe, &job, &info, false)?);
        assert_eq!(media.unread_count(), 0);
        assert_eq!(media.notices(exe).next().unwrap().kind, Kind::Plugin);
        assert!(!media.observe_update(dir, exe, &job, &info, true)?);
        Ok(())
    }

    #[test]
    fn manual_check_retires_old_notices_even_when_schedule_is_off() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let mut media = Media::open(dir);
        let exe = Path::new("YuanShen.exe");
        let job = Job {
            fresh: false,
            ..Job::default()
        };
        let mut info = fixture();
        assert!(media.observe_update(dir, exe, &job, &info, true)?);
        media.set_game_check_hours(dir, 0)?;
        info.local.clone_from(&info.latest);
        info.pre.clear();
        assert!(!media.observe_update(dir, exe, &job, &info, false)?);
        assert_eq!(Media::open(dir).active_notices().count(), 0);
        Ok(())
    }

    #[test]
    fn wuwa_aliases_share_switch_and_intervals_are_independent_of_launcher_updates() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let wrapper = Path::new(r"D:\Wuthering Waves Game\Wuthering Waves.exe");
        let client = wrapper
            .parent()
            .unwrap()
            .join(ninix_kuro_sdk::install::CLIENT);
        let mut media = Media::open(dir);
        media.toggle_watch(dir, &client)?;
        media.toggle_desktop_notifications(dir)?;
        for h in HOURS {
            media.set_game_check_hours(dir, h)?;
            let reloaded = Media::open(dir);
            assert_eq!(reloaded.game_check_hours(), h);
            assert!(!reloaded.watches(wrapper) && !reloaded.desktop_notifications());
            assert!(reloaded.watches(Path::new(r"E:\Wuthering Waves Game\Wuthering Waves.exe")));
        }
        assert!(media.set_game_check_hours(dir, 2).is_err());
        media.toggle_watch(dir, wrapper)?;
        assert!(Media::open(dir).watches(&client));
        Ok(())
    }
}
