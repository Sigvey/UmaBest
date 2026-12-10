use crate::i18n;
use libloading::{Library, Symbol};
use std::ffi::{CStr, CString};
use std::fs;
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::UNIX_EPOCH;

pub const SQLITE_OK: c_int = 0;
pub const SQLITE_ROW: c_int = 100;
pub const SQLITE_OPEN_READONLY: c_int = 1;

type FnOpenV2 = unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type FnClose = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnPrepareV2 = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int;
type FnStep = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnFinalize = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnColInt = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnColText = unsafe extern "C" fn(*mut c_void, c_int) -> *const u8;
type FnColBytes = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnErrmsg = unsafe extern "C" fn(*mut c_void) -> *const c_char;

pub struct SqliteApi {
    _lib: Library,
    open_v2: FnOpenV2,
    close: FnClose,
    prepare_v2: FnPrepareV2,
    step: FnStep,
    finalize: FnFinalize,
    col_int: FnColInt,
    col_text: FnColText,
    col_bytes: FnColBytes,
    errmsg: FnErrmsg,
}

impl SqliteApi {
    pub fn load() -> Result<Self, String> {
        let lib = unsafe { Library::new(r"C:\Windows\System32\winsqlite3.dll") }
            .or_else(|_| unsafe { Library::new("winsqlite3.dll") })
            .map_err(|e| i18n::tf("db.err_sqlite", &[&e.to_string()]))?;

        unsafe {
            let open_v2: Symbol<FnOpenV2> = lib.get(b"sqlite3_open_v2\0").map_err(|e| e.to_string())?;
            let close: Symbol<FnClose> = lib.get(b"sqlite3_close\0").map_err(|e| e.to_string())?;
            let prepare_v2: Symbol<FnPrepareV2> = lib.get(b"sqlite3_prepare_v2\0").map_err(|e| e.to_string())?;
            let step: Symbol<FnStep> = lib.get(b"sqlite3_step\0").map_err(|e| e.to_string())?;
            let finalize: Symbol<FnFinalize> = lib.get(b"sqlite3_finalize\0").map_err(|e| e.to_string())?;
            let col_int: Symbol<FnColInt> = lib.get(b"sqlite3_column_int\0").map_err(|e| e.to_string())?;
            let col_text: Symbol<FnColText> = lib.get(b"sqlite3_column_text\0").map_err(|e| e.to_string())?;
            let col_bytes: Symbol<FnColBytes> = lib.get(b"sqlite3_column_bytes\0").map_err(|e| e.to_string())?;
            let errmsg: Symbol<FnErrmsg> = lib.get(b"sqlite3_errmsg\0").map_err(|e| e.to_string())?;

            let o = *open_v2;
            let c = *close;
            let p = *prepare_v2;
            let s = *step;
            let f = *finalize;
            let ci = *col_int;
            let ct = *col_text;
            let cb = *col_bytes;
            let em = *errmsg;

            Ok(Self {
                _lib: lib,
                open_v2: o,
                close: c,
                prepare_v2: p,
                step: s,
                finalize: f,
                col_int: ci,
                col_text: ct,
                col_bytes: cb,
                errmsg: em,
            })
        }
    }

    pub fn open_readonly(&self, path: &Path) -> Result<*mut c_void, String> {
        let s = path.to_string_lossy();
        let c_path = CString::new(s.as_bytes()).map_err(|e| e.to_string())?;
        let mut db: *mut c_void = ptr::null_mut();
        let rc = unsafe { (self.open_v2)(c_path.as_ptr(), &mut db, SQLITE_OPEN_READONLY, ptr::null()) };
        if rc != SQLITE_OK || db.is_null() {
            let err = if db.is_null() {
                "null db".to_string()
            } else {
                let msg = self.read_errmsg(db);
                unsafe { (self.close)(db) };
                msg
            };
            return Err(err);
        }
        Ok(db)
    }

    pub fn close(&self, db: *mut c_void) {
        if !db.is_null() {
            unsafe {
                (self.close)(db);
            }
        }
    }

    pub fn read_errmsg(&self, db: *mut c_void) -> String {
        if db.is_null() {
            return "null db".to_string();
        }
        unsafe {
            let ptr = (self.errmsg)(db);
            if ptr.is_null() {
                return "unknown sqlite error".to_string();
            }
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }

    pub fn query<F>(&self, db: *mut c_void, sql: &str, mut on_row: F)
    where
        F: FnMut(&SqliteApi, *mut c_void),
    {
        let Ok(c_sql) = CString::new(sql.as_bytes()) else {
            return;
        };
        let mut stmt: *mut c_void = ptr::null_mut();
        let rc = unsafe { (self.prepare_v2)(db, c_sql.as_ptr(), -1, &mut stmt, ptr::null_mut()) };
        if rc != SQLITE_OK || stmt.is_null() {
            return;
        }
        loop {
            let step_rc = unsafe { (self.step)(stmt) };
            if step_rc != SQLITE_ROW {
                break;
            }
            on_row(self, stmt);
        }
        unsafe {
            (self.finalize)(stmt);
        }
    }

    pub fn col_int(&self, stmt: *mut c_void, col: c_int) -> i32 {
        unsafe { (self.col_int)(stmt, col) }
    }

    pub fn read_utf8(&self, stmt: *mut c_void, col: c_int) -> String {
        unsafe {
            let ptr = (self.col_text)(stmt, col);
            if ptr.is_null() {
                return String::new();
            }
            let len = (self.col_bytes)(stmt, col);
            if len <= 0 {
                return String::new();
            }
            let slice = std::slice::from_raw_parts(ptr, len as usize);
            String::from_utf8_lossy(slice).into_owned()
        }
    }
}

pub fn prepare_safe_copy(master_path: &Path) -> Result<PathBuf, String> {
    if !master_path.exists() {
        return Err(i18n::t("db.err_not_found"));
    }
    let cache_path = std::env::temp_dir().join("UmaBest_master_cache.mdb");
    let src_meta = fs::metadata(master_path).map_err(|e| e.to_string())?;
    let src_len = src_meta.len();
    let src_mtime = src_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let mut need_copy = true;
    if let Ok(dst_meta) = fs::metadata(&cache_path) {
        let dst_len = dst_meta.len();
        let dst_mtime = dst_meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if dst_len == src_len && dst_mtime.abs_diff(src_mtime) < 2 {
            need_copy = false;
        }
    }

    if need_copy {
        fs::copy(master_path, &cache_path).map_err(|e| e.to_string())?;
    }
    Ok(cache_path)
}
