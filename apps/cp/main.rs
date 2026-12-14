#![no_std]
#![no_main]

use core::ffi::{c_char, CStr};
use core::panic::PanicInfo;
use syscall::{
    exit, print, sys_open_file, sys_put_string, sys_read_file, O_CREAT, O_RDONLY, O_WRONLY,
};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}

#[no_mangle]
pub unsafe extern "C" fn main(argc: i32, argv: *const *const u8) -> ! {
    let prog = if argc >= 1 {
        CStr::from_ptr(*argv as *const c_char)
            .to_str()
            .unwrap_or("cp")
    } else {
        "cp"
    };

    if argc < 3 {
        print("Usage: ");
        print(prog);
        print(" <src> <dest>\n");
        exit(1);
    }

    let src = match CStr::from_ptr(*argv.add(1) as *const c_char).to_str() {
        Ok(s) => s,
        Err(_) => {
            print("invalid src path\n");
            exit(1);
        }
    };
    let dest = match CStr::from_ptr(*argv.add(2) as *const c_char).to_str() {
        Ok(s) => s,
        Err(_) => {
            print("invalid dest path\n");
            exit(1);
        }
    };

    let res_src = sys_open_file(src, O_RDONLY);
    if res_src.error != 0 {
        print("failed to open for read: ");
        print(src);
        print("\n");
        exit(1);
    }
    let fd_src = res_src.value as i32;

    let res_dest = sys_open_file(dest, O_WRONLY | O_CREAT);
    if res_dest.error != 0 {
        print("failed to open for write: ");
        print(dest);
        print("\n");
        exit(1);
    }
    let fd_dest = res_dest.value as i32;

    let mut buf = [0u8; 256];
    loop {
        let rd = sys_read_file(fd_src, buf.as_mut_ptr(), buf.len());
        if rd.error != 0 || rd.value == 0 {
            break;
        }
        let bytes = rd.value as usize;
        let wr = sys_put_string(fd_dest as u64, buf.as_ptr(), bytes);
        if wr.error != 0 || wr.value as usize != bytes {
            print("failed to write to ");
            print(dest);
            print("\n");
            exit(1);
        }
    }

    exit(0);
}
