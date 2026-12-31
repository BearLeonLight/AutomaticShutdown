use std::sync::Arc;

use anyhow::Result;
use async_channel::Sender;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

pub enum Command {
    Show,
    TogglePause,
    Quit,
    QuitKeepService,
    QuitStopService,
}

fn build_menu(separate_quit_items: bool) -> Result<Menu> {
    let menu = Menu::new();
    menu.append(&MenuItem::with_id("show", "開啟主視窗", true, None))?;
    menu.append(&MenuItem::with_id(
        "pause",
        "暫停／恢復所有排程",
        true,
        None,
    ))?;
    menu.append(&PredefinedMenuItem::separator())?;
    if separate_quit_items {
        menu.append(&MenuItem::with_id(
            "quit-keep",
            "結束程式（退出）",
            true,
            None,
        ))?;
        menu.append(&MenuItem::with_id(
            "quit-stop",
            "結束程式（退出、關閉服務）",
            true,
            None,
        ))?;
    } else {
        menu.append(&MenuItem::with_id("quit", "結束程式", true, None))?;
    }
    Ok(menu)
}

pub fn set_menu(tray: &TrayIcon, separate_quit_items: bool) -> Result<()> {
    tray.set_menu(Some(Box::new(build_menu(separate_quit_items)?)));
    Ok(())
}

/// The icon disappears when the returned value is dropped.
pub fn create(commands: Sender<Command>, separate_quit_items: bool) -> Result<TrayIcon> {
    let menu = build_menu(separate_quit_items)?;

    MenuEvent::set_event_handler(Some(Arc::new({
        let commands = commands.clone();
        move |event: MenuEvent| {
            let command = match event.id.0.as_str() {
                "show" => Command::Show,
                "pause" => Command::TogglePause,
                "quit" => Command::Quit,
                "quit-keep" => Command::QuitKeepService,
                "quit-stop" => Command::QuitStopService,
                _ => return,
            };
            _ = commands.try_send(command);
        }
    })));
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            _ = commands.try_send(Command::Show);
        }
    }));

    let icon = Icon::from_rgba(include_bytes!("../assets/tray.rgba").to_vec(), 32, 32)?;
    Ok(TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("自動關機助手")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?)
}
