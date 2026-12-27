// SAFETY(unsafe_code): synchronous native trace sink and SDK samples, with fixed printf signatures.
use crate::http_transfer::abi::Diagnostic as Http;
use crate::web::{
    config::Event as Config, fetch::Diagnostic as Fetch, fonts::Event as Font, jobs::Event as Job,
    lifecycle::Log as Life, Event as File, TransferEvent as Upload,
};
use core::ffi::{c_char, c_long, c_ulong};
use xp_ui::network::wifi_physical::Diagnostic as Wifi;

// The native sampling leaves only accept compiled-in formats. NonNull
// preserves the provenance of the complete C string through the thin ABI.
#[repr(transparent)]
struct Format(core::ptr::NonNull<c_char>);
impl From<&'static core::ffi::CStr> for Format {
    fn from(value: &'static core::ffi::CStr) -> Self {
        Self(core::ptr::NonNull::from(value).cast())
    }
}

// The ESP GCC and host Clang/GCC C++ ABI for Logging.h's variadic function.
// Keep the logger, its format handling, queue and stack accounting unchanged.
unsafe extern "C" {
    #[link_name = "_Z9logPrintfPKcS0_S0_z"]
    fn trace(level: *const u8, tag: *const c_char, format: *const u8, ...);
    safe fn xp_net_status() -> i32;
    safe fn xp_net_largest() -> u32;
    pub(crate) safe fn xp_web_heap() -> i32;
    safe fn xp_net_addresses(ap: bool, http: Format, ws: Format);
    safe fn xp_net_connected(fmt: Format);
    safe fn xp_mode_scroll(fmt: Format, delta: i32, count: u16);
    safe fn xp_mode_scene_error(fmt: Format);
}

// Keep arguments inside the level check, in particular calls to the SDK.
// All formats are private literals. A span is consumed during this call only.
macro_rules! line {
    ($level:ident, $tag:expr, $fmt:literal $(, $v:expr)* $(,)?) => {{
        if $level {
            // SAFETY: each private literal matches the promoted arguments
            // and the strings remain live until the synchronous call returns.
            unsafe {
                trace(concat!(stringify!($level), "\0").as_ptr(), $tag.as_ptr(),
                      concat!($fmt, "\n\0").as_ptr() $(, $v)*)
            }
        }
    }};
}
const ERR: bool = !cfg!(xp_log_level = "off");
const INF: bool = cfg!(any(xp_log_level = "1", xp_log_level = "2"));
const DBG: bool = cfg!(xp_log_level = "2");

pub(crate) fn transport(memory: bool) {
    if memory {
        line!(ERR, c"WEB", "Out of memory")
    } else {
        line!(DBG, c"WEB", "Client disconnected")
    }
}
pub(crate) fn crypto(operation: &core::ffi::CStr) {
    line!(ERR, c"WEB", "OOM: crypto %s", operation.as_ptr())
}
pub(crate) fn activity(message: &core::ffi::CStr, value: u32) {
    line!(
        DBG,
        c"WEBACT",
        "%s (%ld), free heap %u",
        message.as_ptr(),
        value as c_long,
        xp_web_heap() as u32
    )
}

pub(crate) fn life(event: Life, value: u32) {
    match event {
        Life::AlreadyRunning => line!(DBG, c"WEB", "Web server already running"),
        Life::NoNetwork => line!(
            DBG,
            c"WEB",
            "Cannot start webserver - no valid network (mode=%d, status=%d)",
            value as i32,
            xp_net_status()
        ),
        Life::BeforeBegin => line!(
            DBG,
            c"WEB",
            "[MEM] Free heap before begin: %d bytes",
            xp_web_heap()
        ),
        Life::Network => line!(
            DBG,
            c"WEB",
            "Network mode: %s",
            (if value != 0 { c"AP" } else { c"STA" }).as_ptr()
        ),
        Life::CreateHttp => line!(DBG, c"WEB", "Creating web server on port %d...", 80),
        Life::AfterAllocate => line!(
            DBG,
            c"WEB",
            "[MEM] Free heap after WebServer allocation: %d bytes",
            xp_web_heap()
        ),
        Life::HttpOom => line!(ERR, c"WEB", "Failed to create WebServer!"),
        Life::StartWs => line!(DBG, c"WEB", "Starting WebSocket server on port %d...", 81),
        Life::WsStarted => line!(DBG, c"WEB", "WebSocket server started"),
        Life::Discovery => line!(
            DBG,
            c"WEB",
            "Discovery UDP %s on port %d",
            (if value != 0 { c"enabled" } else { c"failed" }).as_ptr(),
            8134
        ),
        Life::Started => line!(DBG, c"WEB", "Web server started on port %d", 80),
        Life::Addresses => {
            // Preserve the scoped String even with logging off.
            xp_net_addresses(
                value != 0,
                c"Access at http://%s/\n".into(),
                c"WebSocket at ws://%s:%d/\n".into(),
            )
        }
        Life::AfterBegin => line!(
            DBG,
            c"WEB",
            "[MEM] Free heap after server.begin(): %d bytes",
            xp_web_heap()
        ),
        Life::Suspended => line!(
            DBG,
            c"WEB",
            "Transfer services suspended, heap %u, max block %u",
            xp_web_heap() as u32,
            xp_net_largest()
        ),
        Life::RestartOom => line!(ERR, c"WEB", "OOM: WebSocket server restart"),
        Life::Resumed => line!(
            DBG,
            c"WEB",
            "Transfer services resumed, heap %u, max block %u",
            xp_web_heap() as u32,
            xp_net_largest()
        ),
        Life::AlreadyStopped => line!(
            DBG,
            c"WEB",
            "stop() called but already stopped (running=%d, server=%p)",
            0,
            core::ptr::null::<u8>()
        ),
        Life::Stopping => line!(DBG, c"WEB", "STOP INITIATED - setting running=false first"),
        Life::BeforeStop => line!(
            DBG,
            c"WEB",
            "[MEM] Free heap before stop: %d bytes",
            xp_web_heap()
        ),
        Life::WsStopping => line!(DBG, c"WEB", "Stopping WebSocket server..."),
        Life::WsStopped => line!(DBG, c"WEB", "WebSocket server stopped"),
        Life::AfterStop => line!(
            DBG,
            c"WEB",
            "[MEM] Free heap after server->stop(): %d bytes",
            xp_web_heap()
        ),
        Life::Deleted => line!(DBG, c"WEB", "Web server stopped and deleted"),
        Life::AfterDelete => line!(
            DBG,
            c"WEB",
            "[MEM] Free heap after delete server: %d bytes",
            xp_web_heap()
        ),
        Life::Final => line!(
            DBG,
            c"WEB",
            "[MEM] Free heap final: %d bytes",
            xp_web_heap()
        ),
        Life::NullHttp => line!(
            DBG,
            c"WEB",
            "WARNING: handleClient called with null server!"
        ),
        Life::Active => line!(
            DBG,
            c"WEB",
            "handleClient active, server running on port %d",
            80
        ),
    }
}

pub(crate) fn file(event: File, x: &[u8], y: &[u8]) {
    match event {
        File::ListOpen => line!(
            DBG,
            c"WEB",
            "Failed to open directory: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        File::ListNotDir => line!(
            DBG,
            c"WEB",
            "Not a directory: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        File::ListScan => line!(
            DBG,
            c"WEB",
            "Scanning files in: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        File::ListDone => line!(
            DBG,
            c"WEB",
            "Served file listing page for path: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        File::StreamOom => line!(ERR, c"WEB", "OOM: %u byte stream buffer", 4096u32),
        File::FolderUnsafe => line!(
            DBG,
            c"WEB",
            "Rejected unsafe folder name: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        File::FolderProtected => line!(
            DBG,
            c"WEB",
            "Rejected protected folder name: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        File::FolderCreate => line!(
            DBG,
            c"WEB",
            "Creating folder: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        File::FolderDone => line!(
            DBG,
            c"WEB",
            "Folder created successfully: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        File::FolderFailed => line!(
            DBG,
            c"WEB",
            "Failed to create folder: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        File::RenameDone => line!(
            DBG,
            c"WEB",
            "Renamed file: %.*s -> %.*s",
            x.len() as i32,
            x.as_ptr(),
            y.len() as i32,
            y.as_ptr()
        ),
        File::RenameFailed => line!(
            ERR,
            c"WEB",
            "Failed to rename file: %.*s -> %.*s",
            x.len() as i32,
            x.as_ptr(),
            y.len() as i32,
            y.as_ptr()
        ),
        File::MoveDone => line!(
            DBG,
            c"WEB",
            "Moved file: %.*s -> %.*s",
            x.len() as i32,
            x.as_ptr(),
            y.len() as i32,
            y.as_ptr()
        ),
        File::MoveFailed => line!(
            ERR,
            c"WEB",
            "Failed to move file: %.*s -> %.*s",
            x.len() as i32,
            x.as_ptr(),
            y.len() as i32,
            y.as_ptr()
        ),
        File::Oom => line!(ERR, c"WEB", "OOM: web file request"),
        File::RootPage => line!(DBG, c"WEB", "Served root page"),
        File::JszipPage => line!(DBG, c"WEB", "Served jszip.min.js"),
    }
}

pub(crate) fn upload(event: Upload, x: &[u8], y: &[u8], a: usize, b: usize, c: usize) {
    // Preserve the original double calculation rounded to float before promotion.
    let rate = || {
        if b > 0 {
            ((a as f64 / 1024.0) / (b as f64 / 1000.0)) as f32 as f64
        } else {
            0.0
        }
    };
    match event {
        Upload::UploadStopped => line!(
            DBG,
            c"WEB",
            "[UPLOAD] ERROR: handleUpload called but server not running!"
        ),
        Upload::UploadUnsafe => line!(
            DBG,
            c"WEB",
            "[UPLOAD] Rejected unsafe filename: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Upload::UploadStart => line!(
            DBG,
            c"WEB",
            "[UPLOAD] START: %.*s to path: %.*s",
            x.len() as i32,
            x.as_ptr(),
            y.len() as i32,
            y.as_ptr()
        ),
        Upload::UploadHeap => line!(DBG, c"WEB", "[UPLOAD] Free heap: %d bytes", xp_web_heap()),
        Upload::UploadCollision => line!(
            DBG,
            c"WEB",
            "[UPLOAD] Collision: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Upload::UploadOom => line!(ERR, c"WEB", "OOM: upload buffer"),
        Upload::UploadCreateFailed => line!(
            DBG,
            c"WEB",
            "[UPLOAD] FAILED to create file: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Upload::UploadCreated => line!(
            DBG,
            c"WEB",
            "[UPLOAD] File created successfully: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Upload::UploadFlushFailed => line!(
            DBG,
            c"WEB",
            "[UPLOAD] Buffer flush failed: expected %d, wrote %d",
            a as i32,
            b as i32
        ),
        Upload::UploadProgress => line!(
            DBG,
            c"WEB",
            "[UPLOAD] %d bytes (%.1f KB), %.1f KB/s, %d writes",
            a as i32,
            a as f64 / 1024.0,
            rate(),
            c as i32
        ),
        Upload::UploadComplete => line!(
            DBG,
            c"WEB",
            "[UPLOAD] Complete: %.*s (%d bytes in %lu ms, avg %.1f KB/s)",
            x.len() as i32,
            x.as_ptr(),
            a as i32,
            b as c_ulong,
            rate()
        ),
        Upload::UploadDiagnostics => line!(
            DBG,
            c"WEB",
            "[UPLOAD] Diagnostics: %d writes, total write time: %lu ms (%.1f%%)",
            a as i32,
            b as c_ulong,
            if c > 0 {
                (b as f64 * 100.0 / c as f64) as f32 as f64
            } else {
                0.0
            }
        ),
        Upload::UploadAborted => line!(DBG, c"WEB", "Upload aborted"),
        Upload::WsDisconnect => line!(DBG, c"WS", "Client %u disconnected", a as u32),
        Upload::WsConnect => line!(DBG, c"WS", "Client %u connected", a as u32),
        Upload::WsText => line!(
            DBG,
            c"WS",
            "Text from client %u: %.*s",
            a as u32,
            x.len() as i32,
            x.as_ptr()
        ),
        Upload::WsUnsafe => line!(
            DBG,
            c"WS",
            "START rejected: invalid filename '%.*s'",
            x.len() as i32,
            x.as_ptr()
        ),
        Upload::WsBadSize => line!(
            DBG,
            c"WS",
            "START rejected: invalid size token '%.*s'",
            x.len() as i32,
            x.as_ptr()
        ),
        Upload::WsCollision => line!(
            DBG,
            c"WS",
            "Upload collision: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Upload::WsStart => line!(
            DBG,
            c"WS",
            "Starting upload: %.*s (%d bytes) to %.*s",
            x.len() as i32,
            x.as_ptr(),
            a as i32,
            y.len() as i32,
            y.as_ptr()
        ),
        Upload::WsEmpty => line!(
            DBG,
            c"WS",
            "Zero-byte upload complete: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Upload::WsComplete => line!(
            DBG,
            c"WS",
            "Upload complete: %.*s (%d bytes in %lu ms, %.1f KB/s)",
            x.len() as i32,
            x.as_ptr(),
            a as i32,
            b as c_ulong,
            rate()
        ),
        Upload::WsRemoved => line!(
            DBG,
            (if y.len() == 3 { c"WEB" } else { c"WS" }),
            "Deleted incomplete upload: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Upload::WsRemoveFailed => line!(
            DBG,
            (if y.len() == 3 { c"WEB" } else { c"WS" }),
            "Failed to delete incomplete upload: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
    }
}

pub(crate) fn config(event: Config, count: usize, x: &[u8]) {
    match event {
        Config::Page => line!(DBG, c"WEB", "Served settings page"),
        Config::Settings => line!(DBG, c"WEB", "Served settings API"),
        Config::Applied => line!(DBG, c"WEB", "Applied %d setting(s)", count as i32),
        Config::OpdsList => line!(DBG, c"WEB", "Served OPDS servers API (%zu servers)", count),
        Config::OpdsUpdated => line!(DBG, c"WEB", "Updated OPDS server at index %d", count as i32),
        Config::OpdsAdded => line!(
            DBG,
            c"WEB",
            "Added new OPDS server: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Config::OpdsDeleted => line!(DBG, c"WEB", "Deleted OPDS server at index %d", count as i32),
        Config::WifiList => line!(
            DBG,
            c"WEB",
            "Served Wi-Fi credentials API (%zu network(s))",
            count
        ),
        Config::WifiUpdated => line!(
            DBG,
            c"WEB",
            "Updated Wi-Fi network at index %d (SSID: %.*s)",
            count as i32,
            x.len() as i32,
            x.as_ptr()
        ),
        Config::WifiAdded => line!(
            DBG,
            c"WEB",
            "Added Wi-Fi network: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Config::WifiDeleted => line!(
            DBG,
            c"WEB",
            "Deleted Wi-Fi network at index %d (SSID: %.*s)",
            count as i32,
            x.len() as i32,
            x.as_ptr()
        ),
    }
}

pub(crate) fn font(event: Font, x: &[u8], y: &[u8], bytes: usize, valid: bool) {
    match event {
        Font::Served => line!(DBG, c"WEB", "Served fonts page"),
        Font::BadFamily => line!(
            ERR,
            c"WEB",
            "Invalid font family name: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Font::BadName => line!(
            ERR,
            c"WEB",
            "Invalid font filename: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Font::DirFailed => line!(ERR, c"WEB", "Failed to create font family dir"),
        Font::Oom => line!(ERR, c"WEB", "OOM: font upload buffer"),
        Font::OpenFailed => line!(
            ERR,
            c"WEB",
            "Failed to open font file for write: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Font::Started => line!(
            DBG,
            c"WEB",
            "Font upload started: %.*s -> %.*s",
            x.len() as i32,
            x.as_ptr(),
            y.len() as i32,
            y.as_ptr()
        ),
        Font::BadMagic => line!(ERR, c"WEB", "Invalid font magic bytes"),
        Font::WriteFailed => line!(
            ERR,
            c"WEB",
            "Font upload write failed: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Font::Ended => line!(
            DBG,
            c"WEB",
            "Font upload end: valid=%d, %zu bytes",
            valid as i32,
            bytes
        ),
        Font::Aborted => line!(DBG, c"WEB", "Font upload aborted"),
        Font::Complete => line!(
            DBG,
            c"WEB",
            "Font upload complete: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Font::Deleted => line!(
            DBG,
            c"WEB",
            "Deleted font family: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
        Font::DeleteFailed => line!(
            ERR,
            c"WEB",
            "Failed to delete font family: %.*s",
            x.len() as i32,
            x.as_ptr()
        ),
    }
}

pub(crate) fn job(event: Job, id: u32, x: &[u8], y: &[u8]) {
    match event {
        Job::Queued => line!(
            INF,
            c"WEB",
            "Plugin job %u queued: %.*s/%.*s",
            id,
            x.len() as i32,
            x.as_ptr(),
            y.len() as i32,
            y.as_ptr()
        ),
        Job::Expired => line!(INF, c"WEB", "Plugin job %u lease expired; requeued", id),
        Job::Stale => line!(INF, c"WEB", "Plugin job %u: stale completion ignored", id),
        Job::Done => line!(INF, c"WEB", "Plugin job %u %s", id, c"done".as_ptr()),
        Job::Failed => line!(INF, c"WEB", "Plugin job %u %s", id, c"failed".as_ptr()),
    }
}

pub(crate) fn fetch(
    event: Fetch,
    bytes: usize,
    elapsed: u32,
    text: &core::ffi::CStr,
    connected: bool,
    url: *const u8,
) {
    match event {
        Fetch::Progress => line!(
            DBG,
            c"WEB",
            "Fetch %u bytes, heap %u",
            bytes as u32,
            xp_web_heap() as u32
        ),
        Fetch::Failed => line!(
            ERR,
            c"WEB",
            "Fetch failed after %u bytes in %lu ms: %s",
            bytes as u32,
            elapsed as c_ulong,
            url
        ),
        Fetch::Done => line!(
            INF,
            c"WEB",
            "Fetch %s: %u bytes in %lu ms, browser %s: %s",
            text.as_ptr(),
            bytes as u32,
            elapsed as c_ulong,
            (if connected {
                c"connected"
            } else {
                c"disconnected"
            })
            .as_ptr(),
            url
        ),
    }
}

pub(crate) enum Plugin {
    Rejected,
    Served,
    JsonOom,
}
pub(crate) fn plugin(event: Plugin, x: &[u8], y: &[u8]) {
    match event {
        Plugin::Rejected => line!(
            ERR,
            c"WEB",
            "Rejected plugin file write: plugin='%.*s' path='%.*s'",
            x.len() as i32,
            x.as_ptr(),
            y.len() as i32,
            y.as_ptr()
        ),
        Plugin::Served => line!(DBG, c"WEB", "Served plugin runner page"),
        Plugin::JsonOom => line!(ERR, c"WEB", "OOM: JSON response"),
    }
}

pub(crate) fn wifi(event: Wifi, label: *const u8, len: usize, bytes: u32) {
    let label = if len == 0 { c"".as_ptr().cast() } else { label };
    match event {
        Wifi::ExitStart => line!(
            DBG,
            c"WIFI",
            "Free heap at onExit start: %d bytes",
            xp_web_heap()
        ),
        Wifi::ScanDelete => line!(DBG, c"WIFI", "Deleting WiFi scan..."),
        Wifi::ScanDeleted => line!(
            DBG,
            c"WIFI",
            "Free heap after scanDelete: %d bytes",
            xp_web_heap()
        ),
        Wifi::ExitEnd => line!(
            DBG,
            c"WIFI",
            "Free heap at onExit end: %d bytes",
            xp_web_heap()
        ),
        Wifi::AutoAttempt => line!(
            DBG,
            c"WIFI",
            "Attempting saved network: %.*s",
            len as i32,
            label
        ),
        Wifi::Saved => line!(
            DBG,
            c"WiFi",
            "Using saved password for %.*s, length: %zu",
            len as i32,
            label,
            bytes as usize
        ),
        Wifi::HiddenSaved => line!(
            DBG,
            c"WiFi",
            "Using saved password for hidden network %.*s",
            len as i32,
            label
        ),
        Wifi::Connected => line!(
            DBG,
            c"WIFI",
            "Connected with saved/open credentials, completing immediately"
        ),
        Wifi::AutoFailure => line!(
            DBG,
            c"WIFI",
            "Saved network failed: %.*s",
            len as i32,
            label
        ),
        Wifi::Manual => line!(DBG, c"WIFI", "User requested manual network list"),
        Wifi::SnapshotOom => line!(ERR, c"WIFI", "Cannot allocate %u snapshot bytes", bytes),
        Wifi::SceneOom => line!(ERR, c"WIFI", "Cannot allocate %u scene bytes", bytes),
        Wifi::InvalidScene => line!(
            ERR,
            c"RUI",
            "Invalid scene in %s",
            c"WifiSelection".as_ptr()
        ),
    }
}

pub(crate) fn http(event: Http, source: *const u8, path: *const u8, a: usize, b: usize) {
    match event {
        Http::Fetching => line!(DBG, c"HTTP", "Fetching: %s", source),
        Http::Downloading => line!(DBG, c"HTTP", "Downloading: %s -> %s", source, path),
        Http::PostDownload => line!(DBG, c"HTTP", "POST download: %s -> %s", source, path),
        Http::GetHeap => line!(
            DBG,
            c"HTTP",
            "wolfSSL GET: %s (heap %u, max block %u)",
            source,
            xp_web_heap() as u32,
            xp_net_largest()
        ),
        Http::Get => line!(DBG, c"HTTP", "wolfSSL GET: %s", source),
        Http::Post => line!(DBG, c"HTTP", "wolfSSL POST: %s", source),
        Http::BadUrl => line!(ERR, c"HTTP", "bad URL: %s", source),
        Http::Unauthorized => line!(
            ERR,
            c"HTTP",
            "wolfSSL request unauthorized: status %d: %s",
            a as i32,
            source
        ),
        Http::Failed => line!(
            ERR,
            c"HTTP",
            "wolfSSL request failed: status %d: %s",
            a as i32,
            source
        ),
        Http::Incomplete => line!(
            ERR,
            c"HTTP",
            "wolfSSL incomplete: got %zu of %zu bytes",
            a,
            b
        ),
        Http::OpenFailed => line!(ERR, c"HTTP", "Failed to open file for writing"),
        Http::PostFailed => line!(ERR, c"HTTP", "POST failed: status %d: %s", a as i32, source),
        Http::Empty => line!(ERR, c"HTTP", "no data received"),
        Http::PostIncomplete => line!(
            ERR,
            c"HTTP",
            "POST response incomplete: %zu of %zu bytes",
            a,
            b
        ),
        Http::ReplaceFailed => line!(ERR, c"HTTP", "Failed to move download into place: %s", path),
        Http::Downloaded => line!(DBG, c"HTTP", "Downloaded %zu bytes", a),
        Http::GuardEnterFailed => line!(
            ERR,
            c"WIFI",
            "Failed to disable WiFi power-save: %d",
            a as i32
        ),
        Http::GuardRestoreFailed => line!(
            ERR,
            c"WIFI",
            "Failed to restore WiFi power-save: %d",
            a as i32
        ),
    }
}

#[repr(u32)]
#[derive(Clone, Copy)]
pub(crate) enum OpdsEvent {
    LicenseFailed = 5,
    Fulfill = 6,
    UnlockFailed = 7,
    Keygen = 12,
    Enroll = 13,
    Identity = 14,
    Enrolled = 15,
    WrapFailed = 18,
}
pub(crate) fn license(event: OpdsEvent, a: *const c_char, b: *const c_char, n: i32) {
    match event {
        OpdsEvent::LicenseFailed => line!(ERR, c"OPDS", "LCP license fetch failed (status %d)", n),
        OpdsEvent::Fulfill => line!(DBG, c"OPDS", "LCP fulfill: %s -> %s", a, b),
        OpdsEvent::UnlockFailed => line!(ERR, c"OPDS", "LCP unlock failed (status %d)", n),
        OpdsEvent::Keygen => line!(ERR, c"LCPDEV", "Keygen failed"),
        OpdsEvent::Enroll => line!(ERR, c"LCPDEV", "Enroll failed (status %d)", n),
        OpdsEvent::Identity => line!(ERR, c"LCPDEV", "Cannot persist device identity"),
        OpdsEvent::Enrolled => line!(INF, c"LCPDEV", "Enrolled as %s", a),
        OpdsEvent::WrapFailed => line!(ERR, c"BKEY", "Wrap failed"),
    }
}

pub(crate) fn truncated() {
    line!(INF, c"OPDS", "Feed truncated to fit memory")
}
pub(crate) fn mkdir_failed(folder: *const c_char) {
    line!(ERR, c"OPDS", "mkdir failed for %s, using SD root", folder)
}
pub(crate) fn not_epub(m: u32) {
    line!(
        ERR,
        c"OPDS",
        "Downloaded file is not an EPUB (magic %02x%02x%02x%02x)",
        m >> 24,
        (m >> 16) & 255,
        (m >> 8) & 255,
        m & 255
    )
}
pub(crate) fn downloading(url: *const c_char, path: *const c_char) {
    line!(DBG, c"OPDS", "Downloading: %s -> %s", url, path)
}
pub(crate) fn move_failed(path: *const c_char) {
    line!(ERR, c"OPDS", "Failed to move download to %s", path)
}
pub(crate) fn details_memory() {
    line!(ERR, c"OPDS", "OOM: publication details")
}
pub(crate) fn cover_heap() {
    line!(INF, c"OPDS", "Skipping cover: low heap")
}
pub(crate) fn cover_failed(code: i32) {
    line!(ERR, c"OPDS", "Cover download failed: %d", code)
}
pub(crate) fn tokens_failed(url: *const c_char) {
    line!(ERR, c"OPDS", "Failed to persist OPDS tokens for %s", url)
}
pub(crate) fn cache_failed(path: *const c_char) {
    line!(ERR, c"BookCache", "Failed to clear cache: %s", path)
}
pub(crate) fn cache_checked(path: *const c_char) {
    line!(
        DBG,
        c"BookCache",
        "Done checking metadata cache for: %s",
        path
    )
}
pub(crate) fn denied(path: *const c_char, manifest: bool) {
    if manifest {
        line!(ERR, c"PHTP", "Manifest file not allowed: %s", path)
    } else {
        line!(ERR, c"PEVT", "unsafe download dest rejected: %s", path)
    }
}
pub(crate) fn restore_error(path: *const c_char) {
    line!(ERR, c"PEVT", "restore of %s failed", path)
}
pub(crate) fn finished(name: *const u8, failed: bool, stalled: bool) {
    if failed {
        line!(ERR, c"PEVT", "%s: outbox rewrite failed", name)
    }
    line!(
        DBG,
        c"PEVT",
        "%s: drained (stalled=%d)",
        name,
        stalled as i32
    )
}
pub(crate) fn connected() {
    if DBG {
        xp_net_connected(
            c"Connected BSSID: %02x:%02x:%02x:%02x:%02x:%02x, channel: %d, RSSI: %d dBm\n".into(),
        )
    }
}
pub(crate) fn scroll(delta: i32, count: u16) {
    if DBG {
        xp_mode_scroll(c"%s swipe delta=%d count=%d\n".into(), delta, count)
    }
}
pub(crate) fn scene_error(invalid: bool) {
    if ERR {
        let fmt = if invalid {
            c"Invalid scene in %s\n"
        } else {
            c"Cannot build scene in %s\n"
        };
        xp_mode_scene_error(fmt.into())
    }
}

pub(crate) fn subscription(
    event: crate::plugin::SubscriptionDiagnostic,
    name: &core::ffi::CStr,
    key: &[u8],
    mask: u8,
) {
    use crate::plugin::SubscriptionDiagnostic::*;
    let tag = c"PEVT";
    // Names are suffixes of a terminated plugin directory. Keep the original
    // format and bound keys explicitly, as keys can be a borrowed JSON slice.
    let name = name.as_ptr();
    match event {
        Full => line!(ERR, tag, "subscription table full; ignoring %s", name),
        Long => line!(
            ERR,
            tag,
            "plugin name/path too long for events; ignoring %s",
            name
        ),
        Unknown => line!(
            DBG,
            tag,
            "%s: unknown event '%.*s' ignored",
            name,
            key.len() as i32,
            key.as_ptr()
        ),
        InvalidMeta => line!(
            ERR,
            tag,
            "%.*s require_meta is not a string; handler ignored",
            key.len() as i32,
            key.as_ptr()
        ),
        Added => line!(DBG, tag, "%s subscribes mask=0x%02x", name, u32::from(mask)),
    }
}

pub(crate) fn document_oom(tag: &core::ffi::CStr, size: usize, path: &core::ffi::CStr) {
    line!(
        ERR,
        tag,
        "readFileToString OOM: %u bytes for %s",
        size as u32,
        path.as_ptr()
    )
}
pub(crate) fn unreadable(cap: usize, path: &core::ffi::CStr) {
    line!(
        ERR,
        c"PCAT",
        "README unreadable, empty, or over %u bytes: %s",
        cap as u32,
        path.as_ptr()
    )
}
pub(crate) fn oversize(size: usize) {
    line!(
        ERR,
        c"PEVT",
        "event line too large (%u); dropped",
        size as u32
    )
}
pub(crate) fn open_error(name: &core::ffi::CStr) {
    line!(ERR, c"PEVT", "%s: outbox open failed", name.as_ptr())
}
pub(crate) fn short_write(name: &core::ffi::CStr) {
    line!(
        ERR,
        c"PEVT",
        "%s: short outbox append; event dropped",
        name.as_ptr()
    )
}
pub(crate) fn over_cap(name: &core::ffi::CStr) {
    line!(DBG, c"PEVT", "%s: outbox over cap, dropped", name.as_ptr())
}
pub(crate) fn remove_family(path: &core::ffi::CStr) {
    line!(
        ERR,
        c"FONT",
        "Failed to remove family dir: %s",
        path.as_ptr()
    )
}
