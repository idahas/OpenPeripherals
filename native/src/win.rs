//! The parts that belong to Windows: autostart, one running copy, the title bar.
use crate::apo;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::{self, Write},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, GENERIC_READ, GENERIC_WRITE, GetLastError, HWND, LPARAM,
        LRESULT, LocalFree, RECT, WAIT_OBJECT_0, WPARAM,
    },
    Graphics::Dwm::DwmSetWindowAttribute,
    UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput},
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SE_FILE_OBJECT, SetSecurityInfo},
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, UNPROTECTED_DACL_SECURITY_INFORMATION,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        GetFileInformationByHandle, GetFinalPathNameByHandleW, WRITE_DAC,
    },
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData},
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
        },
        Services::{
            CloseServiceHandle, ControlService, ENUM_SERVICE_STATUSW, EnumDependentServicesW, OpenSCManagerW,
            OpenServiceW, QueryServiceStatus, SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_ACTIVE, SERVICE_CONTROL_STOP,
            SERVICE_ENUMERATE_DEPENDENTS, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS,
            SERVICE_STOP, SERVICE_STOPPED, StartServiceW,
        },
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
        SystemInformation::{GetLocalTime, GetSystemDirectoryW},
        Threading::{
            CreateEventW, CreateMutexW, GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
            QueryFullProcessImageNameW, SetEvent,
            TerminateProcess, WaitForSingleObject,
        },
    },
    UI::{
        HiDpi::GetDpiForSystem,
        Shell::{
            FOLDERID_ProgramFiles, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
            ShellExecuteW,
        },
        WindowsAndMessaging::{
            AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, EnumWindows, GetForegroundWindow, GWL_EXSTYLE, GetWindowLongW,
            SetWindowLongW, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, RegisterClassW, SPI_GETWORKAREA,
            SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow, SystemParametersInfoW, WM_ENDSESSION,
            WNDCLASSW, HWND_TOPMOST, HWND_NOTOPMOST, SetWindowPos, SWP_NOMOVE, SWP_NOSIZE, SWP_NOACTIVATE,
        },
    },
};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
/// The name in the list of programs Windows starts, and those it had before.
const NAME: &str = "Perimate";
const OLD_NAMES: [&str; 2] = ["OpenPeripherals", "OpenHeadset"];
/// Never changes, so that a copy from before the new name and this one do not run together.
const LOCK: &str = "OpenPeripherals";

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// With its own settings folder the app is a separate copy: it has its own lock and leaves
/// autostart alone.
fn portable() -> bool {
    std::env::var_os("OPENPERIPHERALS_DIR").is_some()
}

/// Returns false if another copy is running; that copy is then asked to show its window.
/// Otherwise `show` is called whenever a later copy asks the same.
pub fn single_instance(show: impl Fn() + Send + 'static) -> bool {
    let suffix = if portable() { ".portable" } else { "" };
    unsafe {
        let event = CreateEventW(null(), 0, 0, wide(format!("Local\\{LOCK}.Show{suffix}")).as_ptr());
        // Never closed: Windows releases it when the process ends.
        let mutex = CreateMutexW(null(), 0, wide(format!("Local\\{LOCK}.Running{suffix}")).as_ptr());
        if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            const ANY_PROCESS: u32 = u32::MAX;
            AllowSetForegroundWindow(ANY_PROCESS);
            SetEvent(event);
            return false;
        }
        let event = event as usize;
        std::thread::spawn(move || {
            while WaitForSingleObject(event as _, INFINITE) == WAIT_OBJECT_0 {
                show();
            }
        });
    }
    true
}

/// Add or remove the app from the programs Windows starts at sign-in.
pub fn set_autostart(on: bool) -> io::Result<()> {
    if portable() {
        return Ok(());
    }
    let (key, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    if on {
        let command = format!("\"{}\" --background", std::env::current_exe()?.display());
        if !key.get_value::<String, _>(NAME).is_ok_and(|v| v == command) {
            key.set_value(NAME, &command)?;
        }
    } else if let Err(e) = key.delete_value(NAME)
        && e.kind() != io::ErrorKind::NotFound
    {
        return Err(e);
    }
    // Retire the previous startup entries only after the new preference succeeded.
    for old in OLD_NAMES {
        if let Err(e) = key.delete_value(old)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e);
        }
    }
    Ok(())
}

fn hwnd(w: &impl HasWindowHandle) -> Option<HWND> {
    match w.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
        _ => None,
    }
}

/// A colour as Windows wants it: 0x00BBGGRR.
fn colorref([r, g, b]: [u8; 3]) -> u32 {
    u32::from_le_bytes([r, g, b, 0])
}

/// Colour the title bar like the window. Windows 10 ignores the colours and only goes dark.
/// False if there is no window yet.
pub fn tint(w: &impl HasWindowHandle, dark: bool, back: [u8; 3], text: [u8; 3]) -> bool {
    let Some(h) = hwnd(w) else { return false };
    let (back, text) = (colorref(back), colorref(text));
    for (attribute, value) in [(20u32, dark as u32), (35, back), (36, text), (34, back)] {
        unsafe { DwmSetWindowAttribute(h, attribute, (&raw const value).cast(), 4) };
    }
    true
}

pub fn to_front(w: &impl HasWindowHandle) {
    let Some(h) = hwnd(w) else { return };
    unsafe {
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
    }
}

/// Keep the window above the others, or let it back into the usual order.
pub fn keep_on_top(w: &impl HasWindowHandle, on: bool) -> bool {
    let Some(h) = hwnd(w) else { return false };
    let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe { SetWindowPos(h, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) != 0 }
}

/// Size of the main screen without the taskbar, in pixels at 100% scaling. The window cannot be
/// asked for the scaling: before it is first shown it does not know.
pub fn work_area() -> Option<(f32, f32)> {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut r).cast(), 0) };
    let scale = (unsafe { GetDpiForSystem() } as f32 / 96.).max(1.);
    (ok != 0).then_some(((r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale))
}

/// Open a folder or web page with the user's normal program for it.
pub fn open(target: impl AsRef<OsStr>) {
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("open").as_ptr(),
            wide(target).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
}

/// Run a program as administrator and wait for it. Windows asks the user first. Returns the
/// program's exit code.
pub fn elevated(exe: &Path, arguments: &str) -> Result<u32, String> {
    let (verb, file, arguments) = (wide("runas"), wide(exe), wide(arguments));
    let folder = exe.parent().map(wide).unwrap_or_else(|| vec![0]);
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = arguments.as_ptr();
    info.lpDirectory = folder.as_ptr();
    info.nShow = SW_SHOWNORMAL;
    unsafe {
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            return Err(match GetLastError() {
                ERROR_CANCELLED => "Permission was not given, so nothing was installed or changed.".into(),
                code => format!("Windows could not start the setup (error {code})."),
            });
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        Ok(code)
    }
}

/// Windows' own folder for programs like icacls. Not read from the environment, which the user's
/// other programs can change.
pub fn system_dir() -> PathBuf {
    let mut buf = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), 260) } as usize;
    if (1..260).contains(&n) { OsString::from_wide(&buf[..n]).into() } else { "C:\\Windows\\System32".into() }
}

/// The folder for programs, where only administrators can write.
pub fn program_files() -> Option<PathBuf> {
    let mut p = std::ptr::null_mut();
    unsafe {
        if SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, std::ptr::null_mut(), &mut p) != 0 || p.is_null() {
            return None;
        }
        let n = (0..).take_while(|&i| *p.add(i) != 0).count();
        Some(OsString::from_wide(std::slice::from_raw_parts(p, n)).into())
    }
}

/// End a program that another one started, by its file name. Returns whether there was one.
pub fn end_child(parent: u32, name: &str) -> bool {
    let mut ended = false;
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        let mut p: PROCESSENTRY32W = std::mem::zeroed();
        p.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list, &mut p);
        while more != 0 {
            let n = p.szExeFile.iter().position(|&c| c == 0).unwrap_or(p.szExeFile.len());
            if p.th32ParentProcessID == parent && String::from_utf16_lossy(&p.szExeFile[..n]).eq_ignore_ascii_case(name) {
                let h = OpenProcess(PROCESS_TERMINATE, 0, p.th32ProcessID);
                if !h.is_null() {
                    ended |= TerminateProcess(h, 0) != 0;
                    CloseHandle(h);
                }
            }
            more = Process32NextW(list, &mut p);
        }
        CloseHandle(list);
    }
    ended
}

/// Every running program: its number and its file name in small letters.
pub fn programs() -> HashMap<u32, String> {
    let mut all = HashMap::new();
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        let mut p: PROCESSENTRY32W = std::mem::zeroed();
        p.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list, &mut p);
        while more != 0 {
            let n = p.szExeFile.iter().position(|&c| c == 0).unwrap_or(p.szExeFile.len());
            all.insert(p.th32ProcessID, String::from_utf16_lossy(&p.szExeFile[..n]).to_lowercase());
            more = Process32NextW(list, &mut p);
        }
        CloseHandle(list);
    }
    all
}

unsafe extern "system" fn note_window(h: HWND, to: LPARAM) -> i32 {
    unsafe {
        if IsWindowVisible(h) != 0 && GetWindowTextLengthW(h) > 0 {
            let mut id = 0;
            GetWindowThreadProcessId(h, &mut id);
            (*(to as *mut Vec<u32>)).push(id);
        }
    }
    1
}

/// Programs with a window, those in front first. Not this one and not Windows' own.
pub fn open_programs() -> Vec<String> {
    let mut ids: Vec<u32> = vec![];
    unsafe { EnumWindows(Some(note_window), &raw mut ids as LPARAM) };
    let names = programs();
    let mut found: Vec<String> = vec![];
    for name in ids.iter().filter(|id| **id != std::process::id()).filter_map(|id| names.get(id)) {
        let windows = ["explorer.exe", "applicationframehost.exe", "textinputhost.exe", "systemsettings.exe", "shellexperiencehost.exe"];
        if !windows.contains(&name.as_str()) && !found.contains(name) {
            found.push(name.clone());
        }
    }
    found
}

/// The program in front, with its folder. Asks Windows only for the name.
pub fn front_program() -> Option<String> {
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut id);
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if h.is_null() {
            return None;
        }
        let mut name = vec![0u16; 1024];
        let mut len = name.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, name.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&name[..len as usize]))
    }
}

/// Like `to_front`, also when the user pressed something Windows does not count, such as a mouse
/// button that this app reads itself.
pub fn insist(w: &impl HasWindowHandle) {
    to_front(w);
    if in_front() {
        return;
    }
    // A key that does not exist: whoever sent the last one may come to the front.
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0xe8, dwFlags: flags, ..Default::default() } },
    };
    let events = [key(0), key(KEYEVENTF_KEYUP)];
    unsafe { SendInput(2, events.as_ptr(), size_of::<INPUT>() as i32) };
    to_front(w);
}

/// The window that has the keyboard, to give it back later.
pub fn front_window() -> usize {
    unsafe { GetForegroundWindow() as usize }
}

/// Waits until the PC wakes up again.
pub fn sleep() -> bool {
    unsafe { windows_sys::Win32::System::Power::SetSuspendState(false, false, false) }
}

/// Whether Windows shows its apps in light colours.
pub fn light_apps() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .is_ok_and(|v| v != 0)
}

pub fn give_back(window: usize) {
    unsafe { SetForegroundWindow(window as HWND) };
}

/// Without a button in the taskbar.
pub fn no_taskbar(w: &impl HasWindowHandle) -> bool {
    let Some(h) = hwnd(w) else { return false };
    unsafe {
        let style = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        SetWindowLongW(h, GWL_EXSTYLE, ((style | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW) as i32);
        // Rounded corners, on Windows 11.
        let round = 2u32;
        DwmSetWindowAttribute(h, 33, (&raw const round).cast(), 4);
    }
    true
}

/// Windows' sound service is running.
pub fn audio_runs() -> bool {
    let name = wide("Audiosrv");
    unsafe {
        let m = Service(OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT));
        let s = Service(OpenServiceW(m.0, name.as_ptr(), SERVICE_QUERY_STATUS));
        !s.0.is_null() && s.state() == SERVICE_RUNNING
    }
}

/// One of this program's windows has the keyboard.
pub fn in_front() -> bool {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut id) };
    id == std::process::id()
}

/// Year, month, day and the minutes since midnight.
pub fn today() -> ([u16; 3], u16) {
    unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        ([t.wYear, t.wMonth, t.wDay], t.wHour * 60 + t.wMinute)
    }
}

/// Minutes to add to the time in UTC for that of this place.
pub fn local_offset() -> i32 {
    use windows_sys::Win32::{Foundation::FILETIME, System::{SystemInformation::GetSystemTime, Time::SystemTimeToFileTime}};
    let minutes = |t| {
        let mut f = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        unsafe { SystemTimeToFileTime(&t, &mut f) };
        ((u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 600_000_000.).round()
    };
    unsafe {
        let (mut here, mut utc) = (std::mem::zeroed(), std::mem::zeroed());
        GetLocalTime(&mut here);
        GetSystemTime(&mut utc);
        (((minutes(here) - minutes(utc)) / 15.).round() * 15.) as i32
    }
}

/// Since the mouse or the keyboard was last touched.
pub fn idle() -> std::time::Duration {
    use windows_sys::Win32::{System::SystemInformation::GetTickCount, UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO}};
    let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let ms = unsafe { if GetLastInputInfo(&mut l) == 0 { 0 } else { GetTickCount().wrapping_sub(l.dwTime) } };
    // A touch may come between the two questions.
    std::time::Duration::from_millis(if ms > u32::MAX / 2 { 0 } else { ms.into() })
}

/// Whether Windows shows its lock screen. False if it does not say.
pub fn locked() -> bool {
    use windows_sys::Win32::System::RemoteDesktop::*;
    let (mut data, mut size) = (null_mut(), 0);
    unsafe {
        if WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut data, &mut size) == 0 || data.is_null() {
            return false;
        }
        let info = data.cast::<WTSINFOEXW>().read_unaligned();
        WTSFreeMemory(data.cast());
        size as usize >= size_of::<WTSINFOEXW>() && info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32
    }
}

const TEXT: u32 = 13;

pub fn copy_text(text: &str) -> bool {
    let data = wide(text);
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2);
        let to = GlobalLock(memory).cast::<u16>();
        let mut done = false;
        if !to.is_null() {
            std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
            GlobalUnlock(memory);
            // From here on the memory belongs to Windows.
            done = !SetClipboardData(TEXT, memory).is_null();
        }
        CloseClipboard();
        done
    }
}

pub fn pasted_text() -> Option<String> {
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return None;
        }
        let memory = GetClipboardData(TEXT);
        let from = if memory.is_null() { null_mut() } else { GlobalLock(memory).cast::<u16>() };
        let text = (!from.is_null()).then(|| {
            // Not every program ends its text as it should.
            let most = GlobalSize(memory) / 2;
            let all = std::slice::from_raw_parts(from, most);
            String::from_utf16_lossy(&all[..all.iter().position(|&c| c == 0).unwrap_or(most)])
        });
        if !from.is_null() {
            GlobalUnlock(memory);
        }
        CloseClipboard();
        text
    }
}

struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0) };
    }
}

impl Service {
    fn open(manager: &Service, name: &[u16]) -> Option<Service> {
        let access = SERVICE_START | SERVICE_STOP | SERVICE_QUERY_STATUS | SERVICE_ENUMERATE_DEPENDENTS;
        let h = unsafe { OpenServiceW(manager.0, name.as_ptr(), access) };
        (!h.is_null()).then_some(Service(h))
    }

    /// Names of the running services that need this one.
    fn dependents(&self) -> Vec<Vec<u16>> {
        // Eight bytes each, so that the entries in it are aligned.
        let mut buf = vec![0u64; 8192];
        let (mut needed, mut count) = (0, 0);
        unsafe {
            let first = buf.as_mut_ptr().cast::<ENUM_SERVICE_STATUSW>();
            if EnumDependentServicesW(self.0, SERVICE_ACTIVE, first, 65536, &mut needed, &mut count) == 0 {
                return vec![];
            }
            (0..count as usize)
                .map(|i| {
                    let name = (*first.add(i)).lpServiceName;
                    let n = (0..).take_while(|&i| *name.add(i) != 0).count();
                    std::slice::from_raw_parts(name, n + 1).to_vec()
                })
                .collect()
        }
    }

    fn state(&self) -> u32 {
        let mut s: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        unsafe { QueryServiceStatus(self.0, &mut s) };
        s.dwCurrentState
    }

    /// Ask again every few seconds: a service is not always ready to start at the first try.
    fn reach(&self, wanted: u32, end: Instant) -> bool {
        let mut ask = Instant::now();
        while self.state() != wanted {
            if Instant::now() >= ask {
                ask = Instant::now() + Duration::from_secs(4);
                unsafe {
                    if wanted == SERVICE_RUNNING {
                        StartServiceW(self.0, 0, null());
                    } else {
                        let mut s: SERVICE_STATUS = std::mem::zeroed();
                        ControlService(self.0, SERVICE_CONTROL_STOP, &mut s);
                    }
                }
            }
            // Only after asking at least once.
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }
}

/// Start Windows' audio service again, with the services that need it. Sound stops for about a
/// second. Needs administrator rights.
pub fn restart_audio() -> bool {
    let manager = Service(unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) });
    if manager.0.is_null() {
        return false;
    }
    let Some(audio) = Service::open(&manager, &wide("Audiosrv")) else { return false };
    let others: Vec<Service> = audio.dependents().iter().filter_map(|n| Service::open(&manager, n)).collect();
    let soon = || Instant::now() + Duration::from_secs(30);
    let end = soon();
    for s in others.iter().chain([&audio]) {
        s.reach(SERVICE_STOPPED, end);
    }
    // Whatever happened above, nothing may stay stopped.
    let running = audio.reach(SERVICE_RUNNING, soon());
    for s in others.iter().rev() {
        s.reach(SERVICE_RUNNING, soon());
    }
    running
}

/// For programs that would open a console window.
pub const NO_WINDOW: u32 = 0x0800_0000;

/// Open a file for an administrator in a folder that every user can change. The file itself is
/// held, so that what is done next cannot be led to another one by a link put in the way.
fn open_in_place(dir: &Path, name: &str, how: &mut OpenOptions) -> io::Result<File> {
    let refused = || io::Error::other("A link is in Equalizer APO's folder.");
    // Only administrators can change the folder above, so its links are to be trusted.
    let above = dir.parent().ok_or_else(refused)?.canonicalize()?;
    let wanted = above.join(dir.file_name().ok_or_else(refused)?).join(name);
    let file = how.share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(dir.join(name))?;
    let handle = file.as_raw_handle();
    let mut real = vec![0u16; 2048];
    let mut about: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let len = unsafe { GetFinalPathNameByHandleW(handle, real.as_mut_ptr(), real.len() as u32, 0) } as usize;
    let known = unsafe { GetFileInformationByHandle(handle, &mut about) } != 0 && len > 0 && len < real.len();
    let same = known && OsString::from_wide(&real[..len]).eq_ignore_ascii_case(&wanted);
    if !same || about.nNumberOfLinks != 1 || about.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(refused());
    }
    Ok(file)
}

/// Let normal users change a file, on top of what its folder gives them.
fn let_users_change(file: &File) -> io::Result<()> {
    // Users may read, write and delete it.
    let text = wide("D:(A;;0x1301bf;;;BU)");
    let mut descriptor = null_mut();
    let (mut present, mut default, mut list) = (0, 0, null_mut());
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), 1, &mut descriptor, null_mut()) == 0 {
            return Err(io::Error::last_os_error());
        }
        GetSecurityDescriptorDacl(descriptor, &mut present, &mut list, &mut default);
        let code = SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | UNPROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            list,
            null(),
        );
        LocalFree(descriptor);
        if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code as i32)) }
    }
}

/// The administrator part: create our file, let normal users change that one file, include it.
pub fn apo_setup(dir: &Path) -> io::Result<()> {
    let ours = apo::our_file(dir);
    let name = ours.file_name().and_then(OsStr::to_str).unwrap_or_default();
    // A new file instead of the old one, which could be another name of something else.
    let _ = std::fs::remove_file(&ours);
    let mut new = OpenOptions::new();
    new.create_new(true).write(true).access_mode(GENERIC_READ | GENERIC_WRITE | WRITE_DAC);
    let mut file = open_in_place(dir, name, &mut new)?;
    file.write_all(b"# OpenPeripherals\r\nPreamp: 0.0 dB\r\n")?;
    let_users_change(&file)?;
    if !apo::included(dir) {
        let config = open_in_place(dir, "config.txt", OpenOptions::new().create(true).append(true).read(true));
        config?.write_all(apo::include_lines().as_bytes())?;
    }
    Ok(())
}

thread_local! {
    static AT_THE_END: std::cell::Cell<Option<fn()>> = const { std::cell::Cell::new(None) };
    static HOTKEY: std::cell::Cell<Option<fn(i32, u32)>> = const { std::cell::Cell::new(None) };
}

unsafe extern "system" fn session(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == windows_sys::Win32::UI::WindowsAndMessaging::WM_HOTKEY {
        if let Some(f) = HOTKEY.get() {
            f(w as i32, l as u32);
        }
        return 0;
    }
    if message == WM_ENDSESSION && w != 0 {
        // Windows ends the program right after this, without its own way out.
        if let Some(f) = AT_THE_END.get() {
            f();
        }
        return 0;
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// `f` runs when the user signs out or Windows shuts down. For the thread with the windows.
pub fn session_window(f: fn(), hotkey: fn(i32, u32)) -> HWND {
    AT_THE_END.set(Some(f));
    HOTKEY.set(Some(hotkey));
    let name = wide("OpenPeripheralsSession");
    unsafe {
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = Some(session);
        class.lpszClassName = name.as_ptr();
        RegisterClassW(&class);
        // Never shown. Windows tells only real windows, not those made for messages alone.
        CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), null_mut(), null())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn knows_the_time_here_and_whether_someone_is_there() {
        let (_, minute) = today();
        let utc = crate::history::now() as i32 + local_offset();
        let apart = (utc - i32::from(minute)).rem_euclid(1440);
        assert!(apart <= 1 || apart == 1439, "{apart}");
        assert!(idle() < std::time::Duration::from_secs(60 * 60 * 24 * 40));
        // Only that Windows answers without harm.
        locked();
    }

    #[test]
    fn only_the_named_child_is_ended() {
        let mut c = Command::new(system_dir().join("waitfor.exe"))
            .args(["/T", "30", "OpenPeripheralsTest"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert!(!end_child(std::process::id(), "DeviceSelector.exe"));
        assert!(!end_child(c.id(), "waitfor.exe"), "not a child of itself");
        assert!(c.try_wait().unwrap().is_none());
        assert!(end_child(std::process::id(), "WAITFOR.EXE"));
        assert_eq!(c.wait().unwrap().code(), Some(0));
    }

    #[test]
    fn prepares_equalizer_apos_folder_but_follows_no_links() {
        let top = crate::store::temp_dir("apo-admin");
        let (dir, other) = (top.join("config"), top.join("other"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(dir.join("config.txt"), "Preamp: -1 dB").unwrap();
        apo_setup(&dir).unwrap();
        apo_setup(&dir).unwrap();
        let config = std::fs::read_to_string(dir.join("config.txt")).unwrap();
        assert_eq!(config, format!("Preamp: -1 dB{}", apo::include_lines()));
        assert!(std::fs::read_to_string(apo::our_file(&dir)).unwrap().starts_with("# OpenPeripherals"));
        let rights = Command::new(system_dir().join("icacls.exe")).arg(apo::our_file(&dir)).output().unwrap();
        let rights = String::from_utf8_lossy(&rights.stdout).into_owned();
        assert!(rights.contains(":(M)") && rights.contains("(I)"), "{rights}");

        // The folder is now another one, and so is a file.
        let link = top.join("link");
        let made = Command::new(system_dir().join("cmd.exe")).args(["/c", "mklink", "/J"]).args([&link, &other]).output();
        assert!(made.unwrap().status.success());
        assert!(apo_setup(&link).is_err());
        assert!(!other.join("config.txt").exists());
        std::fs::remove_file(dir.join("config.txt")).unwrap();
        std::fs::write(other.join("victim.txt"), "mine").unwrap();
        std::fs::hard_link(other.join("victim.txt"), dir.join("config.txt")).unwrap();
        assert!(apo_setup(&dir).is_err());
        assert_eq!(std::fs::read_to_string(other.join("victim.txt")).unwrap(), "mine");
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(top);
    }

    #[test]
    fn reads_the_audio_service() {
        let name = wide("Audiosrv");
        unsafe {
            let m = Service(OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT));
            let s = Service(OpenServiceW(m.0, name.as_ptr(), SERVICE_QUERY_STATUS | SERVICE_ENUMERATE_DEPENDENTS));
            assert!(!s.0.is_null());
            assert_ne!(s.state(), 0);
            assert!(s.dependents().iter().all(|n| n.len() > 1 && n.last() == Some(&0)));
        }
    }
}
