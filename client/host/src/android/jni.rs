//! JNI by hand, for the host's calls into the platform's Java on a thread
//! the VM already knows (the main thread). The function tables' slots are
//! the JNI specification's.
#![expect(
    clippy::undocumented_unsafe_blocks,
    reason = "every block calls a slot of the env's or the VM's own JNI table with the argument types the JNI specification gives that slot"
)]

use std::ffi::{CStr, CString, c_char, c_void};

/// A local or global reference.
pub(crate) type Obj = *mut c_void;
type Table = *mut *const *const c_void;

/// A `jvalue`: an object, an `int` or a `boolean` in its low bytes.
pub(crate) fn obj(o: Obj) -> u64 {
    o as u64
}

pub(crate) fn int(i: i32) -> u64 {
    u64::from(i.cast_unsigned())
}

pub(crate) fn boolean(b: bool) -> u64 {
    u64::from(b)
}

/// The calling thread's JNI environment.
pub(crate) struct Env(Table);

impl Env {
    /// The env of the calling thread, when the VM knows the thread.
    pub(crate) fn current() -> Option<Env> {
        type Created = unsafe extern "C" fn(*mut Table, i32, *mut i32) -> i32;
        for lib in [c"libnativehelper.so", c"libart.so"] {
            // SAFETY: a library the process already has, looked up by name.
            let f = unsafe {
                let h = libc::dlopen(lib.as_ptr(), libc::RTLD_NOW | libc::RTLD_NOLOAD);
                if h.is_null() {
                    continue;
                }
                libc::dlsym(h, c"JNI_GetCreatedJavaVMs".as_ptr())
            };
            if f.is_null() {
                continue;
            }
            // SAFETY: the symbol has the JNI invocation API's signature.
            let f: Created = unsafe { std::mem::transmute(f) };
            let mut vm: Table = std::ptr::null_mut();
            let mut n = 0;
            // SAFETY: room for one VM.
            if unsafe { f(&raw mut vm, 1, &raw mut n) } != 0 || n == 0 {
                continue;
            }
            let mut env: Table = std::ptr::null_mut();
            // SAFETY: GetEnv, slot 6 of the invoke interface; JNI 1.6.
            let get: unsafe extern "C" fn(Table, *mut Table, i32) -> i32 = unsafe { slot(vm, 6) };
            if unsafe { get(vm, &raw mut env, 0x0001_0006) } == 0 && !env.is_null() {
                return Some(Env(env));
            }
        }
        None
    }

    /// Slot `i` of the env's function table.
    unsafe fn f<T>(&self, i: usize) -> T {
        unsafe { slot(self.0, i) }
    }

    /// True if a call threw, and clears it.
    pub(crate) fn threw(&self) -> bool {
        unsafe {
            let check: unsafe extern "C" fn(Table) -> u8 = self.f(228);
            if check(self.0) == 0 {
                return false;
            }
            let clear: unsafe extern "C" fn(Table) = self.f(17);
            clear(self.0);
        }
        true
    }

    /// Run `body` in a local frame of `n` references, so the references it
    /// makes are freed when it returns.
    pub(crate) fn frame<T>(&self, n: i32, body: impl FnOnce() -> T) -> T {
        unsafe {
            let push: unsafe extern "C" fn(Table, i32) -> i32 = self.f(19);
            push(self.0, n);
        }
        let out = body();
        unsafe {
            let pop: unsafe extern "C" fn(Table, Obj) -> Obj = self.f(20);
            pop(self.0, std::ptr::null_mut());
        }
        out
    }

    /// A class the boot class loader has: the platform's and Java's.
    pub(crate) fn class(&self, name: &CStr) -> Option<Obj> {
        let find: unsafe extern "C" fn(Table, *const c_char) -> Obj = unsafe { self.f(6) };
        let c = unsafe { find(self.0, name.as_ptr()) };
        (!self.threw() && !c.is_null()).then_some(c)
    }

    pub(crate) fn method(&self, class: Obj, name: &CStr, sig: &CStr) -> Option<Obj> {
        let get: unsafe extern "C" fn(Table, Obj, *const c_char, *const c_char) -> Obj =
            unsafe { self.f(33) };
        let m = unsafe { get(self.0, class, name.as_ptr(), sig.as_ptr()) };
        (!self.threw() && !m.is_null()).then_some(m)
    }

    /// The method id of a `java.lang.reflect.Method`.
    pub(crate) fn method_id(&self, method: Obj) -> Obj {
        let from: unsafe extern "C" fn(Table, Obj) -> Obj = unsafe { self.f(7) };
        unsafe { from(self.0, method) }
    }

    pub(crate) fn static_method(&self, class: Obj, name: &CStr, sig: &CStr) -> Option<Obj> {
        let get: unsafe extern "C" fn(Table, Obj, *const c_char, *const c_char) -> Obj =
            unsafe { self.f(113) };
        let m = unsafe { get(self.0, class, name.as_ptr(), sig.as_ptr()) };
        (!self.threw() && !m.is_null()).then_some(m)
    }

    /// `new class(args)` by its constructor `sig`.
    pub(crate) fn construct(&self, class: Obj, sig: &CStr, args: &[u64]) -> Option<Obj> {
        let ctor = self.method(class, c"<init>", sig)?;
        let new: unsafe extern "C" fn(Table, Obj, Obj, *const u64) -> Obj = unsafe { self.f(30) };
        let o = unsafe { new(self.0, class, ctor, args.as_ptr()) };
        (!self.threw() && !o.is_null()).then_some(o)
    }

    /// An object method's result; `None` for null or a throw.
    pub(crate) fn call(&self, o: Obj, m: Obj, args: &[u64]) -> Option<Obj> {
        let call: unsafe extern "C" fn(Table, Obj, Obj, *const u64) -> Obj = unsafe { self.f(36) };
        let r = unsafe { call(self.0, o, m, args.as_ptr()) };
        (!self.threw() && !r.is_null()).then_some(r)
    }

    /// A `boolean` method's result; `None` for a throw.
    pub(crate) fn call_bool(&self, o: Obj, m: Obj, args: &[u64]) -> Option<bool> {
        let call: unsafe extern "C" fn(Table, Obj, Obj, *const u64) -> u8 = unsafe { self.f(39) };
        let r = unsafe { call(self.0, o, m, args.as_ptr()) };
        (!self.threw()).then_some(r != 0)
    }

    /// A `float` method's result; `None` for a throw.
    pub(crate) fn call_float(&self, o: Obj, m: Obj, args: &[u64]) -> Option<f32> {
        let call: unsafe extern "C" fn(Table, Obj, Obj, *const u64) -> f32 = unsafe { self.f(57) };
        let r = unsafe { call(self.0, o, m, args.as_ptr()) };
        (!self.threw()).then_some(r)
    }

    /// An `int` method's result; `None` for a throw.
    pub(crate) fn call_int(&self, o: Obj, m: Obj, args: &[u64]) -> Option<i32> {
        let call: unsafe extern "C" fn(Table, Obj, Obj, *const u64) -> i32 = unsafe { self.f(51) };
        let r = unsafe { call(self.0, o, m, args.as_ptr()) };
        (!self.threw()).then_some(r)
    }

    /// A `void` method; false for a throw.
    pub(crate) fn call_void(&self, o: Obj, m: Obj, args: &[u64]) -> bool {
        let call: unsafe extern "C" fn(Table, Obj, Obj, *const u64) = unsafe { self.f(63) };
        unsafe { call(self.0, o, m, args.as_ptr()) };
        !self.threw()
    }

    /// A static method's result; `None` for null or a throw.
    pub(crate) fn call_static(&self, class: Obj, m: Obj, args: &[u64]) -> Option<Obj> {
        let call: unsafe extern "C" fn(Table, Obj, Obj, *const u64) -> Obj = unsafe { self.f(116) };
        let r = unsafe { call(self.0, class, m, args.as_ptr()) };
        (!self.threw() && !r.is_null()).then_some(r)
    }

    /// A static field's value; `None` for null.
    pub(crate) fn static_field(&self, class: Obj, name: &CStr, sig: &CStr) -> Option<Obj> {
        let id: unsafe extern "C" fn(Table, Obj, *const c_char, *const c_char) -> Obj =
            unsafe { self.f(144) };
        let f = unsafe { id(self.0, class, name.as_ptr(), sig.as_ptr()) };
        if self.threw() || f.is_null() {
            return None;
        }
        let get: unsafe extern "C" fn(Table, Obj, Obj) -> Obj = unsafe { self.f(145) };
        let v = unsafe { get(self.0, class, f) };
        (!v.is_null()).then_some(v)
    }

    /// A `float` field's value; `None` when the class has no such field.
    pub(crate) fn field_float(&self, o: Obj, class: Obj, name: &CStr) -> Option<f32> {
        let id: unsafe extern "C" fn(Table, Obj, *const c_char, *const c_char) -> Obj =
            unsafe { self.f(94) };
        let f = unsafe { id(self.0, class, name.as_ptr(), c"F".as_ptr()) };
        if self.threw() || f.is_null() {
            return None;
        }
        let get: unsafe extern "C" fn(Table, Obj, Obj) -> f32 = unsafe { self.f(102) };
        Some(unsafe { get(self.0, o, f) })
    }

    /// A new `int[]` of `n` zeros.
    pub(crate) fn int_array(&self, n: i32) -> Option<Obj> {
        let new: unsafe extern "C" fn(Table, i32) -> Obj = unsafe { self.f(179) };
        let a = unsafe { new(self.0, n) };
        (!self.threw() && !a.is_null()).then_some(a)
    }

    /// The first `N` elements of an `int[]`.
    pub(crate) fn ints<const N: usize>(&self, array: Obj) -> [i32; N] {
        let mut out = [0i32; N];
        let get: unsafe extern "C" fn(Table, Obj, i32, i32, *mut i32) = unsafe { self.f(203) };
        unsafe { get(self.0, array, 0, N as i32, out.as_mut_ptr()) };
        self.threw();
        out
    }

    /// A static `int` field's value.
    pub(crate) fn static_int(&self, class: Obj, name: &CStr) -> Option<i32> {
        let id: unsafe extern "C" fn(Table, Obj, *const c_char, *const c_char) -> Obj =
            unsafe { self.f(144) };
        let f = unsafe { id(self.0, class, name.as_ptr(), c"I".as_ptr()) };
        if self.threw() || f.is_null() {
            return None;
        }
        let get: unsafe extern "C" fn(Table, Obj, Obj) -> i32 = unsafe { self.f(150) };
        Some(unsafe { get(self.0, class, f) })
    }

    pub(crate) fn string(&self, s: &str) -> Option<Obj> {
        let c = CString::new(s).ok()?;
        let new: unsafe extern "C" fn(Table, *const c_char) -> Obj = unsafe { self.f(167) };
        let o = unsafe { new(self.0, c.as_ptr()) };
        (!self.threw() && !o.is_null()).then_some(o)
    }

    /// A `java.lang.String`'s text.
    pub(crate) fn text(&self, s: Obj) -> Option<String> {
        unsafe {
            let get: unsafe extern "C" fn(Table, Obj, *mut u8) -> *const c_char = self.f(169);
            let release: unsafe extern "C" fn(Table, Obj, *const c_char) = self.f(170);
            let p = get(self.0, s, std::ptr::null_mut());
            if p.is_null() {
                self.threw();
                return None;
            }
            let out = CStr::from_ptr(p).to_string_lossy().into_owned();
            release(self.0, s, p);
            Some(out)
        }
    }

    /// The elements of an object array.
    pub(crate) fn elements(&self, array: Obj) -> Vec<Obj> {
        unsafe {
            let len: unsafe extern "C" fn(Table, Obj) -> i32 = self.f(171);
            let get: unsafe extern "C" fn(Table, Obj, i32) -> Obj = self.f(173);
            (0..len(self.0, array))
                .map(|i| get(self.0, array, i))
                .collect()
        }
    }

    pub(crate) fn is_instance(&self, o: Obj, class: Obj) -> bool {
        let is: unsafe extern "C" fn(Table, Obj, Obj) -> u8 = unsafe { self.f(32) };
        unsafe { is(self.0, o, class) != 0 }
    }

    pub(crate) fn same(&self, a: Obj, b: Obj) -> bool {
        let same: unsafe extern "C" fn(Table, Obj, Obj) -> u8 = unsafe { self.f(24) };
        unsafe { same(self.0, a, b) != 0 }
    }

    pub(crate) fn global(&self, o: Obj) -> Obj {
        let new: unsafe extern "C" fn(Table, Obj) -> Obj = unsafe { self.f(21) };
        unsafe { new(self.0, o) }
    }

    /// A local reference to `o`, which a global one may be.
    pub(crate) fn local(&self, o: Obj) -> Obj {
        let new: unsafe extern "C" fn(Table, Obj) -> Obj = unsafe { self.f(25) };
        unsafe { new(self.0, o) }
    }

    pub(crate) fn drop_global(&self, o: Obj) {
        let delete: unsafe extern "C" fn(Table, Obj) = unsafe { self.f(22) };
        unsafe { delete(self.0, o) }
    }

    /// Run `body` holding `o`'s monitor, as Java's `synchronized (o)`.
    pub(crate) fn synchronized<T>(&self, o: Obj, body: impl FnOnce() -> T) -> T {
        unsafe {
            let enter: unsafe extern "C" fn(Table, Obj) -> i32 = self.f(217);
            enter(self.0, o);
        }
        let out = body();
        unsafe {
            let exit: unsafe extern "C" fn(Table, Obj) -> i32 = self.f(218);
            exit(self.0, o);
        }
        out
    }
}

/// Slot `i` of a JNI function table.
unsafe fn slot<T>(table: Table, i: usize) -> T {
    let f = unsafe { *(*table).add(i) };
    unsafe { std::mem::transmute_copy(&f) }
}
