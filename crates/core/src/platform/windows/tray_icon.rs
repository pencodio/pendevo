//! The tray icon (roadmap milestone 16): an icon in the notification area with a tooltip, a
//! right-click menu and Windows notifications, on a thread with its own hidden window.

use std::cell::OnceCell;
use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_ERROR, NIIF_INFO, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, EnumWindows, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowTextW,
    GetWindowThreadProcessId, HICON, HMENU, IDI_APPLICATION, IMAGE_ICON, IsIconic, IsWindowVisible,
    LR_DEFAULTCOLOR, LoadIconW, LoadImageW, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR,
    MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SM_CXSMICON, SW_HIDE, SW_RESTORE, SW_SHOW, SendMessageW, SetForegroundWindow,
    SetMenuDefaultItem, ShowWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_NULL, WNDCLASSW,
};

use super::{size_of_u32, to_wide_null};
use crate::sync::lock;
use crate::tray::MenuItem;

/// The message Windows sends for clicks on the icon.
const WM_TRAY_ICON: u32 = WM_APP + 1;
/// Posted by [`Tray`] when a new tooltip or notification waits.
const WM_TRAY_UPDATE: u32 = WM_APP + 2;
/// Sent with the keyboard (Enter on the focused icon); `NIN_SELECT | NINF_KEY`.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
/// PenDevo has one icon.
const ICON_ID: u32 = 1;
/// The resource id of the icon that `build.rs` puts into pendevo.exe.
const ICON_RESOURCE: usize = 1;

/// What happened on the icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    /// A left click, Enter on the icon, or a click on a notification.
    Open,
    /// A menu line was chosen, by its id.
    Chosen(u32),
}

/// The look of a notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    Info,
    Error,
}

/// Builds the menu each time it opens.
pub type TrayMenuSource = Box<dyn Fn() -> Vec<MenuItem> + Send>;
/// Handles what happened on the icon; runs on the tray's thread.
pub type TrayEventHandler = Box<dyn Fn(TrayEvent) + Send>;

/// What the app asked to show and the tray's thread has not shown yet.
#[derive(Debug, Default)]
struct Pending {
    tooltip: Option<String>,
    notifications: Vec<(String, String, NotificationKind)>,
}

/// The tray icon. Dropping it removes the icon.
#[derive(Debug)]
pub struct Tray {
    /// The tray's hidden window, as a number so the handle can cross threads.
    window: usize,
    pending: Arc<Mutex<Pending>>,
}

/// What the tray's window procedure uses; lives on the tray's thread only.
struct TrayThread {
    menu: TrayMenuSource,
    events: TrayEventHandler,
    pending: Arc<Mutex<Pending>>,
    icon: HICON,
    tooltip: std::cell::RefCell<String>,
    /// Explorer sends this after it restarts; the icon must then be added again.
    taskbar_created: u32,
}

thread_local! {
    static TRAY_THREAD: OnceCell<Rc<TrayThread>> = const { OnceCell::new() };
}

/// Turns a window number back into a handle.
///
/// * `window` - the number from `expose_provenance`.
///
/// Returns the handle.
fn handle(window: usize) -> HWND {
    std::ptr::with_exposed_provenance_mut(window)
}

impl Tray {
    /// Adds PenDevo's icon to the tray.
    ///
    /// * `tooltip` - the first tooltip.
    /// * `menu` - builds the right-click menu each time it opens.
    /// * `events` - told about clicks and chosen menu lines.
    ///
    /// Returns the tray, or the error when the window or the icon could not be made.
    pub fn start(
        tooltip: &str,
        menu: TrayMenuSource,
        events: TrayEventHandler,
    ) -> io::Result<Tray> {
        let pending = Arc::new(Mutex::new(Pending::default()));
        let thread_pending = Arc::clone(&pending);
        let tooltip = tooltip.to_owned();
        let (ready, created) = std::sync::mpsc::channel::<io::Result<usize>>();
        std::thread::Builder::new()
            .name("pendevo-tray".to_owned())
            .spawn(move || {
                let window = match create_window() {
                    Ok(window) => window,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let name = to_wide_null(OsStr::new("TaskbarCreated"));
                // SAFETY: `name` is a NUL-terminated string that lives for the call.
                let taskbar_created = unsafe { RegisterWindowMessageW(name.as_ptr()) };
                let state = Rc::new(TrayThread {
                    menu,
                    events,
                    pending: thread_pending,
                    icon: load_icon(),
                    tooltip: std::cell::RefCell::new(tooltip),
                    taskbar_created,
                });
                TRAY_THREAD.with(|slot| {
                    let _ = slot.set(Rc::clone(&state));
                });
                if let Err(error) = add_icon(window, &state) {
                    // SAFETY: the window belongs to this thread and is not used again.
                    unsafe { DestroyWindow(window) };
                    let _ = ready.send(Err(error));
                    return;
                }
                let _ = ready.send(Ok(window.expose_provenance()));
                run_message_loop();
            })?;
        let window = match created.recv() {
            Ok(result) => result?,
            Err(_) => return Err(io::Error::other("the tray thread ended early")),
        };
        Ok(Tray { window, pending })
    }

    /// Changes the tooltip.
    ///
    /// * `text` - the new tooltip, at most 127 characters.
    pub fn set_tooltip(&self, text: &str) {
        lock(&self.pending).tooltip = Some(text.to_owned());
        self.wake();
    }

    /// Shows a Windows notification from the icon. Clicking it reports [`TrayEvent::Open`].
    ///
    /// * `title` - the bold first line, at most 63 characters.
    /// * `text` - the message, at most 255 characters.
    /// * `kind` - the small icon next to it.
    pub fn notify(&self, title: &str, text: &str, kind: NotificationKind) {
        lock(&self.pending)
            .notifications
            .push((title.to_owned(), text.to_owned(), kind));
        self.wake();
    }

    /// Tells the tray's thread that something waits.
    fn wake(&self) {
        // SAFETY: plain call; a window that is already gone makes it fail harmlessly.
        unsafe { PostMessageW(handle(self.window), WM_TRAY_UPDATE, 0, 0) };
    }
}

impl Drop for Tray {
    /// Removes the icon and ends the tray's thread; waits until the icon is gone, so it does
    /// not linger in the tray after PenDevo exits.
    fn drop(&mut self) {
        // SAFETY: plain call; the window procedure handles WM_CLOSE on its own thread.
        unsafe { SendMessageW(handle(self.window), WM_CLOSE, 0, 0) };
    }
}

/// Registers the tray's window class (once per process) and creates its hidden window.
///
/// Returns the window, or the OS error.
fn create_window() -> io::Result<HWND> {
    let class = to_wide_null(OsStr::new("PenDevoTray"));
    // SAFETY: a null name returns this program's module handle.
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    // SAFETY: WNDCLASSW is plain data for which all-zero bytes are a valid value.
    let mut description: WNDCLASSW = unsafe { std::mem::zeroed() };
    description.lpfnWndProc = Some(tray_window);
    description.hInstance = instance;
    description.lpszClassName = class.as_ptr();
    // SAFETY: `description` is filled and `class` outlives the call. A second tray in the
    // same process (tests) finds the class registered already, which is fine.
    unsafe { RegisterClassW(&raw const description) };
    // SAFETY: the class is registered; no parent, menu or parameter.
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if window.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(window)
}

/// Runs the tray thread's messages until its window is destroyed.
fn run_message_loop() {
    // SAFETY: MSG is plain data for which all-zero bytes are a valid value.
    let mut message: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: `message` is writable; the loop ends when GetMessageW returns 0 or -1.
    while unsafe { GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) } > 0 {
        // SAFETY: `message` came from GetMessageW.
        unsafe { TranslateMessage(&raw const message) };
        // SAFETY: as above.
        unsafe { DispatchMessageW(&raw const message) };
    }
}

/// Loads PenDevo's icon at the small size the tray uses, or the standard program icon
/// when pendevo.exe has none (tests).
fn load_icon() -> HICON {
    // SAFETY: a null name returns this program's module handle.
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    // SAFETY: plain query.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
    // SAFETY: the name is an integer resource id, which LoadImageW accepts in place of a
    // string; a missing resource returns null.
    let icon = unsafe {
        LoadImageW(
            instance,
            std::ptr::without_provenance(ICON_RESOURCE),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    };
    if !icon.is_null() {
        return icon;
    }
    // SAFETY: a system icon, loaded with no module.
    unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) }
}

/// Returns an empty description of PenDevo's icon.
///
/// * `window` - the tray's window.
fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    // SAFETY: NOTIFYICONDATAW is plain data for which all-zero bytes are a valid value.
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = size_of_u32::<NOTIFYICONDATAW>();
    data.hWnd = window;
    data.uID = ICON_ID;
    data
}

/// Copies text into a fixed UTF-16 field, cut to fit and NUL-terminated.
///
/// * `field` - the field of NOTIFYICONDATAW.
/// * `text` - the text.
fn copy_text(field: &mut [u16], text: &str) {
    let room = field.len().saturating_sub(1);
    let wide: Vec<u16> = OsStr::new(text).encode_wide().take(room).collect();
    field[..wide.len()].copy_from_slice(&wide);
    field[wide.len()] = 0;
}

/// Adds the icon (again, after Explorer restarted) with the current tooltip.
///
/// * `window` - the tray's window.
/// * `state` - the icon and tooltip.
///
/// Returns an error when Windows refused the icon.
fn add_icon(window: HWND, state: &TrayThread) -> io::Result<()> {
    let mut data = icon_data(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = WM_TRAY_ICON;
    data.hIcon = state.icon;
    copy_text(&mut data.szTip, &state.tooltip.borrow());
    // SAFETY: `data` is a filled NOTIFYICONDATAW that lives for the call.
    if unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) } == 0 {
        return Err(io::Error::other("Windows did not add the tray icon"));
    }
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // SAFETY: as above; version 4 reports clicks as NIN_SELECT and WM_CONTEXTMENU.
    unsafe { Shell_NotifyIconW(NIM_SETVERSION, &raw const data) };
    Ok(())
}

/// Shows the tooltip and notifications that wait.
///
/// * `window` - the tray's window.
/// * `state` - where they wait.
fn apply_pending(window: HWND, state: &TrayThread) {
    let pending = std::mem::take(&mut *lock(&state.pending));
    if let Some(tooltip) = pending.tooltip {
        let mut data = icon_data(window);
        data.uFlags = NIF_TIP | NIF_SHOWTIP;
        copy_text(&mut data.szTip, &tooltip);
        *state.tooltip.borrow_mut() = tooltip;
        // SAFETY: `data` is a filled NOTIFYICONDATAW that lives for the call.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) };
    }
    for (title, text, kind) in pending.notifications {
        let mut data = icon_data(window);
        data.uFlags = NIF_INFO;
        copy_text(&mut data.szInfoTitle, &title);
        copy_text(&mut data.szInfo, &text);
        data.dwInfoFlags = match kind {
            NotificationKind::Info => NIIF_INFO,
            NotificationKind::Error => NIIF_ERROR,
        };
        // SAFETY: as above.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) };
    }
}

/// Builds a Windows menu from menu lines.
///
/// * `items` - the lines.
///
/// Returns the menu, or `None` when Windows could not create it.
fn build_menu(items: &[MenuItem]) -> Option<HMENU> {
    // SAFETY: plain call; null means failure.
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return None;
    }
    for item in items {
        match item {
            MenuItem::Action {
                id,
                text,
                checked,
                enabled,
                default,
            } => {
                let mut flags = MF_STRING;
                if *checked {
                    flags |= MF_CHECKED;
                }
                if !*enabled {
                    flags |= MF_GRAYED;
                }
                let wide = to_wide_null(OsStr::new(&text.replace('&', "&&")));
                let command = usize::try_from(*id).unwrap_or(0);
                // SAFETY: `menu` is ours and `wide` is NUL-terminated for the call.
                unsafe { AppendMenuW(menu, flags, command, wide.as_ptr()) };
                if *default {
                    // SAFETY: plain call on our menu; the item was just added.
                    unsafe { SetMenuDefaultItem(menu, *id, 0) };
                }
            }
            MenuItem::Separator => {
                // SAFETY: plain call on our menu; a separator has no text.
                unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null()) };
            }
            MenuItem::Submenu {
                text,
                checked,
                items,
            } => {
                let Some(submenu) = build_menu(items) else {
                    continue;
                };
                let mut flags = MF_STRING | MF_POPUP;
                if *checked {
                    flags |= MF_CHECKED;
                }
                let wide = to_wide_null(OsStr::new(&text.replace('&', "&&")));
                // SAFETY: as above; the menu takes the submenu over and destroys it with
                // itself.
                unsafe { AppendMenuW(menu, flags, submenu.addr(), wide.as_ptr()) };
            }
        }
    }
    Some(menu)
}

/// Opens the right-click menu at the mouse and reports the chosen line.
///
/// * `window` - the tray's window, which owns the menu.
/// * `state` - builds the menu and takes the choice.
fn show_menu(window: HWND, state: &TrayThread) {
    let items = (state.menu)();
    let Some(menu) = build_menu(&items) else {
        return;
    };
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: `point` is writable.
    unsafe { GetCursorPos(&raw mut point) };
    // SAFETY: without the foreground the menu would not close on a click elsewhere.
    unsafe { SetForegroundWindow(window) };
    // SAFETY: `menu` and `window` are ours; TPM_RETURNCMD returns the chosen id.
    let chosen = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            window,
            std::ptr::null(),
        )
    };
    // SAFETY: destroys the menu and its submenus once; not used again.
    unsafe { DestroyMenu(menu) };
    // SAFETY: plain call; Windows asks for it so the next menu opens properly.
    unsafe { PostMessageW(window, WM_NULL, 0, 0) };
    if let Ok(id) = u32::try_from(chosen)
        && id > 0
    {
        (state.events)(TrayEvent::Chosen(id));
    }
}

/// The tray window's procedure.
unsafe extern "system" fn tray_window(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state = TRAY_THREAD.with(|slot| slot.get().map(Rc::clone));
    if let Some(state) = state {
        if message == WM_TRAY_ICON {
            // Version 4 puts the event in the low word of lparam.
            let event = u32::try_from(lparam & 0xFFFF).unwrap_or(0);
            match event {
                WM_CONTEXTMENU => show_menu(window, &state),
                NIN_SELECT | NIN_KEYSELECT | NIN_BALLOONUSERCLICK => {
                    (state.events)(TrayEvent::Open);
                }
                _ => {}
            }
            return 0;
        }
        if message == WM_TRAY_UPDATE {
            apply_pending(window, &state);
            return 0;
        }
        if state.taskbar_created != 0 && message == state.taskbar_created {
            let _ = add_icon(window, &state);
            return 0;
        }
        if message == WM_CLOSE {
            let data = icon_data(window);
            // SAFETY: `data` names our icon; removing it once is all it needs.
            unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
            // SAFETY: the window belongs to this thread and is not used again.
            unsafe { DestroyWindow(window) };
            return 0;
        }
    }
    if message == WM_DESTROY {
        // SAFETY: plain call; ends this thread's message loop.
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    // SAFETY: the arguments are the ones Windows passed to this procedure.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// PenDevo's main window, as a number so it can cross threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppWindow(usize);

impl AppWindow {
    /// Hides the window and its taskbar button.
    pub fn hide(self) {
        // SAFETY: plain call; a window that is gone makes it fail harmlessly.
        unsafe { ShowWindow(handle(self.0), SW_HIDE) };
    }

    /// Shows the window, restores it when minimised and brings it to the front.
    pub fn show(self) {
        let window = handle(self.0);
        // SAFETY: plain calls on a window handle; a window that is gone makes them fail
        // harmlessly.
        unsafe { ShowWindow(window, SW_SHOW) };
        // SAFETY: as above.
        if unsafe { IsIconic(window) } != 0 {
            // SAFETY: as above.
            unsafe { ShowWindow(window, SW_RESTORE) };
        }
        // SAFETY: as above.
        unsafe { SetForegroundWindow(window) };
    }

    /// Returns whether the window is shown (it may be minimised).
    pub fn is_visible(self) -> bool {
        // SAFETY: plain query on a window handle.
        unsafe { IsWindowVisible(handle(self.0)) != 0 }
    }
}

/// What the search for PenDevo's window looks for.
struct AppWindowSearch {
    pid: u32,
    title: Vec<u16>,
    found: Option<AppWindow>,
}

/// Called by `EnumWindows` for each top-level window, hidden ones too; stops at the first
/// window of the process with the title.
unsafe extern "system" fn match_app_window(window: HWND, data: LPARAM) -> windows_sys::core::BOOL {
    // SAFETY: `data` is the address of the AppWindowSearch that `find_app_window` passed,
    // which outlives the EnumWindows call.
    let search = unsafe {
        &mut *std::ptr::with_exposed_provenance_mut::<AppWindowSearch>(data.cast_unsigned())
    };
    let mut pid = 0u32;
    // SAFETY: `window` comes from EnumWindows and `pid` is a writable u32.
    unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
    if pid != search.pid {
        return 1;
    }
    let mut title = [0u16; 64];
    // SAFETY: the buffer holds 64 UTF-16 units and Windows writes at most that many.
    let length = unsafe { GetWindowTextW(window, title.as_mut_ptr(), 64) };
    let length = usize::try_from(length).unwrap_or(0);
    if title[..length] == search.title[..] {
        search.found = Some(AppWindow(window.expose_provenance()));
        return 0;
    }
    1
}

/// Finds a process's top-level window by its title, also when it is hidden.
///
/// * `pid` - the process, PenDevo itself or a running PenDevo.
/// * `title` - the exact window title, "PenDevo".
///
/// Returns the window, or `None` when the process has no such window.
pub fn find_app_window(pid: u32, title: &str) -> Option<AppWindow> {
    let mut search = AppWindowSearch {
        pid,
        title: OsStr::new(title).encode_wide().collect(),
        found: None,
    };
    let data = (&raw mut search).expose_provenance().cast_signed();
    // SAFETY: the callback only reads and writes `search`, which lives until the call
    // returns.
    unsafe { EnumWindows(Some(match_app_window), data) };
    search.found
}
