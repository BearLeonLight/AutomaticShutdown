use autoshutdown_core::{PowerAction, TaskId};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::*,
    *,
};

use crate::{
    model::{AppModel, model},
    text,
    widgets::icon,
};

const WIDTH: Pixels = px(400.);
const HEIGHT: Pixels = px(208.);
const MARGIN: Pixels = px(16.);

struct ReminderPopup {
    task_id: TaskId,
    model: Entity<AppModel>,
    _observer: Subscription,
}

/// Opens a window for every reminder that has none. Windows close themselves
/// once their reminder is gone.
pub fn open_missing(cx: &mut App) {
    let model = model(cx);
    loop {
        let m = model.read(cx);
        let Some(id) = m
            .reminders
            .keys()
            .find(|id| !m.popups.contains(id))
            .copied()
        else {
            return;
        };
        let slot = m.popups.len();
        model.update(cx, |m, _| m.popups.insert(id));
        open(id, slot, cx);
    }
}

fn open(task_id: TaskId, slot: usize, cx: &mut App) {
    let display = cx.primary_display();
    let area = display
        .as_ref()
        .map(|d| d.visible_bounds())
        .unwrap_or_else(|| Bounds::new(Point::default(), size(px(1280.), px(720.))));
    // Stack upwards from the bottom right corner, starting over when full.
    let step = HEIGHT + MARGIN;
    let slots = (((area.size.height - MARGIN) / step) as usize).max(1);
    let origin = point(
        area.right() - WIDTH - MARGIN,
        area.bottom() - step * (slot % slots + 1) as f32,
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            origin,
            size(WIDTH, HEIGHT),
        ))),
        display_id: display.map(|d| d.id()),
        titlebar: None,
        kind: WindowKind::PopUp,
        // Taking the focus could turn a keystroke meant for another window
        // into a click on one of the buttons.
        focus: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| ReminderPopup::new(task_id, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            cx.update(|cx| {
                model(cx).update(cx, |m, _| {
                    m.popups.remove(&task_id);
                    m.reminders.remove(&task_id);
                    m.report_error(format!("無法顯示提醒視窗：{e:#}"));
                })
            });
        }
    })
    .detach();
}

impl ReminderPopup {
    fn new(task_id: TaskId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = model(cx);
        let observer = cx.observe_in(&model, window, |this, model, window, cx| {
            if !model.read(cx).reminders.contains_key(&this.task_id) {
                window.remove_window();
            }
            cx.notify();
        });
        // However the window closes, its reminder counts as seen.
        cx.on_release(move |this: &mut Self, cx| {
            this.model.update(cx, |m, _| {
                m.popups.remove(&this.task_id);
                m.reminders.remove(&this.task_id);
            });
        })
        .detach();
        Self {
            task_id,
            model,
            _observer: observer,
        }
    }
}

impl Render for ReminderPopup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let Some(view) = model.reminders.get(&self.task_id).cloned() else {
            return div().into_any_element();
        };
        let left = text::seconds_until(view.due, model.now());
        let dry_run = model.dry_run();
        let action = text::action(view.action);
        let icon_name = match view.action {
            PowerAction::Restart => "rotate-cw",
            _ => "power",
        };
        let theme = cx.theme();
        let color = if left <= 60 {
            theme.danger
        } else {
            theme.primary
        };

        v_flex()
            .size_full()
            .p_4()
            .gap_3()
            .justify_between()
            .bg(theme.background)
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(icon(icon_name).text_color(color))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_semibold()
                            .child(view.task_name.clone()),
                    )
                    .when(dry_run, |this| {
                        this.child(div().text_xs().text_color(theme.warning).child("測試模式"))
                    }),
            )
            .child(
                v_flex()
                    .child(
                        div()
                            .text_3xl()
                            .font_bold()
                            .text_color(color)
                            .child(text::countdown(left)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(format!("後將{action}（{}）", text::time(view.due.time()))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .children(view.snooze_minutes.iter().map(|&minutes| {
                        Button::new(("snooze", minutes as usize))
                            .outline()
                            .small()
                            .label(format!("延後 {minutes} 分"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.model
                                    .update(cx, |m, cx| m.snooze(this.task_id, minutes, cx));
                            }))
                    }))
                    .when(view.allow_cancel, |this| {
                        this.child(
                            Button::new("cancel")
                                .danger()
                                .small()
                                .label("取消本次")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.model.update(cx, |m, cx| m.cancel(this.task_id, cx));
                                })),
                        )
                    })
                    .child(
                        Button::new("dismiss")
                            .ghost()
                            .small()
                            .label("知道了")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.model
                                    .update(cx, |m, cx| m.dismiss_reminder(this.task_id, cx));
                            })),
                    ),
            )
            .into_any_element()
    }
}
