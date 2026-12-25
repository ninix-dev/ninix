//! 从 Ninix 公开发行版中选择更新。发行说明按纯文本显示，下载地址只使用已验证的版本标签。
use super::*;
use anyhow::{Result, ensure};
use semver::Version;
use serde::Deserialize;
use std::time::{Duration, Instant};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://github.com/ninix-dev/ninix/releases";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
}

impl Release {
    fn parse(bytes: &[u8], current: &str) -> Result<Vec<Self>> {
        let current = Version::parse(current)?;
        let mut newer = Vec::new();
        for mut release in serde_json::from_slice::<Vec<Self>>(bytes)? {
            let tag = &release.tag_name;
            if release.draft || tag.len() > 96 {
                continue;
            }
            let Ok(version) = Version::parse(tag.strip_prefix('v').unwrap_or(tag)) else {
                continue;
            };
            if !version.cmp_precedence(&current).is_gt() {
                continue;
            }
            // GitHub 标记和版本号任一表明是测试版，就只向主动开启的用户提示。
            release.prerelease |= !version.pre.is_empty();
            if let Some(body) = &mut release.body {
                *body = body.trim().replace("\r\n", "\n");
                if let Some((i, _)) = body.char_indices().nth(4096) {
                    body.truncate(i);
                    body.push_str("\n… 完整说明请查看发行页");
                }
            }
            newer.push((version, release));
        }
        newer.sort_by(|a, b| b.0.cmp_precedence(&a.0));
        Ok(newer.into_iter().map(|(_, release)| release).collect())
    }
    fn page(&self) -> String {
        format!("{RELEASES}/tag/{}", self.tag_name)
    }
}

fn fetch() -> Result<Vec<Release>> {
    let client = crate::feed::http::Client::new(Instant::now() + Duration::from_secs(15))?;
    let mut data = Vec::new();
    client.download(
        "api.github.com",
        "/repos/ninix-dev/ninix/releases?per_page=30",
        &[("Accept", "application/vnd.github+json")],
        1024 * 1024,
        &mut data,
    )?;
    Release::parse(&data, CURRENT)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Open,
    Close,
    Check,
    Auto(bool),
    Prereleases(bool),
    Download,
}

#[derive(Default)]
enum Status {
    #[default]
    Idle,
    Checking,
    Failed,
    Checked(Vec<Release>),
}

#[derive(Default)]
pub(crate) struct Updates {
    focus: Option<gpui::FocusHandle>,
    status: Status,
    generation: u64,
}
impl Updates {
    pub(crate) fn offline(&mut self) {
        self.generation += 1;
        self.status = Status::Idle;
    }
    fn latest(&self, include_prereleases: bool) -> Option<&Release> {
        let Status::Checked(releases) = &self.status else {
            return None;
        };
        releases
            .iter()
            .find(|r| include_prereleases || !r.prerelease)
    }

    fn complete(&mut self, generation: u64, result: Result<Vec<Release>>) {
        if self.generation != generation {
            return;
        }
        self.status = match result {
            Ok(releases) => Status::Checked(releases),
            Err(_) => Status::Failed,
        }
    }
}

fn action(e: Event) -> Action {
    Action::Update(e)
}

impl Ninix {
    fn launcher_update(&self) -> Option<&Release> {
        self.updates.latest(self.media.include_prereleases())
    }

    pub(super) fn has_launcher_update(&self) -> bool {
        self.launcher_update().is_some()
    }

    pub(crate) fn check_launcher_on_start(&mut self, cx: &mut Cx) {
        if self.media.auto_update_check() {
            self.check_launcher(cx)
        }
    }

    fn check_launcher(&mut self, cx: &mut Cx) {
        if self.media.offline() || matches!(self.updates.status, Status::Checking) {
            return;
        }
        self.updates.status = Status::Checking;
        self.updates.generation += 1;
        let generation = self.updates.generation;
        let task = cx.background_spawn(async { fetch() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if !app.media.offline() {
                    app.updates.complete(generation, result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn update_event(&mut self, e: Event, cx: &mut Cx) -> Result<()> {
        match e {
            Event::Open => {
                self.updates.focus = Some(cx.focus_handle());
                if !self.has_launcher_update() {
                    self.check_launcher(cx)
                }
            }
            Event::Close => self.updates.focus = None,
            Event::Check => self.check_launcher(cx),
            Event::Auto(enable) => self.media.set_auto_update_check(&self.lib.dir, enable)?,
            Event::Prereleases(enable) => {
                self.media.set_include_prereleases(&self.lib.dir, enable)?
            }
            Event::Download => {
                ensure!(!self.media.offline(), "请先恢复联网");
                if let Some(r) = self.launcher_update() {
                    cx.open_url(&r.page())
                } else {
                    cx.open_url(RELEASES)
                }
            }
        }
        Ok(())
    }

    pub(super) fn launcher_update_dialog(
        &self,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Option<Stateful<Div>> {
        let focus = self.updates.focus.as_ref()?;
        if !focus.is_focused(window) {
            focus.focus(window, cx);
        }
        let c = colors();
        let offline = self.media.offline();
        let status = &self.updates.status;
        let auto = self.media.auto_update_check();
        let preview = self.media.include_prereleases();
        let latest = self.launcher_update();
        let mut card = col()
            .w(px(544.))
            .p(px(24.))
            .gap(px(18.))
            .rounded(px(18.))
            .bg(rgb(c.elevated))
            .border_1()
            .border_color(rgb(c.border))
            .shadow_lg()
            .child(
                row()
                    .gap(px(12.))
                    .child(heading("ninix", "Ninix 启动器", c.primary))
                    .child(subtitle(&format!("当前版本 {CURRENT}")))
                    .child(space())
                    .child(small(cx, action(Event::Close), "x")),
            );
        card = match (status, latest) {
            (Status::Idle, _) => card.child(subtitle("仅用缓存时不检查更新。请在设置中恢复联网。")),
            (Status::Checking, _) => card.child(subtitle("正在检查 GitHub 上的可用更新…")),
            (Status::Failed, _) => card.child(text(
                "未能获取版本信息。请检查网络，或前往 GitHub 查看发行版。",
                14.,
                c.warning,
            )),
            (Status::Checked(_), None) => card.child(strong(
                if preview {
                    "暂无可用更新"
                } else {
                    "暂无更新的正式版"
                },
                16.,
                c.success,
            )),
            (Status::Checked(_), Some(r)) => {
                let kind = if r.prerelease {
                    "测试版"
                } else {
                    "正式版"
                };
                let body = r
                    .body
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("此版本未提供更新说明。");
                card.child(
                    strong(format!("发现新{kind} {}", r.tag_name), 17., c.primary).truncate(),
                )
                .child(
                    col()
                        .id("release-notes")
                        .max_h(px(190.))
                        .overflow_y_scroll()
                        .child(text(body, 14., c.text).flex_none()),
                )
                .child(subtitle(
                    "完全退出 Ninix 后运行新版安装包。便携版请解压 ZIP，保留配置和数据。",
                ))
            }
        };
        let mut bottom = col().gap(px(14.)).child(
            row()
                .child(toggle(
                    cx,
                    action(Event::Auto(!auto)),
                    "启动时自动检查",
                    auto,
                ))
                .child(space())
                .child(
                    toggle(
                        cx,
                        action(Event::Prereleases(!preview)),
                        "接收测试版更新",
                        preview,
                    )
                    .tooltip(hint("开启后也会提示测试版。更新仍需手动下载安装。")),
                ),
        );
        if !offline && !matches!(status, Status::Checking) {
            bottom = bottom.child(
                row()
                    .gap(px(10.))
                    .justify_end()
                    .child(button(
                        cx,
                        action(Event::Check),
                        "refresh-cw",
                        "重新检查",
                        false,
                    ))
                    .child(button(
                        cx,
                        action(Event::Download),
                        "external-link",
                        if latest.is_some() {
                            "前往下载"
                        } else {
                            "发行页面"
                        },
                        latest.is_some(),
                    )),
            );
        }
        let card = card
            .child(divider())
            .child(bottom)
            .id("release-dialog")
            .occlude();
        Some(
            layer()
                .id("release-mask")
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .track_focus(focus)
                .on_key_down(cx.listener(|app, event: &gpui::KeyDownEvent, _, cx| {
                    cx.stop_propagation();
                    if event.keystroke.key == "escape" {
                        app.dispatch(action(Event::Close), cx)
                    }
                }))
                .child(
                    layer()
                        .id("dismiss-release")
                        .occlude()
                        .bg(rgba(0x05071877))
                        .on_click(
                            cx.listener(|app, _, _, cx| app.dispatch(action(Event::Close), cx)),
                        ),
                )
                .child(motion::enter(card, "release-in", 10., 175)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(tag: &str, draft: bool, prerelease: bool) -> Result<Vec<Release>> {
        let data = serde_json::to_vec(&json!([{
            "tag_name":tag,"draft":draft,"prerelease":prerelease,
            "body":"示例说明\r\n".repeat(2000),"html_url":"https://test.invalid/"
        }]))?;
        Release::parse(&data, "0.9.9")
    }

    #[test]
    fn stable_version_and_release_link() -> Result<()> {
        for tag in ["0.9.10", "v0.10.0", "1.0.0+build.1"] {
            let release = parse(tag, false, false)?.pop().unwrap();
            assert_eq!(
                release.page(),
                format!("https://github.com/ninix-dev/ninix/releases/tag/{tag}")
            );
            assert!(release.body.unwrap().ends_with("完整说明请查看发行页"));
        }
        for tag in [
            "v0.9.9",
            "0.8.10",
            "0.9.9+metadata",
            "0.10",
            "1.2.3/../../other",
            "test",
            "v1.0.0?file",
        ] {
            assert!(parse(tag, false, false)?.is_empty());
        }
        assert!(parse("1.0.0", true, false)?.is_empty());
        assert!(Release::parse(b"{}", "0.1.0").is_err());
        Ok(())
    }

    #[test]
    fn beta_can_upgrade_to_the_same_numbered_stable_release() -> Result<()> {
        let data = br#"[{"tag_name":"v0.1.0","draft":false,"prerelease":false}]"#;
        assert_eq!(Release::parse(data, "0.1.0-beta.2")?.len(), 1);
        assert!(Release::parse(data, "0.1.0")?.is_empty());
        Ok(())
    }

    #[test]
    fn changing_channel_reselects_the_highest_version_from_the_same_response() -> Result<()> {
        let data = serde_json::to_vec(&json!([
            {"tag_name":"v1.1.0-beta.2","draft":false,"prerelease":true},
            {"tag_name":"v1.0.1","draft":false,"prerelease":false},
            {"tag_name":"v9.0.0","draft":true,"prerelease":false},
            {"tag_name":"invalid","draft":false,"prerelease":false},
            {"tag_name":"v1.1.0-beta.10","draft":false,"prerelease":true},
            {"tag_name":"v1.0.0","draft":false,"prerelease":false}
        ]))?;
        let mut updates = Updates::default();
        updates.complete(0, Release::parse(&data, "1.0.0"));
        assert_eq!(updates.latest(true).unwrap().tag_name, "v1.1.0-beta.10");
        assert_eq!(updates.latest(false).unwrap().tag_name, "v1.0.1");

        updates.complete(0, Release::parse(&data, "1.1.0-beta.10"));
        assert!(updates.latest(true).is_none());
        updates.complete(0, Release::parse(&data, "1.0.1"));
        assert!(updates.latest(false).is_none());
        assert!(updates.latest(true).is_some());
        Ok(())
    }

    #[test]
    fn either_prerelease_marker_requires_opt_in() {
        for (tag, flag) in [("v1.0.0-beta.1", false), ("1.0.0", true)] {
            let mut updates = Updates::default();
            updates.complete(0, parse(tag, false, flag));
            assert!(updates.latest(false).is_none());
            assert_eq!(updates.latest(true).unwrap().tag_name, tag);
        }
    }

    #[test]
    fn offline_discards_earlier_replies() {
        let mut updates = Updates {
            status: Status::Checking,
            ..Default::default()
        };
        updates.offline();
        updates.complete(0, parse("1.0.0", false, false));
        assert!(matches!(updates.status, Status::Idle));
        updates.complete(1, parse("1.0.0", false, false));
        assert!(updates.latest(false).is_some());
        updates.complete(1, Release::parse(b"invalid", CURRENT));
        assert!(matches!(updates.status, Status::Failed));
    }
}
