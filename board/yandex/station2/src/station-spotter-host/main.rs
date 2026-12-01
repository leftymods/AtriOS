#![no_std]
#![no_main]

use core::ffi::{c_char, c_int, c_void};
use core::panic::PanicInfo;
use core::ptr;

const FRAME_BYTES: usize = 1024; // 512 mono S16 samples = 32 ms at 16 kHz.
const OUTPUT_CAPACITY: usize = 160;
const MODEL_DIR_ENV: &[u8] = b"ATRI_SPOTTER_MODEL_DIR\0";
const DEFAULT_MODEL_DIR: &[u8] = b"/usr/share/atrios/models/spotter/command\0";

#[repr(C)]
struct SpotterError {
    _opaque: [u8; 0],
}
#[repr(C)]
struct SpotterConf {
    _opaque: [u8; 0],
}
#[repr(C)]
struct Spotter {
    _opaque: [u8; 0],
}

#[link(name = "yandex_spotter")]
extern "C" {
    fn spotter_conf_read(dir: *const c_char, err: *mut *mut SpotterError) -> *mut SpotterConf;
    fn spotter_conf_free(conf: *mut SpotterConf, err: *mut *mut SpotterError);
    fn spotter_create(
        conf: *const SpotterConf,
        sample_rate: c_int,
        opt: *mut c_void,
        err: *mut *mut SpotterError,
    ) -> *mut Spotter;
    fn spotter_destroy(spotter: *mut Spotter, err: *mut *mut SpotterError);
    fn spotter_submit_raw_data(
        spotter: *mut Spotter,
        pcm: *const c_void,
        nbytes: usize,
        err: *mut *mut SpotterError,
    );
    fn spotter_get_next_event(
        spotter: *mut Spotter,
        err: *mut *mut SpotterError,
    ) -> c_int;
    fn spotter_get_current_phrase(
        spotter: *mut Spotter,
        err: *mut *mut SpotterError,
    ) -> *const c_char;
    fn is_hit_or_subhit_event(event: c_int) -> c_int;
}

extern "C" {
    fn getenv(name: *const c_char) -> *const c_char;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn exit(status: c_int) -> !;
}

static mut PCM: [u8; FRAME_BYTES] = [0; FRAME_BYTES];
static mut OUTPUT: [u8; OUTPUT_CAPACITY] = [0; OUTPUT_CAPACITY];

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    unsafe { exit(127) }
}

unsafe fn write_all(fd: c_int, mut data: *const u8, mut len: usize) -> bool {
    while len != 0 {
        let n = write(fd, data.cast(), len);
        if n <= 0 {
            return false;
        }
        data = data.add(n as usize);
        len -= n as usize;
    }
    true
}

unsafe fn emit_status(line: &[u8]) -> bool {
    write_all(1, line.as_ptr(), line.len())
}

unsafe fn emit_hit(phrase: *const c_char) -> bool {
    if phrase.is_null() {
        return true;
    }
    let out = ptr::addr_of_mut!(OUTPUT).cast::<u8>();
    let prefix = b"HIT ";
    ptr::copy_nonoverlapping(prefix.as_ptr(), out, prefix.len());
    let text = phrase.cast::<u8>();
    let mut n = 0usize;
    while n < OUTPUT_CAPACITY - prefix.len() - 1 && *text.add(n) != 0 {
        let b = *text.add(n);
        if b == b'\n' || b == b'\r' {
            break;
        }
        *out.add(prefix.len() + n) = b;
        n += 1;
    }
    *out.add(prefix.len() + n) = b'\n';
    write_all(1, out, prefix.len() + n + 1)
}

unsafe fn feed_and_drain(spotter: *mut Spotter, data: *const u8) -> bool {
    let mut err: *mut SpotterError = ptr::null_mut();
    spotter_submit_raw_data(spotter, data.cast(), FRAME_BYTES, &mut err);
    if !err.is_null() {
        let _ = emit_status(b"ERROR submit\n");
        return false;
    }

    loop {
        err = ptr::null_mut();
        let event = spotter_get_next_event(spotter, &mut err);
        if !err.is_null() {
            let _ = emit_status(b"ERROR event\n");
            return false;
        }
        // The station command model sets hit-at-peak subhit. Use the OEM
        // predicate so the ABI event numbers stay defined by the OEM runtime.
        if is_hit_or_subhit_event(event) != 0 {
            err = ptr::null_mut();
            let phrase = spotter_get_current_phrase(spotter, &mut err);
            if !err.is_null() || !emit_hit(phrase) {
                let _ = emit_status(b"ERROR phrase\n");
                return false;
            }
            continue;
        }
        if event == 0 || event == 4 || event == 7 || event == 9 {
            break;
        }
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn _start() -> ! {
    let mut err: *mut SpotterError = ptr::null_mut();
    let configured_model = getenv(MODEL_DIR_ENV.as_ptr().cast());
    let model_dir = if configured_model.is_null() {
        DEFAULT_MODEL_DIR.as_ptr().cast()
    } else {
        configured_model
    };
    let conf = spotter_conf_read(model_dir, &mut err);
    if conf.is_null() || !err.is_null() {
        let _ = emit_status(b"ERROR config\n");
        exit(2);
    }
    let spotter = spotter_create(conf, 16_000, ptr::null_mut(), &mut err);
    if spotter.is_null() || !err.is_null() {
        let mut cleanup_error: *mut SpotterError = ptr::null_mut();
        spotter_conf_free(conf, &mut cleanup_error);
        let _ = emit_status(b"ERROR create\n");
        exit(3);
    }
    if !emit_status(b"READY\n") {
        exit(4);
    }

    let input = ptr::addr_of_mut!(PCM).cast::<u8>();
    let mut filled = 0usize;
    loop {
        let n = read(0, input.add(filled).cast(), FRAME_BYTES - filled);
        if n == 0 {
            break;
        }
        if n < 0 {
            let _ = emit_status(b"ERROR read\n");
            break;
        }
        filled += n as usize;
        if filled == FRAME_BYTES {
            if !feed_and_drain(spotter, input) {
                break;
            }
            filled = 0;
        }
    }

    let mut cleanup_error: *mut SpotterError = ptr::null_mut();
    spotter_destroy(spotter, &mut cleanup_error);
    cleanup_error = ptr::null_mut();
    spotter_conf_free(conf, &mut cleanup_error);
    exit(0);
}
