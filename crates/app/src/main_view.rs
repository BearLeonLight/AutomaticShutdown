use autoshutdown_core::{Phase, Task, TaskId};
use autoshutdown_platform::{self as platform, ServiceState};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _, Theme,
        TitleBar,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        h_flex,
        scroll::ScrollableElement as _,
        switch::Switch,
        tag::Tag,
        v_flex,
    },
    prelude::*,
    *,
};

use crate::{
    editor::{self, Editor, EditorEvent},
    model::{AppModel, model, update_config},
    text,
    widgets::{card, fact, heading, hint, icon},
};

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Tasks,
    History,
    Settings,
}

pub struct MainView {
    model: Entity<AppModel>,
    page: Page,
    editor: Option<(Entity<Editor>, Subscription)>,
    /// The task whose delete button was pressed once.
    confirm_delete: Option<TaskId>,
    autostart: bool,
    service: ServiceState,
    service_busy: bool,
    _subscriptions: [Subscription; 2],
}

/// Brings the main window to the front, opening it when it is closed.
pub fn show(cx: &mut App) {
    let model = model(cx);
    if let Some(handle) = model.read(cx).main_window
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let bounds = Bounds::centered(None, size(px(960.), px(720.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(800.), px(520.))),
        ..TitleBar::window_options()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title("自動關機助手");
        Theme::sync_system_appearance(Some(window), cx);
        cx.new(|cx| MainView::new(window, cx))
    });
    cx.spawn(async move |cx| {
        let result = opened.await;
        model.update(cx, |m, _| match result {
            Ok((handle, _)) => m.main_window = Some(handle),
            Err(e) => m.report_error(format!("無法開啟主視窗：{e:#}")),
        });
    })
    .detach();
}

impl MainView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = model(cx);
        let subscriptions = [
            cx.observe(&model, |this, _, cx| {
                if this.page == Page::Settings {
                    this.refresh_system_state();
                }
                cx.notify();
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
            }),
        ];
        Self {
            model,
            page: Page::Tasks,
            editor: None,
            confirm_delete: None,
            autostart: false,
            service: ServiceState::NotInstalled,
            service_busy: false,
            _subscriptions: subscriptions,
        }
    }

    fn refresh_system_state(&mut self) {
        self.autostart = platform::autostart_enabled();
        self.service = platform::service_state();
    }

    fn change_service(&mut self, command: &'static str, cx: &mut Context<Self>) {
        self.service_busy = true;
        cx.notify();
        let (done, result) = async_channel::bounded(1);
        // A thread of its own, because this blocks until the user has answered
        // the UAC prompt and the command has finished.
        std::thread::spawn(move || {
            _ = done.send_blocking(platform::run_service_command_elevated(command));
        });
        cx.spawn(async move |this, cx| {
            let result = result.recv().await;
            _ = this.update(cx, |this, cx| {
                this.service_busy = false;
                this.refresh_system_state();
                if let Ok(Err(e)) = result {
                    this.model.update(cx, |m, _| {
                        m.report_error(format!("系統服務操作失敗：{e:#}"))
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn edit(&mut self, task: &Task, is_new: bool, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| Editor::new(task, is_new, window, cx));
        let subscription = cx.subscribe(&editor, |this, _, event, cx| {
            if let EditorEvent::Save(task) = event {
                let task = task.clone();
                update_config(cx, |config| {
                    match config.tasks.iter_mut().find(|t| t.id == task.id) {
                        Some(existing) => *existing = task,
                        None => config.tasks.push(task),
                    }
                });
            }
            this.editor = None;
            cx.notify();
        });
        self.editor = Some((editor, subscription));
        self.confirm_delete = None;
        cx.notify();
    }

    fn nav(&self, page: Page, name: &str, label: &'static str, cx: &Context<Self>) -> Button {
        Button::new(label)
            .ghost()
            .w_full()
            .accessibility_label(label)
            // A child of its own, because the button centers its label.
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(icon(name).small())
                    .child(label),
            )
            .selected(self.page == page && self.editor.is_none())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.page = page;
                this.editor = None;
                this.confirm_delete = None;
                if page == Page::Settings {
                    this.refresh_system_state();
                }
                cx.notify();
            }))
    }

    fn render_tasks(&self, cx: &Context<Self>) -> Div {
        let model = self.model.read(cx);
        let tasks = &model.engine().config().tasks;
        let header = h_flex()
            .justify_between()
            .items_center()
            .child(v_flex().child(heading("排程")).child(hint(
                format!("目前已閒置 {}", text::duration(model.idle.as_secs())),
                cx,
            )))
            .child(
                Button::new("new-task")
                    .primary()
                    .icon(icon("plus"))
                    .label("新增排程")
                    .on_click(cx.listener(|this, _, window, cx| {
                        let id = this.model.read(cx).engine().config().next_task_id();
                        this.edit(&editor::template(id), true, window, cx);
                    })),
            );
        let list = v_flex().gap_4().child(header);
        if tasks.is_empty() {
            return list.child(
                card(cx)
                    .items_center()
                    .py_12()
                    .child(
                        icon("calendar-clock")
                            .size_8()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child("還沒有任何排程")
                    .child(hint("按右上角的「新增排程」開始設定", cx)),
            );
        }
        list.children(tasks.iter().map(|task| self.render_task(task, model, cx)))
    }

    fn render_task(&self, task: &Task, model: &AppModel, cx: &Context<Self>) -> Div {
        let id = task.id;
        let key = id as usize;
        let now = model.now();
        let paused = model.engine().config().settings.paused;
        let status = model.engine().status(id);
        let snoozed = status.as_ref().is_some_and(|s| s.snoozed);
        let phase = status.map_or(Phase::Finished, |s| s.phase);
        let live = task.enabled && !paused;
        let (summary, can_cancel) = match &phase {
            _ if !task.enabled => ("已停用".to_owned(), false),
            _ if paused => ("所有排程已暫停".to_owned(), false),
            Phase::Finished => ("已完成，沒有下一次".to_owned(), false),
            Phase::Scheduled { due } => (
                format!(
                    "{}{}（{}後）",
                    if snoozed { "已延後至 " } else { "下次 " },
                    text::moment(*due, now),
                    text::duration(text::seconds_until(*due, now))
                ),
                true,
            ),
            Phase::Waiting { .. } => ("時間已到，等待電腦閒置".to_owned(), true),
            Phase::FinalWarning { due, .. } => (
                format!("即將執行（{} 秒）", text::seconds_until(*due, now)),
                true,
            ),
        };
        let action = text::action(task.action);
        let deleting = self.confirm_delete == Some(id);

        card(cx)
            .when(!live, |this| this.opacity(0.7))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().font_semibold().truncate().child(task.name.clone()))
                    .child(match task.action {
                        autoshutdown_core::PowerAction::ForceShutdown => {
                            Tag::danger().small().child(action)
                        }
                        _ => Tag::secondary().small().child(action),
                    })
                    .child(div().flex_1())
                    .child(
                        Switch::new(("enabled", key))
                            .accessibility_label("啟用")
                            .checked(task.enabled)
                            .on_click(move |on, _, cx| {
                                let on = *on;
                                update_config(cx, |config| {
                                    if let Some(t) = config.tasks.iter_mut().find(|t| t.id == id) {
                                        t.enabled = on;
                                    }
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .text_color(if live {
                        cx.theme().foreground
                    } else {
                        cx.theme().muted_foreground
                    })
                    .child(summary),
            )
            .child(
                h_flex()
                    .gap_x_4()
                    .gap_y_1()
                    .flex_wrap()
                    .children(
                        task.triggers
                            .iter()
                            .map(|t| fact("clock", text::trigger(t), cx)),
                    )
                    .children(
                        task.idle_rules
                            .iter()
                            .map(|r| fact("mouse", text::idle_rule(r), cx)),
                    )
                    .children(
                        task.reminders
                            .iter()
                            .map(|r| fact("bell", text::reminder(r), cx)),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new(("edit", key))
                            .outline()
                            .small()
                            .icon(icon("pencil"))
                            .label("編輯")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(task) = this.find(id, cx) {
                                    this.edit(&task, false, window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new(("copy", key))
                            .outline()
                            .small()
                            .icon(icon("copy"))
                            .label("複製")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(mut task) = this.find(id, cx) {
                                    task.id = this.model.read(cx).engine().config().next_task_id();
                                    task.name.push_str("（複製）");
                                    this.edit(&task, true, window, cx);
                                }
                            })),
                    )
                    .when(can_cancel, |this| {
                        this.child(
                            Button::new(("skip", key))
                                .outline()
                                .small()
                                .icon(icon("skip-forward"))
                                .label("略過這次")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.model.update(cx, |m, cx| m.cancel(id, cx));
                                })),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new(("delete", key))
                            .small()
                            .icon(icon("trash"))
                            .map(|b| {
                                if deleting {
                                    b.danger().label("確定刪除")
                                } else {
                                    b.ghost().label("刪除")
                                }
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.confirm_delete.take() == Some(id) {
                                    update_config(cx, |config| config.tasks.retain(|t| t.id != id));
                                } else {
                                    this.confirm_delete = Some(id);
                                }
                                cx.notify();
                            })),
                    ),
            )
    }

    fn find(&self, id: TaskId, cx: &App) -> Option<Task> {
        let tasks = &self.model.read(cx).engine().config().tasks;
        tasks.iter().find(|t| t.id == id).cloned()
    }

    fn render_history(&self, cx: &Context<Self>) -> Div {
        let history = &self.model.read(cx).history;
        let muted = cx.theme().muted_foreground;
        v_flex().gap_4().child(heading("紀錄")).child(
            card(cx)
                .gap_2()
                .text_sm()
                .when(history.is_empty(), |this| {
                    this.child(hint("目前沒有紀錄", cx))
                })
                .children(history.iter().map(|entry| {
                    h_flex()
                        .gap_4()
                        .items_start()
                        .child(
                            div()
                                .w(px(150.))
                                .flex_none()
                                .text_color(muted)
                                .child(entry.time.clone()),
                        )
                        .child(
                            div()
                                .w(px(160.))
                                .flex_none()
                                .truncate()
                                .child(entry.task.clone()),
                        )
                        .child(div().flex_1().min_w_0().child(entry.message.clone()))
                })),
        )
    }

    fn render_settings(&self, cx: &Context<Self>) -> Div {
        let model = self.model.read(cx);
        let settings = &model.engine().config().settings;
        let item = |title: &'static str, description: &'static str, control: AnyElement| {
            h_flex()
                .gap_4()
                .justify_between()
                .items_center()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(title)
                        .child(hint(description, cx)),
                )
                .child(control)
        };
        let service_text = match self.service {
            ServiceState::NotInstalled => "未安裝",
            ServiceState::Stopped => "已停止",
            ServiceState::Running => "執行中",
        };
        let installed = self.service != ServiceState::NotInstalled;
        v_flex()
            .gap_4()
            .child(heading("設定"))
            .child(
                card(cx)
                    .gap_5()
                    .child(item(
                        "暫停所有排程",
                        "暫停期間不會提醒，也不會執行任何動作",
                        Switch::new("paused")
                            .accessibility_label("暫停所有排程")
                            .checked(settings.paused)
                            .on_click(|on, _, cx| {
                                let on = *on;
                                update_config(cx, |c| c.settings.paused = on);
                            })
                            .into_any_element(),
                    ))
                    .child(item(
                        "測試模式",
                        "流程照常進行，但只寫入紀錄，不會真的關機",
                        Switch::new("dry-run")
                            .accessibility_label("測試模式")
                            .checked(model.dry_run())
                            .when(model.dry_run_forced(), |s| {
                                component::Disableable::disabled(s, true)
                            })
                            .on_click(|on, _, cx| {
                                let on = *on;
                                update_config(cx, |c| c.settings.dry_run = on);
                            })
                            .into_any_element(),
                    ))
                    .child(item(
                        "登入時自動啟動",
                        "登入 Windows 後在系統匣背景執行。關閉主視窗不會結束程式",
                        Switch::new("autostart")
                            .accessibility_label("登入時自動啟動")
                            .checked(self.autostart)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                if let Err(e) = platform::set_autostart(*on) {
                                    this.model.update(cx, |m, _| {
                                        m.report_error(format!("無法變更自動啟動：{e:#}"))
                                    });
                                }
                                this.refresh_system_state();
                                cx.notify();
                            }))
                            .into_any_element(),
                    )),
            )
            .child(
                card(cx).child(item(
                    "系統服務",
                    "讓排程在沒有人登入時（例如停在登入畫面）也能執行。安裝需要系統管理員權限",
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(if self.service == ServiceState::Running {
                            Tag::success().child(service_text)
                        } else {
                            Tag::secondary().child(service_text)
                        })
                        .child(
                            Button::new("service")
                                .outline()
                                .label(if installed { "移除" } else { "安裝" })
                                .loading(self.service_busy)
                                .disabled(self.service_busy)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let command = if installed { "uninstall" } else { "install" };
                                    this.change_service(command, cx);
                                })),
                        )
                        .into_any_element(),
                )),
            )
    }
}

impl Render for MainView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let error = model.error.clone();
        let dry_run = model.dry_run();
        let paused = model.engine().config().settings.paused;
        let content = match (&self.editor, self.page) {
            (Some((editor, _)), _) => editor.clone().into_any_element(),
            (None, page) => {
                let body = match page {
                    Page::Tasks => self.render_tasks(cx),
                    Page::History => self.render_history(cx),
                    Page::Settings => self.render_settings(cx),
                };
                body.size_full()
                    .p_6()
                    .overflow_y_scrollbar()
                    .into_any_element()
            }
        };
        let theme = cx.theme();
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .child(
                TitleBar::new().child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(icon("power").small())
                        .child(div().text_sm().child("自動關機助手"))
                        .when(dry_run, |this| {
                            this.child(Tag::warning().outline().small().child("測試模式"))
                        })
                        .when(paused, |this| {
                            this.child(Tag::secondary().small().child("已暫停"))
                        }),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(
                        v_flex()
                            .w(px(180.))
                            .flex_none()
                            .p_3()
                            .gap_1()
                            .bg(theme.sidebar)
                            .border_r_1()
                            .border_color(theme.border)
                            .child(self.nav(Page::Tasks, "calendar-clock", "排程", cx))
                            .child(self.nav(Page::History, "rotate-ccw-clock", "紀錄", cx))
                            .child(self.nav(Page::Settings, "settings", "設定", cx)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .when_some(error, |this, error| {
                                this.child(div().px_6().pt_4().child(
                                    Alert::error("app-error", error).on_close(cx.listener(
                                        |this, _, _, cx| {
                                            this.model.update(cx, |m, cx| {
                                                m.error = None;
                                                cx.notify();
                                            });
                                        },
                                    )),
                                ))
                            })
                            .child(div().flex_1().min_h_0().child(content)),
                    ),
            )
    }
}
