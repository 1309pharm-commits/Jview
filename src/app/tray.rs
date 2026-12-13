//! The Windows notification-area ("tray") icon that keeps the app running after its last window
//! closes, so alerts still fire. Closing the last window hides it instead of quitting
//! (`App::close_last_window`); a click on the icon shows it again, and its menu quits. Elsewhere
//! there is no tray: macOS stays in the Dock, and a phone has no windows to close.
//!
//! The icon lives on a thread of its own with a hidden message-only window, as the Shell needs
//! a window to post the icon's clicks to. What the person picks reaches the app as a [`TrayEvent`]
//! read on its next frame.

use eframe::egui;

/// What the person asked of the tray icon. Only the Windows icon reports any.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) enum TrayEvent {
    /// Show the hidden window again.
    Open,
    /// End the app.
    Quit,
}

/// The tray icon, present while a window is hidden in it.
#[derive(Default)]
pub(super) struct Tray {
    /// The window that was hidden instead of closed.
    hidden: Option<egui::ViewportId>,
    /// Whether the "still running" note has been shown this session.
    told: bool,
    #[cfg(windows)]
    icon: Option<native::Icon>,
}

impl Tray {
    /// Whether this platform can keep running in the tray.
    pub(super) fn available() -> bool {
        crate::platform::has_tray()
    }

    /// Hides `viewport` and shows the icon in its place.
    pub(super) fn hide(&mut self, ctx: &egui::Context, viewport: egui::ViewportId) {
        ctx.send_viewport_cmd_to(viewport, egui::ViewportCommand::Visible(false));
        self.hidden = Some(viewport);
        #[cfg(windows)]
        {
            let icon = self
                .icon
                .get_or_insert_with(|| native::Icon::spawn(ctx.clone()));
            icon.show(!std::mem::replace(&mut self.told, true));
        }
        #[cfg(not(windows))]
        {
            self.told = true;
        }
    }

    /// Shows the hidden window again and takes the icon away.
    pub(super) fn restore(&mut self, ctx: &egui::Context) {
        if let Some(viewport) = self.hidden.take() {
            ctx.send_viewport_cmd_to(viewport, egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd_to(viewport, egui::ViewportCommand::Focus);
        }
        #[cfg(windows)]
        if let Some(icon) = &self.icon {
            icon.hide();
        }
    }

    /// What was picked on the icon since the last frame. While a window is hidden the app has
    /// no frames of its own to draw, so this also keeps them coming: alerts are checked on them.
    pub(super) fn take_events(&mut self, ctx: &egui::Context) -> Vec<TrayEvent> {
        if self.hidden.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        #[cfg(windows)]
        if let Some(icon) = &self.icon {
            return icon.take_events();
        }
        Vec::new()
    }

    /// Takes the icon off the taskbar as the app ends; Windows would leave a dead one behind.
    pub(super) fn remove(&mut self) {
        #[cfg(windows)]
        if let Some(icon) = self.icon.take() {
            icon.remove();
        }
    }
}

#[cfg(windows)]
mod native {
    use super::TrayEvent;
    use crate::i18n::tr;
    use eframe::egui;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
        DispatchMessageW, GetCursorPos, GetMessageW, HWND_MESSAGE, IDI_APPLICATION, LoadIconW,
        MF_SEPARATOR, MF_STRING, MSG, PostMessageW, RegisterClassW, SetForegroundWindow,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CONTEXTMENU,
        WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
    };

    /// The icon's clicks, as the Shell posts them to the hidden window.
    const WM_TRAY: u32 = WM_APP + 1;
    /// The app asks the icon thread to show the icon (`wparam` 1: with the note).
    const WM_SHOW: u32 = WM_APP + 2;
    /// The app asks the icon thread to take the icon away.
    const WM_HIDE: u32 = WM_APP + 3;
    const MENU_OPEN: usize = 1;
    const MENU_QUIT: usize = 2;
    const ICON_ID: u32 = 1;

    /// What the hidden window's procedure reports to the app.
    struct Channel {
        events: Mutex<Vec<TrayEvent>>,
        ctx: egui::Context,
    }

    static CHANNEL: OnceLock<Arc<Channel>> = OnceLock::new();

    pub(super) struct Icon {
        hwnd: Arc<AtomicIsize>,
        channel: Arc<Channel>,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Copies `text` into a fixed field of the icon's data, cut to fit and ended with a zero.
    fn fill(field: &mut [u16], text: &str) {
        let units: Vec<u16> = text.encode_utf16().take(field.len() - 1).collect();
        field[..units.len()].copy_from_slice(&units);
        field[units.len()] = 0;
    }

    impl Icon {
        pub(super) fn spawn(ctx: egui::Context) -> Self {
            let channel = CHANNEL
                .get_or_init(|| {
                    Arc::new(Channel {
                        events: Mutex::new(Vec::new()),
                        ctx,
                    })
                })
                .clone();
            let hwnd = Arc::new(AtomicIsize::new(0));
            let ready = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
            {
                let hwnd = hwnd.clone();
                let ready = ready.clone();
                let _ = std::thread::Builder::new()
                    .name("dejaview-tray".into())
                    .spawn(move || run(&hwnd, &ready));
            }
            // The window exists before anything is posted to it.
            let (made, signal) = &*ready;
            let made = made.lock().unwrap_or_else(|poison| poison.into_inner());
            let _ =
                signal.wait_timeout_while(made, std::time::Duration::from_secs(2), |made| !*made);
            Self { hwnd, channel }
        }

        fn post(&self, message: u32, wparam: WPARAM) {
            let hwnd = self.hwnd.load(Ordering::Acquire);
            if hwnd != 0 {
                // SAFETY: posting to a window this module created; a gone window only fails.
                unsafe { PostMessageW(hwnd as HWND, message, wparam, 0) };
            }
        }

        pub(super) fn show(&self, with_note: bool) {
            self.post(WM_SHOW, usize::from(with_note));
        }

        pub(super) fn hide(&self) {
            self.post(WM_HIDE, 0);
        }

        /// At once, from the app's thread: the app is ending and the icon thread with it.
        pub(super) fn remove(&self) {
            let hwnd = self.hwnd.load(Ordering::Acquire);
            if hwnd != 0 {
                remove_icon(hwnd as HWND);
            }
        }

        pub(super) fn take_events(&self) -> Vec<TrayEvent> {
            std::mem::take(
                &mut *self
                    .channel
                    .events
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner()),
            )
        }
    }

    fn report(event: TrayEvent) {
        if let Some(channel) = CHANNEL.get() {
            channel
                .events
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(event);
            channel.ctx.request_repaint();
        }
    }

    fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
        // SAFETY: an all-zero NOTIFYICONDATAW is a valid empty value; the size is set next.
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = ICON_ID;
        data
    }

    fn add_icon(hwnd: HWND, with_note: bool) {
        let mut data = icon_data(hwnd);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        // SAFETY: the executable's own icon (winresource embeds it as resource 1), else the
        // system's application icon.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            // MAKEINTRESOURCEW(1): a resource number passed in a pointer, as Win32 expects.
            let own = LoadIconW(module, std::ptr::without_provenance::<u16>(1));
            data.hIcon = if own.is_null() {
                LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
            } else {
                own
            };
        }
        fill(&mut data.szTip, "DejaView");
        // SAFETY: `data` is filled for this window; adding twice only fails.
        if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
        }
        if with_note {
            let mut note = icon_data(hwnd);
            note.uFlags = NIF_INFO;
            note.dwInfoFlags = NIIF_INFO;
            fill(&mut note.szInfoTitle, tr!("DejaView is still running"));
            fill(
                &mut note.szInfo,
                tr!("Alerts keep running. Click this icon to open the window again."),
            );
            // SAFETY: as above.
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &note) };
        }
    }

    fn remove_icon(hwnd: HWND) {
        let data = icon_data(hwnd);
        // SAFETY: deleting an icon that is not there only fails.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
    }

    fn show_menu(hwnd: HWND) {
        // SAFETY: a menu made, shown and destroyed here, on the thread that owns `hwnd`.
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let open = wide(tr!("Open DejaView"));
            let quit = wide(tr!("Quit DejaView"));
            AppendMenuW(menu, MF_STRING, MENU_OPEN, open.as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(menu, MF_STRING, MENU_QUIT, quit.as_ptr());
            let mut at = POINT { x: 0, y: 0 };
            GetCursorPos(&mut at);
            // Without this the menu stays open when the person clicks elsewhere.
            SetForegroundWindow(hwnd);
            let picked = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                at.x,
                at.y,
                0,
                hwnd,
                std::ptr::null(),
            ) as usize;
            PostMessageW(hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
            match picked {
                MENU_OPEN => report(TrayEvent::Open),
                MENU_QUIT => report(TrayEvent::Quit),
                _ => {}
            }
        }
    }

    unsafe extern "system" fn procedure(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_TRAY => {
                match (lparam & 0xFFFF) as u32 {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => report(TrayEvent::Open),
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                    _ => {}
                }
                0
            }
            WM_SHOW => {
                add_icon(hwnd, wparam == 1);
                0
            }
            WM_HIDE => {
                remove_icon(hwnd);
                0
            }
            // SAFETY: the default handling for every other message.
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    fn run(hwnd_out: &AtomicIsize, ready: &(Mutex<bool>, std::sync::Condvar)) {
        let class = wide("DejaViewTray");
        // SAFETY: registers a class and makes a message-only window with it, then pumps its
        // messages until the app ends.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let mut window_class: WNDCLASSW = std::mem::zeroed();
            window_class.lpfnWndProc = Some(procedure);
            window_class.hInstance = module;
            window_class.lpszClassName = class.as_ptr();
            RegisterClassW(&window_class);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                module,
                std::ptr::null(),
            );
            hwnd_out.store(hwnd as isize, Ordering::Release);
            {
                let (made, signal) = ready;
                *made.lock().unwrap_or_else(|poison| poison.into_inner()) = true;
                signal.notify_all();
            }
            if hwnd.is_null() {
                return;
            }
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hidden window is remembered until it is shown again, and keeps frames coming meanwhile.
    #[test]
    fn a_hidden_window_comes_back_once() {
        let ctx = egui::Context::default();
        let mut tray = Tray::default();
        let viewport = egui::ViewportId::from_hash_of("window");
        tray.hide(&ctx, viewport);
        assert_eq!(tray.hidden, Some(viewport));
        assert!(tray.take_events(&ctx).is_empty());
        tray.restore(&ctx);
        assert_eq!(tray.hidden, None);
        tray.restore(&ctx);
        tray.remove();
    }
}
