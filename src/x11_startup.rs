//! X11 启动通知（startup-notification）握手。
//!
//! 从启动台、应用菜单启动时，桌面环境会给进程一个 `DESKTOP_STARTUP_ID`，并按
//! startup-notification 协议开一个「启动序列」。这个序列要等到下面两者之一才结束：
//!
//! - 窗口上出现 `_NET_STARTUP_ID` 属性（值为同一个 id）；
//! - root 窗口收到 `_NET_STARTUP_FINISHED` 消息，`data.l[0]` 是 id 的 atom。
//!
//! 收不到就一直认为「应用还没起来」，于是等待光标一直转，转到超时才停——窗口其实
//! 150ms 就画出来了。winit / CPUI 两件事都不做，所以由我们补上：等自己的窗口映射
//! 出来，写属性、再往 root 发完成消息。
//!
//! 用 `x11-dl` 的 dlopen 绑定（不产生 NEEDED，也不新增运行时依赖）；不是 X11
//! 客户端（原生 Wayland、没有 `DISPLAY`）时直接跳过。

use std::ffi::CString;
use std::os::raw::{c_int, c_long, c_uchar, c_ulong, c_void};
use std::ptr;
use std::time::{Duration, Instant};

use x11_dl::xlib;

/// 等自己窗口出现的最长时间。正常情况 150ms 内就映射好；超时也照样发完成消息，
/// 免得把桌面环境卡在等待状态里。
const WINDOW_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// 启动序列里要用的几个 atom，开一次连接只查一次。
struct Atoms {
    startup_id: xlib::Atom,
    finished: xlib::Atom,
    utf8: xlib::Atom,
    pid: xlib::Atom,
    client_list: xlib::Atom,
}

/// 有 `DESKTOP_STARTUP_ID` 就起个后台线程去收尾，不阻塞首帧。
pub fn notify_finished() {
    let Ok(id) = std::env::var("DESKTOP_STARTUP_ID") else {
        return;
    };
    if id.is_empty() || std::env::var_os("DISPLAY").is_none() {
        return;
    }
    // 走了原生 Wayland（HW_INFO_NATIVE_WAYLAND=1）就没有 X11 顶层窗口可写属性；
    // 那边靠的是 xdg_activation_v1，属于另一套协议，这里不掺和。
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return;
    }
    // 这个 id 只属于本次启动，别让子进程（pkexec、nvidia-smi）继承出去。
    // SAFETY: 在创建任何线程之前调用，环境变量只有本线程读写。
    unsafe { std::env::remove_var("DESKTOP_STARTUP_ID") };
    std::thread::spawn(move || finish(&id));
}

fn finish(id: &str) {
    let Ok(xlib) = xlib::Xlib::open() else {
        eprintln!("启动通知：加载 libX11 失败，跳过握手");
        return;
    };

    // SAFETY: dpy 的非空检查在下面，其余调用都只在该连接上做只读查询或发消息。
    unsafe {
        let dpy = (xlib.XOpenDisplay)(ptr::null());
        if dpy.is_null() {
            eprintln!("启动通知：连不上 X 服务器，跳过握手");
            return;
        }

        let atoms = Atoms {
            startup_id: atom(&xlib, dpy, "_NET_STARTUP_ID"),
            finished: atom(&xlib, dpy, "_NET_STARTUP_FINISHED"),
            utf8: atom(&xlib, dpy, "UTF8_STRING"),
            pid: atom(&xlib, dpy, "_NET_WM_PID"),
            client_list: atom(&xlib, dpy, "_NET_CLIENT_LIST"),
        };

        if let Some(window) = wait_for_client_window(&xlib, dpy, &atoms) {
            debug(&format!(
                "启动通知：找到窗口 {window:#x}（本进程 {}），写 _NET_STARTUP_ID",
                std::process::id()
            ));
            let bytes = id.as_bytes();
            let status = (xlib.XChangeProperty)(
                dpy,
                window,
                atoms.startup_id,
                atoms.utf8,
                8,
                xlib::PropModeReplace,
                bytes.as_ptr(),
                bytes.len() as c_int,
            );
            debug(&format!("启动通知：XChangeProperty 返回 {status}"));
        } else {
            debug(&format!(
                "启动通知：{}ms 内没在 _NET_CLIENT_LIST 里找到本进程窗口（pid {}）",
                WINDOW_TIMEOUT.as_millis(),
                std::process::id()
            ));
        }

        send_finished(&xlib, dpy, atoms.finished, id);
        (xlib.XFlush)(dpy);
        (xlib.XCloseDisplay)(dpy);
    }
}

/// 等窗口管理器把本进程的窗口登记进 `_NET_CLIENT_LIST`。
///
/// 不能直接遍历 root 的子窗口：X11 有窗口管理器时客户端窗口会被重父化进 frame，
/// root 的直接子窗口是 frame（没有 `_NET_WM_PID`），真窗口成了它们的孙子。
unsafe fn wait_for_client_window(
    xlib: &xlib::Xlib,
    dpy: *mut xlib::Display,
    atoms: &Atoms,
) -> Option<xlib::Window> {
    let pid = std::process::id() as c_ulong;
    let deadline = Instant::now() + WINDOW_TIMEOUT;
    loop {
        if let Some(window) = unsafe { find_client_window(xlib, dpy, atoms, pid) } {
            return Some(window);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

unsafe fn find_client_window(
    xlib: &xlib::Xlib,
    dpy: *mut xlib::Display,
    atoms: &Atoms,
    pid: c_ulong,
) -> Option<xlib::Window> {
    let root = unsafe { (xlib.XDefaultRootWindow)(dpy) };
    let (mut actual_type, mut actual_format) = (0 as c_ulong, 0 as c_int);
    let (mut nitems, mut bytes_after) = (0 as c_ulong, 0 as c_ulong);
    let mut prop: *mut c_uchar = ptr::null_mut();
    let status = unsafe {
        (xlib.XGetWindowProperty)(
            dpy,
            root,
            atoms.client_list,
            0,
            4096,
            0,
            xlib::XA_WINDOW,
            &mut actual_type,
            &mut actual_format,
            &mut nitems,
            &mut bytes_after,
            &mut prop,
        )
    };
    if status != 0 || prop.is_null() {
        return None;
    }

    let mut found = None;
    for index in 0..nitems as usize {
        let window = unsafe { *(prop as *const c_ulong).add(index) };
        if unsafe { window_pid(xlib, dpy, window, atoms.pid) } == Some(pid) {
            found = Some(window);
            break;
        }
    }
    unsafe { (xlib.XFree)(prop as *mut c_void) };
    found
}

unsafe fn window_pid(
    xlib: &xlib::Xlib,
    dpy: *mut xlib::Display,
    window: xlib::Window,
    pid_atom: xlib::Atom,
) -> Option<c_ulong> {
    let (mut actual_type, mut actual_format) = (0 as c_ulong, 0 as c_int);
    let (mut nitems, mut bytes_after) = (0 as c_ulong, 0 as c_ulong);
    let mut prop: *mut c_uchar = ptr::null_mut();
    let status = unsafe {
        (xlib.XGetWindowProperty)(
            dpy,
            window,
            pid_atom,
            0,
            1,
            0,
            xlib::XA_CARDINAL,
            &mut actual_type,
            &mut actual_format,
            &mut nitems,
            &mut bytes_after,
            &mut prop,
        )
    };
    if status != 0 || prop.is_null() {
        return None;
    }
    let pid = if actual_format == 32 {
        Some(unsafe { *(prop as *const c_ulong) })
    } else {
        None
    };
    unsafe { (xlib.XFree)(prop as *mut c_void) };
    pid
}

/// 往 root 发 `_NET_STARTUP_FINISHED`：`data.l[0]` 是启动 id 的 atom。
fn send_finished(
    xlib: &xlib::Xlib,
    dpy: *mut xlib::Display,
    finished_atom: xlib::Atom,
    id: &str,
) {
    let root = unsafe { (xlib.XDefaultRootWindow)(dpy) };
    let mut message: xlib::XClientMessageEvent = unsafe { std::mem::zeroed() };
    message.type_ = xlib::ClientMessage;
    message.send_event = 1; // True
    message.display = dpy;
    message.window = root;
    message.message_type = finished_atom;
    message.format = 32;
    message.data.set_long(0, atom(xlib, dpy, id) as c_long);

    let mut event: xlib::XEvent = unsafe { std::mem::zeroed() };
    event.client_message = message;
    unsafe {
        (xlib.XSendEvent)(
            dpy,
            root,
            0,
            xlib::SubstructureRedirectMask | xlib::SubstructureNotifyMask,
            &mut event,
        );
    }
}

fn atom(xlib: &xlib::Xlib, dpy: *mut xlib::Display, name: &str) -> xlib::Atom {
    let Ok(name) = CString::new(name) else {
        return 0;
    };
    unsafe { (xlib.XInternAtom)(dpy, name.as_ptr(), 0) }
}

/// 握手过程的现场记录，只在 `HW_INFO_STARTUP_DEBUG=1` 时输出。
fn debug(message: &str) {
    if std::env::var_os("HW_INFO_STARTUP_DEBUG").is_some() {
        eprintln!("{message}");
    }
}
