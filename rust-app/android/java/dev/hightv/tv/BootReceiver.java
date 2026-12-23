package dev.hightv.tv;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * Starts HighTV after boot when the "boot" flag is on. Android 10+ blocks
 * activity starts from the background, so this relies on an exemption such as
 * the enabled HomeInterceptor service (or HighTV being the HOME app).
 */
public class BootReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        if (Intent.ACTION_BOOT_COMPLETED.equals(intent.getAction())
                && HomeInterceptor.flag(context, "boot")) {
            HomeInterceptor.startHighTv(context);
        }
    }
}
