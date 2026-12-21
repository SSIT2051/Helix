//! The sign-in chooser: a Helix account for community and the global chart,
//! the existing Hydra account for achievements and saves, or a local profile
//! with no account at all.

use std::time::Instant;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Global, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::*, px,
};

use crate::app::tr;
use crate::components::modal::{ModalAnim, ModalSpec, modal_frame_sized};
use crate::theme::{self, hex};

const WIDTH: f32 = 440.;

/// The community page opens its Helix account form for this query.
pub const HELIX_ACCOUNT_ROUTE: &str = "/community?account=1";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// A general sign-in: Helix and Hydra are equally useful.
    General,
    /// A Hydra-only action (reviews, screenshots, cloud saves, ...): the
    /// chooser says so, but still offers both accounts.
    Hydra,
}

struct Open {
    anim: ModalAnim,
    purpose: Purpose,
}

pub struct AuthChoice {
    current: Option<Open>,
    focus: FocusHandle,
}

struct AuthChoiceGlobal(Entity<AuthChoice>);

impl Global for AuthChoiceGlobal {}

pub fn install(cx: &mut App) {
    let entity = cx.new(|cx| AuthChoice {
        current: None,
        focus: cx.focus_handle(),
    });
    cx.set_global(AuthChoiceGlobal(entity));
}

pub fn entity(cx: &App) -> Option<Entity<AuthChoice>> {
    cx.try_global::<AuthChoiceGlobal>()
        .map(|global| global.0.clone())
}

pub fn open(cx: &mut App) {
    open_with(Purpose::General, cx);
}

/// The chooser for an action only a Hydra account can complete.
pub fn open_for_hydra(cx: &mut App) {
    open_with(Purpose::Hydra, cx);
}

fn open_with(purpose: Purpose, cx: &mut App) {
    let Some(entity) = entity(cx) else { return };
    entity.update(cx, |choice, cx| {
        if let Some(open) = choice.current.as_mut().filter(|open| !open.anim.closing) {
            open.purpose = purpose;
            cx.notify();
            return;
        }
        choice.current = Some(Open {
            anim: ModalAnim::opening(),
            purpose,
        });
        cx.notify();
    });
}

/// Big Picture has no community page or local-profile settings: close it and
/// bring the main window forward for those options.
fn show_main(path: &str, cx: &mut App) {
    if crate::big_picture::is_open() {
        crate::big_picture::close(cx);
        crate::services::deeplink::show_main_window(cx);
    }
    crate::shell::navigate(path, cx);
}

impl AuthChoice {
    fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.current.as_mut() {
            open.anim.close();
        }
        cx.notify();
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
            .on_click(cx.listener(move |choice, _, _, cx| on_click(choice, cx)))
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

impl Render for AuthChoice {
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
        let hydra = open.purpose == Purpose::Hydra;
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .when(hydra, |d| {
                d.child(
                    div()
                        .p(px(10.))
                        .rounded(px(6.))
                        .bg(theme::white(0.04))
                        .text_size(px(12.))
                        .text_color(hex(theme::MUTED))
                        .child(tr("auth_choice.hydra_required")),
                )
            })
            .child(self.option(
                "auth-choice-helix",
                tr("auth_choice.helix"),
                tr("auth_choice.helix_hint"),
                |choice, cx| {
                    choice.close(cx);
                    show_main(HELIX_ACCOUNT_ROUTE, cx);
                },
                cx,
            ))
            .child(self.option(
                "auth-choice-hydra",
                tr("auth_choice.hydra"),
                tr("auth_choice.hydra_hint"),
                |choice, cx| {
                    choice.close(cx);
                    super::auth::sign_in_hydra(cx);
                },
                cx,
            ))
            .child(self.option(
                "auth-choice-local",
                tr("auth_choice.local"),
                tr("auth_choice.local_hint"),
                |choice, cx| {
                    choice.close(cx);
                    show_main("/settings?tab=profile", cx);
                },
                cx,
            ))
            .child(
                div().pt(px(4.)).flex().justify_center().child(
                    div()
                        .id("auth-choice-continue")
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(hex(theme::MUTED))
                        .hover(|style| style.bg(theme::white(0.05)))
                        .on_click(cx.listener(|choice, _, _, cx| choice.close(cx)))
                        .child(tr("auth_choice.continue")),
                ),
            )
            .into_any_element();
        let weak = cx.entity().downgrade();
        let frame = modal_frame_sized(
            "auth-choice",
            ModalSpec {
                title: tr("auth_choice.title"),
                description: Some(tr("auth_choice.description")),
                large: false,
                no_padding: false,
                count: None,
            },
            Some(WIDTH),
            &anim,
            now,
            body,
            move |_, cx| {
                let _ = weak.update(cx, |choice, cx| choice.close(cx));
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
    fn helix_option_opens_the_account_form() {
        assert_eq!(HELIX_ACCOUNT_ROUTE, "/community?account=1");
    }

    #[test]
    fn options_are_named_as_requested() {
        let translations = english();
        assert_eq!(translations["auth_choice"]["helix"], "Sign in with Helix");
        assert_eq!(translations["auth_choice"]["hydra"], "Sign in with Hydra");
    }

    #[test]
    fn hydra_context_keeps_both_choices() {
        let translations = english();
        assert!(
            translations["auth_choice"]["hydra_required"]
                .as_str()
                .is_some_and(|text| text.contains("Hydra account"))
        );
        assert_eq!(translations["auth_choice"]["helix"], "Sign in with Helix");
    }
}
