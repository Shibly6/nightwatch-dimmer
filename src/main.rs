#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::io::Write;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const SYNCHRONIZE: u32 = 0x0010_0000;
const TIMER_TICK: usize = 1;
const TIMER_MONITOR_OFF: usize = 2;
const CLASS: &str = "NightWatch";
const BUTTONS: [&str; 6] = ["DIM -", "DIM +", "SCREEN", "TASKBAR", "MONITOR OFF", "EXIT"];

struct State {
    windows: Vec<HWND>, // one window per monitor
    selected: usize,    // 0 = all monitors, otherwise monitor number from the left
    taskbar: bool,      // true = leave the taskbar visible
    level: u32,         // text brightness in percent
    minute: u16,        // last painted minute
    controls_until: Option<Instant>,
    mouse: (i32, i32),
    process: HANDLE,    // watched process, null if none
    pid: u32,
    minimized: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        windows: Vec::new(), selected: 0, taskbar: false, level: 100, minute: 99,
        controls_until: None, mouse: (0, 0), process: null_mut(), pid: 0,
        minimized: false,
    });
}

// Never call a Win32 function that sends messages from inside this closure.
fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn now() -> SYSTEMTIME {
    unsafe {
        let mut t: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    }
}

// Appends a line to nightwatch.log next to the exe.
fn log(msg: &str) {
    let Ok(exe) = std::env::current_exe() else { return };
    let t = now();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(exe.with_file_name("nightwatch.log"))
    {
        let _ = writeln!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}  {}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, msg
        );
    }
}

fn alert(msg: &str) {
    unsafe {
        MessageBoxW(null_mut(), wide(msg).as_ptr(), wide(CLASS).as_ptr(), MB_ICONERROR);
    }
}

unsafe extern "system" fn collect_monitor(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let list = &mut *(data as *mut Vec<MONITORINFO>);
    let mut info: MONITORINFO = std::mem::zeroed();
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(m, &mut info) != 0 {
        list.push(info);
    }
    1
}

unsafe fn monitors() -> Vec<MONITORINFO> {
    let mut list: Vec<MONITORINFO> = Vec::new();
    EnumDisplayMonitors(null_mut(), null(), Some(collect_monitor), &mut list as *mut _ as LPARAM);
    list.sort_by_key(|i| (i.rcMonitor.left, i.rcMonitor.top));
    list
}

// Creates any missing windows, then places and shows them according to the settings.
unsafe fn layout() {
    let list = monitors();
    while state(|s| s.windows.len()) < list.len() {
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            wide(CLASS).as_ptr(),
            wide(CLASS).as_ptr(),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            0, 0, 0, 0,
            null_mut(), null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        state(|s| s.windows.push(hwnd));
    }

    let (windows, selected, taskbar) = state(|s| {
        if s.selected > list.len() {
            s.selected = 0;
        }
        (s.windows.clone(), s.selected, s.taskbar)
    });

    let mut front: HWND = null_mut();
    for (i, &hwnd) in windows.iter().enumerate() {
        // Hidden first: a taskbar button only updates when a window is shown again.
        ShowWindow(hwnd, SW_HIDE);
        if i >= list.len() || (selected != 0 && selected != i + 1) {
            continue;
        }
        // Only the first visible window gets a taskbar button.
        let style = if front.is_null() { WS_EX_APPWINDOW } else { WS_EX_TOOLWINDOW };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style as isize);
        // rcWork is the monitor area without the taskbar.
        let r = if taskbar { list[i].rcWork } else { list[i].rcMonitor };
        let order = if taskbar { HWND_NOTOPMOST } else { HWND_TOPMOST };
        SetWindowPos(hwnd, order, r.left, r.top, r.right - r.left, r.bottom - r.top,
                     SWP_SHOWWINDOW);
        InvalidateRect(hwnd, null(), 0);
        if front.is_null() {
            front = hwnd;
        }
    }
    if !front.is_null() {
        SetForegroundWindow(front);
    }
}

fn repaint_all() {
    for hwnd in state(|s| s.windows.clone()) {
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
}

unsafe fn button_rect(client: &RECT, i: i32) -> RECT {
    let n = BUTTONS.len() as i32;
    let width = (client.right / (n + 1)).min(client.bottom / 6);
    let height = client.bottom / 22;
    let gap = width / 10;
    let left = (client.right - (n * width + (n - 1) * gap)) / 2 + i * (width + gap);
    let top = client.bottom - height * 2;
    RECT { left, top, right: left + width, bottom: top + height }
}

unsafe fn text(dc: HDC, s: &str, height: i32, rc: &RECT, color: u32) {
    let font = CreateFontW(
        height, 0, 0, 0, 700, 0, 0, 0,
        DEFAULT_CHARSET as u32, 0, 0, ANTIALIASED_QUALITY as u32, 0,
        wide("Consolas").as_ptr(),
    );
    let old = SelectObject(dc, font);
    SetTextColor(dc, color);
    let mut area = *rc;
    DrawTextW(dc, wide(s).as_ptr(), -1, &mut area, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    SelectObject(dc, old);
    DeleteObject(font);
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    FillRect(dc, &rc, GetStockObject(BLACK_BRUSH));
    SetBkMode(dc, TRANSPARENT as i32);

    let (level, pid, controls, selected, taskbar) = state(|s| {
        (s.level, s.pid, s.controls_until.is_some(), s.selected, s.taskbar)
    });
    // Base colour #181C14, scaled by the brightness level. COLORREF is 0x00BBGGRR.
    let c = |v: u32| (v * level / 100).min(255);
    let color = c(24) | (c(28) << 8) | (c(20) << 16);

    let t = now();
    // Shift the text a little every minute to protect against burn-in.
    let dx = (t.wMinute as i32 % 7 - 3) * 12;
    let dy = (t.wMinute as i32 % 5 - 2) * 12;
    let h = rc.bottom;
    let row = |top: i32, height: i32| RECT {
        left: rc.left + dx,
        top: top + dy,
        right: rc.right + dx,
        bottom: top + dy + height,
    };

    let hour = match t.wHour % 12 { 0 => 12, n => n };
    let ampm = if t.wHour >= 12 { "PM" } else { "AM" };
    let days = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
    let months = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN",
                  "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

    text(dc, &format!("{}:{:02} {}", hour, t.wMinute, ampm), h / 9,
         &row(h * 3 / 8, h / 8), color);
    text(dc,
         &format!("{} {:02} {} {}", days[t.wDayOfWeek as usize], t.wDay,
                  months[t.wMonth as usize - 1], t.wYear),
         h / 40, &row(h / 2, h / 20), color);
    let status = if pid != 0 {
        format!("> watching PID {pid}. sleep when it exits.")
    } else {
        "> keeping the system awake.".to_string()
    };
    text(dc, &status, h / 50, &row(h * 23 / 40, h / 30), color);

    if controls {
        // Buttons are brighter than the clock so they can be found.
        let bright = 0x0070_7870;
        let brush = CreateSolidBrush(bright);
        for (i, name) in BUTTONS.iter().enumerate() {
            let b = button_rect(&rc, i as i32);
            FrameRect(dc, &b, brush);
            text(dc, name, h / 65, &b, bright);
        }
        DeleteObject(brush);
        let screen = if selected == 0 { "ALL".to_string() } else { selected.to_string() };
        let hint = format!(
            "screen: {screen}   taskbar: {}   keys: 0-9 screen, T taskbar, M off, ESC exit",
            if taskbar { "shown" } else { "covered" }
        );
        let above = button_rect(&rc, 0);
        let area = RECT {
            left: rc.left,
            top: above.top - h / 25,
            right: rc.right,
            bottom: above.top,
        };
        text(dc, &hint, h / 65, &area, bright);
    }
    EndPaint(hwnd, &ps);
}

fn change_level(up: bool) {
    state(|s| {
        s.level = if up { (s.level + 20).min(400) } else { s.level.saturating_sub(20).max(40) };
    });
    repaint_all();
}

unsafe fn select_screen(n: usize) {
    if n <= monitors().len() {
        state(|s| s.selected = n);
        layout();
    }
}

unsafe fn toggle_taskbar() {
    state(|s| s.taskbar = !s.taskbar);
    layout();
}

// Wait a moment so releasing the key or button does not wake the monitor again.
unsafe fn monitor_off(hwnd: HWND) {
    SetTimer(hwnd, TIMER_MONITOR_OFF, 1500, None);
}

unsafe fn click(hwnd: HWND, x: i32, y: i32) {
    if state(|s| s.controls_until.is_none()) {
        return;
    }
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    let point = POINT { x, y };
    let Some(i) = (0..BUTTONS.len())
        .find(|&i| PtInRect(&button_rect(&rc, i as i32), point) != 0)
    else {
        return;
    };
    match i {
        0 => change_level(false),
        1 => change_level(true),
        2 => {
            let next = (state(|s| s.selected) + 1) % (monitors().len() + 1);
            select_screen(next);
        }
        3 => toggle_taskbar(),
        4 => monitor_off(hwnd),
        _ => PostQuitMessage(0),
    }
}

unsafe fn tick() {
    let minute = now().wMinute;
    let (repaint, finished) = state(|s| {
        let mut repaint = s.minute != minute;
        s.minute = minute;
        if s.controls_until.is_some_and(|until| Instant::now() >= until) {
            s.controls_until = None;
            repaint = true;
        }
        let finished = !s.process.is_null()
            && WaitForSingleObject(s.process, 0) == WAIT_OBJECT_0;
        if finished {
            CloseHandle(s.process);
            s.process = null_mut();
            log(&format!("PID {} exited, going to sleep", s.pid));
        }
        (repaint, finished)
    });
    if repaint {
        repaint_all();
    }
    if finished {
        SetThreadExecutionState(ES_CONTINUOUS);
        if SetSuspendState(0, 0, 0) == 0 {
            log("sleep request failed");
        }
        PostQuitMessage(0);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint(hwnd),
        // Minimising from the taskbar hides the other monitors too.
        WM_SIZE if wp as u32 == SIZE_MINIMIZED => {
            state(|s| s.minimized = true);
            for other in state(|s| s.windows.clone()) {
                if other != hwnd {
                    ShowWindow(other, SW_HIDE);
                }
            }
        }
        WM_SIZE if wp as u32 == SIZE_RESTORED => {
            if state(|s| std::mem::replace(&mut s.minimized, false)) {
                layout();
            }
        }
        WM_SETCURSOR => {
            let visible = state(|s| s.controls_until.is_some());
            SetCursor(if visible { LoadCursorW(null_mut(), IDC_ARROW) } else { null_mut() });
            return 1;
        }
        WM_MOUSEMOVE => {
            let mut p = POINT { x: 0, y: 0 };
            GetCursorPos(&mut p);
            // Windows can send this message without the mouse moving.
            let appeared = state(|s| {
                if s.mouse == (p.x, p.y) {
                    return false;
                }
                s.mouse = (p.x, p.y);
                let appeared = s.controls_until.is_none();
                s.controls_until = Some(Instant::now() + Duration::from_secs(4));
                appeared
            });
            if appeared {
                SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
                repaint_all();
            }
        }
        WM_LBUTTONUP => {
            let x = (lp & 0xFFFF) as u16 as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as u16 as i16 as i32;
            click(hwnd, x, y);
        }
        WM_KEYDOWN => match wp as u16 {
            VK_ESCAPE => PostQuitMessage(0),
            VK_UP => change_level(true),
            VK_DOWN => change_level(false),
            key @ 0x30..=0x39 => select_screen((key - 0x30) as usize),
            0x54 => toggle_taskbar(), // T
            0x4D => monitor_off(hwnd), // M
            _ => {}
        },
        WM_TIMER if wp == TIMER_MONITOR_OFF => {
            KillTimer(hwnd, TIMER_MONITOR_OFF);
            PostMessageW(hwnd, WM_SYSCOMMAND, SC_MONITORPOWER as WPARAM, 2);
        }
        WM_TIMER => tick(),
        // A monitor was added, removed or changed resolution.
        WM_DISPLAYCHANGE => layout(),
        WM_CLOSE => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

const USAGE: &str = "Usage: nightwatch.exe [--monitor <number>] [--taskbar] [--pid <number>]";

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut pid, mut selected, mut taskbar) = (0u32, 0usize, false);
    while let Some(arg) = args.next() {
        let mut number = || args.next().and_then(|v| v.parse::<u32>().ok()).filter(|&n| n != 0);
        match arg.as_str() {
            "--taskbar" => taskbar = true,
            "--pid" => match number() {
                Some(n) => pid = n,
                None => return alert(USAGE),
            },
            "--monitor" => match number() {
                Some(n) => selected = n as usize,
                None => return alert(USAGE),
            },
            _ => return alert(USAGE),
        }
    }

    unsafe {
        if pid != 0 {
            let process = OpenProcess(SYNCHRONIZE, 0, pid);
            if process.is_null() {
                return alert("Cannot open that PID. Check that it is running.");
            }
            state(|s| {
                s.process = process;
                s.pid = pid;
            });
        }
        state(|s| {
            s.selected = selected;
            s.taskbar = taskbar;
        });

        // Needed so that monitors with different scaling are measured correctly.
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let class = wide(CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = GetModuleHandleW(null());
        wc.lpszClassName = class.as_ptr();
        // Icon number 1 is the one embedded by build.rs.
        wc.hIcon = LoadIconW(wc.hInstance, 1 as *const u16);
        RegisterClassW(&wc);

        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        state(|s| s.mouse = (p.x, p.y));

        layout();
        let Some(first) = state(|s| s.windows.first().copied()) else {
            return alert("Could not create the window.");
        };
        // Keep the system awake. The display is still allowed to turn off.
        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        SetTimer(first, TIMER_TICK, 1000, None);
        log("started");

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        SetThreadExecutionState(ES_CONTINUOUS);
        log("stopped");
    }
}