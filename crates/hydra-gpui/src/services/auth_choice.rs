//! The sign-in chooser pop-out: a dialog window over the launcher with a
//! Helix account for community and the global chart, the existing Hydra
//! account for achievements and saves, or a local profile with no account.

use std::cell::RefCell;

use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    TitlebarOptions, Window, WindowBounds, WindowKind, WindowOptions, div, prelude::*, px, size,
};

use crate::app::tr;
use crate::theme::{self, hex};

const CONTENT_WIDTH: f32 = 600.;
const CONTENT_HEIGHT: f32 = 640.;
const BORDER_WIDTH: f32 = 1.;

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

thread_local! {
    static OPEN: RefCell<Option<(AnyWindowHandle, Entity<AuthChoiceWindow>)>> =
        const { RefCell::new(None) };
}

pub struct AuthChoiceWindow {
    purpose: Purpose,
    focus: FocusHandle,
}

pub fn open(cx: &mut App) {
    open_with(Purpose::General, cx);
}

/// The chooser for an action only a Hydra account can complete.
pub fn open_for_hydra(cx: &mut App) {
    open_with(Purpose::Hydra, cx);
}

fn open_with(purpose: Purpose, cx: &mut App) {
    let existing = OPEN.with(|open| open.borrow().clone());
    if let Some((window, entity)) = existing {
        if window.update(cx, |_, window, _| window.activate()).is_ok() {
            let _ = entity.update(cx, |choice, cx| {
                choice.purpose = purpose;
                cx.notify();
            });
            return;
        }
        OPEN.with(|open| open.borrow_mut().take());
    }
    if crate::shell::main_window(cx).is_none() {
        return;
    }
    let custom = crate::components::window_title_bar::has_custom_title_bar();
    let (width, height) = if custom {
        (
            CONTENT_WIDTH + BORDER_WIDTH * 2.,
            CONTENT_HEIGHT + crate::components::window_title_bar::HEIGHT + BORDER_WIDTH * 2.,
        )
    } else {
        (CONTENT_WIDTH, CONTENT_HEIGHT)
    };
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Sign in to Helix".into()),
            appears_transparent: custom,
            traffic_light_position: None,
        }),
        kind: WindowKind::Dialog,
        is_resizable: false,
        is_minimizable: custom,
        window_decorations: crate::services::prefs::window_decorations(),
        app_id: Some(crate::services::taskbar_identity::APP_ID.into()),
        ..Default::default()
    };
    let result = crate::services::taskbar_identity::open_window(cx, options, |window, cx| {
        window.on_window_should_close(cx, |_, cx| {
            OPEN.with(|open| open.borrow_mut().take());
            focus_main(cx);
            true
        });
        crate::services::analytics::watch(window, "window.auth-choice", cx);
        cx.new(|cx| AuthChoiceWindow {
            purpose,
            focus: cx.focus_handle(),
        })
    });
    match result {
        Ok(handle) => {
            if let Ok(entity) = handle.entity(cx) {
                OPEN.with(|open| *open.borrow_mut() = Some((handle.into(), entity)));
            }
        }
        Err(error) => log::error!("sign-in chooser window: {error}"),
    }
}

/// Close the pop-out, then give the launcher the focus back.
pub fn close(cx: &mut App) {
    if let Some((window, _)) = OPEN.with(|open| open.borrow_mut().take()) {
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.remove_window());
            focus_main(cx);
        });
    }
}

/// Big Picture has no community page or local-profile settings: close it and
/// bring the main window forward for those options.
fn show_main(path: &str, cx: &mut App) {
    close(cx);
    if crate::big_picture::is_open() {
        crate::big_picture::close(cx);
        crate::services::deeplink::show_main_window(cx);
    }
    crate::shell::navigate(path, cx);
}

fn focus_main(cx: &mut App) {
    if let Some(main) = crate::shell::main_window(cx) {
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, _| window.activate());
        });
    }
}

impl AuthChoiceWindow {
    fn option(
        id: &'static str,
        title: SharedString,
        hint: SharedString,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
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
            .on_click(move |_, window, cx| on_click(window, cx))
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

impl Render for AuthChoiceWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        let hydra = self.purpose == Purpose::Hydra;
        div()
            .id("auth-choice-window")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(hex(theme::DARK_BACKGROUND))
            .text_size(px(theme::BODY_SIZE))
            .text_color(hex(theme::BODY))
            .map(theme::root_font)
            .when(
                crate::components::window_title_bar::has_custom_title_bar(),
                |d| {
                    d.border_1().border_color(theme::border()).child(
                        crate::components::window_title_bar::window_title_bar(
                            "auth-choice-title-bar",
                            |window, _| window.minimize_window(),
                            |_, cx| close(cx),
                        ),
                    )
                },
            )
            .child(
                div()
                    .id("auth-choice-content")
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(12.))
                    .p(px(28.))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(tr("auth_choice.title")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(hex(theme::MUTED))
                            .child(tr("auth_choice.description")),
                    )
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
                    .child(Self::option(
                        "auth-choice-helix",
                        tr("auth_choice.helix"),
                        tr("auth_choice.helix_hint"),
                        |_, cx| show_main(HELIX_ACCOUNT_ROUTE, cx),
                    ))
                    .child(Self::option(
                        "auth-choice-hydra",
                        tr("auth_choice.hydra"),
                        tr("auth_choice.hydra_hint"),
                        |_, cx| {
                            close(cx);
                            super::auth::sign_in_hydra(cx);
                        },
                    ))
                    .child(Self::option(
                        "auth-choice-local",
                        tr("auth_choice.local"),
                        tr("auth_choice.local_hint"),
                        |_, cx| show_main("/settings?tab=profile", cx),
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
                                .on_click(|_, _, cx| close(cx))
                                .child(tr("auth_choice.continue")),
                        ),
                    ),
            )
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
