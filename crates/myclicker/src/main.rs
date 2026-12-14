//! MyClicker: a small, open-source auto clicker for Windows.

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod draw;
mod geom;
mod state;
mod textedit;
mod theme;
mod ui;
mod view;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod gfx;
#[cfg(windows)]
mod picker;
#[cfg(windows)]
mod platform;
#[cfg(windows)]
mod tray;

#[cfg(not(windows))]
fn main() {
    eprintln!("MyClicker runs on Windows 10 and 11 only.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    let started = std::time::Instant::now();
    std::process::exit(win::run(started));
}

#[cfg(windows)]
mod win {
    use crate::app::{self, App, EX_STYLE, Options, STYLE, Shared, WM_ACTIVATE_INSTANCE};
    use std::path::PathBuf;
    use std::time::Instant;
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::UpdateWindow;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::System::LibraryLoader::{
        GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, CS_DBLCLKS, CreateWindowExW, DispatchMessageW, FindWindowW, GWLP_USERDATA,
        GetMessageW, GetWindowThreadProcessId, HWND_TOPMOST, LoadIconW, MB_ICONERROR, MB_OK, MSG, MessageBoxW,
        PostMessageW, RegisterClassExW, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
        ShowWindow, TranslateMessage, WNDCLASSEXW,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    const CLASS: PCWSTR = w!("MyClicker.Main");

    fn parse_args() -> Result<Options, String> {
        // Software rendering by default: GPU drivers add 40+ MB to the process
        // for a window this small (measured; see docs/BENCHMARKS.md).
        let mut o = Options { software: true, ..Options::default() };
        let mut args = std::env::args_os().skip(1);
        while let Some(a) = args.next() {
            match a.to_string_lossy().as_ref() {
                "--tray" => o.tray = true,
                "--software" => o.software = true,
                "--hardware" => o.software = false,
                "--settings-dir" => {
                    o.settings_dir = Some(PathBuf::from(args.next().ok_or("--settings-dir needs a folder")?))
                }
                "--startup-probe" => {
                    o.startup_probe = Some(PathBuf::from(args.next().ok_or("--startup-probe needs a file")?))
                }
                other => return Err(format!("Unknown option: {other}")),
            }
        }
        match std::env::var("MYCLICKER_RENDERER").as_deref() {
            Ok("software") => o.software = true,
            Ok("hardware") => o.software = false,
            _ => {}
        }
        Ok(o)
    }

    fn error_box(text: &str) {
        // SAFETY: plain message box with owned strings.
        unsafe {
            MessageBoxW(None, &HSTRING::from(text), w!("MyClicker"), MB_OK | MB_ICONERROR);
        }
    }

    /// Writes a crash note next to the settings in use (including a
    /// `--settings-dir` folder) and keeps the default hook's output.
    fn install_panic_hook(settings_dir: Option<std::path::PathBuf>) {
        myclicker_engine::install_release_on_panic();
        let crash_dir = crate::platform::paths(settings_dir).map(|p| p.dir);
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if let Some(dir) = &crash_dir {
                let _ = std::fs::create_dir_all(dir);
                let text = format!("MyClicker {} crashed: {info}\n", env!("CARGO_PKG_VERSION"));
                let _ = std::fs::write(dir.join("crash.txt"), text);
            }
            previous(info);
        }));
    }

    /// Brings the already-running copy forward. Returns true if one was found.
    fn activate_existing() -> bool {
        // SAFETY: plain window lookup and message post.
        unsafe {
            let Ok(hwnd) = FindWindowW(CLASS, None) else { return false };
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != 0 {
                let _ = AllowSetForegroundWindow(pid);
            }
            PostMessageW(Some(hwnd), WM_ACTIVATE_INSTANCE, WPARAM(0), LPARAM(0)).is_ok()
        }
    }

    pub fn run(started: Instant) -> i32 {
        app::mark_start(started);
        // DLLs loaded from now on come only from System32, never from the
        // folder MyClicker runs from (for example a Downloads folder someone
        // else can drop files into). Static imports are covered by the
        // /DEPENDENTLOADFLAG linker option in MSVC builds (.cargo/config.toml).
        // SAFETY: plain call with a valid flag; failure leaves the default order.
        let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
        let opts = match parse_args() {
            Ok(o) => o,
            Err(e) => {
                error_box(&format!("{e}\n\nOptions: --tray, --settings-dir <folder>, --software, --hardware"));
                return 2;
            }
        };
        install_panic_hook(opts.settings_dir.clone());
        myclicker_engine::display::enable_per_monitor_dpi_awareness();

        // One copy per user session; a second launch shows the first.
        // SAFETY: named mutex owned by this process until exit.
        let mutex = unsafe { CreateMutexW(None, false, w!("Local\\MyClicker.Instance.v1")) };
        // SAFETY: reads the error of the call above.
        if mutex.is_ok() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS && opts.startup_probe.is_none() {
            activate_existing();
            return 0;
        }

        // SAFETY: COM for file dialogs and UI Automation on this thread.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
        app::mark("COM ready");

        let code = match create_and_run(opts, started) {
            Ok(code) => code,
            Err(e) => {
                error_box(&format!("MyClicker could not start: {e}"));
                1
            }
        };
        if com {
            // SAFETY: paired with CoInitializeEx.
            unsafe { CoUninitialize() };
        }
        if let Ok(m) = mutex {
            // SAFETY: our handle.
            let _ = unsafe { CloseHandle(m) };
        }
        code
    }

    fn create_and_run(opts: Options, started: Instant) -> windows::core::Result<i32> {
        // SAFETY: class registration and window creation with valid parameters;
        // the Shared box outlives the window because the message loop ends
        // only after WM_DESTROY and the user data is cleared before dropping it.
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let icon = LoadIconW(Some(hinst.into()), PCWSTR(1 as _)).ok();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(app::wndproc),
                hInstance: hinst.into(),
                hIcon: icon.unwrap_or_default(),
                hIconSm: icon.unwrap_or_default(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            if RegisterClassExW(&wc) == 0 {
                return Err(windows::core::Error::from_thread());
            }
            let hwnd: HWND = CreateWindowExW(
                EX_STYLE,
                CLASS,
                w!("MyClicker"),
                STYLE,
                0,
                0,
                400,
                600,
                None,
                None,
                Some(hinst.into()),
                None,
            )?;
            app::mark("window created");
            let mut app = match App::new(hwnd, opts) {
                Ok(a) => a,
                Err(e) => {
                    let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                    return Err(e);
                }
            };
            app.set_started(started);
            let (x, y, w, h) = app.initial_rect();
            let hidden = app.start_hidden();
            let topmost = app.always_on_top();
            let shared = Box::new(Shared::new(app));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*shared as *const Shared as isize);
            let after = if topmost { Some(HWND_TOPMOST) } else { None };
            let flags = if topmost { SWP_NOACTIVATE } else { SWP_NOZORDER | SWP_NOACTIVATE };
            let _ = SetWindowPos(hwnd, after, x, y, w, h, flags);
            app::mark("app ready");
            if !hidden {
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
                let _ = UpdateWindow(hwnd);
            }

            let mut msg = MSG::default();
            let mut code = 0;
            loop {
                let r = GetMessageW(&mut msg, None, 0, 0);
                if r.0 == 0 {
                    code = msg.wParam.0 as i32;
                    break;
                }
                if r.0 == -1 {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            // The window is gone; detach before dropping the app.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(shared);
            Ok(code)
        }
    }
}
