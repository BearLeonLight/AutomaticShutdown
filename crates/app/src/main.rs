#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod editor;
mod main_view;
mod model;
mod quit;
mod reminder;
mod text;
mod tray;
mod widgets;

use std::{path::PathBuf, time::Duration};

use autoshutdown_platform::{self as platform, InstanceGuard};
use gpui_kit::{component::Theme, *};

use crate::{
    model::{AppModel, ModelHandle},
    tray::Command,
};

const TICK: Duration = Duration::from_millis(500);

struct Args {
    minimized: bool,
    dry_run: bool,
    data_dir: Option<PathBuf>,
}

fn parse_args() -> anyhow::Result<Args> {
    let mut args = Args {
        minimized: false,
        dry_run: false,
        data_dir: None,
    };
    let mut iter = std::env::args_os().skip(1);
    while let Some(arg) = iter.next() {
        match arg.to_str() {
            Some("--minimized") => args.minimized = true,
            Some("--dry-run") => args.dry_run = true,
            Some("--data-dir") => args.data_dir = iter.next().map(PathBuf::from),
            _ => anyhow::bail!("unknown argument {arg:?}"),
        }
    }
    Ok(args)
}

fn main() -> anyhow::Result<()> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "service")
    {
        platform::attach_console();
        let args: Vec<String> = std::env::args().skip(2).collect();
        return autoshutdown_service::main(&args);
    }
    let args = parse_args()?;
    let Some(instance) = InstanceGuard::acquire()? else {
        return Ok(());
    };
    let data_dir = match args.data_dir {
        Some(dir) => dir,
        None => platform::data_dir()?,
    };
    let (commands, inbox) = async_channel::unbounded();
    instance.on_show_request({
        let commands = commands.clone();
        move || _ = commands.try_send(Command::Show)
    })?;

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            component::set_locale("zh-TW");
            Theme::update(cx, |theme| {
                theme.font_family = "Microsoft JhengHei UI".into()
            });

            let model = cx.new(|_| AppModel::load(data_dir, args.dry_run));
            cx.set_global(ModelHandle(model.clone()));
            let initial_separate = model
                .read(cx)
                .engine()
                .config()
                .settings
                .separate_quit_items;
            let tray = match tray::create(commands, initial_separate) {
                Ok(tray) => Some(tray),
                Err(e) => {
                    model.update(cx, |m, _| {
                        m.report_error(format!("無法建立系統匣圖示：{e:#}"))
                    });
                    None
                }
            };
            let has_tray = tray.is_some();
            model.update(cx, |m, _| m.has_tray = has_tray);
            let tray_sync = tray.map(|tray| {
                let mut last_separate = initial_separate;
                cx.observe(&model, move |model, cx| {
                    let separate = model
                        .read(cx)
                        .engine()
                        .config()
                        .settings
                        .separate_quit_items;
                    if separate != last_separate {
                        last_separate = separate;
                        if let Err(e) = tray::set_menu(&tray, separate) {
                            model.update(cx, |m, _| {
                                m.report_error(format!("無法更新系統匣選單：{e:#}"))
                            });
                        }
                    }
                })
            });
            // Without a tray icon there would be no way to reach the window.
            if !args.minimized || !has_tray {
                main_view::show(cx);
            }

            cx.spawn(async move |cx| {
                loop {
                    cx.update(|cx| {
                        model.update(cx, |m, cx| m.tick(cx));
                        reminder::open_missing(cx);
                        main_view::hide_if_minimized(cx);
                    });
                    cx.background_executor().timer(TICK).await;
                }
            })
            .detach();

            cx.spawn(async move |cx| {
                // Both live as long as the application (`tray_sync` owns the tray icon).
                let (_instance, _tray_sync) = (instance, tray_sync);
                while let Ok(command) = inbox.recv().await {
                    cx.update(|cx| match command {
                        Command::Show => main_view::show(cx),
                        Command::TogglePause => model::update_config(cx, |config| {
                            config.settings.paused = !config.settings.paused;
                        }),
                        Command::Quit => quit::on_tray_quit(cx),
                        Command::QuitKeepService => quit::quit_keep_service(cx),
                        Command::QuitStopService => quit::quit_and_stop_service(cx),
                    });
                }
            })
            .detach();
        });
    Ok(())
}
