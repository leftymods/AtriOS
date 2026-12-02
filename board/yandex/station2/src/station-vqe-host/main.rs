#![no_std]
#![no_main]

use core::ffi::{c_char, c_int, c_void};
use core::panic::PanicInfo;
use core::ptr;

const MICS: usize = 7;
const SPKS: usize = 6;
const FRAME: usize = 1024; // 64 ms at 16 kHz
const IN_MICS_BYTES: usize = MICS * FRAME * 4; // 28672 B interleaved f32
const IN_REF_BYTES: usize = FRAME * 4; // 4096 B mono f32
const OUT_DUAL_BYTES: usize = FRAME * 2 * 2; // 4096 B interleaved (vqe, vqe_bnr) i16

const CH_VQE: c_int = 6;
const CH_VQE_BNR: c_int = 8;

const PRESET_ENV: &[u8] = b"ATRI_VQE_PRESET\0";
const DEFAULT_PRESET: &[u8] = b"yandexstation_2_rev1\0";

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    unsafe { exit(127) }
}

#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

#[link(name = "yandex_vqe")]
extern "C" {
    fn YandexVqeC_Config_CreateFromPreset(
        name: *const c_char,
        out_cfg: *mut *mut c_void,
    ) -> *mut c_void;
    fn YandexVqeC_Config_Free(cfg: *mut c_void);
    fn YandexVqeC_Create(cfg: *const c_void, out_vqe: *mut *mut c_void) -> *mut c_void;
    fn YandexVqeC_Free(vqe: *mut c_void);
    fn YandexVqeC_Process(
        vqe: *mut c_void,
        mics: *const f32,
        mic_len: usize,
        spks: *const f32,
        spk_len: usize,
    ) -> *mut c_void;
    fn YandexVqeC_GetOutputChannelData(
        vqe: *mut c_void,
        ch_type: c_int,
        ch_idx: usize,
        out_data: *mut *const f32,
        out_len: *mut usize,
    ) -> *mut c_void;
    fn YandexVqeC_Error_Free(err: *mut c_void);
}

extern "C" {
    fn getenv(name: *const c_char) -> *const c_char;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn exit(status: c_int) -> !;
}

static mut IN_MICS: [f32; MICS * FRAME] = [0.0; MICS * FRAME];
static mut IN_REF: [f32; FRAME] = [0.0; FRAME];
static mut SPK_BUF: [f32; SPKS * FRAME] = [0.0; SPKS * FRAME];
static mut OUT_DUAL: [i16; FRAME * 2] = [0; FRAME * 2];

unsafe fn read_exact(fd: c_int, mut dst: *mut u8, mut len: usize) -> bool {
    while len != 0 {
        let n = read(fd, dst.cast(), len);
        if n <= 0 {
            return false;
        }
        dst = dst.add(n as usize);
        len -= n as usize;
    }
    true
}

unsafe fn write_all(fd: c_int, mut src: *const u8, mut len: usize) -> bool {
    while len != 0 {
        let n = write(fd, src.cast(), len);
        if n <= 0 {
            return false;
        }
        src = src.add(n as usize);
        len -= n as usize;
    }
    true
}

#[inline(always)]
fn f32_to_i16(x: f32) -> i16 {
    let mut s = x * 32767.0;
    if s > 32767.0 {
        s = 32767.0;
    } else if s < -32768.0 {
        s = -32768.0;
    }
    s as i16
}

#[no_mangle]
pub unsafe extern "C" fn _start() -> ! {
    let env_preset = getenv(PRESET_ENV.as_ptr().cast());
    let preset = if env_preset.is_null() {
        DEFAULT_PRESET.as_ptr().cast()
    } else {
        env_preset
    };

    let mut cfg: *mut c_void = ptr::null_mut();
    let err = YandexVqeC_Config_CreateFromPreset(preset, &mut cfg);
    if !err.is_null() || cfg.is_null() {
        if !err.is_null() {
            YandexVqeC_Error_Free(err);
        }
        let _ = write_all(1, b"ERROR config\n".as_ptr(), 13);
        exit(2);
    }

    let mut vqe: *mut c_void = ptr::null_mut();
    let err = YandexVqeC_Create(cfg, &mut vqe);
    if !err.is_null() || vqe.is_null() {
        if !err.is_null() {
            YandexVqeC_Error_Free(err);
        }
        YandexVqeC_Config_Free(cfg);
        let _ = write_all(1, b"ERROR create\n".as_ptr(), 13);
        exit(3);
    }

    if !write_all(1, b"READY\n".as_ptr(), 6) {
        YandexVqeC_Free(vqe);
        YandexVqeC_Config_Free(cfg);
        exit(4);
    }

    let mics = ptr::addr_of_mut!(IN_MICS).cast::<f32>();
    let rref = ptr::addr_of_mut!(IN_REF).cast::<f32>();
    let spks = ptr::addr_of_mut!(SPK_BUF).cast::<f32>();
    let out = ptr::addr_of_mut!(OUT_DUAL).cast::<i16>();

    loop {
        if !read_exact(0, mics.cast::<u8>(), IN_MICS_BYTES) {
            break;
        }
        if !read_exact(0, rref.cast::<u8>(), IN_REF_BYTES) {
            break;
        }

        // Map mono speaker reference into HW feedback channels 0 & 1 of yandexstation_2_rev1.
        let mut s = 0usize;
        while s < FRAME {
            let rv = *rref.add(s);
            let base = s * SPKS;
            *spks.add(base) = rv;
            *spks.add(base + 1) = rv;
            *spks.add(base + 2) = 0.0;
            *spks.add(base + 3) = 0.0;
            *spks.add(base + 4) = 0.0;
            *spks.add(base + 5) = 0.0;
            s += 1;
        }

        let err = YandexVqeC_Process(vqe, mics, MICS * FRAME, spks, SPKS * FRAME);
        if !err.is_null() {
            YandexVqeC_Error_Free(err);
            break;
        }

        let mut vqe_ptr: *const f32 = ptr::null();
        let mut vqe_len: usize = 0;
        let err = YandexVqeC_GetOutputChannelData(vqe, CH_VQE, 0, &mut vqe_ptr, &mut vqe_len);
        if !err.is_null() || vqe_ptr.is_null() || vqe_len < FRAME {
            if !err.is_null() {
                YandexVqeC_Error_Free(err);
            }
            break;
        }

        let mut bnr_ptr: *const f32 = ptr::null();
        let mut bnr_len: usize = 0;
        let err = YandexVqeC_GetOutputChannelData(vqe, CH_VQE_BNR, 0, &mut bnr_ptr, &mut bnr_len);
        if !err.is_null() || bnr_ptr.is_null() || bnr_len < FRAME {
            if !err.is_null() {
                YandexVqeC_Error_Free(err);
            }
            bnr_ptr = vqe_ptr;
        }

        let mut i = 0usize;
        while i < FRAME {
            *out.add(i * 2) = f32_to_i16(*vqe_ptr.add(i));
            *out.add(i * 2 + 1) = f32_to_i16(*bnr_ptr.add(i));
            i += 1;
        }

        if !write_all(1, out.cast::<u8>(), OUT_DUAL_BYTES) {
            break;
        }
    }

    YandexVqeC_Free(vqe);
    YandexVqeC_Config_Free(cfg);
    exit(0);
}
