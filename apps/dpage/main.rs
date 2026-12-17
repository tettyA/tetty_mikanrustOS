#![no_std]
#![no_main]

use core::ffi::{c_char, CStr};
use core::panic::PanicInfo;
use syscall::{exit, print, print_i64, sys_demand_pages, sys_open_file, sys_read_file, O_RDONLY};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}

/// 文字列ポインタを整数へ変換 (atoi 相当)
unsafe fn atoi(mut s: *const u8) -> i32 {
    let mut v = 0i32;
    while *s != 0 {
        let c = *s;
        if c >= b'0' && c <= b'9' {
            v = v * 10 + (c - b'0') as i32;
        } else {
            break;
        }
        s = s.add(1);
    }
    v
}

/// 1 バイトを 2 桁の 16 進数で表示する
fn print_hex_u8(val: u8) {
    let hex = b"0123456789abcdef";
    let buf = [hex[(val >> 4) as usize], hex[(val & 0x0f) as usize]];
    if let Ok(s) = core::str::from_utf8(&buf) {
        print(s);
    }
}

#[no_mangle]
pub unsafe extern "C" fn main(argc: i32, argv: *const *const u8) -> ! {
    let mut filename = "/memmap";
    let mut ch: u8 = b'\n';
    if argc >= 3 {
        if let Ok(s) = CStr::from_ptr(*argv.add(1) as *const c_char).to_str() {
            filename = s;
        }
        ch = atoi(*argv.add(2)) as u8;
    }

    let res = sys_open_file(filename, O_RDONLY);
    if res.error != 0 {
        print("failed to open ");
        print(filename);
        print("\n");
        exit(1);
    }
    let fd = res.value as i32;

    // まず 1 ページ分だけデマンドページング領域を確保
    let mut dp = sys_demand_pages(1, 0);
    if dp.error != 0 {
        exit(1);
    }
    let buf0 = dp.value as *mut u8;
    let mut buf = buf0;

    // 4096 バイトずつ読み込み、ページが足りなくなったら追加で要求する
    let mut total: usize = 0;
    loop {
        let rd = sys_read_file(fd, buf, 4096);
        if rd.error != 0 {
            exit(1);
        }
        let n = rd.value as usize;
        total += n;
        if n < 4096 {
            break;
        }
        dp = sys_demand_pages(1, 0);
        if dp.error != 0 {
            exit(1);
        }
        buf = buf.add(4096);
    }

    print("size of ");
    print(filename);
    print(" = ");
    print_i64(total as i64);
    print(" bytes\n");

    // 読み込んだ領域を先頭から走査し、指定文字の出現回数を数える
    let data = core::slice::from_raw_parts(buf0, total);
    let mut num: usize = 0;
    for &b in data {
        if b == ch {
            num += 1;
        }
    }

    print("the number of '");
    let ch_buf = [ch];
    if let Ok(s) = core::str::from_utf8(&ch_buf) {
        print(s);
    }
    print("' (0x");
    print_hex_u8(ch);
    print(") = ");
    print_i64(num as i64);
    print("\n");

    exit(0);
}
