#![windows_subsystem = "windows"]

// Compiled directly by rustc. A hidden top-level window can accept or veto
// Restart Manager's request. Both processes also self-expire if the test fails.
use std::{env, fs, path::Path, process::Command, thread, time::Duration};

#[repr(C)]
struct WindowClass {
    style: u32,
    procedure: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
    class_extra: i32,
    window_extra: i32,
    module: isize,
    icon: isize,
    cursor: isize,
    brush: isize,
    menu: *const u16,
    name: *const u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const WindowClass) -> u16;
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: isize,
        menu: isize,
        module: isize,
        param: isize,
    ) -> isize;
    fn GetMessageW(msg: *mut usize, hwnd: isize, min: u32, max: u32) -> i32;
    fn DispatchMessageW(msg: *const usize) -> isize;
    fn DefWindowProcW(hwnd: isize, msg: u32, w: usize, l: isize) -> isize;
    fn PostQuitMessage(code: i32);
}

unsafe extern "system" fn procedure(hwnd: isize, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        0x11 if l & 1 != 0 => {
            // WM_QUERYENDSESSION with ENDSESSION_CLOSEAPP
            let _ = fs::write("queried", []);
            (!Path::new("veto").exists()) as isize
        }
        0x16 if w != 0 && l & 1 != 0 => {
            // WM_ENDSESSION
            let _ = fs::write("accepted", []);
            PostQuitMessage(0);
            0
        }
        0x10 => 0, // WM_CLOSE alone cannot satisfy the test
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

fn main() {
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(75));
        std::process::exit(2);
    });
    if env::args().nth(1).as_deref() == Some("helper") {
        while !Path::new("accepted").exists() {
            thread::sleep(Duration::from_millis(25));
        }
        thread::sleep(Duration::from_millis(400));
        fs::write("helper-finished", []).unwrap();
        return;
    }
    let name: Vec<u16> = "LapraShiftFixture\0".encode_utf16().collect();
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let class = WindowClass {
            style: 0,
            procedure,
            class_extra: 0,
            window_extra: 0,
            module,
            icon: 0,
            cursor: 0,
            brush: 0,
            menu: std::ptr::null(),
            name: name.as_ptr(),
        };
        assert_ne!(RegisterClassW(&class), 0);
        let window = CreateWindowExW(0, class.name, class.name, 0, 0, 0, 1, 1, 0, 0, module, 0);
        assert_ne!(window, 0);
        thread::sleep(Duration::from_millis(30));
        let _helper = Command::new(env::current_exe().unwrap())
            .arg("helper")
            .spawn()
            .unwrap();
        fs::write("ready", []).unwrap();
        // Win32 MSG storage with pointer alignment and room for 32/64-bit layouts.
        let mut msg = [0usize; 16];
        while GetMessageW(msg.as_mut_ptr(), 0, 0, 0) > 0 {
            DispatchMessageW(msg.as_ptr());
        }
    }
}
