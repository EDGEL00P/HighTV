package dev.hightv.tv;

import android.accessibilityservice.AccessibilityService;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.os.SystemClock;
import android.view.KeyEvent;
import android.view.accessibility.AccessibilityEvent;

/**
 * Opt-in launcher takeover: brings HighTV forward on HOME. The system only
 * runs this once the user enables it under Settings - Accessibility, and it
 * does nothing unless the "takeover" flag (Settings - Takeover) is on. The
 * flags are written from Rust (android.rs, set_flag).
 *
 * Escape hatch: system Settings - Accessibility - HighTV - Off, or
 * adb shell settings put secure enabled_accessibility_services ""
 * (disables every accessibility service). Settings windows are never
 * intercepted, so that path stays reachable.
 */
public class HomeInterceptor extends AccessibilityService {
    static final String FLAGS = "hightv_flags";
    /** One HOME press can produce a key event and several window events. */
    private static final long REPEAT_MS = 1000;

    private long lastStart;

    static boolean flag(Context context, String name) {
        SharedPreferences flags = context.getSharedPreferences(FLAGS, Context.MODE_PRIVATE);
        return flags.getBoolean(name, false);
    }

    static void startHighTv(Context context) {
        Intent launch = context.getPackageManager()
                .getLaunchIntentForPackage(context.getPackageName());
        if (launch != null) {
            launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            context.startActivity(launch);
        }
    }

    @Override
    protected boolean onKeyEvent(KeyEvent event) {
        if (event.getKeyCode() == KeyEvent.KEYCODE_HOME
                && event.getAction() == KeyEvent.ACTION_UP
                && flag(this, "takeover")) {
            bringForward();
        }
        return false; // never consume keys
    }

    @Override
    public void onAccessibilityEvent(AccessibilityEvent event) {
        if (event.getEventType() != AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED
                || event.getPackageName() == null
                || !flag(this, "takeover")
                || !flag(this, "enhanced")) {
            return;
        }
        if (isStockLauncher(event.getPackageName().toString())) {
            bringForward();
        }
    }

    /**
     * Another app's HOME activity. Settings packages register a fallback HOME
     * (negative priority); intercepting them would lock the user out of the
     * escape hatch.
     */
    private boolean isStockLauncher(String name) {
        if (name.equals(getPackageName()) || name.contains("settings")) {
            return false;
        }
        Intent home = new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME);
        for (ResolveInfo info : getPackageManager()
                .queryIntentActivities(home, PackageManager.MATCH_DEFAULT_ONLY)) {
            if (info.priority >= 0 && info.activityInfo.packageName.equals(name)) {
                return true;
            }
        }
        return false;
    }

    private void bringForward() {
        long now = SystemClock.elapsedRealtime();
        if (now - lastStart >= REPEAT_MS) {
            lastStart = now;
            startHighTv(this);
        }
    }

    @Override
    public void onInterrupt() {
    }
}
