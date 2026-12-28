//! Dynamic SQLite reader on Linux via `dlopen("libsqlite3.so.0")`.
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

type OpenFn = unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type CloseFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type PrepFn = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int;
type BindFn = unsafe extern "C" fn(*mut c_void, c_int, i64) -> c_int;
type StepFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type ColCountFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type ColBlobFn = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_void;
type ColBytesFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FinFn = unsafe extern "C" fn(*mut c_void) -> c_int;

struct Api {
    open_v2: OpenFn,
    close: CloseFn,
    prepare_v2: PrepFn,
    bind_int64: BindFn,
    step: StepFn,
    column_count: ColCountFn,
    column_blob: ColBlobFn,
    column_bytes: ColBytesFn,
    finalize: FinFn,
}

unsafe fn sym<T>(h: *mut c_void, name: &CStr) -> Option<T> {
    let p = libc::dlsym(h, name.as_ptr());
    (!p.is_null()).then(|| std::mem::transmute_copy(&p))
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let mut h = libc::dlopen(c"libsqlite3.so.0".as_ptr(), libc::RTLD_LAZY);
        if h.is_null() {
            h = libc::dlopen(c"libsqlite3.so".as_ptr(), libc::RTLD_LAZY);
        }
        if h.is_null() {
            return None;
        }
        Some(Api {
            open_v2: sym(h, c"sqlite3_open_v2")?,
            close: sym(h, c"sqlite3_close")?,
            prepare_v2: sym(h, c"sqlite3_prepare_v2")?,
            bind_int64: sym(h, c"sqlite3_bind_int64")?,
            step: sym(h, c"sqlite3_step")?,
            column_count: sym(h, c"sqlite3_column_count")?,
            column_blob: sym(h, c"sqlite3_column_blob")?,
            column_bytes: sym(h, c"sqlite3_column_bytes")?,
            finalize: sym(h, c"sqlite3_finalize")?,
        })
    })
    .as_ref()
}

const READONLY: c_int = 1;
const ROW: c_int = 100;
const DONE: c_int = 101;

pub struct Db(*mut c_void);

impl Db {
    pub fn open(path: &Path) -> Option<Db> {
        let a = api()?;
        let path = CString::new(path.to_string_lossy().as_bytes()).ok()?;
        let mut db = Db(null_mut());
        let ok = unsafe { (a.open_v2)(path.as_ptr(), &mut db.0, READONLY, null()) } == 0;
        ok.then_some(db)
    }

    pub fn rows(&self, sql: &CStr, arg: i64) -> Option<Vec<Vec<String>>> {
        let a = api()?;
        let mut st = null_mut();
        let mut out = vec![];
        unsafe {
            if (a.prepare_v2)(self.0, sql.as_ptr(), -1, &mut st, null_mut()) != 0 {
                return None;
            }
            (a.bind_int64)(st, 1, arg);
            let end = loop {
                match (a.step)(st) {
                    ROW => {
                        let cols = (a.column_count)(st);
                        let mut row = Vec::with_capacity(cols.max(0) as usize);
                        for i in 0..cols {
                            let p = (a.column_blob)(st, i) as *const u8;
                            let n = (a.column_bytes)(st, i);
                            if p.is_null() || n <= 0 {
                                row.push(String::new());
                            } else {
                                row.push(String::from_utf8_lossy(std::slice::from_raw_parts(p, n as usize)).into_owned());
                            }
                        }
                        out.push(row);
                    }
                    end => break end,
                }
            };
            (a.finalize)(st);
            (end == DONE).then_some(out)
        }
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        if !self.0.is_null() {
            if let Some(a) = api() {
                unsafe { (a.close)(self.0) };
            }
        }
    }
}
