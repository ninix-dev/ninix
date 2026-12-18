//! 用显示内容标识过渡动画，避免视频换帧或计时器触发时重播动画。
use super::{Cx, Page, Theme};
use gpui::{
    Animation, AnimationExt, App, ElementId, IntoElement, SpringAnimation, SpringConfig, Styled,
    Window, px,
};
use std::time::Duration;

pub(super) fn ease(ms: u64) -> Animation {
    Animation::new(Duration::from_millis(ms)).with_easing(|t| 1. - (1. - t).powi(3))
}

pub(super) fn enter<T: IntoElement + Styled + 'static>(
    element: T,
    id: impl Into<ElementId>,
    distance: f32,
    ms: u64,
) -> impl IntoElement {
    element.with_animation(id, ease(ms), move |element, t| {
        element
            .opacity(0.16 + t * 0.84)
            .top(px((distance * (1. - t)).round()))
    })
}

pub(super) fn spring(target: f32) -> SpringAnimation<f32> {
    SpringAnimation::new(SpringConfig::new(1150., 62., 1.))
        .to(target)
        .with_epsilon(0.003)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hot {
    Rail(Page),
    Launch,
    Theme(Theme),
    Avatar(usize),
}

impl Hot {
    pub(super) fn watch(self, cx: &Cx) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        cx.listener(move |view, over, _, cx| {
            let next = if *over {
                Some(self)
            } else {
                view.hovered.filter(|key| *key != self)
            };
            if next != view.hovered {
                view.hovered = next;
                cx.notify();
            }
        })
    }
}

pub(crate) fn reduced() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
        };
        let mut enabled = 1_i32;
        // SPI_GETCLIENTAREAANIMATION 会写入一个 BOOL 值，查询失败时仍启用动画。
        let ok = unsafe {
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0)
        };
        ok != 0 && enabled == 0
    }
    #[cfg(not(windows))]
    false
}
