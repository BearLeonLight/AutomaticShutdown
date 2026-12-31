use std::rc::Rc;

use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonGroup, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::*,
    *,
};

/// An icon of the Lucide set by its file name.
pub fn icon(name: &str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

/// A row of buttons of which exactly one is selected.
pub fn segmented(
    id: impl Into<ElementId>,
    labels: &[&'static str],
    selected: usize,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> ButtonGroup {
    let on_select = Rc::new(on_select);
    ButtonGroup::new(id)
        .outline()
        .small()
        .children(labels.iter().enumerate().map(|(index, label)| {
            let on_select = on_select.clone();
            Button::new(index)
                .label(*label)
                .selected(index == selected)
                .when(index == selected, |b| b.primary())
                .on_click(move |_, window, cx| on_select(&index, window, cx))
        }))
}

pub fn card(cx: &App) -> Div {
    v_flex()
        .w_full()
        .p_4()
        .gap_3()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
}

pub fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Icon and text describing one module of a task.
pub fn fact(name: &str, text: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .gap_1p5()
        .items_center()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(icon(name).small())
        .child(text.into())
}

pub fn heading(text: impl Into<SharedString>) -> Div {
    div().text_xl().font_semibold().child(text.into())
}
