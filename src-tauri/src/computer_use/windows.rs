use super::{Action, Window};
use std::{ffi::c_void, mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::Gdi::*,
    Storage::Xps::PrintWindow,
    UI::WindowsAndMessaging::*,
};

fn read_window(hwnd: HWND) -> Option<Window> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0
            || pid == std::process::id()
            || IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
        {
            return None;
        }
        let mut title = [0u16; 512];
        let len = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
        (len > 0).then(|| Window {
            handle: hwnd as usize,
            pid,
            title: String::from_utf16_lossy(&title[..len as usize]),
        })
    }
}

pub fn windows() -> Vec<Window> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> i32 {
        let out = unsafe { &mut *(data as *mut Vec<Window>) };
        if let Some(window) = read_window(hwnd) {
            out.push(window);
        }
        (out.len() < 100) as i32
    }
    let mut out = Vec::new();
    unsafe { EnumWindows(Some(collect), &mut out as *mut _ as LPARAM) };
    out
}

pub fn refresh(window: &Window) -> Result<Window, String> {
    read_window(window.handle as HWND)
        .filter(|live| live.pid == window.pid)
        .ok_or_else(|| "The selected window closed or is unavailable.".into())
}

fn checked(window: &Window) -> Result<HWND, String> {
    let hwnd = window.handle as HWND;
    if read_window(hwnd).as_ref() != Some(window) {
        return Err("The selected window changed or closed. Select it again.".into());
    }
    Ok(hwnd)
}

pub fn capture(window: &Window) -> Result<(Vec<u8>, i32, i32), String> {
    static CAPTURING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let window = window.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("computer-window-capture".into())
        .spawn(move || {
            let result = match CAPTURING.try_lock() {
                Ok(_guard) => capture_window(&window),
                Err(_) => Err("A previous window capture is still busy.".into()),
            };
            let _ = tx.send(result);
        })
        .map_err(|_| "Could not start window capture.")?;
    rx.recv_timeout(std::time::Duration::from_secs(4))
        .map_err(|_| "The selected window did not finish rendering.")?
}

fn capture_window(window: &Window) -> Result<(Vec<u8>, i32, i32), String> {
    let hwnd = checked(window)?;
    let mut bounds: RECT = unsafe { std::mem::zeroed() };
    if unsafe { GetClientRect(hwnd, &mut bounds) } == 0 {
        return Err("Could not read the selected window size.".into());
    }
    let (width, height) = (bounds.right, bounds.bottom);
    if !(1..=3840).contains(&width) || !(1..=2160).contains(&height) {
        return Err("Resize the selected window to fit within 3840 × 2160.".into());
    }
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    unsafe {
        let source = GetDC(hwnd);
        if source.is_null() {
            return Err("Could not access the selected window.".into());
        }
        let dc = CreateCompatibleDC(source);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut pixels: *mut c_void = null_mut();
        let bitmap = CreateDIBSection(source, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
        let copied = if !dc.is_null() && !bitmap.is_null() && !pixels.is_null() {
            let old = SelectObject(dc, bitmap);
            // PW_CLIENTONLY | PW_RENDERFULLCONTENT, with a client-only fallback for older apps.
            let ok =
                !old.is_null() && (PrintWindow(hwnd, dc, 3) != 0 || PrintWindow(hwnd, dc, 1) != 0);
            if ok {
                GdiFlush();
                std::ptr::copy_nonoverlapping(pixels.cast::<u8>(), rgba.as_mut_ptr(), rgba.len());
            }
            if !old.is_null() {
                SelectObject(dc, old);
            }
            ok
        } else {
            false
        };
        DeleteDC(dc);
        DeleteObject(bitmap);
        ReleaseDC(hwnd, source);
        if !copied {
            return Err("The selected window could not be captured.".into());
        }
    }
    if rgba.chunks_exact(4).all(|p| p[..3] == [0; 3]) {
        return Err("The selected window returned a blank capture.".into());
    }
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
    }
    Ok((png, width, height))
}

pub fn execute(window: &Window, action: &Action, width: i32, height: i32) -> Result<(), String> {
    action.validate(width, height)?;
    let hwnd = checked(window)?;
    let same_process = |target: HWND| {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(target, &mut pid) };
        pid == window.pid && (target == hwnd || unsafe { IsChild(hwnd, target) != 0 })
    };
    let post = |target, msg, w, l| {
        if checked(window).is_ok()
            && same_process(target)
            && unsafe { PostMessageW(target, msg, w, l) } != 0
        {
            Ok(())
        } else {
            Err("Input could not be delivered to the selected window.".to_string())
        }
    };
    let point = |x: i32, y: i32| ((y as u16 as isize) << 16) | x as u16 as isize;
    let child_at = |x, y| {
        let mut target = hwnd;
        let mut local = POINT { x, y };
        for _ in 0..16 {
            let child = unsafe {
                ChildWindowFromPointEx(
                    target,
                    local,
                    CWP_SKIPINVISIBLE | CWP_SKIPDISABLED | CWP_SKIPTRANSPARENT,
                )
            };
            if child.is_null() || child == target || !same_process(child) {
                break;
            }
            unsafe { MapWindowPoints(target, child, &mut local, 1) };
            target = child;
        }
        (target, local)
    };
    match action {
        Action::Click { x, y } => {
            let (target, coord) = child_at(*x, *y);
            post(target, WM_LBUTTONDOWN, 1, point(coord.x, coord.y))?;
            post(target, WM_LBUTTONUP, 0, point(coord.x, coord.y))
        }
        Action::Scroll { x, y, ticks } => {
            let (target, _) = child_at(*x, *y);
            let mut screen = POINT { x: *x, y: *y };
            if unsafe { ClientToScreen(hwnd, &mut screen) } == 0 {
                return Err("Could not locate the scroll point.".into());
            }
            post(
                target,
                WM_MOUSEWHEEL,
                ((*ticks * 120) as u16 as usize) << 16,
                point(screen.x, screen.y),
            )
        }
        Action::Type { text } => {
            // Clicking Approve transfers focus to WiskBot. Restore only the reviewed window.
            if unsafe { GetForegroundWindow() } != hwnd {
                let mut foreground_pid = 0;
                unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut foreground_pid) };
                if foreground_pid != std::process::id()
                    || unsafe { SetForegroundWindow(hwnd) } == 0
                {
                    return Err("Activate the selected window, then review the action again.".into());
                }
                for _ in 0..20 {
                    if unsafe { GetForegroundWindow() } == hwnd {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
            let thread = unsafe { GetWindowThreadProcessId(hwnd, null_mut()) };
            let mut info: GUITHREADINFO = unsafe { std::mem::zeroed() };
            info.cbSize = size_of::<GUITHREADINFO>() as u32;
            if unsafe { GetGUIThreadInfo(thread, &mut info) } == 0 || !same_process(info.hwndFocus)
            {
                return Err("Focus the text field in the selected window and resume.".into());
            }
            for unit in text.encode_utf16() {
                let target = info.hwndFocus;
                if unsafe { GetForegroundWindow() } != hwnd
                    || unsafe { GetGUIThreadInfo(thread, &mut info) } == 0
                    || info.hwndFocus != target
                {
                    return Err("Focus changed. Check the text before resuming.".into());
                }
                post(target, WM_CHAR, unit as usize, 1)?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::windows::process::CommandExt, process, thread, time::Duration};

    struct Child(process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn fixture() -> (Child, Window) {
        let title = format!("WiskBot computer smoke {}", process::id());
        let script = format!(
            r#"
Add-Type -AssemblyName System.Windows.Forms
$form = New-Object Windows.Forms.Form
$form.Text = '{title}'
$form.ClientSize = New-Object Drawing.Size(300,180)
$button = New-Object Windows.Forms.Button
$button.FlatStyle = [Windows.Forms.FlatStyle]::System
$button.Text = 'Before'
$button.Size = New-Object Drawing.Size(300,180)
$button.Font = New-Object Drawing.Font('Arial',28)
$button.Add_Click({{ $button.Text = 'After'; $button.BackColor = [Drawing.Color]::LightBlue }})
$form.Controls.Add($button)
[void]$form.ShowDialog()
"#
        );
        let child = Child(
            process::Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
                .creation_flags(0x08000000)
                .stdin(process::Stdio::null())
                .spawn()
                .expect("start temporary Windows fixture"),
        );
        let window = (0..80)
            .find_map(|_| {
                thread::sleep(Duration::from_millis(100));
                windows()
                    .into_iter()
                    .find(|w| w.title == title && w.pid == child.0.id())
            })
            .expect("find fixture window");
        thread::sleep(Duration::from_millis(350));
        (child, window)
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn selected_window_capture_and_click_smoke() {
        let (_child, window) = fixture();
        let (before, width, height) = capture(&window).expect("capture selected window");
        execute(&window, &Action::Click { x: 40, y: 30 }, width, height)
            .expect("send targeted click");
        let changed = (0..20).any(|_| {
            thread::sleep(Duration::from_millis(100));
            capture(&window).is_ok_and(|(png, _, _)| png != before)
        });
        assert!(changed, "the fixture button did not change after click");
    }

    #[tokio::test]
    #[ignore = "requires an interactive Windows session and a downloaded Ollama vision model"]
    async fn local_vision_approval_round_trip() {
        use super::super::{advance, control, decide, Control};
        use std::sync::{Arc, Mutex};
        use wiskbot_core::{task_runs::Status, ApprovalDecision, BotStore, ExecutionTarget};

        let temp = tempfile::tempdir().unwrap();
        let data_dir = temp.path().to_owned();
        let store = BotStore::new(data_dir.clone());
        store.init_and_seed().unwrap();
        let store = Arc::new(Mutex::new(store));
        let state = crate::AppState {
            scheduler: wiskbot_core::scheduler::Scheduler::new(
                store.clone(),
                data_dir.clone(),
                ExecutionTarget::Local,
                |_| Ok(None),
                |_, _| {},
            ),
            started_at: chrono::Utc::now(),
            provider_store: Arc::new(wiskbot_core::ProviderStore::new(data_dir.clone())),
            mcp_store: Arc::new(wiskbot_core::McpStore::new(data_dir.clone())),
            mcp_manager: Arc::new(wiskbot_core::McpManager::new()),
            store,
            data_dir,
            active_streams: Default::default(),
            pending_approvals: Default::default(),
            session_allowed_reads: Default::default(),
            daemon_child: Default::default(),
            daemon_lifecycle_lock: Default::default(),
        };
        let (_child, window) = fixture();
        let bot = "wisk".to_owned();
        let model = Some("gemma3:4b".to_owned());
        let request = Control::Start {
            goal: "Click the Before button once at its center. When you see After, report done with the visible word.".into(),
            window: window.clone(),
        };
        let disabled = control(
            &state,
            bot.clone(),
            Control::Start {
                goal: "test".into(),
                window: window.clone(),
            },
        )
        .await;
        assert!(disabled.is_err());
        control(&state, bot.clone(), Control::Enable { enabled: true })
            .await
            .unwrap();
        let run = control(&state, bot.clone(), request)
            .await
            .unwrap()
            .run
            .unwrap();
        let before = capture(&window).unwrap().0;
        let review = advance(
            &state,
            bot.clone(),
            run.id.clone(),
            run.revision,
            model.clone(),
        )
        .await
        .unwrap();
        let pending = review.run.unwrap();
        assert_eq!(
            pending.status,
            Status::WaitingApproval,
            "{}",
            pending.message
        );
        assert!(before == capture(&window).unwrap().0);
        let proposal = pending.pending.unwrap();
        assert!(matches!(proposal.action, Action::Click { .. }));
        let reviewed = serde_json::to_value(proposal).unwrap();
        let approved = decide(
            &state,
            bot.clone(),
            run.id.clone(),
            pending.revision,
            reviewed.clone(),
            ApprovalDecision::ApproveOnce,
        )
        .await
        .unwrap()
        .run
        .unwrap();
        assert_eq!(approved.status, Status::Running, "{}", approved.message);
        assert!(decide(
            &state,
            bot.clone(),
            run.id.clone(),
            pending.revision,
            reviewed,
            ApprovalDecision::ApproveOnce
        )
        .await
        .is_err());
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(before != capture(&window).unwrap().0);
        let verified = advance(&state, bot, run.id, approved.revision, model)
            .await
            .unwrap()
            .run
            .unwrap();
        assert_eq!(verified.status, Status::Completed, "{:?}", verified);
        assert!(
            verified.message.to_lowercase().contains("after"),
            "{}",
            verified.message
        );
    }
}
