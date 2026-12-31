//! Closing the main window and quitting the application (with or without
//! stopping the Windows service).

use autoshutdown_core::{CloseAction, QuitService};
use autoshutdown_platform::{self as platform, ServiceState};
use gpui_kit::{
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        v_flex,
    },
    prelude::*,
    *,
};

use crate::{
    main_view,
    model::{self, model},
    widgets::hint,
};

pub fn on_close_window(window: &mut Window, cx: &mut App) {
    let m = model(cx).read(cx);
    let has_tray = m.has_tray;
    let action = m.engine().config().settings.close_action;
    if !has_tray {
        match action {
            CloseAction::QuitAndStopService => quit_and_stop_service(cx),
            CloseAction::Tray | CloseAction::Quit | CloseAction::Ask => quit_keep_service(cx),
        }
        return;
    }
    match action {
        CloseAction::Tray => main_view::hide(window),
        CloseAction::Quit => quit_keep_service(cx),
        CloseAction::QuitAndStopService => quit_and_stop_service(cx),
        CloseAction::Ask => open_close_dialog(window, cx),
    }
}

pub fn on_tray_quit(cx: &mut App) {
    let quit_service = model(cx).read(cx).engine().config().settings.quit_service;
    match quit_service {
        QuitService::Keep => quit_keep_service(cx),
        QuitService::Stop => quit_and_stop_service(cx),
        QuitService::Ask => {
            if model(cx).read(cx).service_busy() {
                return;
            }
            if platform::service_state() != ServiceState::Running {
                quit_keep_service(cx);
                return;
            }
            main_view::show_and(cx, open_tray_quit_dialog);
        }
    }
}

/// Quits and leaves the service as it is.
pub fn quit_keep_service(cx: &mut App) {
    // Windows starts the elevated command suspended and needs this process to
    // resume it, so quitting now could leave it hanging.
    if model(cx).read(cx).service_busy() {
        model(cx).update(cx, |m, cx| {
            m.report_error("系統服務的操作尚未完成，請完成後再結束程式".into());
            cx.notify();
        });
        // Deferred, because the caller may be updating this very window.
        cx.defer(main_view::show);
        return;
    }
    cx.quit();
}

pub fn quit_and_stop_service(cx: &mut App) {
    if model(cx).read(cx).service_busy() {
        return;
    }
    if platform::service_state() != ServiceState::Running {
        cx.quit();
        return;
    }
    model::run_service_command(cx, "stop", |result, cx| match result {
        Ok(()) => cx.quit(),
        Err(e) => {
            model(cx).update(cx, |m, cx| {
                m.report_error(format!("無法關閉系統服務：{e:#}"));
                cx.notify();
            });
            main_view::show(cx);
        }
    });
}

fn open_close_dialog(window: &mut Window, cx: &mut App) {
    main_view::reveal(window);
    if window.has_active_dialog(cx) {
        return;
    }
    window.open_dialog(cx, |dialog, _, cx| {
        dialog
            .centered()
            .width(px(500.))
            .title("關閉主視窗")
            .child(
                v_flex()
                    .gap_2()
                    .child("要縮小到系統匣繼續執行，還是結束程式？")
                    .child(hint(
                        "結束程式後，有人登入期間排程不會執行（系統服務只在沒有人登入時作用）；關閉服務後下次開機仍會隨 Windows 啟動。",
                        cx,
                    )),
            )
            .footer(
                DialogFooter::new()
                    .flex_wrap()
                    .child(
                        Button::new("cancel")
                            .outline()
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("hide-to-tray")
                            .primary()
                            .label("縮小到系統匣")
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                main_view::hide(window);
                            }),
                    )
                    .child(
                        Button::new("quit")
                            .outline()
                            .label("退出")
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                quit_keep_service(cx);
                            }),
                    )
                    .child(
                        Button::new("quit-stop")
                            .danger()
                            .label("退出並關閉服務")
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                quit_and_stop_service(cx);
                            }),
                    ),
            )
    });
}

fn open_tray_quit_dialog(window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    window.open_dialog(cx, |dialog, _, cx| {
        dialog
            .centered()
            .width(px(480.))
            .title("結束程式")
            .child(
                v_flex()
                    .gap_2()
                    .child("系統服務目前正在執行中，結束程式時要同時關閉服務嗎？")
                    .child(hint(
                        "結束程式後，有人登入期間排程不會執行；若關閉服務，下次開機仍會隨 Windows 自動啟動。",
                        cx,
                    )),
            )
            .footer(
                DialogFooter::new()
                    .flex_wrap()
                    .child(
                        Button::new("cancel")
                            .outline()
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("quit-keep")
                            .primary()
                            .label("保留服務並退出")
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                quit_keep_service(cx);
                            }),
                    )
                    .child(
                        Button::new("quit-stop")
                            .danger()
                            .label("關閉服務並退出")
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                quit_and_stop_service(cx);
                            }),
                    ),
            )
    });
}
