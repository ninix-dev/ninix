use super::{Cx, GameId, HashMap, HashSet, Ninix, Page};
use gpui::{AppContext as _, RenderImage, Task};
use ninix_hoyo_sdk::catalog;
use std::sync::Arc;

const MAX_ICONS: usize = 64;
type Catalog = HashMap<String, String>;

#[derive(Default)]
pub(super) struct Artwork {
    catalogs: HashMap<GameId, Arc<Catalog>>,
    active: Option<(usize, GameId)>,
    task: Option<Task<()>>,
    images: HashMap<String, Arc<RenderImage>>,
}

impl Artwork {
    pub(super) fn stop(&mut self) {
        // 释放前台任务后就不会再发起下一次请求。
        self.task = None;
        self.active = None;
    }

    pub(super) fn image(&self, name: &str) -> Option<Arc<RenderImage>> {
        let (_, game) = self.active?;
        let url = self.catalogs.get(&game)?.get(name.trim())?;
        self.images.get(url).cloned()
    }
}

pub(in crate::ui) fn fetch_catalog(game: GameId) -> Option<Catalog> {
    catalog::icons(&crate::net::Official, crate::hoyo::game(game))
}

impl Ninix {
    pub(crate) fn clear_gacha_art(&mut self, cx: &mut Cx) {
        let art = &mut self.gacha_view.art;
        art.stop();
        for (_, image) in art.images.drain() {
            cx.drop_image(image, None);
        }
    }

    fn gacha_art_active(&self, key: (usize, GameId)) -> bool {
        self.page == Page::Gacha
            && !self.media.offline()
            && self.account == key.0
            && self.gacha_account().is_some_and(|a| a.game == key.1)
            && self.gacha_view.art.active == Some(key)
    }

    pub(crate) fn gacha_art(&mut self, cx: &mut Cx) {
        if self
            .gacha_view
            .art
            .active
            .is_some_and(|key| self.gacha_art_active(key))
        {
            return;
        }
        self.clear_gacha_art(cx);
        let Some(account) = self.gacha_account() else {
            return;
        };
        if self.page != Page::Gacha
            || self.media.offline()
            || account.uid.to_ascii_lowercase().starts_with("demo")
        {
            return;
        }
        let game = account.game;
        if game == GameId::Zenless {
            return;
        }
        // 只查询公开图标目录，不发送 UID、记录中的物品名或凭据。
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        for rank in [5, 4] {
            for record in account.records.iter().rev() {
                let name = record.name.trim();
                if !record.name_is_fallback
                    && !name.is_empty()
                    && record.analysis_rank(game) == rank
                    && seen.insert(name)
                {
                    names.push(name.to_owned());
                }
                if names.len() >= MAX_ICONS * 2 {
                    break;
                }
            }
        }
        if names.is_empty() {
            return;
        }
        let key = (self.account, game);
        let art = &mut self.gacha_view.art;
        art.active = Some(key);
        let catalog = art.catalogs.get(&game).cloned();
        art.task = Some(cx.spawn(async move |this, cx| {
            let catalog = if let Some(existing) = catalog {
                existing
            } else {
                let Some(new) = cx
                    .background_spawn(async move { fetch_catalog(game).map(Arc::new) })
                    .await
                else {
                    return;
                };
                let current = this.update(cx, |app, _| {
                    if !app.gacha_art_active(key) {
                        return false;
                    }
                    app.gacha_view.art.catalogs.insert(game, new.clone());
                    true
                });
                if !matches!(current, Ok(true)) {
                    return;
                }
                new
            };
            let mut requested = HashSet::new();
            for url in names
                .iter()
                .filter_map(|name| catalog.get(name))
                .filter(|url| requested.insert(url.as_str()))
                .take(MAX_ICONS)
            {
                if !matches!(
                    this.update(cx, |app, _| app.gacha_art_active(key)),
                    Ok(true)
                ) {
                    break;
                }
                let path = url.clone();
                let Some(image) = cx
                    .background_spawn(async move { crate::art::official_icon(&path, 64) })
                    .await
                else {
                    continue;
                };
                let _ = this.update(cx, |app, cx| {
                    if app.gacha_art_active(key) {
                        app.gacha_view.art.images.insert(url.clone(), image);
                        cx.notify();
                    }
                });
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "需联网请求公开角色图鉴和图片"]
    fn public_catalogs_have_decodable_images() {
        for (game, name) in [(GameId::Genshin, "安柏"), (GameId::StarRail, "三月七")] {
            let catalog = fetch_catalog(game).expect("public catalog");
            let url = catalog
                .get(name)
                .unwrap_or_else(|| panic!("missing public catalog entry for {name}"));
            assert!(
                crate::art::official_icon(url, 64).is_some(),
                "could not decode icon for {name}"
            );
        }
    }
}
