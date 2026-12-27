//! 批量清理共享单份安装的确认计划。逐项重新核对，单项失败时保留错误并继续。
use super::*;

pub(super) enum Phase {
    Choose,
    Review,
    Running,
    Report,
}

pub(super) struct Batch {
    pub focus: FocusHandle,
    pub rows: Vec<(usize, bool)>,
    pub kinds: [bool; 3],
    pub phase: Phase,
    pub results: Vec<(usize, Result<Total, String>)>,
}

impl Batch {
    pub(super) fn new(space: &Space, only: Option<usize>, focus: FocusHandle) -> Result<Self> {
        let rows = space.eligible(only);
        ensure!(!rows.is_empty(), "当前没有可清理的资源");
        Ok(Self {
            focus,
            rows,
            kinds: [true; 3],
            phase: Phase::Choose,
            results: Vec::new(),
        })
    }

    pub(super) fn selection<'a>(
        &'a self,
        space: &'a Space,
    ) -> impl Iterator<Item = (usize, Total)> + 'a {
        self.rows.iter().filter_map(|&(i, on)| {
            let total = space.entries[i].total(self.kinds);
            (on && total.count > 0).then_some((i, total))
        })
    }

    pub(super) fn summary(&self, space: &Space) -> (usize, Total) {
        let mut sum = Total::default();
        let mut count = 0;
        for (_, total) in self.selection(space) {
            accumulate(&mut sum, total);
            count += 1;
        }
        (count, sum)
    }
}

impl Ninix {
    pub(crate) fn space_dialog_open(&self) -> bool {
        self.installs
            .space
            .as_ref()
            .is_some_and(|s| s.batch.is_some())
    }

    pub(crate) fn cleaning_space(&self) -> bool {
        self.installs
            .space
            .as_ref()
            .and_then(|s| s.batch.as_ref())
            .is_some_and(|b| matches!(b.phase, Phase::Running))
    }

    pub(super) fn batch_event(&mut self, e: Event, cx: &mut Cx) -> Result<()> {
        let Some(s) = self.installs.space.as_mut() else {
            return Ok(());
        };
        let Some(b) = s.batch.as_mut() else {
            return Ok(());
        };
        match e {
            Event::Back => match b.phase {
                Phase::Choose => s.batch = None,
                Phase::Review => b.phase = Phase::Choose,
                Phase::Running => (),
                Phase::Report => {
                    s.batch = None;
                    self.refresh_space(cx);
                }
            },
            Event::Select(index) if matches!(b.phase, Phase::Choose) => {
                if let Some((_, on)) = b.rows.iter_mut().find(|(i, _)| *i == index) {
                    *on = !*on;
                }
            }
            Event::Toggle(kind) if matches!(b.phase, Phase::Choose) => {
                b.kinds[kind as usize] ^= true
            }
            Event::Review if matches!(b.phase, Phase::Choose) => {
                ensure!(
                    b.rows
                        .iter()
                        .any(|&(i, on)| on && s.entries[i].total(b.kinds).count > 0),
                    "请选择要清理的资源"
                );
                b.phase = Phase::Review;
            }
            Event::Confirm if matches!(b.phase, Phase::Review) => self.start_batch(cx)?,
            _ => (),
        }
        Ok(())
    }

    fn start_batch(&mut self, cx: &mut Cx) -> Result<()> {
        let s = self.installs.space.as_ref().context("请重新检查磁盘")?;
        let b = s.batch.as_ref().context("请确认清理清单")?;
        let chosen = b.kinds;
        let focus = b.focus.clone();
        let jobs: Vec<_> = b
            .selection(s)
            .map(|(i, _)| {
                let item = &s.entries[i];
                (i, item.exe.clone(), item.cache.clone().unwrap())
            })
            .collect();
        ensure!(!jobs.is_empty(), "未选择缓存文件");
        self.installs
            .space
            .as_mut()
            .unwrap()
            .batch
            .as_mut()
            .unwrap()
            .phase = Phase::Running;
        cx.spawn(async move |this, cx| {
            for (i, exe, plan) in jobs {
                let Ok(Some(target)) = this.update(cx, |app, _| {
                    let batch = app.installs.space.as_ref()?.batch.as_ref()?;
                    if batch.focus != focus || !matches!(batch.phase, Phase::Running) {
                        return None;
                    }
                    Some(app.ensure_idle(&exe).map(|_| app.installation(&exe)))
                }) else {
                    return;
                };
                let result = match target {
                    Ok(target) => {
                        cx.background_executor()
                            .spawn(async move {
                                let albums =
                                    album::protected_folders(&target.profile, &target.exe)?;
                                target.clean_cache(&plan, chosen, &albums)
                            })
                            .await
                    }
                    Err(e) => Err(e),
                };
                let _ = this.update(cx, |app, cx| {
                    if let Some(b) = app
                        .installs
                        .space
                        .as_mut()
                        .and_then(|s| s.batch.as_mut())
                        .filter(|b| b.focus == focus)
                    {
                        app.downloads.forget_location(&exe);
                        b.results.push((i, result.map_err(|e| format!("{e:#}"))));
                        cx.notify();
                    }
                });
            }
            let _ = this.update(cx, |app, cx| {
                if let Some(b) = app
                    .installs
                    .space
                    .as_mut()
                    .and_then(|s| s.batch.as_mut())
                    .filter(|b| b.focus == focus)
                {
                    b.phase = Phase::Report;
                    cx.notify();
                }
            });
        })
        .detach();
        Ok(())
    }
}
