use eframe::egui;
use std::{
    cell::{Cell, RefCell},
    ffi::{OsStr, OsString, c_void},
    io,
    os::windows::{
        ffi::OsStringExt,
        io::{FromRawHandle, OwnedHandle},
    },
    ptr::{null, null_mut},
    sync::{Arc, Mutex, OnceLock, mpsc},
    thread,
};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_FILES, HWND, INVALID_HANDLE_VALUE, POINT, RECT, SYSTEMTIME},
    Graphics::Gdi::{
        BLACK_BRUSH, ClientToScreen, CombineRgn, CreateRectRgn, DeleteObject, GetStockObject, HRGN,
        RGN_OR, SetWindowRgn, WHITE_BRUSH,
    },
    System::{
        Diagnostics::{
            Debug::MessageBeep,
            ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
        },
        SystemInformation::GetLocalTime,
        Threading::GetCurrentThreadId,
    },
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
            SetThreadDpiAwarenessContext,
        },
        WindowsAndMessaging::{
            CreateIconFromResourceEx, DestroyIcon, EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
            FLASHW_TRAY, FLASHWINFO, FindWindowW, FlashWindowEx, GCLP_HBRBACKGROUND, GWL_EXSTYLE,
            GetClientRect, GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics,
            GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HICON, HWND_TOPMOST,
            IDI_APPLICATION, IsIconic, IsWindowVisible, KillTimer, LWA_ALPHA, LoadIconW,
            MB_ICONERROR, MB_OK, MessageBoxW, OBJID_WINDOW, PM_NOREMOVE, PeekMessageW,
            PostThreadMessageW, SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetClassLongPtrW,
            SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
            WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_TIMER, WS_EX_APPWINDOW,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
        },
    },
};

const GAME_EXE: &str = "Hearthstone.exe";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GameClient {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
}

#[allow(dead_code)]
pub type ClientRect = GameClient;

impl GameClient {
    pub(crate) fn is_fullscreen(self) -> bool {
        unsafe {
            self.left <= 0
                && self.top <= 0
                && self.width >= GetSystemMetrics(0)
                && self.height >= GetSystemMetrics(1)
        }
    }
}

struct Hooks {
    state: Arc<Mutex<WindowState>>,
    context: egui::Context,
    game_window: Cell<HWND>,
    last_window: Cell<HWND>,
}

#[derive(Default)]
struct WindowState {
    client: Option<GameClient>,
    game_running: Option<bool>,
}

thread_local! {
    static HOOK_STATE: RefCell<Option<Hooks>> = const { RefCell::new(None) };
}

pub struct WindowObserver {
    state: Arc<Mutex<WindowState>>,
    worker: Option<(u32, thread::JoinHandle<()>)>,
}

impl WindowObserver {
    pub fn start(context: egui::Context) -> Self {
        let state = Arc::new(Mutex::new(WindowState::default()));
        let shared = Arc::clone(&state);
        let (ready, thread_id) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || unsafe {
            let original = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let mut message = std::mem::zeroed();
            // Create this thread's message queue before exposing its ID to Drop.
            PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
            HOOK_STATE.with(|cell| {
                *cell.borrow_mut() = Some(Hooks {
                    state: Arc::clone(&shared),
                    context: context.clone(),
                    game_window: Cell::new(null_mut()),
                    last_window: Cell::new(null_mut()),
                });
            });
            let hooks = [
                register(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0),
                register(
                    EVENT_SYSTEM_MINIMIZESTART,
                    EVENT_SYSTEM_MINIMIZEEND,
                    WINEVENT_SKIPOWNPROCESS,
                ),
                register(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    WINEVENT_SKIPOWNPROCESS,
                ),
            ];
            let timer = SetTimer(null_mut(), 0, 1000, None);
            let check_game = || {
                let running = process_running(OsStr::new(GAME_EXE)).ok();
                let mut state = shared.lock().unwrap();
                if running != state.game_running {
                    state.game_running = running;
                    drop(state);
                    context.request_repaint();
                }
            };
            check_game();
            notify();
            let _ = ready.send(GetCurrentThreadId());
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                if message.message == WM_TIMER && message.wParam == timer {
                    check_game();
                }
            }
            if timer != 0 {
                KillTimer(null_mut(), timer);
            }
            for hook in hooks.into_iter().filter(|hook| !hook.is_null()) {
                UnhookWinEvent(hook);
            }
            if !original.is_null() {
                SetThreadDpiAwarenessContext(original);
            }
        });
        let worker = thread_id.recv().ok().map(|id| (id, worker));
        Self { state, worker }
    }

    pub fn client(&self) -> Option<GameClient> {
        self.state.lock().unwrap().client
    }

    pub fn cursor(&self) -> Option<(i32, i32)> {
        self.client().and_then(cursor_in_client_px)
    }

    #[allow(dead_code)]
    pub fn cursor_pos(&self) -> Option<(f32, f32)> {
        self.client().and_then(cursor_in_client)
    }

    pub fn game_running(&self) -> Option<bool> {
        self.state.lock().unwrap().game_running
    }
}

impl Drop for WindowObserver {
    fn drop(&mut self) {
        if let Some((thread, worker)) = self.worker.take() {
            // This message targets Tavern Trace's own geometry thread.
            if unsafe { PostThreadMessageW(thread, WM_QUIT, 0, 0) } != 0 {
                let _ = worker.join();
            }
        }
    }
}

fn register(first: u32, last: u32, flags: u32) -> HWINEVENTHOOK {
    // Out-of-context delivery executes callbacks only in this recorder process.
    unsafe {
        SetWinEventHook(
            first,
            last,
            null_mut(),
            Some(on_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | flags,
        )
    }
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if event == EVENT_SYSTEM_FOREGROUND
        || (object == OBJID_WINDOW && child == 0 && window == unsafe { GetForegroundWindow() })
    {
        notify();
    }
}

fn notify() {
    HOOK_STATE.with(|cell| {
        let state = cell.borrow();
        let Some(state) = state.as_ref() else { return };
        let foreground = unsafe { GetForegroundWindow() };
        if foreground != state.last_window.replace(foreground) {
            state.game_window.set(if game_process(foreground) {
                foreground
            } else {
                null_mut()
            });
        }
        let game = state.game_window.get();
        let next = if game.is_null() {
            None
        } else {
            client_geometry(game)
        };
        let mut current = state.state.lock().unwrap();
        if next != current.client {
            current.client = next;
            state.context.request_repaint();
        }
    });
}

fn find_process(executable: &OsStr, expected_pid: Option<u32>) -> io::Result<bool> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let _snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = unsafe { Process32FirstW(snapshot, &mut entry) };
    while found != 0 {
        let name = entry.szExeFile.split(|&unit| unit == 0).next().unwrap();
        let pid_matches = expected_pid.is_none_or(|pid| entry.th32ProcessID == pid);
        if pid_matches && OsString::from_wide(name).eq_ignore_ascii_case(executable) {
            return Ok(true);
        }
        found = unsafe { Process32NextW(snapshot, &mut entry) };
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
        Ok(false)
    } else {
        Err(error)
    }
}

fn process_running(executable: &OsStr) -> io::Result<bool> {
    find_process(executable, None)
}

fn game_process(window: HWND) -> bool {
    if window.is_null() {
        return false;
    }
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(window, &mut process_id) };
    process_id != 0 && find_process(OsStr::new(GAME_EXE), Some(process_id)).unwrap_or(false)
}

fn client_geometry(window: HWND) -> Option<GameClient> {
    unsafe {
        let mut region: RECT = std::mem::zeroed();
        let mut origin = POINT { x: 0, y: 0 };
        if IsIconic(window) != 0
            || GetClientRect(window, &mut region) == 0
            || ClientToScreen(window, &mut origin) == 0
            || region.right <= 0
            || region.bottom <= 0
        {
            return None;
        }
        Some(GameClient {
            left: origin.x,
            top: origin.y,
            width: region.right,
            height: region.bottom,
            dpi: GetDpiForWindow(window).max(96),
        })
    }
}

pub fn position_hud(
    title: &str,
    client: GameClient,
    offset: [i32; 2],
    opacity: u8,
    size: [i32; 2],
) {
    let title = wide(title);
    unsafe {
        let window = FindWindowW(null(), title.as_ptr());
        if window.is_null() {
            return;
        }
        let mut owner = 0;
        GetWindowThreadProcessId(window, &mut owner);
        if owner != std::process::id() {
            return;
        }
        let current_style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        let desired = (current_style
            | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED) as isize)
            & !(WS_EX_APPWINDOW as isize);
        if current_style != desired {
            SetWindowLongPtrW(window, GWL_EXSTYLE, desired);
        }
        SetLayeredWindowAttributes(window, 0, opacity, LWA_ALPHA);
        let physical = |points: i32| points * client.dpi as i32 / 96;
        let width = physical(size[0]).min(client.width);
        let height = physical(size[1]).min(client.height);
        let left = client.left + physical(offset[0]).clamp(0, client.width - width);
        let top = client.top + physical(offset[1]).clamp(0, client.height - height);
        let mut actual: RECT = std::mem::zeroed();
        let _ = GetWindowRect(window, &mut actual);
        // Reassert TOPMOST every frame so focus changes cannot leave the HUD behind Hearthstone.
        SetWindowPos(
            window,
            HWND_TOPMOST,
            left,
            top,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

fn cursor_in_client_px(client: ClientRect) -> Option<(i32, i32)> {
    unsafe {
        let mut point = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut point) == 0 {
            return None;
        }
        let x = point.x - client.left;
        let y = point.y - client.top;
        (x >= 0 && y >= 0 && x < client.width && y < client.height).then_some((x, y))
    }
}

/// Reads the cursor without changing focus or overlay `WS_EX_TRANSPARENT` click-through state
/// and returns physical pixel `(x, y)` coordinates relative to the Hearthstone client's top-left
/// corner. Divide by `ctx.pixels_per_point()` (and add `game_rect.min`) to convert to `egui::Pos2`.
#[allow(dead_code)]
pub fn cursor_in_client(client: ClientRect) -> Option<(f32, f32)> {
    cursor_in_client_px(client).map(|(x, y)| (x as f32, y as f32))
}

pub fn leaderboard_hitbox(client: GameClient, slot: usize, total: usize) -> Option<RECT> {
    if slot >= total || total == 0 {
        return None;
    }
    let scale = client.height as f32 / 1080.0;
    let width = (86.0 * scale).round() as i32;
    let height = (62.0 * scale).round() as i32;
    let gap = (8.0 * scale).round() as i32;
    let top = client.top + (145.0 * scale).round() as i32 + slot as i32 * (height + gap);
    Some(RECT {
        left: client.left,
        top,
        right: client.left + width,
        bottom: top + height,
    })
}

/// Returns the leaderboard slot under a client-relative cursor position.
///
/// The game portrait strip is laid out from the top-left of the client and
/// scales with the client height. Keeping this calculation separate from the
/// Win32 `RECT` helper makes it usable by the passive hover path without
/// changing the overlay's click-through style.
pub fn leaderboard_slot_at(client: GameClient, cursor: (i32, i32), total: usize) -> Option<usize> {
    if total == 0
        || cursor.0 < 0
        || cursor.1 < 0
        || cursor.0 >= client.width
        || cursor.1 >= client.height
    {
        return None;
    }
    let screen_x = client.left + cursor.0;
    let screen_y = client.top + cursor.1;
    (0..total).find(|&slot| {
        let Some(hitbox) = leaderboard_hitbox(client, slot, total) else {
            return false;
        };
        screen_x >= hitbox.left
            && screen_x < hitbox.right
            && screen_y >= hitbox.top
            && screen_y < hitbox.bottom
    })
}

/// Returns the Win32 `HWND` (as `isize`, or `0` if missing/foreign) of a window owned by this
/// process whose title matches `title`.
#[allow(dead_code)]
pub fn find_own_window_by_title(title: &str) -> isize {
    let wide_title = wide(title);
    unsafe {
        let hwnd = FindWindowW(null(), wide_title.as_ptr());
        if hwnd.is_null() {
            return 0;
        }
        let mut owner = 0_u32;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner == std::process::id() {
            hwnd as isize
        } else {
            0
        }
    }
}

/// Synchronizes the DX12 `HWND` overlay window's visibility, click-through extended style,
/// alpha opacity, `SetWindowRgn` clip (eliminating the DX12 opaque black background outside
/// painted panels), and `HWND_TOPMOST` placement aligned to `client`.
#[allow(dead_code)]
pub fn sync_overlay_window(
    title: &str,
    client: Option<ClientRect>,
    visible: bool,
    passthrough: bool,
    opacity: u8,
    paint_rects_px: &[[i32; 4]],
    apply_region: bool,
) -> bool {
    let raw_hwnd = find_own_window_by_title(title);
    if raw_hwnd == 0 {
        return false;
    }
    let hwnd = raw_hwnd as HWND;
    let Some(c) = client.filter(|_| visible) else {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        return true;
    };

    unsafe {
        let current_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let base_flags = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED) as isize;
        let transparent_flag = WS_EX_TRANSPARENT as isize;
        let mut desired = (current_style | base_flags) & !(WS_EX_APPWINDOW as isize);
        if passthrough {
            desired |= transparent_flag;
        } else {
            desired &= !transparent_flag;
        }
        if current_style != desired {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired);
        }

        let _ = SetLayeredWindowAttributes(hwnd, 0, opacity.max(40), LWA_ALPHA);

        if apply_region {
            let combined: HRGN = if let Some(&[x0, y0, x1, y1]) = paint_rects_px.first() {
                let rgn = CreateRectRgn(x0, y0, x1, y1);
                if !rgn.is_null() {
                    for &[rx0, ry0, rx1, ry1] in &paint_rects_px[1..] {
                        let next = CreateRectRgn(rx0, ry0, rx1, ry1);
                        if !next.is_null() {
                            let _ = CombineRgn(rgn, rgn, next, RGN_OR);
                            let _ = DeleteObject(next.cast());
                        }
                    }
                }
                rgn
            } else {
                CreateRectRgn(0, 0, 0, 0)
            };
            if !combined.is_null() && SetWindowRgn(hwnd, combined, 1) == 0 {
                let _ = DeleteObject(combined.cast());
            }
        }

        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            c.left,
            c.top,
            c.width,
            c.height,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
        );
    }
    true
}

#[repr(C)]
struct DwmBlurBehind {
    dw_flags: u32,
    f_enable: i32,
    h_rgn_blur: HRGN,
    f_transition_on_maximized: i32,
}

unsafe fn reapply_dwm_transparent_backdrop(hwnd: HWND) {
    const DWM_BB_ENABLE: u32 = 0x0000_0001;
    const DWM_BB_BLURREGION: u32 = 0x0000_0002;
    let region = unsafe { CreateRectRgn(0, 0, -1, -1) };
    if region.is_null() {
        return;
    }
    let bb = DwmBlurBehind {
        dw_flags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
        f_enable: 1,
        h_rgn_blur: region,
        f_transition_on_maximized: 0,
    };
    let _ = unsafe { DwmEnableBlurBehindWindow(hwnd, &raw const bb) };
    let _ = unsafe { DeleteObject(region.cast()) };
}

/// Cloaks or uncloaks `hwnd` in DWM (`DWMWA_CLOAK`) so newly created/resized surfaces can finish
/// their first DX12 frame before becoming visible.
#[allow(dead_code)]
pub fn set_window_cloaked(hwnd: isize, cloaked: bool) {
    if hwnd == 0 {
        return;
    }
    const DWMWA_CLOAK: u32 = 13;
    let value: i32 = i32::from(cloaked);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd as HWND,
            DWMWA_CLOAK,
            (&raw const value).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Cloaks or uncloaks a window owned by this process matching `title`.
#[allow(dead_code)]
pub fn set_window_cloaked_by_title(title: &str, cloaked: bool) -> bool {
    let raw_hwnd = find_own_window_by_title(title);
    if raw_hwnd == 0 {
        return false;
    }
    set_window_cloaked(raw_hwnd, cloaked);
    true
}

/// Positions and styles an already-created transparent overlay `HWND` to match `client`
/// before `SW_SHOW`, avoiding a flash at the default creation size/origin.
#[allow(dead_code)]
pub fn prepare_transparent_overlay_bounds(
    title: &str,
    client: ClientRect,
    passthrough: bool,
) -> bool {
    let raw_hwnd = find_own_window_by_title(title);
    if raw_hwnd == 0 {
        return false;
    }
    let hwnd = raw_hwnd as HWND;
    set_window_cloaked(raw_hwnd, true);
    unsafe {
        let current_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let base_flags = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize;
        let passthrough_flags = (WS_EX_TRANSPARENT | WS_EX_LAYERED) as isize;
        let mut desired = (current_style | base_flags) & !(WS_EX_APPWINDOW as isize);
        if passthrough {
            desired |= passthrough_flags;
        } else {
            desired &= !passthrough_flags;
        }
        if current_style != desired {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired);
        }
        reapply_dwm_transparent_backdrop(hwnd);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            client.left,
            client.top,
            client.width,
            client.height,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
    true
}

/// Synchronizes a per-pixel DWM-transparent `HWND` overlay window's visibility,
/// click-through extended style (`WS_EX_TRANSPARENT | WS_EX_LAYERED` when `passthrough`),
/// and `HWND_TOPMOST` bounds aligned to `client` without touching `SetLayeredWindowAttributes`
/// or `SetWindowRgn`.
pub fn sync_transparent_overlay_window(
    title: &str,
    client: Option<ClientRect>,
    visible: bool,
    passthrough: bool,
) -> bool {
    let raw_hwnd = find_own_window_by_title(title);
    if raw_hwnd == 0 {
        return false;
    }
    let hwnd = raw_hwnd as HWND;
    let Some(c) = client.filter(|_| visible) else {
        set_window_cloaked(raw_hwnd, true);
        set_window_tray_hidden(raw_hwnd, true);
        return true;
    };

    unsafe {
        let was_visible = IsWindowVisible(hwnd) != 0;
        let mut actual: RECT = std::mem::zeroed();
        let same_bounds = was_visible
            && GetWindowRect(hwnd, &mut actual) != 0
            && actual.left == c.left
            && actual.top == c.top
            && actual.right == c.left + c.width
            && actual.bottom == c.top + c.height;
        if !was_visible {
            set_window_cloaked(raw_hwnd, true);
        }

        let current_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let base_flags = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize;
        let passthrough_flags = (WS_EX_TRANSPARENT | WS_EX_LAYERED) as isize;
        let mut desired = (current_style | base_flags) & !(WS_EX_APPWINDOW as isize);
        if passthrough {
            desired |= passthrough_flags;
        } else {
            desired &= !passthrough_flags;
        }
        let style_changed = current_style != desired;
        if style_changed {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired);
        }
        if style_changed || !was_visible {
            reapply_dwm_transparent_backdrop(hwnd);
        }

        let mut flags = if same_bounds {
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER
        } else {
            SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW
        };
        if style_changed {
            flags |= SWP_FRAMECHANGED;
        }
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, c.left, c.top, c.width, c.height, flags);
    }
    true
}

/// Reasserts `HWND_TOPMOST` on an already-visible overlay window without activating, moving, or
/// resizing it so click-through previews remain visually above interactive popovers.
pub fn raise_overlay_window_topmost(title: &str) {
    let raw_hwnd = find_own_window_by_title(title);
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = raw_hwnd as HWND;
    unsafe {
        if IsWindowVisible(hwnd) == 0 {
            return;
        }
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

/// Returns `true` when the named overlay window exists, is visible, and the current physical
/// screen cursor lies inside its bounding window rectangle.
pub fn cursor_inside_overlay_window(title: &str) -> bool {
    let raw_hwnd = find_own_window_by_title(title);
    if raw_hwnd == 0 {
        return false;
    }
    let hwnd = raw_hwnd as HWND;
    unsafe {
        if IsWindowVisible(hwnd) == 0 {
            return false;
        }
        let mut pt = POINT { x: 0, y: 0 };
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetCursorPos(&raw mut pt) == 0 || GetWindowRect(hwnd, &raw mut rect) == 0 {
            return false;
        }
        pt.x >= rect.left && pt.x < rect.right && pt.y >= rect.top && pt.y < rect.bottom
    }
}

/// Returns `true` when the named overlay window exists and is currently visible (`IsWindowVisible != 0`).
pub fn is_overlay_window_visible(title: &str) -> bool {
    let raw_hwnd = find_own_window_by_title(title);
    if raw_hwnd == 0 {
        return false;
    }
    unsafe { IsWindowVisible(raw_hwnd as HWND) != 0 }
}

/// Converts logical egui overlay rectangles into physical pixel `[x0, y0, x1, y1]` bounds
/// expanded by `1px` and clamped to `[0..max_w, 0..max_h]` for `SetWindowRgn`.
#[allow(dead_code)]
pub fn quantize_region_rects(
    regions: &[egui::Rect],
    pixels_per_point: f32,
    max_w: i32,
    max_h: i32,
) -> Vec<[i32; 4]> {
    if max_w <= 0 || max_h <= 0 {
        return Vec::new();
    }
    let ppp = pixels_per_point.max(0.5);
    regions
        .iter()
        .filter_map(|r| {
            if r.width() <= 0.0 || r.height() <= 0.0 {
                return None;
            }
            let x0 = ((r.left() * ppp).floor() as i32 - 1).clamp(0, max_w);
            let y0 = ((r.top() * ppp).floor() as i32 - 1).clamp(0, max_h);
            let x1 = ((r.right() * ppp).ceil() as i32 + 1).clamp(0, max_w);
            let y1 = ((r.bottom() * ppp).ceil() as i32 + 1).clamp(0, max_h);
            (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
        })
        .collect()
}

pub fn show_error_titled(title: &str, message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide(title).as_ptr(),
            MB_ICONERROR,
        );
    }
}

pub fn show_error(message: &str) {
    show_error_titled("Tavern Trace", message);
}

#[allow(dead_code)]
pub fn open_folder_in_explorer(path: &std::path::Path) {
    let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
}

#[allow(dead_code)]
pub fn is_window_occluded_by(window_hwnd: isize, cover_hwnd: isize) -> bool {
    if window_hwnd == 0 || cover_hwnd == 0 || window_hwnd == cover_hwnd {
        return false;
    }
    let mut win_rect: RECT = unsafe { std::mem::zeroed() };
    let mut cover_rect: RECT = unsafe { std::mem::zeroed() };
    unsafe {
        if GetWindowRect(window_hwnd as HWND, &raw mut win_rect) == 0
            || GetWindowRect(cover_hwnd as HWND, &raw mut cover_rect) == 0
        {
            return false;
        }
    }
    let has_area = win_rect.right > win_rect.left && win_rect.bottom > win_rect.top;
    has_area
        && cover_rect.left <= win_rect.left
        && cover_rect.top <= win_rect.top
        && cover_rect.right >= win_rect.right
        && cover_rect.bottom >= win_rect.bottom
}

pub fn local_clock_ms() -> u32 {
    let mut clock = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut clock) };
    ((u32::from(clock.wHour) * 60 + u32::from(clock.wMinute)) * 60 + u32::from(clock.wSecond))
        * 1000
        + u32::from(clock.wMilliseconds)
}

pub fn alert_dashboard(title: &str, sound: bool) {
    let title = wide(title);
    unsafe {
        let window = FindWindowW(null(), title.as_ptr());
        if window.is_null() {
            return;
        }
        let mut owner = 0;
        GetWindowThreadProcessId(window, &mut owner);
        if owner != std::process::id() {
            return;
        }
        FlashWindowEx(&FLASHWINFO {
            cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
            hwnd: window,
            dwFlags: FLASHW_TRAY,
            uCount: 3,
            dwTimeout: 0,
        });
        if sound {
            MessageBeep(MB_OK);
        }
    }
}

/// Enables or disables DWM dark title-bar framing (`DWMWA_USE_IMMERSIVE_DARK_MODE`) for `hwnd`.
#[allow(dead_code)]
pub fn apply_dwm_dark_mode(hwnd: isize, dark: bool) {
    if hwnd == 0 {
        return;
    }
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1: u32 = 19;
    let value: i32 = i32::from(dark);
    let hwnd = hwnd as HWND;
    unsafe {
        let brush = GetStockObject(if dark { BLACK_BRUSH } else { WHITE_BRUSH });
        if !brush.is_null() {
            let _ = SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush as isize);
        }
        let hr = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const value).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        if hr < 0 {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1,
                (&raw const value).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

#[allow(dead_code)]
pub fn post_window_close(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    const WM_CLOSE: u32 = 0x0010;
    unsafe {
        let _ = PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
    }
}

#[allow(dead_code)]
pub fn set_window_tray_hidden(hwnd: isize, hidden: bool) {
    if hwnd == 0 {
        return;
    }
    let h = hwnd as HWND;
    unsafe {
        if hidden {
            let _ = ShowWindow(h, SW_HIDE);
            let ex = (GetWindowLongPtrW(h, GWL_EXSTYLE) | WS_EX_TOOLWINDOW as isize)
                & !(WS_EX_APPWINDOW as isize);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
            let _ = SetWindowPos(
                h,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        } else {
            let ex = (GetWindowLongPtrW(h, GWL_EXSTYLE) | WS_EX_APPWINDOW as isize)
                & !(WS_EX_TOOLWINDOW as isize);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
            let _ = SetWindowPos(
                h,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

#[allow(dead_code)]
pub fn show_and_focus_window(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    set_window_tray_hidden(hwnd, false);
    let h = hwnd as HWND;
    unsafe {
        let cmd = if IsIconic(h) != 0 {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(h, cmd);
        let _ = SetForegroundWindow(h);
    }
}

#[allow(dead_code)]
pub fn is_window_visible(hwnd: isize) -> bool {
    hwnd != 0 && unsafe { IsWindowVisible(hwnd as HWND) != 0 }
}

/// Registers or removes the `"Cinder"` auto-start entry under
/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
#[allow(dead_code)]
pub fn set_launch_with_windows(enabled: bool) -> Result<(), String> {
    type Hkey = *mut c_void;
    const HKEY_CURRENT_USER: Hkey = -2147483647i32 as _;
    const KEY_SET_VALUE: u32 = 2;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_FILE_NOT_FOUND: u32 = 2;

    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let value_name = wide("Cinder");
    let mut key: Hkey = null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!("RegOpenKeyExW failed with error {status}"));
    }

    let result = if enabled {
        match std::env::current_exe() {
            Ok(exe) => {
                let quoted = wide(&format!("\"{}\"", exe.display()));
                let byte_len = u32::try_from(quoted.len() * std::mem::size_of::<u16>())
                    .map_err(|_| "Executable path too long for registry value".to_owned());
                match byte_len {
                    Ok(len) => {
                        let rc = unsafe {
                            RegSetValueExW(
                                key,
                                value_name.as_ptr(),
                                0,
                                REG_SZ,
                                quoted.as_ptr().cast(),
                                len,
                            )
                        };
                        if rc == ERROR_SUCCESS {
                            Ok(())
                        } else {
                            Err(format!("RegSetValueExW failed with error {rc}"))
                        }
                    }
                    Err(err) => Err(err),
                }
            }
            Err(err) => Err(format!("Could not locate current executable: {err}")),
        }
    } else {
        let rc = unsafe { RegDeleteValueW(key, value_name.as_ptr()) };
        if rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("RegDeleteValueW failed with error {rc}"))
        }
    };

    unsafe {
        let _ = RegCloseKey(key);
    }
    result
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TrayGuid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

fn fnv1a_64(seed: u64, bytes: &[u8]) -> u64 {
    let mut h = seed;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn tray_icon_guid(id: u32) -> TrayGuid {
    let exe_norm = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| "cinder".to_owned());
    let mut material = Vec::with_capacity(exe_norm.len() + 8);
    material.extend_from_slice(exe_norm.as_bytes());
    material.extend_from_slice(&id.to_le_bytes());

    let h1 = fnv1a_64(0xcbf2_9ce4_8422_2325, &material);
    material.push(0xA5);
    let h2 = fnv1a_64(0xaf63_bd4c_8601_b7df, &material);

    let data1 = (h1 >> 32) as u32;
    let data2 = ((h1 >> 16) & 0xFFFF) as u16;
    let data3 = (((h1 & 0xFFFF) as u16) & 0x0FFF) | 0x4000;
    let mut data4 = h2.to_le_bytes();
    data4[0] = (data4[0] & 0x3F) | 0x80;

    TrayGuid {
        data1,
        data2,
        data3,
        data4,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
union NotifyIconTimeout {
    u_timeout: u32,
    u_version: u32,
}

impl Default for NotifyIconTimeout {
    fn default() -> Self {
        Self { u_timeout: 0 }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NotifyIconDataW {
    cb_size: u32,
    hwnd: HWND,
    u_id: u32,
    u_flags: u32,
    u_callback_message: u32,
    h_icon: HICON,
    sz_tip: [u16; 128],
    dw_state: u32,
    dw_state_mask: u32,
    sz_info: [u16; 256],
    anonymous: NotifyIconTimeout,
    sz_info_title: [u16; 64],
    dw_info_flags: u32,
    guid_item: TrayGuid,
    h_balloon_icon: HICON,
}

impl Default for NotifyIconDataW {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

/// Manages a Windows system tray icon (`Shell_NotifyIconW`) for `cinder`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum TrayAction {
    Restore,
    ToggleOverlay,
    ToggleCompanion,
    Quit,
}

#[allow(dead_code)]
pub struct SingleInstanceGuard {
    handle: *mut c_void,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
            self.handle = null_mut();
        }
    }
}

/// Acquires a per-user named Win32 mutex; if another `cinder` instance already holds it,
/// focuses/restores that instance's window and returns `None`.
#[allow(dead_code)]
pub fn acquire_single_instance_or_focus(
    mutex_name: &str,
    window_title: &str,
) -> Option<SingleInstanceGuard> {
    const ERROR_ALREADY_EXISTS: u32 = 183;
    let wide_name = wide(mutex_name);
    let handle = unsafe { CreateMutexW(null(), 0, wide_name.as_ptr()) };
    if handle.is_null() {
        return Some(SingleInstanceGuard { handle });
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        const HWND_MESSAGE: HWND = -3isize as HWND;
        let tray_cls = wide("CinderTrayMsgWindow");
        let tray_title = wide("cinder-tray-msg");
        let title_w = wide(window_title);
        unsafe {
            let mut tray_hwnd = FindWindowExW(
                HWND_MESSAGE,
                null_mut(),
                tray_cls.as_ptr(),
                tray_title.as_ptr(),
            );
            if tray_hwnd.is_null() {
                tray_hwnd = FindWindowW(tray_cls.as_ptr(), tray_title.as_ptr());
            }
            if !tray_hwnd.is_null() {
                let _ = PostMessageW(tray_hwnd, WM_TRAY_RESTORE_REQ, 0, 0);
            }
            let hwnd = FindWindowW(null(), title_w.as_ptr());
            if !hwnd.is_null() {
                show_and_focus_window(hwnd as isize);
            }
            let _ = CloseHandle(handle);
        }
        return None;
    }
    Some(SingleInstanceGuard { handle })
}

/// Returns the local Windows UTC offset in seconds (including DST when active), cached once per process.
#[allow(dead_code)]
pub fn local_utc_offset_secs() -> i64 {
    static OFFSET_SECS: OnceLock<i64> = OnceLock::new();
    *OFFSET_SECS.get_or_init(|| {
        #[repr(C)]
        struct TimeZoneInformation {
            bias: i32,
            standard_name: [u16; 32],
            standard_date: SYSTEMTIME,
            standard_bias: i32,
            daylight_name: [u16; 32],
            daylight_date: SYSTEMTIME,
            daylight_bias: i32,
        }
        let mut tzi: TimeZoneInformation = unsafe { std::mem::zeroed() };
        let id = unsafe { GetTimeZoneInformation((&raw mut tzi).cast()) };
        let total_bias_mins = match id {
            2 => tzi.bias.saturating_add(tzi.daylight_bias),
            1 => tzi.bias.saturating_add(tzi.standard_bias),
            _ => tzi.bias,
        };
        -i64::from(total_bias_mins) * 60
    })
}

#[allow(dead_code)]
pub struct TrayHandle {
    hwnd: HWND,
    id: u32,
    uses_guid: bool,
    active: bool,
    owned_icon: HICON,
    msg_thread: Option<thread::JoinHandle<()>>,
}

struct TrayMsgCtx {
    tx: mpsc::Sender<TrayAction>,
    wake: Box<dyn Fn(TrayAction) + Send>,
}

const WM_TRAY_CALLBACK: u32 = 0x8001; // WM_APP + 1
const WM_TRAY_RESTORE_REQ: u32 = 0x8002; // WM_APP + 2
const NIF_GUID: u32 = 0x0000_0020;
const GWLP_USERDATA: i32 = -21;

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    const WM_NULL: u32 = 0x0000;
    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_NCDESTROY: u32 = 0x0082;
    const WM_CONTEXTMENU: u32 = 0x007B;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_HOTKEY: u32 = 0x0312;

    if msg == WM_TRAY_CALLBACK {
        let mouse_msg = (lparam as u32) & 0xFFFF;
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayMsgCtx;
        if !ptr.is_null() {
            let ctx = unsafe { &*ptr };
            match mouse_msg {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    let _ = ctx.tx.send(TrayAction::Restore);
                    (ctx.wake)(TrayAction::Restore);
                    return 0;
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    let mut pt = POINT { x: 0, y: 0 };
                    unsafe {
                        let _ = GetCursorPos(&raw mut pt);
                        let _ = SetForegroundWindow(hwnd);
                        let menu = CreatePopupMenu();
                        if !menu.is_null() {
                            const MF_STRING: u32 = 0x0000;
                            const MF_SEPARATOR: u32 = 0x0800;
                            const TPM_RETURNCMD: u32 = 0x0100;
                            const TPM_RIGHTBUTTON: u32 = 0x0002;
                            const CMD_OPEN: usize = 1001;
                            const CMD_TOGGLE_OVERLAY: usize = 1002;
                            const CMD_QUIT: usize = 1003;
                            let open_w = wide("Open cinder");
                            let ov_w = wide("Toggle Overlay");
                            let quit_w = wide("Quit cinder");
                            AppendMenuW(menu, MF_STRING, CMD_OPEN, open_w.as_ptr());
                            AppendMenuW(menu, MF_STRING, CMD_TOGGLE_OVERLAY, ov_w.as_ptr());
                            AppendMenuW(menu, MF_SEPARATOR, 0, null());
                            AppendMenuW(menu, MF_STRING, CMD_QUIT, quit_w.as_ptr());
                            let cmd = TrackPopupMenu(
                                menu,
                                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                                pt.x,
                                pt.y,
                                0,
                                hwnd,
                                null(),
                            );
                            let _ = PostMessageW(hwnd, WM_NULL, 0, 0);
                            let _ = DestroyMenu(menu);
                            let act = match cmd as usize {
                                CMD_OPEN => Some(TrayAction::Restore),
                                CMD_TOGGLE_OVERLAY => Some(TrayAction::ToggleOverlay),
                                CMD_QUIT => Some(TrayAction::Quit),
                                _ => None,
                            };
                            if let Some(action) = act {
                                let _ = ctx.tx.send(action);
                                (ctx.wake)(action);
                            }
                        }
                    }
                    return 0;
                }
                _ => {}
            }
        }
        return 0;
    } else if msg == WM_TRAY_RESTORE_REQ {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayMsgCtx;
        if !ptr.is_null() {
            let ctx = unsafe { &*ptr };
            let _ = ctx.tx.send(TrayAction::Restore);
            (ctx.wake)(TrayAction::Restore);
        }
        return 0;
    } else if msg == WM_HOTKEY && wparam == 1 {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayMsgCtx;
        if !ptr.is_null() {
            let ctx = unsafe { &*ptr };
            let _ = ctx.tx.send(TrayAction::ToggleCompanion);
            (ctx.wake)(TrayAction::ToggleCompanion);
        }
        return 0;
    } else if msg == WM_CLOSE {
        unsafe {
            let _ = UnregisterHotKey(hwnd, 1);
            let _ = DestroyWindow(hwnd);
        }
        return 0;
    } else if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return 0;
    } else if msg == WM_NCDESTROY {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayMsgCtx;
        if !ptr.is_null() {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[allow(dead_code)]
impl TrayHandle {
    pub fn create(hwnd: isize, id: u32, tooltip: &str) -> Result<Self, String> {
        Self::create_with_png_icon(hwnd, id, tooltip, &[])
    }

    pub fn create_with_png_icon(
        hwnd: isize,
        id: u32,
        tooltip: &str,
        png_bytes: &[u8],
    ) -> Result<Self, String> {
        Self::create_tray_icon(hwnd, id, 0, tooltip, png_bytes, None)
    }

    pub fn create_with_message(
        hwnd: isize,
        id: u32,
        callback_message: u32,
        tooltip: &str,
    ) -> Result<Self, String> {
        Self::create_tray_icon(hwnd, id, callback_message, tooltip, &[], None)
    }

    /// Creates an interactive system-tray icon backed by a dedicated message-only Win32 thread
    /// handling left-click restore, right-click menu (`Open` / `Toggle Overlay` / `Quit`),
    /// and global `F9` (`RegisterHotKey`) without polling.
    pub fn create_interactive(
        id: u32,
        tooltip: &str,
        png_bytes: &[u8],
        wake: impl Fn(TrayAction) + Send + 'static,
    ) -> Result<(Self, mpsc::Receiver<TrayAction>), String> {
        let (action_tx, action_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(isize, usize, bool), String>>(1);
        let tip = tooltip.to_owned();
        let icon_bytes = png_bytes.to_vec();

        let join = thread::spawn(move || {
            #[repr(C)]
            struct WndClassExW {
                cb_size: u32,
                style: u32,
                lpfn_wnd_proc: unsafe extern "system" fn(HWND, u32, usize, isize) -> isize,
                cb_cls_extra: i32,
                cb_wnd_extra: i32,
                h_instance: *mut c_void,
                h_icon: HICON,
                h_cursor: *mut c_void,
                hbr_background: *mut c_void,
                lpsz_menu_name: *const u16,
                lpsz_class_name: *const u16,
                h_icon_sm: HICON,
            }
            const VK_F9: u32 = 0x78;

            let cls_name = wide("CinderTrayMsgWindow");
            let h_inst = unsafe { GetModuleHandleW(null()) };
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: tray_wnd_proc,
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: h_inst,
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: cls_name.as_ptr(),
                h_icon_sm: null_mut(),
            };
            unsafe {
                let _ = RegisterClassExW((&raw const wc).cast());
            }
            let wnd_title = wide("cinder-tray-msg");
            let msg_hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    cls_name.as_ptr(),
                    wnd_title.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    h_inst,
                    null(),
                )
            };
            if msg_hwnd.is_null() {
                let _ = ready_tx.send(Err("CreateWindowExW(HWND_MESSAGE) failed".to_owned()));
                return;
            }
            let ctx_ptr = Box::into_raw(Box::new(TrayMsgCtx {
                tx: action_tx,
                wake: Box::new(wake),
            }));
            unsafe {
                SetWindowLongPtrW(msg_hwnd, GWLP_USERDATA, ctx_ptr as isize);
                let _ = RegisterHotKey(msg_hwnd, 1, 0, VK_F9);
            }

            let h_icon = create_tray_hicon(&icon_bytes);
            let Some(uses_guid) = add_tray_icon(msg_hwnd, id, WM_TRAY_CALLBACK, &tip, h_icon.0)
            else {
                unsafe {
                    let _ = UnregisterHotKey(msg_hwnd, 1);
                    if !h_icon.1.is_null() {
                        let _ = DestroyIcon(h_icon.1);
                    }
                    let _ = DestroyWindow(msg_hwnd);
                }
                let _ = ready_tx.send(Err("Shell_NotifyIconW(NIM_ADD) failed".to_owned()));
                return;
            };

            let _ = ready_tx.send(Ok((msg_hwnd as isize, h_icon.1 as usize, uses_guid)));

            let mut msg = unsafe { std::mem::zeroed() };
            loop {
                let rc = unsafe { GetMessageW(&raw mut msg, null_mut(), 0, 0) };
                if rc <= 0 {
                    break;
                }
                unsafe {
                    TranslateMessage(&raw const msg);
                    DispatchMessageW(&raw const msg);
                }
            }
        });

        match ready_rx.recv() {
            Ok(Ok((raw_hwnd, raw_owned_icon, uses_guid))) => Ok((
                Self {
                    hwnd: raw_hwnd as HWND,
                    id,
                    uses_guid,
                    active: true,
                    owned_icon: raw_owned_icon as HICON,
                    msg_thread: Some(join),
                },
                action_rx,
            )),
            Ok(Err(err)) => {
                let _ = join.join();
                Err(err)
            }
            Err(_) => {
                let _ = join.join();
                Err("Tray message thread exited prematurely".to_owned())
            }
        }
    }

    fn create_tray_icon(
        hwnd: isize,
        id: u32,
        callback_message: u32,
        tooltip: &str,
        png_bytes: &[u8],
        msg_thread: Option<thread::JoinHandle<()>>,
    ) -> Result<Self, String> {
        if hwnd == 0 {
            return Err("TrayHandle requires a non-null HWND".to_owned());
        }
        let hwnd_ptr = hwnd as HWND;
        let (h_icon, owned_icon) = create_tray_hicon(png_bytes);
        if let Some(uses_guid) = add_tray_icon(hwnd_ptr, id, callback_message, tooltip, h_icon) {
            Ok(Self {
                hwnd: hwnd_ptr,
                id,
                uses_guid,
                active: true,
                owned_icon,
                msg_thread,
            })
        } else {
            if !owned_icon.is_null() {
                unsafe {
                    let _ = DestroyIcon(owned_icon);
                }
            }
            Err("Shell_NotifyIconW(NIM_ADD) failed".to_owned())
        }
    }

    pub fn update_tooltip(&mut self, tooltip: &str) -> Result<(), String> {
        const NIM_MODIFY: u32 = 1;
        const NIF_TIP: u32 = 4;
        if !self.active {
            return Err("TrayHandle is inactive".to_owned());
        }
        let mut flags = NIF_TIP;
        let guid_item = if self.uses_guid {
            flags |= NIF_GUID;
            tray_icon_guid(self.id)
        } else {
            TrayGuid::default()
        };
        let mut data = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            hwnd: self.hwnd,
            u_id: self.id,
            u_flags: flags,
            guid_item,
            ..Default::default()
        };
        copy_wide_fixed(tooltip, &mut data.sz_tip);
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) } != 0 {
            Ok(())
        } else {
            Err("Shell_NotifyIconW(NIM_MODIFY) failed".to_owned())
        }
    }

    pub fn remove(&mut self) {
        const NIM_DELETE: u32 = 2;
        const WM_CLOSE: u32 = 0x0010;
        if self.active {
            let (u_flags, guid_item) = if self.uses_guid {
                (NIF_GUID, tray_icon_guid(self.id))
            } else {
                (0, TrayGuid::default())
            };
            let data = NotifyIconDataW {
                cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
                hwnd: self.hwnd,
                u_id: self.id,
                u_flags,
                guid_item,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &raw const data);
            }
            self.active = false;
        }
        if let Some(join) = self.msg_thread.take() {
            if !self.hwnd.is_null() {
                unsafe {
                    let _ = PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
                }
            }
            let _ = join.join();
        }
        if !self.owned_icon.is_null() {
            unsafe {
                let _ = DestroyIcon(self.owned_icon);
            }
            self.owned_icon = null_mut();
        }
    }
}

fn create_tray_hicon(png_bytes: &[u8]) -> (HICON, HICON) {
    let mut owned_icon: HICON = null_mut();
    let h_icon = if !png_bytes.is_empty() {
        let custom = unsafe {
            CreateIconFromResourceEx(
                png_bytes.as_ptr(),
                png_bytes.len() as u32,
                1,
                0x0003_0000,
                32,
                32,
                0,
            )
        };
        if !custom.is_null() {
            owned_icon = custom;
            custom
        } else {
            unsafe { LoadIconW(null_mut(), IDI_APPLICATION) }
        }
    } else {
        unsafe { LoadIconW(null_mut(), IDI_APPLICATION) }
    };
    (h_icon, owned_icon)
}

fn add_tray_icon(
    hwnd_ptr: HWND,
    id: u32,
    callback_message: u32,
    tooltip: &str,
    h_icon: HICON,
) -> Option<bool> {
    const NIM_ADD: u32 = 0;
    const NIM_DELETE: u32 = 2;
    const NIF_MESSAGE: u32 = 1;
    const NIF_ICON: u32 = 2;
    const NIF_TIP: u32 = 4;
    let mut base_flags = NIF_ICON | NIF_TIP;
    if callback_message != 0 {
        base_flags |= NIF_MESSAGE;
    }
    let guid_item = tray_icon_guid(id);

    // Purge any orphaned ghost tray icon registered with our deterministic GUID before re-adding.
    let stale_guid = NotifyIconDataW {
        cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
        hwnd: hwnd_ptr,
        u_id: id,
        u_flags: NIF_GUID,
        guid_item,
        ..Default::default()
    };
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &raw const stale_guid);
    }

    let mut data_guid = NotifyIconDataW {
        cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
        hwnd: hwnd_ptr,
        u_id: id,
        u_flags: base_flags | NIF_GUID,
        u_callback_message: callback_message,
        h_icon,
        guid_item,
        ..Default::default()
    };
    copy_wide_fixed(tooltip, &mut data_guid.sz_tip);
    if unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data_guid) != 0 } {
        return Some(true);
    }

    let mut data_legacy = NotifyIconDataW {
        cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
        hwnd: hwnd_ptr,
        u_id: id,
        u_flags: base_flags,
        u_callback_message: callback_message,
        h_icon,
        ..Default::default()
    };
    copy_wide_fixed(tooltip, &mut data_legacy.sz_tip);
    (unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data_legacy) != 0 }).then_some(false)
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        self.remove();
    }
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: HWND,
        dw_attribute: u32,
        pv_attribute: *const c_void,
        cb_attribute: u32,
    ) -> i32;
    fn DwmEnableBlurBehindWindow(hwnd: HWND, p_blur_behind: *const DwmBlurBehind) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegOpenKeyExW(
        hkey: *mut c_void,
        lp_sub_key: *const u16,
        ul_options: u32,
        sam_desired: u32,
        phk_result: *mut *mut c_void,
    ) -> u32;
    fn RegSetValueExW(
        hkey: *mut c_void,
        lp_value_name: *const u16,
        reserved: u32,
        dw_type: u32,
        lp_data: *const u8,
        cb_data: u32,
    ) -> u32;
    fn RegDeleteValueW(hkey: *mut c_void, lp_value_name: *const u16) -> u32;
    fn RegCloseKey(hkey: *mut c_void) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NotifyIconDataW) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(
        lp_mutex_attributes: *const c_void,
        b_initial_owner: i32,
        lp_name: *const u16,
    ) -> *mut c_void;
    fn CloseHandle(h_object: *mut c_void) -> i32;
    fn GetLastError() -> u32;
    fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
    fn GetTimeZoneInformation(lp_time_zone_information: *mut c_void) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowExW(
        hwnd_parent: HWND,
        hwnd_child_after: HWND,
        lpsz_class: *const u16,
        lpsz_window: *const u16,
    ) -> HWND;
    fn RegisterClassExW(lpwcx: *const c_void) -> u16;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        hwnd_parent: HWND,
        h_menu: *mut c_void,
        h_instance: *mut c_void,
        lp_param: *const c_void,
    ) -> HWND;
    fn DestroyWindow(hwnd: HWND) -> i32;
    fn DefWindowProcW(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn PostQuitMessage(n_exit_code: i32);
    fn PostMessageW(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn TranslateMessage(lp_msg: *const windows_sys::Win32::UI::WindowsAndMessaging::MSG) -> i32;
    fn DispatchMessageW(lp_msg: *const windows_sys::Win32::UI::WindowsAndMessaging::MSG) -> isize;
    fn SetForegroundWindow(hwnd: HWND) -> i32;
    fn CreatePopupMenu() -> *mut c_void;
    fn AppendMenuW(
        h_menu: *mut c_void,
        u_flags: u32,
        u_id_new_item: usize,
        lp_new_item: *const u16,
    ) -> i32;
    fn TrackPopupMenu(
        h_menu: *mut c_void,
        u_flags: u32,
        x: i32,
        y: i32,
        n_reserved: i32,
        hwnd: HWND,
        prc_rect: *const c_void,
    ) -> i32;
    fn DestroyMenu(h_menu: *mut c_void) -> i32;
    fn RegisterHotKey(hwnd: HWND, id: i32, fs_modifiers: u32, vk: u32) -> i32;
    fn UnregisterHotKey(hwnd: HWND, id: i32) -> i32;
}

fn copy_wide_fixed<const N: usize>(text: &str, dest: &mut [u16; N]) {
    dest.fill(0);
    for (slot, unit) in dest
        .iter_mut()
        .take(N.saturating_sub(1))
        .zip(text.encode_utf16())
    {
        *slot = unit;
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_executable_presence_without_a_game_window() {
        let current = std::env::current_exe().unwrap();
        let executable = current.file_name().unwrap().to_ascii_uppercase();
        assert!(process_running(&executable).unwrap());
        assert!(find_process(&executable, Some(std::process::id())).unwrap());
        assert!(!find_process(&executable, Some(0)).unwrap());
        assert!(!process_running(OsStr::new("TavernTrace-missing-process.exe")).unwrap());
    }

    #[test]
    fn leaderboard_hover_uses_scaled_client_coordinates_and_ignores_gaps() {
        let client = GameClient {
            left: 100,
            top: 50,
            width: 1920,
            height: 1080,
            dpi: 96,
        };
        assert_eq!(leaderboard_slot_at(client, (10, 150), 8), Some(0));
        assert_eq!(leaderboard_slot_at(client, (10, 214), 8), None);
        assert_eq!(leaderboard_slot_at(client, (10, 221), 8), Some(1));
        assert_eq!(leaderboard_slot_at(client, (90, 150), 8), None);
        assert_eq!(leaderboard_slot_at(client, (10, 900), 2), None);
    }

    #[test]
    fn quantizes_logical_rects_to_clamped_physical_pixels() {
        let regions = [
            egui::Rect::from_min_max(egui::Pos2::new(10.2, 0.0), egui::Pos2::new(100.4, 48.2)),
            egui::Rect::from_min_max(
                egui::Pos2::new(1200.0, 100.0),
                egui::Pos2::new(1400.0, 200.0),
            ),
            egui::Rect::from_min_max(
                egui::Pos2::new(2000.0, 100.0),
                egui::Pos2::new(2100.0, 200.0),
            ),
            egui::Rect::ZERO,
        ];
        let out = quantize_region_rects(&regions, 1.5, 1920, 1080);
        assert_eq!(out, vec![[14, 0, 152, 74], [1799, 149, 1920, 301]]);
    }

    #[test]
    fn tray_icon_guid_is_deterministic_and_unique_per_id() {
        let a1 = tray_icon_guid(1);
        let a2 = tray_icon_guid(1);
        let b = tray_icon_guid(2);
        assert_eq!(a1, a2);
        assert_ne!(a1, b);
        assert_eq!(a1.data3 & 0xF000, 0x4000);
        assert_eq!(a1.data4[0] & 0xC0, 0x80);
    }

    #[test]
    fn tray_hide_removes_appwindow_and_sets_toolwindow_and_restore_reverts() {
        let cls = wide("STATIC");
        let title = wide("cinder-tray-test-wnd");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_APPWINDOW,
                cls.as_ptr(),
                title.as_ptr(),
                0,
                0,
                0,
                10,
                10,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        assert!(!hwnd.is_null());

        set_window_tray_hidden(hwnd as isize, true);
        let hidden_ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(hidden_ex & WS_EX_APPWINDOW, 0);
        assert_ne!(hidden_ex & WS_EX_TOOLWINDOW, 0);
        assert!(!is_window_visible(hwnd as isize));

        set_window_tray_hidden(hwnd as isize, false);
        let restored_ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(restored_ex & WS_EX_APPWINDOW, 0);
        assert_eq!(restored_ex & WS_EX_TOOLWINDOW, 0);

        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}
