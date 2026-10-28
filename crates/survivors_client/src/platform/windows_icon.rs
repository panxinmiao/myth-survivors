//! Complete the Win32 class fallback and record the actual icon query paths.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{io::Write, mem::size_of, path::Path, ptr};
use windows_sys::Win32::{
    Foundation::{GetLastError, SetLastError, HINSTANCE, HWND},
    Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GetClassLongPtrW, GetIconInfo,
            IsWindowVisible, LoadImageW, RegisterClassExW, SendMessageW, SetClassLongPtrW,
            UnregisterClassW, GCLP_HICON, GCLP_HICONSM, HICON, ICONINFO, ICON_BIG, ICON_SMALL,
            ICON_SMALL2, IMAGE_ICON, LR_SHARED, WM_GETICON, WM_SETICON, WNDCLASSEXW,
            WS_OVERLAPPEDWINDOW,
        },
    },
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

fn hwnd(window: &winit::window::Window) -> HWND {
    match window
        .window_handle()
        .expect("native window handle")
        .as_raw()
    {
        RawWindowHandle::Win32(handle) => handle.hwnd.get() as HWND,
        _ => unreachable!("Windows native window"),
    }
}

fn class_icons(window: HWND) -> Result<()> {
    for (slot, size) in [(GCLP_HICONSM, 32), (GCLP_HICON, 256)] {
        let icon = resource_icon(size)?;
        // The shared resource belongs to the EXE for the process lifetime.
        // Do not borrow a winit-owned HICON that could be destroyed with a window.
        unsafe { SetLastError(0) };
        let previous = unsafe { SetClassLongPtrW(window, slot, icon as isize) };
        ensure!(
            previous != 0 || unsafe { GetLastError() } == 0,
            "SetClassLongPtrW({slot}) failed: {}",
            std::io::Error::last_os_error()
        );
        ensure!(unsafe { GetClassLongPtrW(window, slot) } == icon as usize);
    }
    Ok(())
}

fn resource_icon(size: i32) -> Result<HICON> {
    // LR_SHARED gives these class references process lifetime; never DestroyIcon.
    let icon = unsafe {
        LoadImageW(
            GetModuleHandleW(ptr::null()),
            // MAKEINTRESOURCEW(1): a numeric resource ordinal, not an address.
            ptr::without_provenance::<u16>(1),
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )
    };
    ensure!(
        !icon.is_null(),
        "EXE icon group 1 could not load at {size}px"
    );
    Ok(icon)
}

fn icon_pixels(icon: HICON) -> Value {
    if icon.is_null() {
        return Value::Null;
    }
    let mut info = ICONINFO::default();
    if unsafe { GetIconInfo(icon, &mut info) } == 0 {
        return json!({"error":"GetIconInfo"});
    }
    let result = (|| {
        let mut bitmap = BITMAP::default();
        if unsafe {
            GetObjectW(
                info.hbmColor,
                size_of::<BITMAP>() as i32,
                (&mut bitmap as *mut BITMAP).cast(),
            )
        } == 0
        {
            return json!({"error":"GetObjectW"});
        }
        let (width, height) = (bitmap.bmWidth, bitmap.bmHeight);
        if width <= 0 || height <= 0 || width > 1024 || height > 1024 {
            return json!({"error":"icon dimensions", "size":[width,height]});
        }
        let mut bytes = vec![0_u8; (width * height * 4) as usize];
        let mut format = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = unsafe { CreateCompatibleDC(ptr::null_mut()) };
        if dc.is_null() {
            return json!({"error":"CreateCompatibleDC"});
        }
        let lines = unsafe {
            GetDIBits(
                dc,
                info.hbmColor,
                0,
                height as u32,
                bytes.as_mut_ptr().cast(),
                &mut format,
                DIB_RGB_COLORS,
            )
        };
        unsafe { DeleteDC(dc) };
        if lines != height {
            return json!({"error":"GetDIBits", "lines":lines});
        }
        let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
        json!({"size":[width,height],"bgra_fnv1a64":format!("{hash:016x}"),
            "nonzero_alpha_pixels":bytes.as_chunks::<4>().0.iter().filter(|pixel|pixel[3]!=0).count()})
    })();
    // GetIconInfo returns owned bitmap copies, unlike the borrowed HICON.
    unsafe {
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask);
        }
    }
    result
}

fn snapshot(window: HWND, phase: &str) -> Value {
    let dpi = unsafe { GetDpiForWindow(window) };
    let query = |kind| {
        icon_pixels(
            unsafe { SendMessageW(window, WM_GETICON, kind as usize, dpi as isize) } as HICON,
        )
    };
    json!({"phase":phase,"pid":std::process::id(),"executable":std::env::current_exe().ok(),
        "hwnd":format!("{:#x}",window as usize),"visible":unsafe {IsWindowVisible(window)}!=0,"dpi":dpi,
        "window_small":query(ICON_SMALL),"window_big":query(ICON_BIG),"window_small2":query(ICON_SMALL2),
        "class_small":icon_pixels(unsafe {GetClassLongPtrW(window,GCLP_HICONSM)} as HICON),
        "class_big":icon_pixels(unsafe {GetClassLongPtrW(window,GCLP_HICON)} as HICON)})
}

pub(super) fn record(window: &winit::window::Window, phase: &str) {
    let report = snapshot(hwnd(window), phase);
    println!("application_window_icon={report}");
    // GUI stdout can be detached/cached; keep a direct per-event log too.
    let write = || -> std::io::Result<()> {
        let runs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runs");
        std::fs::create_dir_all(&runs)?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(runs.join(format!("window-icon-{}.jsonl", std::process::id())))?;
        writeln!(file, "{report}")
    };
    let _ = write();
}

pub(super) fn initialize(window: &winit::window::Window) -> Result<()> {
    class_icons(hwnd(window))?;
    record(window, "before-taskbar-registration");
    Ok(())
}

/// Runs the production class-icon setup on an owned, never-shown HWND.
/// No MPQ, GPU, taskbar registration or player profile is involved.
pub(super) fn verify(directory: &Path) -> Result<()> {
    struct Probe {
        window: HWND,
        module: HINSTANCE,
        class: Vec<u16>,
    }
    impl Drop for Probe {
        fn drop(&mut self) {
            unsafe {
                if !self.window.is_null() {
                    DestroyWindow(self.window);
                }
                UnregisterClassW(self.class.as_ptr(), self.module);
            }
        }
    }
    let mut probe = Probe {
        window: ptr::null_mut(),
        module: unsafe { GetModuleHandleW(ptr::null()) },
        class: format!("MythSurvivorsIconProbe.{}\0", std::process::id())
            .encode_utf16()
            .collect(),
    };
    let attributes = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        hInstance: probe.module,
        lpfnWndProc: Some(DefWindowProcW),
        lpszClassName: probe.class.as_ptr(),
        ..Default::default()
    };
    ensure!(
        unsafe { RegisterClassExW(&attributes) } != 0,
        "RegisterClassExW failed"
    );
    probe.window = unsafe {
        CreateWindowExW(
            0,
            probe.class.as_ptr(),
            probe.class.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            32,
            32,
            ptr::null_mut(),
            ptr::null_mut(),
            probe.module,
            ptr::null(),
        )
    };
    ensure!(!probe.window.is_null(), "CreateWindowExW failed");
    let before = snapshot(probe.window, "empty-class-before-setup");
    ensure!(before["class_small"].is_null() && before["class_big"].is_null());
    class_icons(probe.window)?;
    let fallback = snapshot(probe.window, "class-fallback-without-instance-icons");
    let small = resource_icon(32)?;
    let big = resource_icon(256)?;
    unsafe {
        SendMessageW(
            probe.window,
            WM_SETICON,
            ICON_SMALL as usize,
            small as isize,
        );
        SendMessageW(probe.window, WM_SETICON, ICON_BIG as usize, big as isize);
    }
    let explicit = snapshot(probe.window, "instance-and-class-icons");
    let source_small = icon_pixels(small);
    let source_big = icon_pixels(big);
    for (stamp, size) in [
        (&source_small, 32),
        (&source_big, 256),
        (&fallback["class_small"], 32),
        (&fallback["class_big"], 256),
        (&explicit["window_small"], 32),
        (&explicit["window_small2"], 32),
        (&explicit["window_big"], 256),
    ] {
        ensure!(stamp.get("error").is_none(), "Icon query failed: {stamp}");
        ensure!(
            stamp["size"] == json!([size, size]),
            "Unexpected icon size: {stamp}"
        );
        ensure!(stamp["bgra_fnv1a64"]
            .as_str()
            .is_some_and(|hash| hash.len() == 16));
        ensure!(stamp["nonzero_alpha_pixels"]
            .as_u64()
            .is_some_and(|count| count > 0));
    }
    ensure!(fallback["class_small"] == source_small);
    ensure!(fallback["class_big"] == source_big);
    ensure!(explicit["window_small"] == fallback["class_small"]);
    ensure!(explicit["window_big"] == fallback["class_big"]);
    ensure!(explicit["visible"] == false, "probe must never be shown");
    std::fs::create_dir_all(directory)?;
    let report = json!({"passed":true,"scope":"hidden Win32 resource/instance/class icon query paths; no taskbar pixels",
        "exe":std::env::current_exe()?,"before":before,"class_fallback":fallback,"explicit":explicit});
    std::fs::write(
        directory.join("window-icon.json"),
        serde_json::to_vec_pretty(&report)?,
    )
    .context("write hidden window icon verification")?;
    println!("window_icon_verification={report}");
    Ok(())
}
