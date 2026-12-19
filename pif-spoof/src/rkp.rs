//! RKP manufacturer auto-match, merged into the CustomMyKeymint Zygisk payload.
//!
//! Ported from Najip/RKP-Mfr-Auto-Match (`zygisk/jni/main.cpp`, GPL-3.0-only). The module keeps
//! its settings in `/data/adb/rkp_mfr_auto/` (written by the shell side, `rkp/paths.sh`); the
//! root companion reads them and tells each app process what to do with `Build.MANUFACTURER`.
//!
//! Wire format (companion opcodes 5 and 6, big endian):
//!   OP_DECIDE: [5][u32 name_len][name][i32 uid]  ->  FRAME_LEN byte reply (see `Reply`)
//!   OP_REPORT: [6][u32 len][text]                ->  1 ack byte
//!
//! The kernel-object path of the original module (`kernel_covers`, rkpvb LKM) is not ported.

use std::{
    ffi::{CStr, CString},
    fs,
    io::{Read, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    ptr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
    time::Duration,
};

use jni::{
    JNIEnv,
    objects::{JClass, JObject, JString, JValue},
};
use libc::{c_char, c_int, c_void};
use zygisk_api::api::{V4, ZygiskApi, v4::ZygiskOption};

pub(super) const OP_DECIDE: u8 = 5;
pub(super) const OP_REPORT: u8 = 6;

const IPC_TIMEOUT: Duration = Duration::from_secs(2);
const PROP_VALUE_MAX: usize = 92;
const FRAME_LEN: usize = 4 + PROP_VALUE_MAX;
const MAX_NAME_BYTES: usize = 255;
const MAX_REPORT_BYTES: usize = 300;
const MAX_LOG_BYTES: u64 = 256 * 1024;

const MFR_PATH: &str = "/data/adb/rkp_mfr_auto/state/mfr";
const REAL_MFR_PATH: &str = "/data/adb/rkp_mfr_auto/state/real_mfr";
const CONF_PATH: &str = "/data/adb/rkp_mfr_auto/state/conf";
const EXCLUDE_PATH: &str = "/data/adb/rkp_mfr_auto/state/exclude";
const MODE_PATH: &str = "/data/adb/rkp_mfr_auto/state/mode";
const PROTECTED_PATH: &str = "/data/adb/rkp_mfr_auto/state/protected";
const CAM_AUTO_PATH: &str = "/data/adb/rkp_mfr_auto/state/cam_auto";
const HOT_APPLIED_PATH: &str = "/data/adb/rkp_mfr_auto/state/hot_applied";
const DEBUG_LOG_PATH: &str = "/data/adb/rkp_mfr_auto/logs/log";
const BOOT_ID_PATH: &str = "/proc/sys/kernel/random/boot_id";

// Detector apps compare the RKP keybox manufacturer with Build fields, so they get the keybox
// manufacturer in-process. Only Duck Detector is hardcoded; Key Attestation is deliberately
// not here (it is kept on the real manufacturer, see STOCK_IDENTITY_PACKAGES).
const DETECTOR_PACKAGES: &[&str] = &["com.eltavine.duckdetector"];

// Root managers and WebUI hosts always keep the real manufacturer.
const MANAGER_PACKAGES: &[&str] = &[
    "me.weishu.kernelsu",
    "com.rifsxd.ksunext",
    "com.sukisu.nova",
    "com.sukisu.ultra",
    "com.resukisu.resukisu",
    "org.bakasu.bakasu",
    "me.bmax.apatch",
    "com.topjohnwu.magisk",
    "io.github.huskydg.magisk",
    "com.dergoogler.mmrl",
    "com.dergoogler.mmrl.wx",
    "io.github.a13e300.ksuwebui",
];

// Attestation verifiers compare Build.MANUFACTURER with the keystore-attested value.
const STOCK_IDENTITY_PACKAGES: &[&str] =
    &["com.lingqing.trustattestor", "io.github.vvb2060.keyattestation"];

// System apps that misbehave on a spoofed manufacturer (cameras and the like).
const PROTECTED_SYSTEM_PACKAGES: &[&str] = &[
    "com.android.camera",
    "com.android.camera2",
    "com.sec.android.app.camera",
    "com.oneplus.camera",
    "com.oplus.camera",
    "com.huawei.camera",
];

const OVERRIDE_PROP: &str = "ro.appcompat_override.ro.product.manufacturer";
const OVERRIDE_ATTEST_PROP: &str = "ro.appcompat_override.ro.product.manufacturer_for_attestation";
const OVERRIDE_MIN_SDK: i32 = 37;

pub(super) const ACTION_NONE: u8 = 0;
const ACTION_STEALTH_JAVA: u8 = 1;
const ACTION_FULL_CAMERA: u8 = 2;
const ACTION_STEALTH_SPOOF: u8 = 3;

unsafe extern "C" {
    fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
}

fn prop_get(name: &str) -> String {
    let Ok(name) = CString::new(name) else {
        return String::new();
    };
    let mut buffer = [0u8; PROP_VALUE_MAX];
    let length = unsafe { __system_property_get(name.as_ptr(), buffer.as_mut_ptr().cast()) };
    if length <= 0 {
        return String::new();
    }
    let end = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());
    String::from_utf8_lossy(&buffer[..end]).into_owned()
}

// ---------------------------------------------------------------------------------------------
// Reply frame
// ---------------------------------------------------------------------------------------------

#[derive(Default, Debug, PartialEq, Eq)]
struct Reply {
    action: u8,
    hook_vendor: bool,
    prop_override: bool,
    debug: bool,
    target_mfr: String,
}

impl Reply {
    fn encode(&self) -> [u8; FRAME_LEN] {
        let mut frame = [0u8; FRAME_LEN];
        frame[0] = self.action;
        frame[1] = u8::from(self.hook_vendor);
        frame[2] = u8::from(self.prop_override);
        frame[3] = u8::from(self.debug);
        let bytes = self.target_mfr.as_bytes();
        let length = bytes.len().min(PROP_VALUE_MAX - 1);
        frame[4..4 + length].copy_from_slice(&bytes[..length]);
        frame
    }

    fn decode(frame: &[u8; FRAME_LEN]) -> Self {
        let value = &frame[4..];
        let end = value.iter().position(|byte| *byte == 0).unwrap_or(value.len());
        Self {
            action: frame[0],
            hook_vendor: frame[1] != 0,
            prop_override: frame[2] != 0,
            debug: frame[3] != 0,
            target_mfr: String::from_utf8_lossy(&value[..end]).into_owned(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Companion side (root): decide what an app process gets
// ---------------------------------------------------------------------------------------------

fn trim_line(line: &str) -> &str {
    line.trim_matches(['\n', '\r', ' ', '\t'])
}

fn pkg_matches(process: &str, pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    match process.strip_prefix(pattern) {
        Some(rest) => rest.is_empty() || rest.starts_with(':') || rest == "_zygote",
        None => false,
    }
}

fn pkg_or_subprocess(process: &str, package: &str) -> bool {
    if package.is_empty() {
        return false;
    }
    match process.strip_prefix(package) {
        Some(rest) => {
            rest.is_empty() || rest.starts_with(':') || rest.starts_with('.') || rest == "_zygote"
        }
        None => false,
    }
}

fn file_has_package(path: &str, process: &str) -> bool {
    let Ok(contents) = fs::read_to_string(path) else {
        return false;
    };
    contents
        .lines()
        .map(trim_line)
        .any(|line| !line.is_empty() && !line.starts_with('#') && pkg_matches(process, line))
}

fn read_single_line(path: &str) -> Option<String> {
    let contents = fs::read_to_string(path).ok()?;
    let line = trim_line(contents.lines().next()?);
    (!line.is_empty()).then(|| line.to_owned())
}

// Whitelist is the default of this build: only an explicit "black" in the mode file selects the
// blacklist (every app keeps its real manufacturer except the listed ones).
fn is_blacklist_mode() -> bool {
    read_single_line(MODE_PATH).as_deref() == Some("black")
}

fn is_listed_in(list: &[&str], process: &str, matcher: fn(&str, &str) -> bool) -> bool {
    !process.is_empty() && list.iter().any(|package| matcher(process, package))
}

fn is_protected_package(process: &str) -> bool {
    is_listed_in(PROTECTED_SYSTEM_PACKAGES, process, pkg_matches)
        || file_has_package(PROTECTED_PATH, process)
}

// Google's core packages must keep the keybox manufacturer: Play Integrity compares what they
// see with the keybox. Play services names most processes with a dot, so match both forms.
fn is_hardcoded_package(process: &str) -> bool {
    pkg_or_subprocess(process, "com.google.android.gms")
        || pkg_or_subprocess(process, "com.google.android.gsf")
        || pkg_or_subprocess(process, "com.android.vending")
        || pkg_matches(process, "com.google.android.GoogleCamera")
}

fn is_hot_applied_this_boot() -> bool {
    let Some(hot_line) = read_single_line(HOT_APPLIED_PATH) else {
        return false;
    };
    let Some(boot_id) = read_single_line(BOOT_ID_PATH) else {
        return true;
    };
    hot_line.strip_prefix(boot_id.as_str()).is_some_and(|rest| rest.starts_with('|'))
}

fn props_already_match(target: &str) -> bool {
    if target.is_empty() {
        return true;
    }
    // After a hot apply without reboot, zygote may still hold stale Build fields.
    if is_hot_applied_this_boot() {
        return false;
    }
    let current = prop_get("ro.product.manufacturer");
    let attest = prop_get("ro.product.manufacturer_for_attestation");
    let effective_attest = if attest.is_empty() { current.as_str() } else { attest.as_str() };
    current == target && effective_attest == target
}

// What libc answers for `prop` once the override lookup is on.
fn reads_as(prop: &str, override_prop: &str, want: &str, overridden: &mut bool) -> bool {
    let value = prop_get(override_prop);
    if !value.is_empty() {
        *overridden = true;
        return value == want;
    }
    prop_get(prop) == want
}

fn override_prop_ready(target: &str) -> bool {
    if target.is_empty() {
        return false;
    }
    let sdk = prop_get("ro.build.version.sdk").parse::<i32>().unwrap_or(0);
    if sdk < OVERRIDE_MIN_SDK {
        return false;
    }
    let mut overridden = false;
    reads_as("ro.product.manufacturer", OVERRIDE_PROP, target, &mut overridden)
        && reads_as(
            "ro.product.manufacturer_for_attestation",
            OVERRIDE_ATTEST_PROP,
            target,
            &mut overridden,
        )
        && overridden
}

#[derive(Default)]
struct Config {
    spoof_vendor: bool,
    debug: bool,
    stock_global: bool,
}

fn read_config() -> Config {
    let mut config = Config::default();
    if let Ok(contents) = fs::read_to_string(CONF_PATH) {
        for line in contents.lines().map(trim_line) {
            match line {
                "SPOOF_VENDOR_MFR=1" => config.spoof_vendor = true,
                "DEBUG_LOG=1" => config.debug = true,
                "STOCK_GLOBAL_MFR=1" => config.stock_global = true,
                _ => {}
            }
        }
    }
    config
}

/// A reply that applies `action` with the manufacturer stored in `path`; `None` when the file has
/// no value or the properties already read it.
fn reply_from(path: &str, action: u8) -> Option<Reply> {
    let target = read_single_line(path).filter(|value| !props_already_match(value))?;
    Some(Reply { action, target_mfr: target, ..Reply::default() })
}

fn decide(process: &str, config: &Config) -> (Reply, bool, bool) {
    let is_cam = file_has_package(CAM_AUTO_PATH, process);
    let listed = file_has_package(EXCLUDE_PATH, process);
    let is_detector = is_listed_in(DETECTOR_PACKAGES, process, pkg_or_subprocess);

    // is_wl: this app gets its real manufacturer back. Whitelist mode: the listed apps.
    // Blacklist mode: every app except the listed ones, detectors, Pixel Camera and Google core.
    let mut is_wl = if is_blacklist_mode() {
        !listed && !is_detector && !is_cam && !is_hardcoded_package(process)
    } else {
        listed && !is_detector
    };
    if is_listed_in(MANAGER_PACKAGES, process, pkg_matches)
        || is_listed_in(STOCK_IDENTITY_PACKAGES, process, pkg_matches)
        || is_protected_package(process)
    {
        is_wl = true;
    }
    // Detectors always get the spoof, whatever any list says.
    if is_detector {
        is_wl = false;
    }

    let reply = if config.stock_global {
        // ro.product.manufacturer stays stock globally; spoof the keybox value per app.
        if is_cam || is_wl {
            None
        } else {
            let action = if is_detector { ACTION_STEALTH_SPOOF } else { ACTION_STEALTH_JAVA };
            reply_from(MFR_PATH, action).map(|mut reply| {
                // only detectors read the prop below Java (see OVERRIDE_PROP)
                reply.prop_override = is_detector && override_prop_ready(&reply.target_mfr);
                reply
            })
        }
    } else if is_cam {
        read_single_line(REAL_MFR_PATH).map(|target| Reply {
            action: ACTION_FULL_CAMERA,
            hook_vendor: config.spoof_vendor,
            target_mfr: target,
            ..Reply::default()
        })
    } else if is_wl {
        reply_from(REAL_MFR_PATH, ACTION_STEALTH_JAVA)
    } else if is_detector {
        reply_from(MFR_PATH, ACTION_STEALTH_SPOOF).map(|mut reply| {
            reply.prop_override = override_prop_ready(&reply.target_mfr);
            reply
        })
    } else {
        None
    };
    (reply.unwrap_or_default(), is_cam, is_wl)
}

static LOG_LOCK: Mutex<()> = Mutex::new(());

fn timestamp() -> String {
    unsafe {
        let now = libc::time(ptr::null_mut());
        let mut parts: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut parts).is_null() {
            return String::from("boot");
        }
        let mut buffer = [0u8; 32];
        let written = libc::strftime(
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            c"%Y-%m-%d %H:%M:%S".as_ptr(),
            &parts,
        );
        String::from_utf8_lossy(&buffer[..written]).into_owned()
    }
}

fn append_log(text: &str) {
    let Ok(_guard) = LOG_LOCK.lock() else {
        return;
    };
    let truncate = fs::metadata(DEBUG_LOG_PATH).is_ok_and(|meta| meta.len() > MAX_LOG_BYTES);
    let mut options = fs::OpenOptions::new();
    options.create(true);
    if truncate {
        options.write(true).truncate(true);
    } else {
        options.append(true);
    }
    let Ok(mut file) = options.open(DEBUG_LOG_PATH) else {
        return;
    };
    let _ = writeln!(file, "[{}] [zygisk] {text}", timestamp());
    let _ = fs::set_permissions(DEBUG_LOG_PATH, fs::Permissions::from_mode(0o644));
}

fn log_decision(process: &str, reply: &Reply, config: &Config, is_cam: bool, is_wl: bool) {
    let action = match reply.action {
        ACTION_FULL_CAMERA => "FULL_CAM_RESTORE",
        ACTION_STEALTH_SPOOF => "DETECTOR_SPOOF+DLCLOSE",
        ACTION_STEALTH_JAVA if config.stock_global => "STEALTH_SPOOF+DLCLOSE",
        ACTION_STEALTH_JAVA => "STEALTH_RESTORE+DLCLOSE",
        _ => "DLCLOSE",
    };
    let mfr = if reply.target_mfr.is_empty() { "-" } else { reply.target_mfr.as_str() };
    append_log(&format!(
        "{process} -> {action} mfr={mfr} (stock_global={} cam={} wl={} prop_override={})",
        u8::from(config.stock_global),
        u8::from(is_cam),
        u8::from(is_wl),
        u8::from(reply.prop_override)
    ));
}

/// Companion side of `OP_DECIDE`; the opcode byte is already consumed.
pub(super) fn serve_decide(stream: &mut UnixStream) {
    if stream.set_read_timeout(Some(IPC_TIMEOUT)).is_err()
        || stream.set_write_timeout(Some(IPC_TIMEOUT)).is_err()
    {
        return;
    }
    let mut length = [0u8; 4];
    if stream.read_exact(&mut length).is_err() {
        return;
    }
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_NAME_BYTES {
        let _ = stream.write_all(&Reply::default().encode());
        return;
    }
    let mut name = vec![0u8; length];
    let mut uid = [0u8; 4];
    if stream.read_exact(&mut name).is_err() || stream.read_exact(&mut uid).is_err() {
        return;
    }
    let process = String::from_utf8_lossy(&name).into_owned();
    let config = read_config();
    let (mut reply, is_cam, is_wl) = decide(&process, &config);
    if config.debug {
        reply.debug = true;
        log_decision(&process, &reply, &config, is_cam, is_wl);
    }
    let _ = stream.write_all(&reply.encode());
}

/// Companion side of `OP_REPORT`: one printable line for the debug log.
pub(super) fn serve_report(stream: &mut UnixStream) {
    if stream.set_read_timeout(Some(IPC_TIMEOUT)).is_err()
        || stream.set_write_timeout(Some(IPC_TIMEOUT)).is_err()
    {
        return;
    }
    let mut length = [0u8; 4];
    if stream.read_exact(&mut length).is_err() {
        return;
    }
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_REPORT_BYTES {
        return;
    }
    let mut text = vec![0u8; length];
    if stream.read_exact(&mut text).is_err() {
        return;
    }
    let printable: String = text
        .iter()
        .map(|byte| if (0x20..=0x7e).contains(byte) { char::from(*byte) } else { '?' })
        .collect();
    append_log(&printable);
    let _ = stream.write_all(&[0]);
}

// ---------------------------------------------------------------------------------------------
// App side (inside the specializing process)
// ---------------------------------------------------------------------------------------------

static TARGET_MFR: OnceLock<CString> = OnceLock::new();
static HOOK_VENDOR: AtomicBool = AtomicBool::new(false);
static ORIGINAL_READ_CALLBACK: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static ORIGINAL_PROP_GET: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

type PropCallback = unsafe extern "C" fn(
    cookie: *mut c_void,
    name: *const c_char,
    value: *const c_char,
    serial: u32,
);
type PropReadCallbackFn = unsafe extern "C" fn(*const c_void, Option<PropCallback>, *mut c_void);
type PropGetFn = unsafe extern "C" fn(*const c_char, *mut c_char) -> c_int;

fn is_target_prop(name: *const c_char) -> bool {
    if name.is_null() {
        return false;
    }
    let name = unsafe { CStr::from_ptr(name) }.to_bytes();
    name == b"ro.product.manufacturer"
        || name == b"ro.product.manufacturer_for_attestation"
        || (HOOK_VENDOR.load(Ordering::Relaxed) && name == b"ro.product.vendor.manufacturer")
}

struct CallbackWrap {
    callback: PropCallback,
    cookie: *mut c_void,
}

unsafe extern "C" fn wrapped_callback(
    cookie: *mut c_void,
    name: *const c_char,
    value: *const c_char,
    serial: u32,
) {
    let wrap = unsafe { &*(cookie as *const CallbackWrap) };
    match TARGET_MFR.get() {
        Some(target) if is_target_prop(name) => unsafe {
            (wrap.callback)(wrap.cookie, name, target.as_ptr(), serial);
        },
        _ => unsafe { (wrap.callback)(wrap.cookie, name, value, serial) },
    }
}

unsafe extern "C" fn hooked_read_callback(
    info: *const c_void,
    callback: Option<PropCallback>,
    cookie: *mut c_void,
) {
    let original = ORIGINAL_READ_CALLBACK.load(Ordering::Acquire);
    if original.is_null() {
        return;
    }
    let original = unsafe { std::mem::transmute::<*mut c_void, PropReadCallbackFn>(original) };
    match (TARGET_MFR.get(), callback) {
        (Some(_), Some(callback)) => {
            let mut wrap = CallbackWrap { callback, cookie };
            unsafe {
                original(info, Some(wrapped_callback), (&mut wrap as *mut CallbackWrap).cast());
            }
        }
        _ => unsafe { original(info, callback, cookie) },
    }
}

unsafe extern "C" fn hooked_prop_get(name: *const c_char, value: *mut c_char) -> c_int {
    let spoofed = TARGET_MFR.get().filter(|_| !value.is_null() && is_target_prop(name));
    if let Some(target) = spoofed {
        let bytes = target.as_bytes();
        let length = bytes.len().min(PROP_VALUE_MAX - 1);
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr().cast::<c_char>(), value, length);
            *value.add(length) = 0;
        }
        return length as c_int;
    }
    let original = ORIGINAL_PROP_GET.load(Ordering::Acquire);
    if original.is_null() {
        return 0;
    }
    let original = unsafe { std::mem::transmute::<*mut c_void, PropGetFn>(original) };
    unsafe { original(name, value) }
}

fn current_tid() -> libc::pid_t {
    unsafe { libc::syscall(libc::SYS_gettid) as libc::pid_t }
}

// Android 17: once __system_properties_zygote_reload() ran in this process, every property
// lookup tries "ro.appcompat_override.<name>" first. Returns 1 when libc now answers both
// manufacturer props with `want`, 0 when it does not, -1 when libc has no such function.
fn enable_prop_override(want: &str) -> i32 {
    // The bionic function aborts off the main thread.
    if unsafe { libc::getpid() } != current_tid() {
        return -1;
    }
    let symbol =
        unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"__system_properties_zygote_reload".as_ptr()) };
    if symbol.is_null() {
        return -1;
    }
    let reload =
        unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> c_int>(symbol) };
    unsafe { reload() };
    let ok = prop_get("ro.product.manufacturer") == want
        && prop_get("ro.product.manufacturer_for_attestation") == want;
    i32::from(ok)
}

fn find_lib_dev_inode(suffix: &str) -> Option<(libc::dev_t, libc::ino_t)> {
    let maps = fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 6 || !fields[5].ends_with(suffix) {
            continue;
        }
        let Some((major, minor)) = fields[3].split_once(':') else {
            continue;
        };
        let (Ok(major), Ok(minor), Ok(inode)) = (
            u32::from_str_radix(major, 16),
            u32::from_str_radix(minor, 16),
            fields[4].parse::<libc::ino_t>(),
        ) else {
            continue;
        };
        return Some((libc::makedev(major, minor), inode));
    }
    None
}

fn install_camera_hooks(api: &mut ZygiskApi<'_, V4>) -> bool {
    let Some((device, inode)) = find_lib_dev_inode("/libandroid_runtime.so") else {
        return false;
    };
    // LSPlt fills the backup slots at commit time, so they must outlive this function.
    let read_slot: &'static mut *const () = Box::leak(Box::new(ptr::null()));
    let get_slot: &'static mut *const () = Box::leak(Box::new(ptr::null()));
    unsafe {
        api.plt_hook_register(
            device,
            inode,
            c"__system_property_read_callback",
            hooked_read_callback as *const (),
            &mut *read_slot,
        );
        api.plt_hook_register(
            device,
            inode,
            c"__system_property_get",
            hooked_prop_get as *const (),
            &mut *get_slot,
        );
    }
    let committed = api.plt_hook_commit().is_ok();
    if !read_slot.is_null() {
        ORIGINAL_READ_CALLBACK.store((*read_slot).cast_mut().cast(), Ordering::Release);
    }
    if !get_slot.is_null() {
        ORIGINAL_PROP_GET.store((*get_slot).cast_mut().cast(), Ordering::Release);
    }
    committed && (!read_slot.is_null() || !get_slot.is_null())
}

fn ask_companion(stream: &mut UnixStream, process: &str, uid: i32) -> std::io::Result<Reply> {
    stream.set_read_timeout(Some(IPC_TIMEOUT))?;
    stream.set_write_timeout(Some(IPC_TIMEOUT))?;
    let mut message = Vec::with_capacity(1 + 4 + process.len() + 4);
    message.push(OP_DECIDE);
    message.extend_from_slice(&(process.len() as u32).to_be_bytes());
    message.extend_from_slice(process.as_bytes());
    message.extend_from_slice(&uid.to_be_bytes());
    stream.write_all(&message)?;
    let mut frame = [0u8; FRAME_LEN];
    stream.read_exact(&mut frame)?;
    Ok(Reply::decode(&frame))
}

fn report_override(api: &mut ZygiskApi<'_, V4>, process: &str, result: i32) {
    let text = format!(
        "{process}: property override {}",
        match result {
            1 => "on, libc says the keybox manufacturer",
            0 => "on, but libc does not say the keybox manufacturer (override prop not readable?)",
            _ => "not available in this libc",
        }
    );
    let text = &text.as_bytes()[..text.len().min(MAX_REPORT_BYTES)];
    let _ = api.with_companion(|stream| -> std::io::Result<()> {
        stream.set_read_timeout(Some(IPC_TIMEOUT))?;
        stream.set_write_timeout(Some(IPC_TIMEOUT))?;
        let mut message = Vec::with_capacity(5 + text.len());
        message.push(OP_REPORT);
        message.extend_from_slice(&(text.len() as u32).to_be_bytes());
        message.extend_from_slice(text);
        stream.write_all(&message)?;
        let mut ack = [0u8; 1];
        stream.read_exact(&mut ack)
    });
}

/// Runs in `pre_app_specialize` for every app process that no other CustomMyKeymint feature
/// claimed. Returns the action chosen for `post_app_specialize`; when there is nothing to do
/// (or only a Java-side change is needed) the module library is scheduled for unloading, so
/// no Zygisk mapping stays behind in ordinary apps.
pub(super) fn prepare(api: &mut ZygiskApi<'_, V4>, process: Option<&str>, uid: i32) -> u8 {
    let Some(process) = process.filter(|name| !name.is_empty() && name.len() <= MAX_NAME_BYTES)
    else {
        api.set_option(ZygiskOption::DlCloseModuleLibrary);
        return ACTION_NONE;
    };
    let reply = match api.with_companion(|stream| ask_companion(stream, process, uid)) {
        Ok(Ok(reply)) => reply,
        _ => {
            api.set_option(ZygiskOption::DlCloseModuleLibrary);
            return ACTION_NONE;
        }
    };
    if reply.action == ACTION_NONE || reply.target_mfr.is_empty() {
        api.set_option(ZygiskOption::DlCloseModuleLibrary);
        return ACTION_NONE;
    }
    let Ok(target) = CString::new(reply.target_mfr.as_str()) else {
        api.set_option(ZygiskOption::DlCloseModuleLibrary);
        return ACTION_NONE;
    };
    let _ = TARGET_MFR.set(target);
    HOOK_VENDOR.store(reply.hook_vendor, Ordering::Relaxed);

    if reply.prop_override {
        let result = enable_prop_override(&reply.target_mfr);
        if reply.debug {
            report_override(api, process, result);
        }
    }

    if matches!(reply.action, ACTION_STEALTH_JAVA | ACTION_STEALTH_SPOOF) {
        // Unloaded right after post_app_specialize sets the Java fields.
        api.set_option(ZygiskOption::DlCloseModuleLibrary);
        return reply.action;
    }

    // ACTION_FULL_CAMERA: restore the stock manufacturer natively as well as in Java.
    if !install_camera_hooks(api) {
        api.set_option(ZygiskOption::DlCloseModuleLibrary);
    }
    reply.action
}

fn clear_exception(env: &mut JNIEnv<'_>) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}

fn set_build_field(env: &mut JNIEnv<'_>, class: &JClass<'_>, name: &str, value: &str) {
    match env.get_static_field(class, name, "Ljava/lang/String;").and_then(|field| field.l()) {
        Ok(current) if !current.is_null() => {
            let current = JString::from(current);
            let same = env.get_string(&current).map(String::from).is_ok_and(|text| text == value);
            let _ = env.delete_local_ref(current);
            if same {
                return;
            }
        }
        Ok(_) => {}
        Err(_) => {
            clear_exception(env);
            return;
        }
    }
    let Ok(new_value) = env.new_string(value) else {
        clear_exception(env);
        return;
    };
    let object = JObject::from(new_value);
    if env
        .set_static_field(class, (class, name, "Ljava/lang/String;"), JValue::Object(&object))
        .is_err()
    {
        clear_exception(env);
    }
    let _ = env.delete_local_ref(object);
}

/// Runs in `post_app_specialize` when `prepare` chose an action.
pub(super) fn apply_build_fields(env: &mut JNIEnv<'_>) {
    let Some(target) = TARGET_MFR.get().and_then(|value| value.to_str().ok()) else {
        return;
    };
    let result = env.with_local_frame(8, |env| -> jni::errors::Result<()> {
        let build = env.find_class("android/os/Build")?;
        set_build_field(env, &build, "MANUFACTURER", target);
        set_build_field(env, &build, "MANUFACTURER_FOR_ATTESTATION", target);
        Ok(())
    });
    if result.is_err() {
        clear_exception(env);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_matching_follows_the_original_rules() {
        assert!(pkg_matches("com.a.b", "com.a.b"));
        assert!(pkg_matches("com.a.b:service", "com.a.b"));
        assert!(pkg_matches("com.a.b_zygote", "com.a.b"));
        assert!(!pkg_matches("com.a.bc", "com.a.b"));
        assert!(!pkg_matches("com.a.b.sub", "com.a.b"));
        assert!(pkg_or_subprocess("com.a.b.sub", "com.a.b"));
        assert!(!pkg_or_subprocess("com.a.bc", "com.a.b"));
        assert!(!pkg_matches("anything", ""));
    }

    #[test]
    fn google_core_processes_are_hardcoded() {
        assert!(is_hardcoded_package("com.google.android.gms.unstable"));
        assert!(is_hardcoded_package("com.google.android.gms"));
        assert!(is_hardcoded_package("com.android.vending:background"));
        assert!(!is_hardcoded_package("com.example.app"));
    }

    #[test]
    fn reply_frame_round_trips() {
        let reply = Reply {
            action: ACTION_STEALTH_SPOOF,
            hook_vendor: true,
            prop_override: true,
            debug: false,
            target_mfr: String::from("nubia"),
        };
        assert_eq!(Reply::decode(&reply.encode()), reply);
        let long = Reply { target_mfr: "x".repeat(200), ..Reply::default() };
        assert_eq!(Reply::decode(&long.encode()).target_mfr.len(), PROP_VALUE_MAX - 1);
    }
}
