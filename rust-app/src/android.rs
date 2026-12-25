//! The JNI bridge to the NativeActivity.
//!
//! Slint's Android backend runs the app inside `android_main`, which hands us
//! the android-activity `AndroidApp` handle. Before `slint::android::init`
//! consumes it we take the JavaVM and the Activity object, keep a global ref,
//! and from then on call Android APIs straight from Rust: package queries and
//! app launches are fat, rare calls, so they cross the bridge; nothing per
//! frame ever does.
//!
//! Every call here is best-effort: a launcher that cannot list apps must still
//! show its UI, so failures are logged and answered with an empty result.

use std::ffi::c_void;
use std::sync::{Arc, RwLock};

use jni::objects::{Global, JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::jobject;
use jni::{Env, JavaVM, jni_sig, jni_str};

struct Bridge {
    vm: JavaVM,
    activity: Global<JObject<'static>>,
}

/// Upper bound on a single asset read (the CA bundle is ~190 KB, the license
/// texts ~40 KB; this guards against an APK asset running the loop wild).
const MAX_ASSET_BYTES: usize = 32 * 1024 * 1024;

/// The Activity rebinds on recreation: `android_main` runs again on a fresh
/// thread per Activity, so `init` replaces the stored bridge; callers hold
/// their own `Arc` for the duration of a call.
static BRIDGE: RwLock<Option<Arc<Bridge>>> = RwLock::new(None);

fn bridge() -> Option<Arc<Bridge>> {
    BRIDGE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Attach the current thread for one JNI operation and clear any pending Java
/// exception on failure so subsequent bridge calls start from a clean JVM state.
fn jni_call<T>(
    vm: &JavaVM,
    op: impl for<'local> FnOnce(&mut Env<'local>) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    vm.attach_current_thread(|env| {
        let result = op(env);
        // Void JNI calls (close(), addFlags(), setBounds(), ...) return Ok
        // even when the Java method threw; a pending exception left behind
        // poisons the next bridge call on this thread, and ART can abort a
        // thread that detaches with one pending. Always drain it; if the op
        // itself reported Ok, surface the swallowed failure as Err so
        // callers log it like every other bridge failure.
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
            if result.is_ok() {
                return Err(jni::errors::Error::JavaException);
            }
        }
        result
    })
}

/// Keep the VM and Activity, replacing any bridge left by a destroyed
/// Activity. Called on the `android_main` thread, which is the one the
/// Activity object belongs to.
pub fn init(vm: *mut c_void, activity: *mut c_void) {
    // jni 0.22 from_raw is infallible (singleton JavaVM).
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    let result = vm.attach_current_thread(|env| {
        let obj = unsafe { JObject::from_raw(env, activity as jobject) };
        env.new_global_ref(obj)
    });
    match result {
        Ok(activity) => {
            let previous = BRIDGE
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .replace(Arc::new(Bridge { vm, activity }));
            if previous.is_some() {
                log::info!("jni: bridge re-bound to the recreated activity");
            }
        }
        Err(error) => log::warn!("jni: cannot hold the activity: {error}"),
    }
}

/// Installed apps that declare a Leanback (TV) launcher entry, as
/// (package, label) sorted by label. `Err` when the bridge is unavailable or
/// the query itself fails, so the UI can tell an error from an empty TV.
pub fn launcher_apps() -> Result<Vec<(String, String)>, String> {
    let bridge = bridge().ok_or("the JNI bridge is unavailable")?;
    query_launcher_apps(&bridge).map_err(|error| error.to_string())
}

fn query_launcher_apps(bridge: &Bridge) -> jni::errors::Result<Vec<(String, String)>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        // The walk holds ~10 local refs per listed app; app-dense TVs would
        // blow the per-thread table (ART aborts past 8192), so everything
        // runs inside one scoped frame. The returned strings are owned.
        env.with_local_frame(64, |env| query_apps_in_frame(env, activity))
    })
}

/// The PackageManager walk itself; only ever called inside a local frame.
fn query_apps_in_frame(
    env: &mut Env<'_>,
    activity: &JObject<'_>,
) -> jni::errors::Result<Vec<(String, String)>> {
    {
        let manager = env.call_method(
            activity,
            jni_str!("getPackageManager"),
            jni_sig!("()Landroid/content/pm/PackageManager;"),
            &[],
        )?;
        let manager = manager.l()?;

        let main = JObject::from(env.new_string("android.intent.action.MAIN")?);
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&main)],
        )?;
        let leanback = JObject::from(env.new_string("android.intent.category.LEANBACK_LAUNCHER")?);
        env.call_method(
            &intent,
            jni_str!("addCategory"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&leanback)],
        )?;

        let list = env.call_method(
            &manager,
            jni_str!("queryIntentActivities"),
            jni_sig!("(Landroid/content/Intent;I)Ljava/util/List;"),
            &[JValue::Object(&intent), JValue::Int(0)],
        )?;
        let list = list.l()?;
        let size = env
            .call_method(&list, jni_str!("size"), jni_sig!("()I"), &[])?
            .i()?;

        let mut apps = Vec::with_capacity(size as usize);
        for index in 0..size {
            let info = env.call_method(
                &list,
                jni_str!("get"),
                jni_sig!("(I)Ljava/lang/Object;"),
                &[JValue::Int(index)],
            )?;
            let info = info.l()?;
            let activity_info = env.get_field(
                &info,
                jni_str!("activityInfo"),
                jni_sig!("Landroid/content/pm/ActivityInfo;"),
            )?;
            let activity_info = activity_info.l()?;
            let package = env.get_field(
                &activity_info,
                jni_str!("packageName"),
                jni_sig!("Ljava/lang/String;"),
            )?;
            let package = JString::cast_local(env, package.l()?)?;
            let package = package.try_to_string(env)?;
            // ResolveInfo.loadLabel is what the TV's own launcher shows.
            let label = env.call_method(
                &info,
                jni_str!("loadLabel"),
                jni_sig!("(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;"),
                &[JValue::Object(&manager)],
            )?;
            let label = label.l()?;
            let label = env.call_method(
                &label,
                jni_str!("toString"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?;
            let label = JString::cast_local(env, label.l()?)?;
            let label = label.try_to_string(env)?;
            apps.push((package, label));
        }
        apps.sort();
        apps.dedup();
        apps.sort_by_key(|(_, label)| label.to_lowercase());
        Ok(apps)
    }
}

/// A string extra from the Activity's launch intent, e.g.
/// `am start ... --es index-url http://host/list.m3u`. `None` when absent.
/// Read at startup only: a warm relaunch (`am start` on the existing task)
/// brings the task forward without delivering new extras — `getIntent()`
/// still returns the original — so config extras need a cold start
/// (`adb shell am force-stop dev.hightv.tv` first).
pub fn intent_extra(key: &str) -> Option<String> {
    let bridge = bridge()?;
    match try_intent_extra(&bridge, key) {
        Ok(value) => value,
        Err(error) => {
            log::warn!("jni: intent extra {key} failed: {error}");
            None
        }
    }
}

fn try_intent_extra(bridge: &Bridge, key: &str) -> jni::errors::Result<Option<String>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let intent = env
            .call_method(
                activity,
                jni_str!("getIntent"),
                jni_sig!("()Landroid/content/Intent;"),
                &[],
            )?
            .l()?;
        if intent.is_null() {
            return Ok(None);
        }
        let key = JObject::from(env.new_string(key)?);
        let value = env
            .call_method(
                &intent,
                jni_str!("getStringExtra"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&key)],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        let value = JString::cast_local(env, value)?;
        Ok(Some(value.try_to_string(env)?))
    })
}

/// The app's private files directory (writable, owned by this app).
pub fn files_dir() -> Option<String> {
    let bridge = bridge()?;
    match try_files_dir(&bridge) {
        Ok(path) => Some(path),
        Err(error) => {
            log::warn!("jni: files dir failed: {error}");
            None
        }
    }
}

fn try_files_dir(bridge: &Bridge) -> jni::errors::Result<String> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let dir = env
            .call_method(
                activity,
                jni_str!("getFilesDir"),
                jni_sig!("()Ljava/io/File;"),
                &[],
            )?
            .l()?;
        let path = env
            .call_method(
                &dir,
                jni_str!("getAbsolutePath"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let path = JString::cast_local(env, path)?;
        path.try_to_string(env)
    })
}

/// The app's external files directory (`getExternalFilesDir(null)`), which
/// the user can reach over USB or adb. `None` without shared storage.
pub fn external_files_dir() -> Option<String> {
    let bridge = bridge()?;
    match try_external_files_dir(&bridge) {
        Ok(path) => path,
        Err(error) => {
            log::warn!("jni: external files dir failed: {error}");
            None
        }
    }
}

fn try_external_files_dir(bridge: &Bridge) -> jni::errors::Result<Option<String>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let dir = env
            .call_method(
                activity,
                jni_str!("getExternalFilesDir"),
                jni_sig!("(Ljava/lang/String;)Ljava/io/File;"),
                &[JValue::Object(&JObject::null())],
            )?
            .l()?;
        if dir.is_null() {
            return Ok(None);
        }
        let path = env
            .call_method(
                &dir,
                jni_str!("getAbsolutePath"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let path = JString::cast_local(env, path)?;
        path.try_to_string(env).map(Some)
    })
}

/// Resolve an app class through the Activity's ClassLoader. `FindClass` on a
/// native-attached thread only sees the bootstrap loader, so app classes
/// (`dev.hightv.tv.PlaybackService`) must be loaded from the app's loader.
fn app_class<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'_>,
    name: &str,
) -> jni::errors::Result<JClass<'local>> {
    // Context.getClassLoader() is the app's PathClassLoader; the Activity
    // instance's own class is the framework NativeActivity (boot loader), so
    // `activity.getClass().getClassLoader()` would be the bootstrap loader.
    let loader = env
        .call_method(
            activity,
            jni_str!("getClassLoader"),
            jni_sig!("()Ljava/lang/ClassLoader;"),
            &[],
        )?
        .l()?;
    let class_name = JObject::from(env.new_string(name)?);
    let class = env
        .call_method(
            &loader,
            jni_str!("loadClass"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
            &[JValue::Object(&class_name)],
        )?
        .l()?;
    env.cast_local::<JClass>(class)
}

/// Push title + play state to the framework MediaSession service, which owns
/// the Now Playing notification. Best-effort: `false` when the bridge or the
/// service call fails (logged, never fatal to playback).
pub fn playback_update(title: &str, playing: bool) -> bool {
    let Some(bridge) = bridge() else {
        return false;
    };
    match try_playback_update(&bridge, title, playing) {
        Ok(()) => true,
        Err(error) => {
            log::warn!("jni: playback update failed: {error}");
            false
        }
    }
}

fn try_playback_update(bridge: &Bridge, title: &str, playing: bool) -> jni::errors::Result<()> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let class = app_class(env, activity, "dev.hightv.tv.PlaybackService")?;
        let title = JObject::from(env.new_string(title)?);
        env.call_static_method(
            &class,
            jni_str!("update"),
            jni_sig!("(Landroid/content/Context;Ljava/lang/String;Z)V"),
            &[
                JValue::Object(activity),
                JValue::Object(&title),
                JValue::Bool(playing),
            ],
        )?;
        Ok(())
    })
}

/// Remove the Now Playing notification and release the MediaSession.
pub fn playback_stop() {
    let Some(bridge) = bridge() else {
        return;
    };
    if let Err(error) = try_playback_stop(&bridge) {
        log::warn!("jni: playback stop failed: {error}");
    }
}

fn try_playback_stop(bridge: &Bridge) -> jni::errors::Result<()> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let class = app_class(env, activity, "dev.hightv.tv.PlaybackService")?;
        env.call_static_method(
            &class,
            jni_str!("stop"),
            jni_sig!("(Landroid/content/Context;)V"),
            &[JValue::Object(activity)],
        )?;
        Ok(())
    })
}

/// The device's UTC offset in seconds, from java.util.TimeZone. `None` when
/// the bridge or query fails, so callers can fall back to the IP timezone.
pub fn utc_offset_seconds() -> Option<i64> {
    let bridge = bridge()?;
    match try_utc_offset(&bridge) {
        Ok(offset) => Some(offset),
        Err(error) => {
            log::warn!("jni: utc offset failed: {error}");
            None
        }
    }
}

fn try_utc_offset(bridge: &Bridge) -> jni::errors::Result<i64> {
    jni_call(&bridge.vm, |env| {
        let zone = env
            .call_static_method(
                jni_str!("java/util/TimeZone"),
                jni_str!("getDefault"),
                jni_sig!("()Ljava/util/TimeZone;"),
                &[],
            )?
            .l()?;
        let millis = env
            .call_static_method(
                jni_str!("java/lang/System"),
                jni_str!("currentTimeMillis"),
                jni_sig!("()J"),
                &[],
            )?
            .j()?;
        // getOffset returns milliseconds east of UTC for that instant (DST aware).
        let offset = env
            .call_method(
                &zone,
                jni_str!("getOffset"),
                jni_sig!("(J)I"),
                &[JValue::Long(millis)],
            )?
            .i()?;
        Ok((offset / 1000) as i64)
    })
}

/// The device locale's country code (uppercase ISO-3166, e.g. `AU`), or an
/// empty string when unknown. Used as the initial holiday-greeting region
/// before `ipwho.is` resolves; fat and rare, read once at startup.
pub fn locale_country() -> String {
    let Some(bridge) = bridge() else {
        return String::new();
    };
    match try_locale_country(&bridge) {
        Ok(country) => country,
        Err(error) => {
            log::warn!("jni: locale country failed: {error}");
            String::new()
        }
    }
}

fn try_locale_country(bridge: &Bridge) -> jni::errors::Result<String> {
    jni_call(&bridge.vm, |env| {
        let locale = env
            .call_static_method(
                jni_str!("java/util/Locale"),
                jni_str!("getDefault"),
                jni_sig!("()Ljava/util/Locale;"),
                &[],
            )?
            .l()?;
        let country = env
            .call_method(
                &locale,
                jni_str!("getCountry"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        if country.is_null() {
            return Ok(String::new());
        }
        let country = JString::cast_local(env, country)?;
        Ok(country.try_to_string(env)?.trim().to_ascii_uppercase())
    })
}

/// Whether the device's system 12/24-hour clock setting is 24-hour
/// (`android.text.format.DateFormat.is24HourFormat(Context)`). `None` when
/// the bridge or call fails; callers keep a sensible default.
pub fn is_24_hour_format() -> Option<bool> {
    let bridge = bridge()?;
    match try_is_24_hour_format(&bridge) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: 24-hour format query failed: {error}");
            None
        }
    }
}

fn try_is_24_hour_format(bridge: &Bridge) -> jni::errors::Result<bool> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.call_static_method(
            jni_str!("android/text/format/DateFormat"),
            jni_str!("is24HourFormat"),
            jni_sig!("(Landroid/content/Context;)Z"),
            &[JValue::Object(activity)],
        )?
        .z()
    })
}

/// The system animator duration scale (`Settings.Global.ANIMATOR_DURATION_SCALE`):
/// 1.0 = normal, 0.0 = animations removed ("Remove animations" accessibility
/// setting or the developer-option scale). `None` when the bridge or query
/// fails; callers keep normal motion.
pub fn animator_duration_scale() -> Option<f32> {
    let bridge = bridge()?;
    match try_animator_duration_scale(&bridge) {
        Ok(scale) => Some(scale),
        Err(error) => {
            log::warn!("jni: animator duration scale query failed: {error}");
            None
        }
    }
}

fn try_animator_duration_scale(bridge: &Bridge) -> jni::errors::Result<f32> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let resolver = env
            .call_method(
                activity,
                jni_str!("getContentResolver"),
                jni_sig!("()Landroid/content/ContentResolver;"),
                &[],
            )?
            .l()?;
        let key = JObject::from(env.new_string("animator_duration_scale")?);
        env.call_static_method(
            jni_str!("android/provider/Settings$Global"),
            jni_str!("getFloat"),
            jni_sig!("(Landroid/content/ContentResolver;Ljava/lang/String;F)F"),
            &[
                JValue::Object(&resolver),
                JValue::Object(&key),
                JValue::Float(1.0),
            ],
        )?
        .f()
    })
}

/// The system memory view (`ActivityManager.MemoryInfo`): available/total RAM,
/// the system's low-memory threshold and its `lowMemory` flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryStatus {
    pub avail_bytes: u64,
    pub total_bytes: u64,
    pub threshold_bytes: u64,
    pub low: bool,
}

/// One `ActivityManager.MemoryInfo` read. `None` without the bridge or when
/// the call fails (logged).
pub fn memory_status() -> Option<MemoryStatus> {
    let bridge = bridge()?;
    match try_memory_status(&bridge) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: memory status failed: {error}");
            None
        }
    }
}

fn try_memory_status(bridge: &Bridge) -> jni::errors::Result<MemoryStatus> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(12, |env| {
            let service = env.new_string("activity")?;
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&service)],
                )?
                .l()?;
            let info = env.new_object(
                jni_str!("android/app/ActivityManager$MemoryInfo"),
                jni_sig!("()V"),
                &[],
            )?;
            env.call_method(
                &manager,
                jni_str!("getMemoryInfo"),
                jni_sig!("(Landroid/app/ActivityManager$MemoryInfo;)V"),
                &[JValue::Object(&info)],
            )?;
            let avail = env
                .get_field(&info, jni_str!("availMem"), jni_sig!("J"))?
                .j()?;
            let total = env
                .get_field(&info, jni_str!("totalMem"), jni_sig!("J"))?
                .j()?;
            let threshold = env
                .get_field(&info, jni_str!("threshold"), jni_sig!("J"))?
                .j()?;
            let low = env
                .get_field(&info, jni_str!("lowMemory"), jni_sig!("Z"))?
                .z()?;
            Ok(MemoryStatus {
                avail_bytes: avail.max(0) as u64,
                total_bytes: total.max(0) as u64,
                threshold_bytes: threshold.max(0) as u64,
                low,
            })
        })
    })
}

/// (available, total) RAM in bytes (ActivityManager.MemoryInfo).
pub fn ram_info() -> Option<(u64, u64)> {
    memory_status().map(|status| (status.avail_bytes, status.total_bytes))
}

/// The device's Java heap budget in MB (ActivityManager.getMemoryClass).
/// `None` when the bridge or the call fails; callers keep their defaults.
/// Config uses this to scale the playlist/guide limits to the device.
pub fn memory_class_mb() -> Option<i32> {
    let bridge = bridge()?;
    match try_memory_class(&bridge) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: memory class failed: {error}");
            None
        }
    }
}

fn try_memory_class(bridge: &Bridge) -> jni::errors::Result<i32> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        // Hoisted: new_string borrows env mutably, so it cannot sit inside
        // the call_method argument list.
        let service = env.new_string("activity")?;
        let manager = env
            .call_method(
                activity,
                jni_str!("getSystemService"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&service)],
            )?
            .l()?;
        env.call_method(&manager, jni_str!("getMemoryClass"), jni_sig!("()I"), &[])?
            .i()
    })
}

/// Open the system Settings app through the standard ACTION_SETTINGS intent.
/// Works on every OEM build, unlike the `com.android.tv.settings` package
/// name (absent on Fire TV and some Google TV boxes). `false` on failure.
pub fn launch_system_settings() -> bool {
    start_settings("android.settings.SETTINGS")
}

/// Open Settings → Accessibility, where the takeover service is switched.
pub fn launch_accessibility_settings() -> bool {
    start_settings("android.settings.ACCESSIBILITY_SETTINGS")
}

/// Open the system Wi-Fi settings (control panel).
pub fn launch_wifi_settings() -> bool {
    start_settings("android.settings.WIFI_SETTINGS")
}

/// Open the system Bluetooth settings (control panel). TV builds without a
/// Bluetooth settings activity throw on the typed intent; fall back to the
/// main Settings screen rather than doing nothing.
pub fn launch_bluetooth_settings() -> bool {
    start_settings("android.settings.BLUETOOTH_SETTINGS")
        || start_settings("android.settings.SETTINGS")
}

/// Open the system Do-Not-Disturb settings (control panel). Same fallback:
/// TV builds handle DND inside their main Settings screen.
pub fn launch_zen_settings() -> bool {
    start_settings("android.settings.ZEN_MODE_SETTINGS")
        || start_settings("android.settings.SETTINGS")
}

/// The active network's real transport + internet validation, for the
/// top-bar status glyphs. `None` without the bridge (host builds — the UI
/// hides the icon: unknown, not fake). Low bits: 0 offline · 1 ethernet ·
/// 2 wifi. Bit 4 (16) adds "connected but no validated internet" — the `!`
/// badge.
pub fn network_status() -> Option<i32> {
    let bridge = bridge()?;
    match try_network_status(&bridge) {
        Ok(code) => Some(code),
        Err(error) => {
            log::warn!("jni: network status failed: {error}");
            None
        }
    }
}

/// `android.net.NetworkCapabilities` transport ids (2 is Bluetooth).
const TRANSPORT_WIFI: i32 = 1;
const TRANSPORT_ETHERNET: i32 = 3;

/// Low bits of the status code: 1 ethernet, 2 wifi; `None` if neither.
fn transport_kind(wifi: bool, ethernet: bool) -> Option<i32> {
    if wifi {
        Some(2)
    } else if ethernet {
        Some(1)
    } else {
        None
    }
}

fn try_network_status(bridge: &Bridge) -> jni::errors::Result<i32> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(8, |env| {
            let service = env.new_string("connectivity")?;
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&service)],
                )?
                .l()?;
            // ConnectivityManager.getActiveNetwork() -> Network | null.
            let network = env
                .call_method(
                    &manager,
                    jni_str!("getActiveNetwork"),
                    jni_sig!("()Landroid/net/Network;"),
                    &[],
                )?
                .l()?;
            if network.is_null() {
                return Ok(0);
            }
            let caps = env
                .call_method(
                    &manager,
                    jni_str!("getNetworkCapabilities"),
                    jni_sig!("(Landroid/net/Network;)Landroid/net/NetworkCapabilities;"),
                    &[JValue::Object(&network)],
                )?
                .l()?;
            if caps.is_null() {
                return Ok(0);
            }
            // hasTransport: TRANSPORT_WIFI = 1, TRANSPORT_ETHERNET = 3.
            let wifi = env
                .call_method(
                    &caps,
                    jni_str!("hasTransport"),
                    jni_sig!("(I)Z"),
                    &[JValue::Int(TRANSPORT_WIFI)],
                )?
                .z()?;
            let ethernet = !wifi
                && env
                    .call_method(
                        &caps,
                        jni_str!("hasTransport"),
                        jni_sig!("(I)Z"),
                        &[JValue::Int(TRANSPORT_ETHERNET)],
                    )?
                    .z()?;
            let Some(kind) = transport_kind(wifi, ethernet) else {
                return Ok(0);
            };
            // hasCapability: NET_CAPABILITY_VALIDATED = 16. Unset means
            // connected without confirmed internet (captive portal & co).
            let validated = env
                .call_method(
                    &caps,
                    jni_str!("hasCapability"),
                    jni_sig!("(I)Z"),
                    &[JValue::Int(16)],
                )?
                .z()?;
            Ok(if validated { kind } else { kind | 16 })
        })
    })
}

/// Real Bluetooth state for the status glyph: `Some(0)` off/unavailable ·
/// `Some(1)` radio on · `Some(2)` a device is connected · `None` unknown
/// (icon hides). The connected check needs BLUETOOTH_CONNECT on Android 12+;
/// a rejection there degrades to the plain on state — still real, just less
/// specific.
pub fn bluetooth_status() -> Option<i32> {
    let bridge = bridge()?;
    let on = match try_bluetooth_on(&bridge) {
        Ok(state) => state?,
        Err(error) => {
            log::warn!("jni: bluetooth state failed: {error}");
            return None;
        }
    };
    if on == 0 {
        return Some(0);
    }
    let connected = try_bluetooth_connected(&bridge).unwrap_or_default();
    Some(if connected { 2 } else { 1 })
}

/// `Some(1)` radio on, `Some(0)` off, `None` no adapter at all.
/// BluetoothAdapter.isEnabled() needs no runtime permission on any API.
fn try_bluetooth_on(bridge: &Bridge) -> jni::errors::Result<Option<i32>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(8, |env| {
            let service = env.new_string("bluetooth")?;
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&service)],
                )?
                .l()?;
            if manager.is_null() {
                return Ok(None);
            }
            let adapter = env
                .call_method(
                    &manager,
                    jni_str!("getAdapter"),
                    jni_sig!("()Landroid/bluetooth/BluetoothAdapter;"),
                    &[],
                )?
                .l()?;
            if adapter.is_null() {
                return Ok(None);
            }
            let enabled = env
                .call_method(&adapter, jni_str!("isEnabled"), jni_sig!("()Z"), &[])?
                .z()?;
            Ok(Some(if enabled { 1 } else { 0 }))
        })
    })
}

/// Any connected classic/BLE profile? A2DP 1 · HEADSET 2 · HID host 4.
/// BluetoothProfile.STATE_CONNECTED = 2.
fn try_bluetooth_connected(bridge: &Bridge) -> jni::errors::Result<bool> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(8, |env| {
            let service = env.new_string("bluetooth")?;
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&service)],
                )?
                .l()?;
            if manager.is_null() {
                return Ok(false);
            }
            let adapter = env
                .call_method(
                    &manager,
                    jni_str!("getAdapter"),
                    jni_sig!("()Landroid/bluetooth/BluetoothAdapter;"),
                    &[],
                )?
                .l()?;
            if adapter.is_null() {
                return Ok(false);
            }
            for profile in [1, 2, 4] {
                let state = env
                    .call_method(
                        &adapter,
                        jni_str!("getProfileConnectionState"),
                        jni_sig!("(I)I"),
                        &[JValue::Int(profile)],
                    )?
                    .i()?;
                if state == 2 {
                    return Ok(true);
                }
            }
            Ok(false)
        })
    })
}

/// Whether a cast/remote-display route is active (MediaRouter). Boxes that
/// only RECEIVE casts (Chromecast built-in) expose no such route — the icon
/// then stays hidden, which is the honest state. `None` = unknown (hidden).
pub fn cast_active() -> Option<bool> {
    let bridge = bridge()?;
    match try_cast_active(&bridge) {
        Ok(active) => Some(active),
        Err(error) => {
            log::warn!("jni: cast state failed: {error}");
            None
        }
    }
}

fn try_cast_active(bridge: &Bridge) -> jni::errors::Result<bool> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(8, |env| {
            let router = env
                .call_static_method(
                    jni_str!("android/media/MediaRouter"),
                    jni_str!("getInstance"),
                    jni_sig!("(Landroid/content/Context;)Landroid/media/MediaRouter;"),
                    &[JValue::Object(activity)],
                )?
                .l()?;
            // Read the constant instead of hardcoding it.
            let route_type = env
                .get_static_field(
                    jni_str!("android/media/MediaRouter"),
                    jni_str!("ROUTE_TYPE_REMOTE_DISPLAY"),
                    jni_sig!("I"),
                )?
                .i()?;
            env.call_method(
                &router,
                jni_str!("isRouteAvailable"),
                jni_sig!("(I)Z"),
                &[JValue::Int(route_type)],
            )?
            .z()
        })
    })
}

/// The device's real audio output: `(kind, product name)`. Kind: 1 built-in
/// speaker · 2 HDMI/ARC/eARC · 3 wired · 4 Bluetooth A2DP · 5 USB. The
/// highest-priority active output wins (bluetooth > usb > wired > hdmi >
/// speaker), so plugging in headphones visibly retargets the glyph.
/// `None` without the bridge; an empty name when AudioDeviceInfo has none.
pub fn audio_output() -> Option<(i32, String)> {
    let bridge = bridge()?;
    match try_audio_output(&bridge) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: audio output failed: {error}");
            None
        }
    }
}

fn try_audio_output(bridge: &Bridge) -> jni::errors::Result<(i32, String)> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(32, |env| {
            let service = env.new_string("audio")?;
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&service)],
                )?
                .l()?;
            // getDevices(GET_DEVICES_OUTPUTS = 2) -> AudioDeviceInfo[].
            let devices = env
                .call_method(
                    &manager,
                    jni_str!("getDevices"),
                    jni_sig!("(I)[Landroid/media/AudioDeviceInfo;"),
                    &[JValue::Int(2)],
                )?
                .l()?;
            let array = unsafe { JObjectArray::<JObject>::from_raw(env, devices.as_raw()) };
            let count = array.len(env)?;
            // AudioDeviceInfo types: BLUETOOTH_A2DP 8 · USB 11/12/22 ·
            // WIRED_HEADSET 3 / HEADPHONES 4 · HDMI 9, ARC 10, eARC 30 ·
            // BUILTIN_SPEAKER 2.
            let classify = |t: i32| match t {
                8 => 4,
                11 | 12 | 22 => 5,
                3 | 4 => 3,
                9 | 10 | 30 => 2,
                2 => 1,
                _ => 0,
            };
            let mut best = 0;
            let mut name = String::new();
            for i in 0..count {
                let item = array.get_element(env, i)?;
                let kind = classify(
                    env.call_method(&item, jni_str!("getType"), jni_sig!("()I"), &[])?
                        .i()?,
                );
                if kind <= best {
                    continue;
                }
                best = kind;
                let product = env
                    .call_method(
                        &item,
                        jni_str!("getProductName"),
                        jni_sig!("()Ljava/lang/CharSequence;"),
                        &[],
                    )?
                    .l()?;
                let text = env
                    .call_method(
                        &product,
                        jni_str!("toString"),
                        jni_sig!("()Ljava/lang/String;"),
                        &[],
                    )?
                    .l()?;
                let name_string = JString::cast_local(env, text)?;
                name = name_string.mutf8_chars(env)?.into();
            }
            Ok((best, name))
        })
    })
}

/// (current, max) of the media volume stream (AudioManager, STREAM_MUSIC).
/// `delta` adjusts before reading: 0 just reads. `None` without the bridge
/// (host builds) — the control panel degrades to an unavailable row.
pub fn media_volume(delta: i32) -> Option<(i32, i32)> {
    let bridge = bridge()?;
    match try_media_volume(&bridge, delta) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: media volume failed: {error}");
            None
        }
    }
}

fn try_media_volume(bridge: &Bridge, delta: i32) -> jni::errors::Result<(i32, i32)> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(8, |env| {
            let service = env.new_string("audio")?;
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&service)],
                )?
                .l()?;
            let stream = JValue::Int(3); // AudioManager.STREAM_MUSIC
            let max = env
                .call_method(
                    &manager,
                    jni_str!("getStreamMaxVolume"),
                    jni_sig!("(I)I"),
                    &[stream],
                )?
                .i()?;
            let mut current = env
                .call_method(
                    &manager,
                    jni_str!("getStreamVolume"),
                    jni_sig!("(I)I"),
                    &[stream],
                )?
                .i()?;
            if delta != 0 && max > 0 {
                current = (current + delta).clamp(0, max);
                env.call_method(
                    &manager,
                    jni_str!("setStreamVolume"),
                    jni_sig!("(III)V"),
                    &[stream, JValue::Int(current), JValue::Int(0)],
                )?;
            }
            Ok((current, max))
        })
    })
}

fn start_settings(action: &str) -> bool {
    let Some(bridge) = bridge() else {
        return false;
    };
    match try_start_settings(&bridge, action) {
        Ok(started) => started,
        Err(error) => {
            log::warn!("jni: {action} failed: {error}");
            false
        }
    }
}

fn try_start_settings(bridge: &Bridge, action: &str) -> jni::errors::Result<bool> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let action = JObject::from(env.new_string(action)?);
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        // Starting an activity from a NativeActivity context needs NEW_TASK.
        let flag = env
            .get_static_field(
                jni_str!("android/content/Intent"),
                jni_str!("FLAG_ACTIVITY_NEW_TASK"),
                jni_sig!("I"),
            )?
            .i()?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(flag)],
        )?;
        env.call_method(
            activity,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&intent)],
        )?;
        Ok(true)
    })
}

/// Store one boolean in the `hightv_flags` SharedPreferences, which the
/// takeover service and boot receiver read.
pub fn set_flag(name: &str, value: bool) {
    let Some(bridge) = bridge() else {
        return;
    };
    if let Err(error) = try_set_flag(&bridge, name, value) {
        log::warn!("jni: flag {name} failed: {error}");
    }
}

fn try_set_flag(bridge: &Bridge, name: &str, value: bool) -> jni::errors::Result<()> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(8, |env| {
            let file = JObject::from(env.new_string("hightv_flags")?);
            let prefs = env
                .call_method(
                    activity,
                    jni_str!("getSharedPreferences"),
                    jni_sig!("(Ljava/lang/String;I)Landroid/content/SharedPreferences;"),
                    // Context.MODE_PRIVATE
                    &[JValue::Object(&file), JValue::Int(0)],
                )?
                .l()?;
            let editor = env
                .call_method(
                    &prefs,
                    jni_str!("edit"),
                    jni_sig!("()Landroid/content/SharedPreferences$Editor;"),
                    &[],
                )?
                .l()?;
            let name = JObject::from(env.new_string(name)?);
            env.call_method(
                &editor,
                jni_str!("putBoolean"),
                jni_sig!("(Ljava/lang/String;Z)Landroid/content/SharedPreferences$Editor;"),
                &[JValue::Object(&name), JValue::Bool(value)],
            )?;
            env.call_method(&editor, jni_str!("apply"), jni_sig!("()V"), &[])?;
            Ok(())
        })
    })
}

/// Read a bundled asset (APK `assets/`) as a UTF-8 string. `None` when the
/// bridge or the read fails — callers fall back to their other sources.
pub fn read_asset(name: &str) -> Option<String> {
    let bridge = bridge()?;
    match try_read_asset(&bridge, name) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: asset {name} read failed: {error}");
            None
        }
    }
}

fn try_read_asset(bridge: &Bridge, name: &str) -> jni::errors::Result<String> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let assets = env
            .call_method(
                activity,
                jni_str!("getAssets"),
                jni_sig!("()Landroid/content/res/AssetManager;"),
                &[],
            )?
            .l()?;
        let name_string = env.new_string(name)?;
        let stream = env
            .call_method(
                &assets,
                jni_str!("open"),
                jni_sig!("(Ljava/lang/String;)Ljava/io/InputStream;"),
                &[JValue::Object(&name_string)],
            )?
            .l()?;
        // Read([B) returns -1 at EOF. Accumulate raw bytes and decode once
        // in Rust: decoding each chunk as UTF-8 corrupts a multi-byte
        // character that straddles a chunk boundary (Java's String ctor
        // silently replaces it), and per-chunk Strings churn the GC for no
        // gain. The total stays capped like every other download in the app.
        let size = env
            .call_method(&stream, jni_str!("available"), jni_sig!("()I"), &[])?
            .i()?;
        let buffer = env.new_byte_array(size.clamp(1, 64 * 1024) as usize)?;
        let mut bytes = Vec::new();
        loop {
            let read = env
                .call_method(
                    &stream,
                    jni_str!("read"),
                    jni_sig!("([B)I"),
                    &[JValue::Object(&buffer)],
                )?
                .i()?;
            if read <= 0 {
                break;
            }
            // read is > 0 here: <= 0 broke out of the loop above.
            let read = read as usize;
            if bytes.len() + read > MAX_ASSET_BYTES {
                log::warn!("jni: asset read exceeds the {MAX_ASSET_BYTES}-byte cap");
                return Err(jni::errors::Error::JavaException);
            }
            let mut chunk = vec![0 as jni::sys::jbyte; read];
            buffer.get_region(env, 0, &mut chunk)?;
            bytes.extend(chunk.into_iter().map(|byte| byte as u8));
        }
        // Close is best-effort: a throwing close() must not discard the
        // bytes already read (the wrapper drains the pending exception).
        let _ = env.call_method(&stream, jni_str!("close"), jni_sig!("()V"), &[]);
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    })
}

/// The launcher icon for `package` as PNG bytes: PackageManager returns a
/// Drawable (adaptive on API 26+), which is drawn into a 128px ARGB bitmap
/// and compressed to PNG in Java. `None` when the bridge, the package, or
/// the draw/compress path fails (the UI keeps its text tile).
pub fn app_icon_png(package: &str) -> Option<Vec<u8>> {
    let bridge = bridge()?;
    match try_app_icon(&bridge, package) {
        Ok(value) => value,
        Err(error) => {
            log::warn!("jni: icon {package} failed: {error}");
            None
        }
    }
}

fn try_app_icon(bridge: &Bridge, package: &str) -> jni::errors::Result<Option<Vec<u8>>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        // One icon allocates ~15 local references (bitmap, canvas, stream...);
        // the frame keeps the worker's local-ref table bounded across runs.
        env.with_local_frame(24, |env| {
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getPackageManager"),
                    jni_sig!("()Landroid/content/pm/PackageManager;"),
                    &[],
                )?
                .l()?;
            let package = env.new_string(package)?;
            let drawable = env
                .call_method(
                    &manager,
                    jni_str!("getApplicationIcon"),
                    jni_sig!("(Ljava/lang/String;)Landroid/graphics/drawable/Drawable;"),
                    &[JValue::Object(&package)],
                )?
                .l()?;
            // Bitmap.createBitmap(128, 128, ARGB_8888).
            let config = env
                .get_static_field(
                    jni_str!("android/graphics/Bitmap$Config"),
                    jni_str!("ARGB_8888"),
                    jni_sig!("Landroid/graphics/Bitmap$Config;"),
                )?
                .l()?;
            let bitmap = env
                .call_static_method(
                    jni_str!("android/graphics/Bitmap"),
                    jni_str!("createBitmap"),
                    jni_sig!("(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;"),
                    &[JValue::Int(128), JValue::Int(128), JValue::Object(&config)],
                )?
                .l()?;
            let canvas = env.new_object(
                jni_str!("android/graphics/Canvas"),
                jni_sig!("(Landroid/graphics/Bitmap;)V"),
                &[JValue::Object(&bitmap)],
            )?;
            // Adaptive icons draw their layers into whatever bounds are set.
            env.call_method(
                &drawable,
                jni_str!("setBounds"),
                jni_sig!("(IIII)V"),
                &[
                    JValue::Int(0),
                    JValue::Int(0),
                    JValue::Int(128),
                    JValue::Int(128),
                ],
            )?;
            env.call_method(
                &drawable,
                jni_str!("draw"),
                jni_sig!("(Landroid/graphics/Canvas;)V"),
                &[JValue::Object(&canvas)],
            )?;
            // Bitmap.compress(PNG, 90, ByteArrayOutputStream).
            let stream = env.new_object(
                jni_str!("java/io/ByteArrayOutputStream"),
                jni_sig!("()V"),
                &[],
            )?;
            let format = env
                .get_static_field(
                    jni_str!("android/graphics/Bitmap$CompressFormat"),
                    jni_str!("PNG"),
                    jni_sig!("Landroid/graphics/Bitmap$CompressFormat;"),
                )?
                .l()?;
            env.call_method(
                &bitmap,
                jni_str!("compress"),
                jni_sig!("(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z"),
                &[
                    JValue::Object(&format),
                    JValue::Int(90),
                    JValue::Object(&stream),
                ],
            )?;
            let bytes = env
                .call_method(&stream, jni_str!("toByteArray"), jni_sig!("()[B"), &[])?
                .l()?;
            let array = jni::objects::JByteArray::cast_local(env, bytes)?;
            Ok(Some(env.convert_byte_array(array)?))
        })
    })
}

/// Start an app by package name. `false` when it is not installed or has no
/// launcher intent; errors are logged, never thrown into the UI.
pub fn launch(package: &str) -> bool {
    let Some(bridge) = bridge() else {
        return false;
    };
    match try_launch(&bridge, package) {
        Ok(started) => started,
        Err(error) => {
            log::warn!("jni: launching {package} failed: {error}");
            false
        }
    }
}

fn try_launch(bridge: &Bridge, package: &str) -> jni::errors::Result<bool> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let manager = env.call_method(
            activity,
            jni_str!("getPackageManager"),
            jni_sig!("()Landroid/content/pm/PackageManager;"),
            &[],
        )?;
        let manager = manager.l()?;

        // Resolve the TV launcher intent for the package. getLaunchIntentForPackage
        // is the phone path and returns null for many TV-only apps (verified:
        // Android TV Settings has no phone launch intent).
        let main = JObject::from(env.new_string("android.intent.action.MAIN")?);
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&main)],
        )?;
        let leanback = JObject::from(env.new_string("android.intent.category.LEANBACK_LAUNCHER")?);
        env.call_method(
            &intent,
            jni_str!("addCategory"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&leanback)],
        )?;
        let name = JObject::from(env.new_string(package)?);
        env.call_method(
            &intent,
            jni_str!("setPackage"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&name)],
        )?;

        // Starting an activity from a NativeActivity context needs NEW_TASK,
        // mirroring try_start_settings. Without it some OEM TV builds reject
        // the launch with "Calling startActivity() from outside of an Activity
        // context requires the FLAG_ACTIVITY_NEW_TASK flag."
        let flag = env
            .get_static_field(
                jni_str!("android/content/Intent"),
                jni_str!("FLAG_ACTIVITY_NEW_TASK"),
                jni_sig!("I"),
            )?
            .i()?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(flag)],
        )?;

        let resolved = env.call_method(
            &manager,
            jni_str!("resolveActivity"),
            jni_sig!("(Landroid/content/Intent;I)Landroid/content/pm/ResolveInfo;"),
            &[JValue::Object(&intent), JValue::Int(0)],
        )?;
        let resolved = resolved.l()?;
        if resolved.is_null() {
            return Ok(false);
        }
        let info = env.get_field(
            &resolved,
            jni_str!("activityInfo"),
            jni_sig!("Landroid/content/pm/ActivityInfo;"),
        )?;
        let info = info.l()?;
        let package_name = env.get_field(
            &info,
            jni_str!("packageName"),
            jni_sig!("Ljava/lang/String;"),
        )?;
        let class_name = env.get_field(&info, jni_str!("name"), jni_sig!("Ljava/lang/String;"))?;
        let component = env.new_object(
            jni_str!("android/content/ComponentName"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[
                JValue::Object(&package_name.l()?),
                JValue::Object(&class_name.l()?),
            ],
        )?;

        env.call_method(
            &intent,
            jni_str!("setComponent"),
            jni_sig!("(Landroid/content/ComponentName;)Landroid/content/Intent;"),
            &[JValue::Object(&component)],
        )?;
        env.call_method(
            activity,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&intent)],
        )?;
        Ok(true)
    })
}

/// Real Wi-Fi state: the radio, and whether a validated Wi-Fi network carries
/// the traffic. The network name is deliberately not read: Android returns
/// `<unknown ssid>` to an app without a location or `NEARBY_WIFI_DEVICES`
/// permission, and a TV launcher must not ask for one to decorate a readout.
/// `None` when the bridge or the read fails, so the UI says "Unavailable"
/// rather than guessing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiStatus {
    pub enabled: bool,
    pub connected: bool,
}

pub fn wifi_status() -> Option<WifiStatus> {
    let bridge = bridge()?;
    match try_wifi_status(&bridge) {
        Ok(status) => status,
        Err(error) => {
            log::warn!("jni: wifi status failed: {error}");
            None
        }
    }
}

fn try_wifi_status(bridge: &Bridge) -> jni::errors::Result<Option<WifiStatus>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(16, |env| {
            let service = env.new_string("connectivity")?;
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&service)],
                )?
                .l()?;
            if manager.is_null() {
                return Ok(None);
            }
            let network = env
                .call_method(
                    &manager,
                    jni_str!("getActiveNetwork"),
                    jni_sig!("()Landroid/net/Network;"),
                    &[],
                )?
                .l()?;
            let caps = if network.is_null() {
                JObject::null()
            } else {
                env.call_method(
                    &manager,
                    jni_str!("getNetworkCapabilities"),
                    jni_sig!("(Landroid/net/Network;)Landroid/net/NetworkCapabilities;"),
                    &[JValue::Object(&network)],
                )?
                .l()?
            };
            // TRANSPORT_WIFI = 1. Anything else means the active link is not
            // Wi-Fi, so only the radio toggle can say anything.
            let on_wifi = !caps.is_null()
                && env
                    .call_method(
                        &caps,
                        jni_str!("hasTransport"),
                        jni_sig!("(I)Z"),
                        &[JValue::Int(1)],
                    )?
                    .z()?;
            if !on_wifi {
                return Ok(Some(WifiStatus {
                    enabled: wifi_enabled(env, activity)?,
                    connected: false,
                }));
            }
            // NET_CAPABILITY_VALIDATED = 16. Unvalidated Wi-Fi is still "On":
            // a link with no internet is not "Connected".
            let validated = env
                .call_method(
                    &caps,
                    jni_str!("hasCapability"),
                    jni_sig!("(I)Z"),
                    &[JValue::Int(16)],
                )?
                .z()?;
            Ok(Some(WifiStatus {
                enabled: true,
                connected: validated,
            }))
        })
    })
}

/// The radio toggle alone (`WifiManager.isWifiEnabled`; needs
/// ACCESS_WIFI_STATE).
fn wifi_enabled(env: &mut Env<'_>, activity: &JObject<'_>) -> jni::errors::Result<bool> {
    let service = env.new_string("wifi")?;
    let manager = env
        .call_method(
            activity,
            jni_str!("getSystemService"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
            &[JValue::Object(&service)],
        )?
        .l()?;
    if manager.is_null() {
        return Ok(false);
    }
    env.call_method(&manager, jni_str!("isWifiEnabled"), jni_sig!("()Z"), &[])?
        .z()
}

pub fn zen_mode_enabled() -> Option<bool> {
    let bridge = bridge()?;
    match try_zen_mode_enabled(&bridge) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: zen mode failed: {error}");
            None
        }
    }
}

fn try_zen_mode_enabled(bridge: &Bridge) -> jni::errors::Result<bool> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(8, |env| {
            let service = env.new_string("notification")?;
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&service)],
                )?
                .l()?;
            if manager.is_null() {
                return Ok(false);
            }
            // NotificationManager has no isZenModeEnabled(); Do Not Disturb is
            // "on" when the interruption filter is not INTERRUPTION_FILTER_ALL.
            let all = env
                .get_static_field(
                    jni_str!("android/app/NotificationManager"),
                    jni_str!("INTERRUPTION_FILTER_ALL"),
                    jni_sig!("I"),
                )?
                .i()?;
            let filter = env
                .call_method(
                    &manager,
                    jni_str!("getCurrentInterruptionFilter"),
                    jni_sig!("()I"),
                    &[],
                )?
                .i()?;
            Ok(filter != all)
        })
    })
}

pub fn battery_status() -> Option<(i32, bool)> {
    let bridge = bridge()?;
    match try_battery_status(&bridge) {
        Ok(value) => value,
        Err(error) => {
            log::warn!("jni: battery status failed: {error}");
            None
        }
    }
}

/// `(percent, charging)`; `None` when the box has no battery. Boxes without
/// one report `BATTERY_STATUS_UNKNOWN` (1) — showing its zero level as "0%"
/// would be a lie.
fn try_battery_status(bridge: &Bridge) -> jni::errors::Result<Option<(i32, bool)>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(16, |env| {
            let action = env.new_string("android.intent.action.BATTERY_CHANGED")?;
            let filter = env.new_object(
                jni_str!("android/content/IntentFilter"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&JObject::from(action))],
            )?;
            let intent = env
                .call_method(
                    activity,
                    jni_str!("registerReceiver"),
                    jni_sig!("(Landroid/content/BroadcastReceiver;Landroid/content/IntentFilter;)Landroid/content/Intent;"),
                    &[JValue::Object(&JObject::null()), JValue::Object(&filter)],
                )?
                .l()?;
            if intent.is_null() {
                return Ok(None);
            }
            let level_key = env.new_string("level")?;
            let level = env
                .call_method(
                    &intent,
                    jni_str!("getIntExtra"),
                    jni_sig!("(Ljava/lang/String;I)I"),
                    &[JValue::Object(&level_key), JValue::Int(0)],
                )?
                .i()?;
            let scale_key = env.new_string("scale")?;
            let scale = env
                .call_method(
                    &intent,
                    jni_str!("getIntExtra"),
                    jni_sig!("(Ljava/lang/String;I)I"),
                    &[JValue::Object(&scale_key), JValue::Int(100)],
                )?
                .i()?;
            let level_pct = if scale > 0 { (level * 100) / scale } else { 0 };
            let status_key = env.new_string("status")?;
            let status = env
                .call_method(
                    &intent,
                    jni_str!("getIntExtra"),
                    jni_sig!("(Ljava/lang/String;I)I"),
                    &[JValue::Object(&status_key), JValue::Int(0)],
                )?
                .i()?;
            // BATTERY_STATUS_UNKNOWN = 1: no battery on this device.
            if status == 1 || scale <= 0 {
                return Ok(None);
            }
            let charging = status == 2 || status == 5;
            Ok(Some((level_pct.clamp(0, 100), charging)))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_ids_match_android_network_capabilities() {
        // android.net.NetworkCapabilities: TRANSPORT_WIFI = 1,
        // TRANSPORT_ETHERNET = 3 (2 is TRANSPORT_BLUETOOTH).
        assert_eq!(TRANSPORT_WIFI, 1);
        assert_eq!(TRANSPORT_ETHERNET, 3);
    }

    #[test]
    fn transport_kind_maps_ethernet_and_wifi_bits() {
        assert_eq!(transport_kind(false, true), Some(1));
        assert_eq!(transport_kind(true, false), Some(2));
        assert_eq!(transport_kind(false, false), None);
        assert_eq!(transport_kind(true, true), Some(2));
    }
}
