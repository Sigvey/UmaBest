use libloading::{Library, Symbol};
use std::ffi::c_void;
use std::ptr;
use std::sync::OnceLock;

type HInternet = *mut c_void;

const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
const WINHTTP_ADDREQ_FLAG_ADD: u32 = 0x2000_0000;
const WINHTTP_ADDREQ_FLAG_REPLACE: u32 = 0x8000_0000;
const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

type FnWinHttpOpen = unsafe extern "system" fn(*const u16, u32, *const u16, *const u16, u32) -> HInternet;
type FnWinHttpSetTimeouts = unsafe extern "system" fn(HInternet, i32, i32, i32, i32) -> i32;
type FnWinHttpConnect = unsafe extern "system" fn(HInternet, *const u16, u16, u32) -> HInternet;
type FnWinHttpOpenRequest =
    unsafe extern "system" fn(HInternet, *const u16, *const u16, *const u16, *const u16, *const *const u16, u32) -> HInternet;
type FnWinHttpAddRequestHeaders = unsafe extern "system" fn(HInternet, *const u16, u32, u32) -> i32;
type FnWinHttpSendRequest = unsafe extern "system" fn(HInternet, *const u16, u32, *const c_void, u32, u32, usize) -> i32;
type FnWinHttpReceiveResponse = unsafe extern "system" fn(HInternet, *mut c_void) -> i32;
type FnWinHttpQueryHeaders =
    unsafe extern "system" fn(HInternet, u32, *const u16, *mut c_void, *mut u32, *mut u32) -> i32;
type FnWinHttpQueryDataAvailable = unsafe extern "system" fn(HInternet, *mut u32) -> i32;
type FnWinHttpReadData = unsafe extern "system" fn(HInternet, *mut u8, u32, *mut u32) -> i32;
type FnWinHttpCloseHandle = unsafe extern "system" fn(HInternet) -> i32;

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct ParsedUrl {
    secure: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse_url(url: &str) -> Result<ParsedUrl, String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("Unsupported URL scheme: {}", url));
    };

    let (host_port, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };

    let (host, port) = match host_port.find(':') {
        Some(idx) => {
            let p = host_port[idx + 1..]
                .parse::<u16>()
                .map_err(|_| format!("Invalid port in URL: {}", url))?;
            (host_port[..idx].to_string(), p)
        }
        None => (host_port.to_string(), if secure { 443 } else { 80 }),
    };

    Ok(ParsedUrl {
        secure,
        host,
        port,
        path_and_query,
    })
}

struct WinHttpApi {
    _lib: Library,
    open: FnWinHttpOpen,
    set_timeouts: FnWinHttpSetTimeouts,
    connect: FnWinHttpConnect,
    open_req: FnWinHttpOpenRequest,
    add_hdr: FnWinHttpAddRequestHeaders,
    send: FnWinHttpSendRequest,
    recv: FnWinHttpReceiveResponse,
    query_hdr: FnWinHttpQueryHeaders,
    query_avail: FnWinHttpQueryDataAvailable,
    read: FnWinHttpReadData,
    close: FnWinHttpCloseHandle,
}

// The winhttp.dll handle and resolved function pointers are immutable after initialization.
unsafe impl Send for WinHttpApi {}
unsafe impl Sync for WinHttpApi {}

static WINHTTP_API: OnceLock<Result<WinHttpApi, String>> = OnceLock::new();

fn winhttp_api() -> Result<&'static WinHttpApi, String> {
    match WINHTTP_API.get_or_init(load_winhttp_api) {
        Ok(api) => Ok(api),
        Err(err) => Err(err.clone()),
    }
}

fn load_winhttp_api() -> Result<WinHttpApi, String> {
    let lib = unsafe { Library::new("winhttp.dll") }.map_err(|e| format!("winhttp.dll load failed: {}", e))?;
    unsafe {
        let open: Symbol<FnWinHttpOpen> = lib.get(b"WinHttpOpen\0").map_err(|e| e.to_string())?;
        let set_timeouts: Symbol<FnWinHttpSetTimeouts> = lib.get(b"WinHttpSetTimeouts\0").map_err(|e| e.to_string())?;
        let connect: Symbol<FnWinHttpConnect> = lib.get(b"WinHttpConnect\0").map_err(|e| e.to_string())?;
        let open_req: Symbol<FnWinHttpOpenRequest> = lib.get(b"WinHttpOpenRequest\0").map_err(|e| e.to_string())?;
        let add_hdr: Symbol<FnWinHttpAddRequestHeaders> =
            lib.get(b"WinHttpAddRequestHeaders\0").map_err(|e| e.to_string())?;
        let send: Symbol<FnWinHttpSendRequest> = lib.get(b"WinHttpSendRequest\0").map_err(|e| e.to_string())?;
        let recv: Symbol<FnWinHttpReceiveResponse> = lib.get(b"WinHttpReceiveResponse\0").map_err(|e| e.to_string())?;
        let query_hdr: Symbol<FnWinHttpQueryHeaders> = lib.get(b"WinHttpQueryHeaders\0").map_err(|e| e.to_string())?;
        let query_avail: Symbol<FnWinHttpQueryDataAvailable> =
            lib.get(b"WinHttpQueryDataAvailable\0").map_err(|e| e.to_string())?;
        let read: Symbol<FnWinHttpReadData> = lib.get(b"WinHttpReadData\0").map_err(|e| e.to_string())?;
        let close: Symbol<FnWinHttpCloseHandle> = lib.get(b"WinHttpCloseHandle\0").map_err(|e| e.to_string())?;

        Ok(WinHttpApi {
            open: *open,
            set_timeouts: *set_timeouts,
            connect: *connect,
            open_req: *open_req,
            add_hdr: *add_hdr,
            send: *send,
            recv: *recv,
            query_hdr: *query_hdr,
            query_avail: *query_avail,
            read: *read,
            close: *close,
            _lib: lib,
        })
    }
}

pub fn http_get_bytes(url: &str, headers: &[(&str, &str)], timeout_ms: u32) -> Result<(u16, Vec<u8>), String> {
    let parsed = parse_url(url)?;
    let api = winhttp_api()?;

    unsafe {
        let p_open = api.open;
        let p_timeouts = api.set_timeouts;
        let p_connect = api.connect;
        let p_open_req = api.open_req;
        let p_add_hdr = api.add_hdr;
        let p_send = api.send;
        let p_recv = api.recv;
        let p_q_hdr = api.query_hdr;
        let p_q_avail = api.query_avail;
        let p_read = api.read;
        let p_close = api.close;

        let ua = to_wide("UmaBest/2.0");
        let h_session = p_open(ua.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, ptr::null(), ptr::null(), 0);
        if h_session.is_null() {
            return Err("WinHttpOpen failed".to_string());
        }

        let t = timeout_ms as i32;
        p_timeouts(h_session, t, t, t, t);

        let w_host = to_wide(&parsed.host);
        let h_connect = p_connect(h_session, w_host.as_ptr(), parsed.port, 0);
        if h_connect.is_null() {
            p_close(h_session);
            return Err("WinHttpConnect failed".to_string());
        }

        let w_verb = to_wide("GET");
        let w_path = to_wide(&parsed.path_and_query);
        let flags = if parsed.secure { WINHTTP_FLAG_SECURE } else { 0 };
        let h_req = p_open_req(
            h_connect,
            w_verb.as_ptr(),
            w_path.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            flags,
        );
        if h_req.is_null() {
            p_close(h_connect);
            p_close(h_session);
            return Err("WinHttpOpenRequest failed".to_string());
        }

        if !headers.is_empty() {
            let mut hdr_str = String::new();
            for (k, v) in headers {
                hdr_str.push_str(k);
                hdr_str.push_str(": ");
                hdr_str.push_str(v);
                hdr_str.push_str("\r\n");
            }
            let w_hdr = to_wide(&hdr_str);
            p_add_hdr(
                h_req,
                w_hdr.as_ptr(),
                u32::MAX,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
        }

        let ok_send = p_send(h_req, ptr::null(), 0, ptr::null(), 0, 0, 0);
        if ok_send == 0 {
            p_close(h_req);
            p_close(h_connect);
            p_close(h_session);
            return Err("Ошибка сетевого запроса (WinHttpSendRequest)".to_string());
        }

        let ok_recv = p_recv(h_req, ptr::null_mut());
        if ok_recv == 0 {
            p_close(h_req);
            p_close(h_connect);
            p_close(h_session);
            return Err("Ошибка получения ответа (WinHttpReceiveResponse)".to_string());
        }

        let mut status_code: u32 = 0;
        let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
        p_q_hdr(
            h_req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&mut status_code as *mut u32).cast::<c_void>(),
            &mut status_size,
            ptr::null_mut(),
        );

        let mut body = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if p_q_avail(h_req, &mut avail) == 0 || avail == 0 {
                break;
            }
            let mut chunk = vec![0u8; avail as usize];
            let mut downloaded: u32 = 0;
            if p_read(h_req, chunk.as_mut_ptr(), avail, &mut downloaded) == 0 || downloaded == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..downloaded as usize]);
        }

        p_close(h_req);
        p_close(h_connect);
        p_close(h_session);

        Ok((status_code as u16, body))
    }
}

pub fn http_get_text(url: &str, headers: &[(&str, &str)], timeout_ms: u32) -> Result<(u16, String), String> {
    let (status, bytes) = http_get_bytes(url, headers, timeout_ms)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok((status, text))
}

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}
