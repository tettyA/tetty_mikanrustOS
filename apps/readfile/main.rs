#![no_std]
#![no_main]

use core::ffi::{c_char, CStr};
use core::panic::PanicInfo;
use syscall::{exit, print, sys_open_file, sys_read_file, O_RDONLY};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}

/// 改行または EOF まで最大 buf.len() バイト読み込む（C の fgets 相当）
fn read_line(fd: i32, buf: &mut [u8]) -> Option<usize> {
    let mut len = 0;
    while len < buf.len() {
        let mut byte = 0u8;
        let res = sys_read_file(fd, &mut byte, 1);
        if res.error != 0 || res.value == 0 {
            break;
        }
        buf[len] = byte;
        len += 1;
        if byte == b'\n' {
            break;
        }
    }
    if len == 0 {
        None
    } else {
        Some(len)
    }
}

#[no_mangle]
pub unsafe extern "C" fn main(argc: i32, argv: *const *const u8) -> ! {
    let path = if argc >= 2 {
        CStr::from_ptr(*argv.add(1) as *const c_char)
            .to_str()
            .unwrap_or("/memmap")
    } else {
        "/memmap"
    };

    let res = sys_open_file(path, O_RDONLY);
    if res.error != 0 {
        print("failed to open: ");
        print(path);
        print("\n");
        exit(1);
    }
    let fd = res.value as i32;

    let mut line = [0u8; 256];
    for _ in 0..3 {
        let Some(len) = read_line(fd, &mut line) else {
            print("failed to get a line\n");
            exit(1);
        };
        if let Ok(s) = core::str::from_utf8(&line[..len]) {
            print(s);
        }
    }
    print("----\n");
    exit(0);
}
