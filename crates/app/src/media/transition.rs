//! 切换游戏时只保留上一幕的最后一帧。解码器和旧游戏的后台任务无需等待动效。
use super::{Art, Context, Duration, Instant, Ninix, Overlay, Page, Window};
use gpui::ImageSource;

pub struct Outgoing {
    pub poster: ImageSource,
    pub official: bool,
    pub overlay: Option<Overlay>,
    pub opacity: f32,
    captured: Instant,
    fading: Option<Instant>,
}

impl Ninix {
    pub(super) fn begin_transition(&mut self, cx: &mut Context<Self>) {
        let fallback = Art::builtin(self.lib.data.selected_game());
        if self.page != Page::Home || self.media.selection == 1 || cx.reduce_motion() {
            self.finish_transition(cx);
            self.art.replace(fallback, cx);
            return;
        }
        // 连点时，若中间游戏还没显示过，就继续从屏幕上的那一幕淡出。
        if let Some(old) = &mut self.media.outgoing
            && old.fading.is_none()
        {
            old.captured = Instant::now();
            self.art.replace(fallback, cx);
            return;
        }
        self.finish_transition(cx);
        let (poster, overlay) = if let Some(frame) = self.media.frame.take() {
            let art = frame.read(cx);
            let poster = art.poster.clone();
            let ambient = art.ambient.clone();
            cx.drop_image(ambient, None);
            self.art.replace(fallback, cx);
            self.media.theme = None;
            (poster, self.media.overlay.take())
        } else {
            (self.art.swap_poster(fallback, cx), None)
        };
        self.media.outgoing = Some(Outgoing {
            poster,
            official: self.media.official,
            overlay,
            opacity: 1.,
            captured: Instant::now(),
            fading: None,
        });
    }

    pub(crate) fn advance_transition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old) = &mut self.media.outgoing else {
            return;
        };
        if self.page != Page::Home || cx.reduce_motion() || !window.is_visible() {
            self.finish_transition(cx);
            return;
        }
        // 给本地海报和视频首帧一个短暂的解码窗口。慢盘或解码失败时按时回退到内置插画。
        let pending = self.media.frame.is_none()
            && (self.media.poster.is_some() || self.media.playing.is_some())
            && matches!(self.art.poster, ImageSource::Resource(_));
        if old.fading.is_some() || !pending || old.captured.elapsed() >= Duration::from_millis(140)
        {
            let t = old
                .fading
                .get_or_insert_with(Instant::now)
                .elapsed()
                .as_secs_f32()
                / 0.28;
            if t >= 1. {
                self.finish_transition(cx);
                return;
            }
            old.opacity = 1. - t * t * (3. - 2. * t);
        }
        window.request_animation_frame();
    }

    fn finish_transition(&mut self, cx: &mut Context<Self>) {
        if let Some(old) = self.media.outgoing.take() {
            self.art.release_poster(old.poster, cx);
            if let Some(overlay) = old.overlay {
                cx.drop_image(overlay.image, None);
            }
        }
    }
}
