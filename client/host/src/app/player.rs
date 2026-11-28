//! Play an audio file through the phone's own player, for a theme's sound
//! pack.
//!
//! On Android a `android.media.MediaPlayer` is made through JNI on a thread
//! of rekindle's, attached to the app's Java VM. On iOS an `AVAudioPlayer`
//! is made through the Objective-C runtime. The last few players are kept
//! alive until they are replaced, long enough for a notification sound.

use std::path::Path;

/// Players kept alive at once.
const KEEP: usize = 4;

/// Play `file`. False when the platform's player couldn't be reached; the
/// result of the playback itself is logged.
pub(crate) fn play(file: &Path) -> bool {
    let file = file.to_path_buf();
    std::thread::Builder::new()
        .name("rekindle-sound".into())
        .spawn(move || {
            if let Err(e) = imp::play(&file) {
                super::log(&format!("sounds: {}: {e}", file.display()));
            }
        })
        .is_ok()
}

#[cfg(target_os = "android")]
mod imp {
    //! JNI by hand: the function tables' slots are the JNI specification's.
    use std::ffi::{CString, c_char, c_void};
    use std::path::Path;
    use std::sync::Mutex;

    type Env = *mut *const *const c_void;
    type Vm = *mut *const *const c_void;

    /// Global refs to the players kept alive.
    static PLAYERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

    unsafe fn vm() -> Result<Vm, String> {
        type Created = unsafe extern "C" fn(*mut Vm, i32, *mut i32) -> i32;
        for lib in [c"libnativehelper.so", c"libart.so"] {
            let h = unsafe { libc::dlopen(lib.as_ptr(), libc::RTLD_NOW | libc::RTLD_NOLOAD) };
            let h = if h.is_null() {
                unsafe { libc::dlopen(lib.as_ptr(), libc::RTLD_NOW) }
            } else {
                h
            };
            if h.is_null() {
                continue;
            }
            let f = unsafe { libc::dlsym(h, c"JNI_GetCreatedJavaVMs".as_ptr()) };
            if f.is_null() {
                continue;
            }
            let f: Created = unsafe { std::mem::transmute(f) };
            let mut vm: Vm = std::ptr::null_mut();
            let mut n = 0;
            if unsafe { f(&raw mut vm, 1, &raw mut n) } == 0 && n > 0 {
                return Ok(vm);
            }
        }
        Err("no Java VM".into())
    }

    /// Slot `i` of a JNI function table.
    unsafe fn slot<T>(table: *mut *const *const c_void, i: usize) -> T {
        let f = unsafe { *(*table).add(i) };
        unsafe { std::mem::transmute_copy(&f) }
    }

    pub(super) fn play(file: &Path) -> Result<(), String> {
        unsafe {
            let vm = vm()?;
            let mut env: Env = std::ptr::null_mut();
            // AttachCurrentThreadAsDaemon.
            let attach: unsafe extern "C" fn(Vm, *mut Env, *mut c_void) -> i32 = slot(vm, 7);
            if attach(vm, &raw mut env, std::ptr::null_mut()) != 0 {
                return Err("can't attach to the Java VM".into());
            }
            let r = player(env, file);
            // ExceptionCheck is 228; clear whatever a call threw.
            let check: unsafe extern "C" fn(Env) -> u8 = slot(env, 228);
            if check(env) != 0 {
                let clear: unsafe extern "C" fn(Env) = slot(env, 17);
                clear(env);
            }
            let detach: unsafe extern "C" fn(Vm) -> i32 = slot(vm, 5);
            detach(vm);
            r
        }
    }

    unsafe fn player(env: Env, file: &Path) -> Result<(), String> {
        type Ptr = *mut c_void;
        unsafe {
            let find: unsafe extern "C" fn(Env, *const c_char) -> Ptr = slot(env, 6);
            let method: unsafe extern "C" fn(Env, Ptr, *const c_char, *const c_char) -> Ptr =
                slot(env, 33);
            let new_object: unsafe extern "C" fn(Env, Ptr, Ptr, *const u64) -> Ptr = slot(env, 30);
            let call_void: unsafe extern "C" fn(Env, Ptr, Ptr, *const u64) = slot(env, 63);
            let string: unsafe extern "C" fn(Env, *const c_char) -> Ptr = slot(env, 167);
            let global: unsafe extern "C" fn(Env, Ptr) -> Ptr = slot(env, 21);
            let drop_global: unsafe extern "C" fn(Env, Ptr) = slot(env, 22);
            let check: unsafe extern "C" fn(Env) -> u8 = slot(env, 228);
            let threw = |what: &str| -> Result<(), String> {
                if check(env) != 0 {
                    return Err(format!("MediaPlayer.{what} threw"));
                }
                Ok(())
            };
            let class = find(env, c"android/media/MediaPlayer".as_ptr());
            if class.is_null() {
                return Err("no android.media.MediaPlayer".into());
            }
            let m = |name: &std::ffi::CStr, sig: &std::ffi::CStr| {
                method(env, class, name.as_ptr(), sig.as_ptr())
            };
            let init = m(c"<init>", c"()V");
            let source = m(c"setDataSource", c"(Ljava/lang/String;)V");
            let prepare = m(c"prepare", c"()V");
            let start = m(c"start", c"()V");
            let release = m(c"release", c"()V");
            if [init, source, prepare, start, release]
                .iter()
                .any(|p| p.is_null())
            {
                return Err("MediaPlayer has no such method".into());
            }
            let p = new_object(env, class, init, std::ptr::null());
            threw("<init>")?;
            let path =
                CString::new(file.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
            let s = string(env, path.as_ptr());
            call_void(env, p, source, [s as u64].as_ptr());
            threw("setDataSource")?;
            call_void(env, p, prepare, std::ptr::null());
            threw("prepare")?;
            call_void(env, p, start, std::ptr::null());
            threw("start")?;
            let mut keep = PLAYERS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            keep.push(global(env, p) as usize);
            while keep.len() > super::KEEP {
                let old = keep.remove(0) as Ptr;
                call_void(env, old, release, std::ptr::null());
                drop_global(env, old);
            }
            Ok(())
        }
    }
}

#[cfg(target_os = "ios")]
mod imp {
    //! `AVAudioPlayer` through the Objective-C runtime.
    use std::ffi::{CString, c_char, c_void};
    use std::path::Path;
    use std::sync::Mutex;

    type Id = *mut c_void;
    type Sel = *const c_void;

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
        fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    }

    /// The players kept alive, retained.
    static PLAYERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

    fn sel(name: &std::ffi::CStr) -> Sel {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    pub(super) fn play(file: &Path) -> Result<(), String> {
        unsafe {
            dlopen(
                c"/System/Library/Frameworks/AVFoundation.framework/AVFoundation".as_ptr(),
                2,
            );
            let send0: unsafe extern "C" fn(Id, Sel) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let send1: unsafe extern "C" fn(Id, Sel, *const c_void) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let send2: unsafe extern "C" fn(Id, Sel, Id, *mut Id) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let class = objc_getClass(c"AVAudioPlayer".as_ptr());
            if class.is_null() {
                return Err("no AVAudioPlayer".into());
            }
            let path =
                CString::new(file.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
            let s = send1(
                objc_getClass(c"NSString".as_ptr()),
                sel(c"stringWithUTF8String:"),
                path.as_ptr().cast(),
            );
            let url = send1(
                objc_getClass(c"NSURL".as_ptr()),
                sel(c"fileURLWithPath:"),
                s.cast_const(),
            );
            let mut error: Id = std::ptr::null_mut();
            let p = send0(class, sel(c"alloc"));
            let p = send2(p, sel(c"initWithContentsOfURL:error:"), url, &raw mut error);
            if p.is_null() {
                return Err("AVAudioPlayer can't read it".into());
            }
            send0(p, sel(c"prepareToPlay"));
            send0(p, sel(c"play"));
            let mut keep = PLAYERS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            keep.push(p as usize);
            while keep.len() > super::KEEP {
                send0(keep.remove(0) as Id, sel(c"release"));
            }
            Ok(())
        }
    }
}
