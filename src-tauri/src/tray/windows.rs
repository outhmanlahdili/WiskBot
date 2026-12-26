// The icon, balloon notifications and power broadcasts share the main window.
// All shell operations run on its owner thread. No Rust pointers cross the Win32 boundary.
use super::*;
use std::cell::OnceCell;
use tauri::menu::{Menu, MenuBuilder};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{Shell::*, WindowsAndMessaging::*},
};

const ICON_EVENT: u32 = WM_APP + 0x421;
struct Tray {
    window: tauri::WebviewWindow,
    menu: Menu<tauri::Wry>,
    hwnd: HWND,
    taskbar_created: u32,
    wake: Arc<Notify>,
}

thread_local! {
    static TRAY: OnceCell<Tray> = const { OnceCell::new() };
}

fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut buf = [0; N];
    for (dest, ch) in buf.iter_mut().take(N - 1).zip(text.encode_utf16()) {
        *dest = ch;
    }
    buf
}

impl Tray {
    fn data(&self, flags: u32) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: flags,
            ..Default::default()
        }
    }

    fn register(&self) {
        let mut icon = self.data(NIF_MESSAGE | NIF_ICON | NIF_TIP);
        icon.uCallbackMessage = ICON_EVENT;
        icon.szTip = wide("WiskBot");
        // WM_GETICON returns a borrowed handle owned by the main window.
        let ready = unsafe {
            icon.hIcon = SendMessageW(self.hwnd, WM_GETICON, ICON_SMALL as usize, 0) as HICON;
            if icon.hIcon.is_null() {
                icon.hIcon = SendMessageW(self.hwnd, WM_GETICON, ICON_BIG as usize, 0) as HICON;
            }
            !icon.hIcon.is_null()
                && (Shell_NotifyIconW(NIM_ADD, &icon) != 0
                    || Shell_NotifyIconW(NIM_MODIFY, &icon) != 0)
        };
        self.window
            .state::<Desktop>()
            .ready
            .store(ready, Ordering::Relaxed);
        if !ready {
            eprintln!("Unable to register WiskBot tray icon");
            let _ = self.window.show();
        }
    }
}

fn open(window: &tauri::WebviewWindow, approvals: bool) {
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
    if approvals {
        let _ = window.emit("review-approvals", ());
    }
}

pub fn install(app: &tauri::App, wake: Arc<Notify>) -> Result<(), Box<dyn std::error::Error>> {
    let window = app
        .get_webview_window("main")
        .ok_or("Missing main window")?;
    let hwnd = window.hwnd()?.0;
    let menu = MenuBuilder::new(app)
        .text("tray-open", "Open WiskBot")
        .text("tray-review", "Pending approvals")
        .separator()
        .text("tray-quit", "Quit WiskBot")
        .build()?;
    app.on_menu_event(|app, event| {
        let id = event.id().as_ref();
        if id == "tray-quit" {
            app.exit(0);
        } else if matches!(id, "tray-open" | "tray-review") {
            if let Some(window) = app.get_webview_window("main") {
                open(&window, id == "tray-review");
            }
        }
    });
    // Tauri setup runs on the window thread. Explorer broadcasts this after a restart.
    let taskbar_created = unsafe { RegisterWindowMessageW(windows_sys::w!("TaskbarCreated")) };
    TRAY.with(|slot| -> Result<(), Box<dyn std::error::Error>> {
        slot.set(Tray {
            window,
            hwnd,
            menu,
            wake,
            taskbar_created,
        })
        .map_err(|_| "Tray already initialized")?;
        if unsafe { SetWindowSubclass(hwnd, Some(subclass), 1, 0) } == 0 {
            return Err("Cannot listen for Windows tray and power messages".into());
        }
        if let Some(tray) = slot.get() {
            tray.register();
            if tray.window.state::<Desktop>().ready.load(Ordering::Relaxed)
                && std::env::args_os().any(|arg| arg == "--background")
            {
                tray.window.hide()?;
            }
        }
        Ok(())
    })
}

pub fn remove() {
    TRAY.with(|slot| {
        if let Some(tray) = slot.get() {
            if tray
                .window
                .state::<Desktop>()
                .ready
                .swap(false, Ordering::Relaxed)
            {
                unsafe {
                    Shell_NotifyIconW(NIM_DELETE, &tray.data(0));
                }
            }
        }
    });
}

pub fn notify(text: &str) {
    TRAY.with(|slot| {
        if let Some(tray) = slot.get() {
            let mut icon = tray.data(NIF_INFO);
            icon.szInfoTitle = wide("WiskBot");
            icon.szInfo = wide(text);
            icon.dwInfoFlags = NIIF_INFO;
            if unsafe { Shell_NotifyIconW(NIM_MODIFY, &icon) } == 0 {
                tray.register();
            }
        }
    });
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    TRAY.with(|slot| {
        let Some(tray) = slot.get() else { return };
        match msg {
            WM_POWERBROADCAST
                if matches!(
                    wp as u32,
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL
                ) =>
            {
                tray.wake.notify_one()
            }
            ICON_EVENT if wp == 1 => match lp as u32 {
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK => open(&tray.window, false),
                WM_RBUTTONUP => {
                    // A foreground owner is required for click-away dismissal.
                    unsafe { SetForegroundWindow(hwnd) };
                    let _ = tray.window.popup_menu(&tray.menu);
                }
                _ => {}
            },
            WM_NCDESTROY => unsafe {
                remove();
                RemoveWindowSubclass(hwnd, Some(subclass), id);
            },
            m if m != 0 && m == tray.taskbar_created => tray.register(),
            _ => {}
        }
    });
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

#[test]
#[ignore = "Requires an interactive Windows desktop with Explorer and WebView2"]
fn native_tray_smoke() {
    use std::time::Duration;
    // Exercise a blank window only, without starting the bot store or scheduler.
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    let restored = Arc::new(AtomicBool::new(false));
    let verified = restored.clone();
    let app = tauri::Builder::default()
        .any_thread()
        .on_window_event(super::on_window_event)
        .setup(move |app| {
            let window = tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::External("about:blank".parse()?),
            )
            .title("WiskBot tray test")
            .inner_size(320., 160.)
            .build()?;
            app.manage(Desktop::default());
            let wake = Arc::new(Notify::new());
            install(app, wake.clone())?;
            app.state::<Desktop>()
                .close_to_tray
                .store(true, Ordering::Relaxed);
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let check = async {
                    if !handle.state::<Desktop>().ready.load(Ordering::Relaxed) {
                        return Err("tray registration");
                    }
                    let hwnd = window.hwnd().map_err(|_| "window")?.0 as usize;
                    window.close().map_err(|_| "close")?;
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    if window.is_visible().unwrap_or(true) {
                        return Err("hide");
                    }
                    unsafe {
                        SendMessageW(
                            hwnd as HWND,
                            WM_POWERBROADCAST,
                            PBT_APMRESUMEAUTOMATIC as usize,
                            0,
                        );
                    }
                    tokio::time::timeout(Duration::from_secs(2), wake.notified())
                        .await
                        .map_err(|_| "resume")?;
                    unsafe {
                        SendMessageW(hwnd as HWND, ICON_EVENT, 1, WM_LBUTTONUP as isize);
                    }
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    if !window.is_visible().unwrap_or(false) {
                        return Err("restore");
                    }
                    Ok(())
                };
                match check.await {
                    Err(e) => {
                        eprintln!("Smoke test failed at {e}");
                        handle.exit(1);
                    }
                    Ok(()) => {
                        verified.store(true, Ordering::Relaxed);
                        handle.exit(0);
                    }
                }
            });
            Ok(())
        })
        .build(context)
        .unwrap();
    assert_eq!(
        app.run_return(|_, event| {
            if let tauri::RunEvent::Exit = event {
                remove();
            }
        }),
        0
    );
    assert!(restored.load(Ordering::Relaxed));
}
