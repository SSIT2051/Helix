//! The post-registration cloud recommendation. It is a recommendation, not a
//! gate: skipping keeps every local feature and the user can connect storage
//! later from Settings -> Cloud Save.

use std::time::Instant;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Global, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::*, px,
};
use serde_json::{Map, Value};

use crate::app::tr;
use crate::components::modal::{ModalAnim, ModalSpec, modal_frame_sized};
use crate::services::prefs;
use crate::theme::{self, hex};

const WIDTH: f32 = 460.;
const SEEN_PREF: &str = "cloudOnboardingSeen";
pub const CLOUD_SAVE_ROUTE: &str = "/settings?tab=cloud_save";

struct Open {
    anim: ModalAnim,
}

pub struct CloudOnboarding {
    current: Option<Open>,
    focus: FocusHandle,
}

struct CloudOnboardingGlobal(Entity<CloudOnboarding>);

impl Global for CloudOnboardingGlobal {}

pub fn install(cx: &mut App) {
    let entity = cx.new(|cx| CloudOnboarding {
        current: None,
        focus: cx.focus_handle(),
    });
    cx.set_global(CloudOnboardingGlobal(entity));
}

pub fn entity(cx: &App) -> Option<Entity<CloudOnboarding>> {
    cx.try_global::<CloudOnboardingGlobal>()
        .map(|global| global.0.clone())
}

fn seen(prefs: &Map<String, Value>) -> bool {
    prefs::flag(prefs, SEEN_PREF)
}

/// Shows the recommendation after a new account is created, unless it was
/// already answered.
pub fn open_after_sign_up(cx: &mut App) {
    if seen(&prefs::get()) {
        return;
    }
    open(cx);
}

pub fn open(cx: &mut App) {
    let Some(entity) = entity(cx) else { return };
    entity.update(cx, |onboarding, cx| {
        if onboarding
            .current
            .as_ref()
            .is_some_and(|open| !open.anim.closing)
        {
            return;
        }
        onboarding.current = Some(Open {
            anim: ModalAnim::opening(),
        });
        cx.notify();
    });
}

fn remember(cx: &mut App) {
    let mut patch = Map::new();
    patch.insert(SEEN_PREF.to_string(), Value::Bool(true));
    prefs::update(patch, cx);
}

impl CloudOnboarding {
    fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.current.as_mut() {
            open.anim.close();
        }
        cx.notify();
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        remember(cx);
        self.close(cx);
        crate::shell::navigate(CLOUD_SAVE_ROUTE, cx);
    }

    fn choose_helix_cloud(&mut self, cx: &mut Context<Self>) {
        if prefs::get()
            .get(hydra_cloud_save::provider::CONFIG_KEY)
            .is_none()
        {
            let mut patch = Map::new();
            patch.insert(
                hydra_cloud_save::provider::CONFIG_KEY.to_string(),
                serde_json::json!({ "kind": "helix-cloud" }),
            );
            prefs::update(patch, cx);
        }
        self.choose(cx);
    }

    fn later(&mut self, cx: &mut Context<Self>) {
        remember(cx);
        self.close(cx);
    }

    fn option(
        &self,
        id: &'static str,
        title: SharedString,
        hint: SharedString,
        on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .p(px(14.))
            .rounded(px(8.))
            .border_1()
            .border_color(theme::border())
            .bg(hex(theme::DARK_BACKGROUND))
            .cursor_pointer()
            .hover(|style| style.bg(theme::white(0.05)))
            .on_click(cx.listener(move |onboarding, _, _, cx| on_click(onboarding, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(hex(theme::BODY))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(hex(theme::MUTED))
                            .child(hint),
                    ),
            )
    }
}

impl Render for CloudOnboarding {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if self
            .current
            .as_ref()
            .is_some_and(|open| open.anim.done(now))
        {
            self.current = None;
        }
        let Some(open) = self.current.as_ref() else {
            return div().into_any_element();
        };
        if open.anim.running(now) {
            window.request_animation_frame();
        }
        if !self.focus.contains_focused(window, cx) && !open.anim.closing {
            window.focus(&self.focus, cx);
        }
        let anim = open.anim.clone();
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .p(px(10.))
                    .rounded(px(6.))
                    .bg(theme::white(0.04))
                    .text_size(px(12.))
                    .text_color(hex(theme::MUTED))
                    .child(tr("cloud_onboarding.recommended")),
            )
            .child(self.option(
                "cloud-onboarding-helix",
                tr("cloud_onboarding.helix"),
                tr("cloud_onboarding.helix_hint"),
                |onboarding, cx| onboarding.choose_helix_cloud(cx),
                cx,
            ))
            .child(self.option(
                "cloud-onboarding-dropbox",
                tr("cloud_onboarding.dropbox"),
                tr("cloud_onboarding.dropbox_hint"),
                |onboarding, cx| onboarding.choose(cx),
                cx,
            ))
            .child(self.option(
                "cloud-onboarding-choose",
                tr("cloud_onboarding.choose"),
                tr("cloud_onboarding.choose_hint"),
                |onboarding, cx| onboarding.choose(cx),
                cx,
            ))
            .child(self.option(
                "cloud-onboarding-later",
                tr("cloud_onboarding.later"),
                tr("cloud_onboarding.later_hint"),
                |onboarding, cx| onboarding.later(cx),
                cx,
            ))
            .into_any_element();
        let weak = cx.entity().downgrade();
        let frame = modal_frame_sized(
            "cloud-onboarding",
            ModalSpec {
                title: tr("cloud_onboarding.title"),
                description: Some(tr("cloud_onboarding.description")),
                large: false,
                no_padding: false,
                count: None,
            },
            Some(WIDTH),
            &anim,
            now,
            body,
            move |_, cx| {
                let _ = weak.update(cx, |onboarding, cx| onboarding.later(cx));
            },
        );
        div()
            .size_full()
            .track_focus(&self.focus)
            .child(frame)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn english() -> serde_json::Value {
        serde_json::from_str(include_str!(
            "../../../../assets/locales/en/translation.json"
        ))
        .expect("translation.json")
    }

    #[test]
    fn the_recommendation_opens_cloud_save_settings() {
        assert_eq!(CLOUD_SAVE_ROUTE, "/settings?tab=cloud_save");
    }

    #[test]
    fn skipping_is_recorded() {
        let mut prefs = Map::new();
        assert!(!seen(&prefs));
        prefs.insert(SEEN_PREF.into(), Value::Bool(true));
        assert!(seen(&prefs));
    }

    #[test]
    fn copy_mentions_the_built_in_dropbox_client() {
        let translations = english();
        assert_eq!(translations["cloud_onboarding"]["dropbox"], "Use Dropbox");
        assert!(
            translations["cloud_onboarding"]["recommended"]
                .as_str()
                .is_some_and(|text| text.contains("do not paste a client ID"))
        );
        assert_eq!(translations["cloud_onboarding"]["helix"], "Use Helix Cloud");
    }
}
