# Windows APIs, permissions and data

Everything MyClicker asks of Windows, and every file and registry value it reads or writes. If something here is out of date, that's a bug; please report it.

## Permissions

- **Runs as the signed-in user.** The manifest asks for `asInvoker` with `uiAccess="false"`. MyClicker never requests administrator rights, installs no service or driver, and changes no system settings.
- **No networking code.** The executable imports no networking library (no `ws2_32`, `winhttp`, `wininet` or similar), and packaging refuses one. You can confirm this with any PE viewer, for example `dumpbin /imports MyClicker.exe`. The Import and Export dialogs are the standard Windows file dialogs; while one is open, Windows loads your installed shell extensions (such as cloud-storage providers) into the process, and MyClicker doesn't control what they do.
- **No keyboard or mouse hooks.** Global shortcuts use `RegisterHotKey`, which delivers only the registered combinations. MyClicker never sees other keystrokes or mouse events. With *Hold to click* on, it also reads the state of the start/stop key itself, and only while that key is down.
- **No process access.** MyClicker doesn't open, read or write other processes, and doesn't inject code anywhere.

One consequence of running without elevation: Windows blocks input from a normal process into windows of a higher integrity level (User Interface Privilege Isolation). MyClicker can't click into an app running as administrator, Task Manager, UAC prompts or the lock screen. That's intended; asking for `uiAccess` or elevation to get around it would be a security risk.

How MyClicker notices: when the lock screen or a UAC prompt is showing, `SendInput` fails and MyClicker stops after three failed clicks in a row and shows "Stopped: clicks blocked". Input aimed at an elevated window is different: Windows discards it but `SendInput` still reports success, so MyClicker can't detect it and keeps counting clicks that the target never receives.

## Imported libraries

From the import table of the 0.1.0 release executable (MSVC x64):

`kernel32`, `ntdll`, `user32`, `advapi32`, `shell32`, `ole32`, `oleaut32`, `combase`, `d2d1`, `dwrite`, `dwmapi`, `winmm`, `wtsapi32`, `uiautomationcore`, `api-ms-win-shcore-scaling-l1-1-1`, `api-ms-win-core-synch-l1-2-0` and `bcryptprimitives` (random numbers for Rust's hash maps). No delay-loaded DLLs. The C runtime is linked statically, so there's no `vcruntime140.dll` or `ucrtbase.dll` dependency. Imports that aren't Windows "known DLLs" (`d2d1`, `dwrite`, `dwmapi`, `winmm`, `wtsapi32`, `uiautomationcore`, `bcryptprimitives`) are loaded from System32 only, because the executable's `DependentLoadFlags` is `LOAD_LIBRARY_SEARCH_SYSTEM32`.

## APIs by purpose

### Clicking

| API | Used for |
|---|---|
| `SendInput` | Mouse moves, presses and releases. Each click is one call. Every event is tagged `dwExtraInfo = 0x4D59434C` ("MYCL"). |
| `GetCursorPos` | Reading the pointer position for "Cursor position" mode and the point picker. |
| `GetAsyncKeyState` | Checking that Ctrl, Alt, Shift and Win are up before the first click. With *Hold to click*, checking every millisecond whether the start/stop key is still down, from the moment it's pressed until it's released. |
| `SetCursorPos` | Moving the pointer when you nudge a picked point with the arrow keys. |
| `CreateWaitableTimerExW`, `SetWaitableTimer`, `WaitForMultipleObjects`, `CreateEventW`, `SetEvent` | Interruptible high-resolution waits between clicks. |
| `timeBeginPeriod`, `timeEndPeriod` | Fallback if a high-resolution waitable timer can't be created (Windows 10 before version 1803, which the installer doesn't support); held only during a run. |
| `SetThreadPriority` | Raising the engine thread to `THREAD_PRIORITY_HIGHEST` while it runs. |

### Shortcuts

| API | Used for |
|---|---|
| `RegisterHotKey`, `UnregisterHotKey` | The start/stop shortcut (always) and the emergency stop (only during a run). |
| `GetKeyState` | Reading modifier state while you record a new shortcut in Settings. |

### Displays and DPI

| API | Used for |
|---|---|
| `SetProcessDpiAwarenessContext` | Per-monitor DPI awareness (v2), with the manifest as the primary declaration. |
| `EnumDisplayMonitors`, `GetMonitorInfoW`, `GetDpiForMonitor`, `GetSystemMetrics` | Display bounds and scaling, the virtual-desktop rectangle, and validating fixed points. |
| `GetDpiForWindow`, `GetSystemMetricsForDpi` | Sizing the window and icons for the monitor the window is on. |

### Window, drawing and accessibility

| API | Used for |
|---|---|
| `CreateWindowExW` and the usual window and message functions | The main window, the point picker and the hidden message windows. |
| `D2D1CreateFactory`, `DWriteCreateFactory` | Drawing the interface and its text. |
| `DwmSetWindowAttribute` | Dark title bar and rounded corners to match the theme. |
| `SystemParametersInfoW` | Reading high-contrast mode and whether Windows animation effects are on. |
| `GetCaretBlinkTime` | Matching the text caret's blink rate to Windows. |
| `SetLayeredWindowAttributes` | Making the point picker's full-screen overlay almost invisible. |
| UI Automation (through `accesskit_windows`) | Exposing every control to screen readers and other assistive technology. |
| `OpenClipboard`, `GetClipboardData`, `SetClipboardData`, `EmptyClipboard`, `GlobalAlloc` | Copy and paste in text fields, and "Copy diagnostics". Only when you ask. |

### Shell integration

| API | Used for |
|---|---|
| `Shell_NotifyIconW`, `TrackPopupMenuEx` | The notification-area icon, its tooltip and its menu. |
| `RegisterWindowMessageW("TaskbarCreated")` | Restoring the icon after Explorer restarts. |
| `WTSRegisterSessionNotification` | Stopping when the session is locked or disconnected. |
| `WM_POWERBROADCAST`, `WM_DISPLAYCHANGE`, `WM_QUERYENDSESSION` (messages) | Stopping on suspend, on display changes with a fixed point, and before shutdown or sign-out. |
| `CreateMutexW`, `FindWindowW`, `AllowSetForegroundWindow`, `PostMessageW` | Allowing one copy at a time, and bringing the running copy forward when you start another. |
| `SHGetKnownFolderPath(FOLDERID_RoamingAppData)` | Finding `%APPDATA%`. |
| `IFileOpenDialog`, `IFileSaveDialog` | The standard dialogs for importing and exporting profiles. |
| `ShellExecuteW("open")` | "Open folder" in Settings, which opens the settings folder in Explorer. |
| `GetModuleFileNameW` | Finding the executable's folder (portable mode) and building the Start with Windows command. |

## Files

| Path | Written | Contents |
|---|---|---|
| `%APPDATA%\MyClicker\settings.json` | When settings change (700 ms after the last edit) | Profiles, shortcuts, theme, window options and position. |
| `%APPDATA%\MyClicker\settings.json.tmp` | Briefly during each save | The new settings before they replace the old file. |
| `%APPDATA%\MyClicker\settings.invalid-<time>.json` | Only if the settings file can't be read | The unreadable file, set aside rather than deleted. |
| `%APPDATA%\MyClicker\settings.newer-<time>.json` | Only if a newer version wrote the settings | A copy kept before this version saves over it. |
| `%APPDATA%\MyClicker\crash.txt` | Only if MyClicker crashes | The panic message and source location. |
| Files you choose | When you export profiles | The exported profiles as JSON. |

In portable mode (an empty `myclicker.portable` file next to `MyClicker.exe`) the same files live next to the executable instead. With `--settings-dir` they live in the folder you give.

MyClicker writes nothing else: no logs, caches, temporary files elsewhere, or registry values (apart from the one below).

## Registry

| Key | Value | Access | When |
|---|---|---|---|
| `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | `MyClicker` | Read; written or deleted | Read to show the Start with Windows switch. Written as `"<path to MyClicker.exe>" --tray` when you turn it on, deleted when you turn it off. |
| `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize` | `AppsUseLightTheme` | Read | Following the Windows light or dark setting when the theme is System. |
| `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion` | `ProductName`, `DisplayVersion`, `CurrentBuild`, `UBR` | Read | The Windows version line in "Copy diagnostics". |

The uninstaller removes the `Run` value if it exists. Settings are left in place unless you choose to remove them.

## Dependencies

Crates compiled into `MyClicker.exe` (from `cargo tree`, Windows target):

| Crate | Version | Licence | Why |
|---|---|---|---|
| `windows`, `windows-core` and related `windows-*` crates | 0.62 | MIT or Apache-2.0 | Microsoft's Win32 and COM bindings. |
| `accesskit`, `accesskit_consumer`, `accesskit_windows` | 0.25, 0.39, 0.35 | MIT or Apache-2.0 | Accessibility tree and UI Automation provider. |
| `serde`, `serde_derive`, `serde_json` | 1.0 | MIT or Apache-2.0 | Reading and writing the settings file. |
| `hashbrown`, `foldhash` | 0.17, 0.2 | MIT or Apache-2.0, Zlib | Hash maps used by AccessKit. |
| `itoa`, `memchr`, `zmij` | | MIT or Apache-2.0, Unlicense or MIT, MIT | Number formatting and searching for `serde_json`. |
| `uuid`, `static_assertions` | | Apache-2.0 or MIT | Used by the `windows` crates. |
| `proc-macro2`, `quote`, `syn`, `unicode-ident` | | MIT or Apache-2.0 (Unicode-3.0 data) | Compile-time only (derive macros); no code from them ships. |

`deny.toml` enforces the licence allow-list and checks the RustSec advisory database. CI runs it on every pull request and weekly; see [SECURITY.md](../SECURITY.md).
