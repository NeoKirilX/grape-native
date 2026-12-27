//! Zero-dependency platform host for the Material 3 Expressive GUI.
//! - Windows: native Win32 window + StretchDIBits + GetOpenFileNameW + Drag & Drop + 60 FPS spring timer.
//! - Linux: raw X11 protocol over Unix socket ($DISPLAY), zero libX11.so needed (works in static musl & AppImage).

use crate::m3_gui::{Canvas, GuiApp, WIN_H, WIN_W};

pub fn run_gui<F>(mut app: GuiApp, mut on_action: F) -> Result<(), String>
where
    F: FnMut(&mut GuiApp, &str),
{
    #[cfg(windows)]
    {
        win_host::run(&mut app, &mut on_action)
    }
    #[cfg(unix)]
    {
        x11_host::run(&mut app, &mut on_action)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (&mut app, &mut on_action);
        Err("GUI is supported on Windows and Linux (X11/XWayland)".to_string())
    }
}

#[cfg(windows)]
mod win_host {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    type Hwnd = *mut c_void;
    type Hdc = *mut c_void;
    type Hinstance = *mut c_void;
    type Hcursor = *mut c_void;
    type Hbrush = *mut c_void;
    type Hdrop = *mut c_void;
    type Lresult = isize;
    type Wparam = usize;
    type Lparam = isize;
    type WndProc = extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult;

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: WndProc,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: *mut c_void,
        h_cursor: Hcursor,
        hbr_background: Hbrush,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: Wparam,
        l_param: Lparam,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }

    #[repr(C)]
    struct PaintStruct {
        hdc: Hdc,
        f_erase: i32,
        rc_paint: [i32; 4],
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: Hwnd,
        h_instance: Hinstance,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: Lparam,
        lpfn_hook: *mut c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    #[repr(C)]
    struct RectW {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(wc: *const WndClassW) -> u16;
        fn CreateWindowExW(
            ex: u32,
            cls: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: *mut c_void,
            inst: Hinstance,
            param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wp: Wparam, lp: Lparam) -> Lresult;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> Lresult;
        fn PostQuitMessage(code: i32);
        fn LoadCursorW(inst: Hinstance, name: *const u16) -> Hcursor;
        fn BeginPaint(hwnd: Hwnd, ps: *mut PaintStruct) -> Hdc;
        fn EndPaint(hwnd: Hwnd, ps: *const PaintStruct) -> i32;
        fn InvalidateRect(hwnd: Hwnd, rect: *const c_void, erase: i32) -> i32;
        fn AdjustWindowRect(r: *mut RectW, style: u32, menu: i32) -> i32;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn SetTimer(hwnd: Hwnd, id: usize, elapse_ms: u32, proc: *const c_void) -> usize;
        fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
        fn SetCapture(hwnd: Hwnd) -> Hwnd;
        fn ReleaseCapture() -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Hinstance;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn StretchDIBits(
            hdc: Hdc,
            xd: i32,
            yd: i32,
            wd: i32,
            hd: i32,
            xs: i32,
            ys: i32,
            ws: i32,
            hs: i32,
            bits: *const c_void,
            bmi: *const BitmapInfoHeader,
            usage: u32,
            rop: u32,
        ) -> i32;
    }

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn DragAcceptFiles(hwnd: Hwnd, accept: i32);
        fn DragQueryFileW(hdrop: Hdrop, idx: u32, buf: *mut u16, size: u32) -> u32;
        fn DragFinish(hdrop: Hdrop);
    }

    const WM_DESTROY: u32 = 0x0002;
    const WM_PAINT: u32 = 0x000F;
    const WM_CHAR: u32 = 0x0102;
    const WM_TIMER: u32 = 0x0113;
    const WM_MOUSEMOVE: u32 = 0x0200;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_DROPFILES: u32 = 0x0233;
    const WS_OVERLAPPED: u32 = 0x00000000;
    const WS_CAPTION: u32 = 0x00C00000;
    const WS_SYSMENU: u32 = 0x00080000;
    const WS_MINIMIZEBOX: u32 = 0x00020000;
    const WS_VISIBLE: u32 = 0x10000000;
    const SW_SHOW: i32 = 5;
    const CW_USEDEFAULT: i32 = -2147483648;
    const SRCCOPY: u32 = 0x00CC0020;
    const ANIM_TIMER_ID: usize = 1;

    struct State {
        app: *mut GuiApp,
        action: *mut (dyn FnMut(&mut GuiApp, &str) + 'static),
        canvas: Canvas,
        hwnd: Hwnd,
        timer_on: bool,
    }

    static mut G_STATE: *mut State = null_mut();

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn ensure_anim_timer(st: &mut State, need: bool) {
        if need && !st.timer_on {
            SetTimer(st.hwnd, ANIM_TIMER_ID, 16, null());
            st.timer_on = true;
        } else if !need && st.timer_on {
            KillTimer(st.hwnd, ANIM_TIMER_ID);
            st.timer_on = false;
        }
    }

    fn browse_file(hwnd: Hwnd) -> Option<String> {
        let mut buf = vec![0u16; 1024];
        let filter: Vec<u16> = "GrapeLang (*.manda)\0*.manda\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title = to_wide("Select GrapeLang Source File");
        let mut ofn = OpenFileNameW {
            l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
            hwnd_owner: hwnd,
            h_instance: null_mut(),
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: buf.as_mut_ptr(),
            n_max_file: buf.len() as u32,
            lpstr_file_title: null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: null(),
            lpstr_title: title.as_ptr(),
            flags: 0x0008_0000 | 0x0000_1000,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: null(),
            l_cust_data: 0,
            lpfn_hook: null_mut(),
            lp_template_name: null(),
            pv_reserved: null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };
        unsafe {
            if GetOpenFileNameW(&mut ofn) != 0 {
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                Some(String::from_utf16_lossy(&buf[..end]))
            } else {
                None
            }
        }
    }

    extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, wp: Wparam, lp: Lparam) -> Lresult {
        unsafe {
            if G_STATE.is_null() {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let st = &mut *G_STATE;
            let app = &mut *st.app;
            match msg {
                WM_PAINT => {
                    let mut ps = std::mem::zeroed::<PaintStruct>();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    app.render(&mut st.canvas);
                    let bmi = BitmapInfoHeader {
                        bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                        bi_width: WIN_W as i32,
                        bi_height: -(WIN_H as i32),
                        bi_planes: 1,
                        bi_bit_count: 32,
                        bi_compression: 0,
                        bi_size_image: 0,
                        bi_x_pels_per_meter: 0,
                        bi_y_pels_per_meter: 0,
                        bi_clr_used: 0,
                        bi_clr_important: 0,
                    };
                    StretchDIBits(
                        hdc,
                        0,
                        0,
                        WIN_W as i32,
                        WIN_H as i32,
                        0,
                        0,
                        WIN_W as i32,
                        WIN_H as i32,
                        st.canvas.buf.as_ptr() as *const c_void,
                        &bmi,
                        0,
                        SRCCOPY,
                    );
                    EndPaint(hwnd, &ps);
                    ensure_anim_timer(st, app.needs_anim);
                    0
                }
                WM_TIMER => {
                    if wp == ANIM_TIMER_ID {
                        InvalidateRect(hwnd, null(), 0);
                    }
                    0
                }
                WM_MOUSEMOVE => {
                    app.mouse_x = (lp & 0xFFFF) as i16 as i32;
                    app.mouse_y = ((lp >> 16) & 0xFFFF) as i16 as i32;
                    ensure_anim_timer(st, true);
                    InvalidateRect(hwnd, null(), 0);
                    0
                }
                WM_LBUTTONDOWN => {
                    let x = (lp & 0xFFFF) as i16 as i32;
                    let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
                    SetCapture(hwnd);
                    app.handle_mouse_down(x, y);
                    ensure_anim_timer(st, true);
                    InvalidateRect(hwnd, null(), 0);
                    0
                }
                WM_LBUTTONUP => {
                    let x = (lp & 0xFFFF) as i16 as i32;
                    let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
                    ReleaseCapture();
                    if let Some(act) = app.handle_mouse_up(x, y) {
                        if act == "browse" {
                            if let Some(p) = browse_file(hwnd) {
                                app.input_path = p;
                                (*st.action)(app, "input_changed");
                            }
                        } else {
                            (*st.action)(app, &act);
                        }
                    }
                    ensure_anim_timer(st, true);
                    InvalidateRect(hwnd, null(), 0);
                    0
                }
                WM_CHAR => {
                    if let Some(ch) = char::from_u32(wp as u32) {
                        app.handle_char(ch);
                        InvalidateRect(hwnd, null(), 0);
                    }
                    0
                }
                WM_DROPFILES => {
                    let hdrop = wp as Hdrop;
                    let mut buf = vec![0u16; 1024];
                    let len = DragQueryFileW(hdrop, 0, buf.as_mut_ptr(), buf.len() as u32);
                    DragFinish(hdrop);
                    if len > 0 {
                        app.input_path = String::from_utf16_lossy(&buf[..len as usize]);
                        (*st.action)(app, "input_changed");
                        InvalidateRect(hwnd, null(), 0);
                    }
                    0
                }
                WM_DESTROY => {
                    if st.timer_on {
                        KillTimer(hwnd, ANIM_TIMER_ID);
                        st.timer_on = false;
                    }
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }

    pub fn run(app: &mut GuiApp, action: &mut dyn FnMut(&mut GuiApp, &str)) -> Result<(), String> {
        unsafe {
            let hinst = GetModuleHandleW(null());
            let cls_name = to_wide("GrapeM3ExpressiveWindow");
            let wc = WndClassW {
                style: 0,
                lpfn_wnd_proc: wnd_proc,
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: null_mut(),
                h_cursor: LoadCursorW(null_mut(), 32512 as *const u16),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: cls_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE;
            let mut wr = RectW {
                left: 0,
                top: 0,
                right: WIN_W as i32,
                bottom: WIN_H as i32,
            };
            AdjustWindowRect(&mut wr, style, 0);

            let action_ptr: *mut (dyn FnMut(&mut GuiApp, &str) + 'static) =
                std::mem::transmute(action as *mut dyn FnMut(&mut GuiApp, &str));
            let mut st = State {
                app,
                action: action_ptr,
                canvas: Canvas::new(WIN_W, WIN_H),
                hwnd: null_mut(),
                timer_on: false,
            };
            G_STATE = &mut st;

            let title = to_wide(&format!("{} — Material 3 Expressive", (*st.app).title));
            let hwnd = CreateWindowExW(
                0,
                cls_name.as_ptr(),
                title.as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                wr.right - wr.left,
                wr.bottom - wr.top,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );
            if hwnd.is_null() {
                G_STATE = null_mut();
                return Err("failed to create Win32 window".to_string());
            }
            st.hwnd = hwnd;
            DragAcceptFiles(hwnd, 1);
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);

            let mut msg = std::mem::zeroed::<Msg>();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            G_STATE = null_mut();
            Ok(())
        }
    }
}

#[cfg(unix)]
mod x11_host {
    //! Pure-Rust raw X11 v11 protocol client over Unix domain socket ($DISPLAY).
    //! Zero libX11 dependency — runs natively on Ubuntu, Debian, Fedora, Arch, XWayland, and AppImage!
    use super::*;
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    fn connect_display() -> Result<UnixStream, String> {
        let disp = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".to_string());
        let after_colon = disp
            .rsplit(':')
            .next()
            .ok_or_else(|| format!("invalid DISPLAY '{}'", disp))?;
        let num_str = after_colon.split('.').next().unwrap_or("0");
        let num: u32 = num_str.parse().unwrap_or(0);
        let sock_path = format!("/tmp/.X11-unix/X{}", num);
        UnixStream::connect(&sock_path)
            .map_err(|e| format!("cannot connect X11 socket {} ({}). Pass CLI args to run headless.", sock_path, e))
    }

    pub fn run(app: &mut GuiApp, action: &mut dyn FnMut(&mut GuiApp, &str)) -> Result<(), String> {
        let mut sock = connect_display()?;
        let setup = [b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        sock.write_all(&setup).map_err(|e| e.to_string())?;

        let mut hdr = [0u8; 8];
        sock.read_exact(&mut hdr).map_err(|e| e.to_string())?;
        if hdr[0] != 1 {
            return Err("X11 connection refused (check XAUTHORITY / DISPLAY)".to_string());
        }
        let extra_len = u16::from_le_bytes([hdr[6], hdr[7]]) as usize * 4;
        let mut body = vec![0u8; extra_len];
        sock.read_exact(&mut body).map_err(|e| e.to_string())?;

        let res_id_base = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
        let vendor_len = u16::from_le_bytes([body[16], body[17]]) as usize;
        let num_formats = body[21] as usize;
        let screen_off = 32 + ((vendor_len + 3) & !3) + num_formats * 8;
        let root_win = u32::from_le_bytes([
            body[screen_off],
            body[screen_off + 1],
            body[screen_off + 2],
            body[screen_off + 3],
        ]);
        let root_depth = body[screen_off + 38];

        let wid = res_id_base | 1;
        let gc = res_id_base | 2;

        // CreateWindow with Exposure | ButtonPress | ButtonRelease | PointerMotion | KeyPress
        let mut cw = Vec::with_capacity(36);
        cw.push(1);
        cw.push(root_depth);
        cw.extend_from_slice(&9u16.to_le_bytes());
        cw.extend_from_slice(&wid.to_le_bytes());
        cw.extend_from_slice(&root_win.to_le_bytes());
        cw.extend_from_slice(&100i16.to_le_bytes());
        cw.extend_from_slice(&100i16.to_le_bytes());
        cw.extend_from_slice(&(WIN_W as u16).to_le_bytes());
        cw.extend_from_slice(&(WIN_H as u16).to_le_bytes());
        cw.extend_from_slice(&0u16.to_le_bytes());
        cw.extend_from_slice(&1u16.to_le_bytes());
        cw.extend_from_slice(&0u32.to_le_bytes());
        cw.extend_from_slice(&0x0000_0800u32.to_le_bytes());
        let event_mask: u32 = (1 << 15) | (1 << 2) | (1 << 3) | (1 << 6) | (1 << 0);
        cw.extend_from_slice(&event_mask.to_le_bytes());
        sock.write_all(&cw).map_err(|e| e.to_string())?;

        // WM_NAME
        let title_bytes = format!("{} - Material 3 Expressive", app.title);
        let tlen = title_bytes.len();
        let pad = (4 - (tlen % 4)) % 4;
        let wlen = (24 + tlen + pad) / 4;
        let mut cp = Vec::with_capacity(wlen * 4);
        cp.push(18);
        cp.push(0);
        cp.extend_from_slice(&(wlen as u16).to_le_bytes());
        cp.extend_from_slice(&wid.to_le_bytes());
        cp.extend_from_slice(&39u32.to_le_bytes());
        cp.extend_from_slice(&31u32.to_le_bytes());
        cp.push(8);
        cp.extend_from_slice(&[0; 3]);
        cp.extend_from_slice(&(tlen as u32).to_le_bytes());
        cp.extend_from_slice(title_bytes.as_bytes());
        cp.resize(wlen * 4, 0);
        sock.write_all(&cp).map_err(|e| e.to_string())?;

        // CreateGC
        let mut cg = Vec::with_capacity(16);
        cg.push(55);
        cg.push(0);
        cg.extend_from_slice(&4u16.to_le_bytes());
        cg.extend_from_slice(&gc.to_le_bytes());
        cg.extend_from_slice(&wid.to_le_bytes());
        cg.extend_from_slice(&0u32.to_le_bytes());
        sock.write_all(&cg).map_err(|e| e.to_string())?;

        // MapWindow
        let mut mw = Vec::with_capacity(8);
        mw.push(8);
        mw.push(0);
        mw.extend_from_slice(&2u16.to_le_bytes());
        mw.extend_from_slice(&wid.to_le_bytes());
        sock.write_all(&mw).map_err(|e| e.to_string())?;

        let mut canvas = Canvas::new(WIN_W, WIN_H);
        let draw_frame = |s: &mut UnixStream, app: &mut GuiApp, canvas: &mut Canvas| -> Result<(), String> {
            app.render(canvas);
            let strip_h = 16usize;
            let mut y = 0usize;
            while y < WIN_H {
                let h = strip_h.min(WIN_H - y);
                let total_bytes = 24 + WIN_W * h * 4;
                let mut pkt = Vec::with_capacity(total_bytes);
                pkt.push(72);
                pkt.push(2);
                pkt.extend_from_slice(&((total_bytes / 4) as u16).to_le_bytes());
                pkt.extend_from_slice(&wid.to_le_bytes());
                pkt.extend_from_slice(&gc.to_le_bytes());
                pkt.extend_from_slice(&(WIN_W as u16).to_le_bytes());
                pkt.extend_from_slice(&(h as u16).to_le_bytes());
                pkt.extend_from_slice(&0i16.to_le_bytes());
                pkt.extend_from_slice(&(y as i16).to_le_bytes());
                pkt.push(0);
                pkt.push(root_depth);
                pkt.extend_from_slice(&[0, 0]);
                for row in y..y + h {
                    let base = row * WIN_W;
                    for px in &canvas.buf[base..base + WIN_W] {
                        pkt.extend_from_slice(&px.to_le_bytes());
                    }
                }
                s.write_all(&pkt).map_err(|e| e.to_string())?;
                y += h;
            }
            Ok(())
        };

        draw_frame(&mut sock, app, &mut canvas)?;
        let _ = sock.set_read_timeout(Some(Duration::from_millis(16)));

        let mut ev = [0u8; 32];
        loop {
            match sock.read_exact(&mut ev) {
                Ok(()) => {
                    let code = ev[0] & 0x7F;
                    match code {
                        12 => {
                            let _ = draw_frame(&mut sock, app, &mut canvas);
                        }
                        6 => {
                            app.mouse_x = i16::from_le_bytes([ev[24], ev[25]]) as i32;
                            app.mouse_y = i16::from_le_bytes([ev[26], ev[27]]) as i32;
                            app.needs_anim = true;
                        }
                        4 => {
                            let x = i16::from_le_bytes([ev[24], ev[25]]) as i32;
                            let y = i16::from_le_bytes([ev[26], ev[27]]) as i32;
                            app.handle_mouse_down(x, y);
                        }
                        5 => {
                            let x = i16::from_le_bytes([ev[24], ev[25]]) as i32;
                            let y = i16::from_le_bytes([ev[26], ev[27]]) as i32;
                            if let Some(act) = app.handle_mouse_up(x, y) {
                                if act == "browse" {
                                    app.focus = crate::m3_gui::FocusField::Input;
                                    app.logs = vec!["Type path directly into SOURCE box or pass file via CLI.".to_string()];
                                } else {
                                    action(app, &act);
                                }
                            }
                        }
                        2 => {
                            if ev[1] == 9 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    let _ = draw_frame(&mut sock, app, &mut canvas);
                }
                Err(ref e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                    if app.needs_anim {
                        let _ = draw_frame(&mut sock, app, &mut canvas);
                    }
                }
                Err(_) => break,
            }
        }
        Ok(())
    }
}
