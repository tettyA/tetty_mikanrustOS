#![no_std]
#![allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPushArgs {
    pub modifier: u8,
    pub keycode: u8,
    pub ascii: u8,
    pub press: i32,
}
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerArgs {
    pub timeout: u64,
    pub value: i32,
}
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseButtonArgs {
    pub x: i32,
    pub y: i32,
    pub press: i32, // 1: press, 0: release
    pub button: i32,
}
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseMoveArgs {
    pub x: i32,
    pub y: i32,
    pub dx: i32,
    pub dy: i32,
    pub buttons: u8,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub union AppEventArgs {
    pub mouse_move: MouseMoveArgs,
    pub mouse_button: MouseButtonArgs,
    pub timer: TimerArgs,
    pub keypush: KeyPushArgs,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyscallResult {
    pub value: u64,
    pub error: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AppEvent {
    pub event_type: u32,
    pub arg: AppEventArgs,
}
impl AppEvent {
    pub const fn empty() -> Self {
        Self {
            event_type: 0,
            arg: AppEventArgs {
                mouse_move: MouseMoveArgs {
                    x: 0,
                    y: 0,
                    dx: 0,
                    dy: 0,
                    buttons: 0,
                },
            },
        }
    }
}
pub mod app_event {
    pub const QUIT: u32 = 0;
    pub const MOUSE_MOVE: u32 = 1;
    pub const MOUSE_BUTTON: u32 = 2;
    pub const TIMER_TIMEOUT: u32 = 3;
    pub const KEY_PUSH: u32 = 4;
}
pub const TIMER_ONESHOT_REL: u32 = 1;
pub const TIMER_ONESHOT_ABS: u32 = 0;
pub const LAYER_NO_REDRAW: u64 = 0x0000_0001_0000_0000;
pub const O_RDONLY: i32 = 0;
pub const O_WRONLY: i32 = 1;
pub const O_RDWR: i32 = 2;
pub const O_CREAT: i32 = 0x0200;
/// システムコール 0x80000000: ログ文字列出力
pub fn sys_log_string(level: u64, message: *const u8) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_0000u32,
            in("rdi") level,
            in("rsi") message,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}

/// システムコール 0x80000001: ターミナルへ文字列出力 (PutString)
pub fn sys_put_string(fd: u64, buf: *const u8, len: usize) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_0001u32,
            in("rdi") fd,
            in("rsi") buf,
            in("rdx") len as u64,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}

/// システムコール 0x80000002: アプリケーション終了 (Exit)
fn sys_exit(exit_code: i32) -> ! {
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_0002u32,
            in("rdi") exit_code as u64,
            options(noreturn),
        );
    }
}

/// システムコール 0x80000004: ウィンドウに文字列を描画 (WinWriteString)
pub fn sys_win_write_string(
    layer_id_flags: u64,
    x: i32,
    y: i32,
    color: u32,
    s: &str,
) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    // 文字列を NUL 終端にして渡すため一時バッファにコピー
    let mut buf = [0u8; 1024];
    let len = s.len().min(1023);
    buf[..len].copy_from_slice(&s.as_bytes()[..len]);
    buf[len] = 0;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_0004u32,
            in("rdi") layer_id_flags,
            in("rsi") x as u64,
            in("rdx") y as u64,
            in("r10") color as u64,
            in("r8") buf.as_ptr(),
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}

pub fn sys_open_window(w: usize, h: usize, x: i32, y: i32, title: &str) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;

    let mut title_buf = [0u8; 128];
    let len = title.len().min(127);

    title_buf[..len].copy_from_slice(&title.as_bytes()[..len]);
    title_buf[len] = 0;

    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_0003u32,
            in("rdi") w as u64,
            in("rsi") h as u64,
            in("rdx") x as u64,
            in("r10") y as u64,
            in("r8") title_buf.as_ptr(),
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }

    SyscallResult { value, error }
}

/// 文字列を標準出力 (fd=1) に出力するラッパー
pub fn print(s: &str) {
    sys_put_string(1, s.as_ptr(), s.len());
}

/// 整数 (i64) を文字列に変換して標準出力に出力するラッパー
pub fn print_i64(mut val: i64) {
    if val == 0 {
        print("0");
        return;
    }
    let mut buf = [0u8; 32];
    let mut i = buf.len();
    let neg = val < 0;
    if neg {
        val = -val;
    }
    while val > 0 {
        i -= 1;
        buf[i] = b'0' + (val % 10) as u8;
        val /= 10;
    }
    if neg {
        i -= 1;
        buf[i] = b'-';
    }
    let s = unsafe { core::str::from_utf8_unchecked(&buf[i..]) };
    print(s);
}

/// システムコール 0x80000005: ウィンドウに矩形を描画 (WinFillRectangle)
pub fn sys_win_fill_rectangle(
    layer_id_flags: u64,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: u32,
) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_0005u32,
            in("rdi") layer_id_flags,
            in("rsi") x as u64,
            in("rdx") y as u64,
            in("r10") w as u64,
            in("r8") h as u64,
            in("r9") color as u64,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}
/// システムコール 0x80000006: 現在のタイマ値 (tick) と周波数を取得 (GetCurrentTick)
/// 戻り値: SyscallResult { value: 現在のtick値, error: タイマ周波数(Hz) }
pub fn sys_get_current_tick() -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_0006u32,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}
/// システムコール 0x80000007: ウィンドウを再描画 (WinRedraw)
pub fn sys_win_redraw(layer_id_flags: u64) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_0007u32,
            in("rdi") layer_id_flags,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}
/// 終了コードを指定してプロセスを終了する。
pub fn exit(exit_code: i32) -> ! {
    sys_exit(exit_code);
}

/// システムコール 0x80000008: ウィンドウに線を描画 (WinDrawLine)
pub fn sys_win_draw_line(
    layer_id_flags: u64,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    color: u32,
) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_0008u32,
            in("rdi") layer_id_flags,
            in("rsi") x0 as u64,
            in("rdx") y0 as u64,
            in("r10") x1 as u64,
            in("r8") y1 as u64,
            in("r9") color as u64,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}
/// システムコール 0x80000009: ウィンドウを閉じる (CloseWindow)
pub fn sys_close_window(layer_id_flags: u64) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_0009u32,
            in("rdi") layer_id_flags,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}
/// システムコール 0x8000000a: イベント読み込み (ReadEvent)
pub fn sys_read_event(events: *mut AppEvent, len: usize) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_000au32,
            in("rdi") events as u64,
            in("rsi") len as u64,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}
/// システムコール 0x8000000b: タイマ作成 (CreateTimer) (osbook_day23c)
pub fn sys_create_timer(mode: u32, timer_value: i32, timeout_ms: u64) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_000bu32,
            in("rdi") mode as u64,
            in("rsi") timer_value as u64,
            in("rdx") timeout_ms,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}

/// システムコール 0x8000000c: ファイルを開く (OpenFile)
pub fn sys_open_file(path: &str, flags: i32) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    let mut buf = [0u8; 1024];
    let len = path.len().min(1023);
    buf[..len].copy_from_slice(&path.as_bytes()[..len]);
    buf[len] = 0;

    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_000cu32,
            in("rdi") buf.as_ptr(),
            in("rsi") flags as u64,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}

/// システムコール 0x8000000d: ファイルから読み込む (ReadFile)
pub fn sys_read_file(fd: i32, buf: *mut u8, count: usize) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_000du32,
            in("rdi") fd as u64,
            in("rsi") buf,
            in("rdx") count as u64,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}

// システムコール 0x8000000e: デマンドページング領域の要求 (DemandPages)
pub fn sys_demand_pages(num_pages: usize, flags: i32) -> SyscallResult {
    let mut value: u64;
    let mut error: i32;
    unsafe {
        core::arch::asm!(
            "syscall",
            in("eax") 0x8000_000eu32,
            in("rdi") num_pages as u64,
            in("rsi") flags as u64,
            out("rcx") _,
            out("r11") _,
            lateout("rax") value,
            lateout("rdx") error,
            clobber_abi("C"),
        );
    }
    SyscallResult { value, error }
}
