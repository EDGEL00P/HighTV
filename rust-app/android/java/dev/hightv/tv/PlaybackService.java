package dev.hightv.tv;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Build;
import android.os.IBinder;

/**
 * Framework-only (no AndroidX) foreground service that publishes the libmpv
 * player as a MediaSession with a MediaStyle Now Playing notification.
 *
 * The audio itself stays in the Rust player (libmpv threads in this same
 * process). This service is only the session/notification facade: the system
 * media controls call the natives below, and Rust calls update()/stop() as
 * playback starts, pauses, resumes, or closes.
 */
public class PlaybackService extends Service {
    private static final String CHANNEL_ID = "hightv_playback";
    private static final int NOTIFICATION_ID = 0x4854;
    private static final String ACTION_UPDATE = "dev.hightv.tv.PlaybackService.UPDATE";
    private static final String ACTION_TOGGLE = "dev.hightv.tv.PlaybackService.TOGGLE";
    private static final String ACTION_STOP = "dev.hightv.tv.PlaybackService.STOP";
    private static final String EXTRA_TITLE = "title";
    private static final String EXTRA_PLAYING = "playing";

    private MediaSession session;
    private String title = "";
    private boolean playing = false;

    // Implemented in Rust (player.rs): media-session callbacks into the engine.
    private static native void nativeCommand(String command);
    private static native void nativeSeek(double seconds);

    /** Start the service if needed and refresh its title/playback state. */
    public static void update(Context context, String title, boolean playing) {
        Intent intent = new Intent(context, PlaybackService.class);
        intent.setAction(ACTION_UPDATE);
        intent.putExtra(EXTRA_TITLE, title != null ? title : "");
        intent.putExtra(EXTRA_PLAYING, playing);
        context.startForegroundService(intent);
    }

    /** Remove the notification and release the session. */
    public static void stop(Context context) {
        context.stopService(new Intent(context, PlaybackService.class));
    }

    @Override
    public void onCreate() {
        super.onCreate();
        NotificationChannel channel = new NotificationChannel(
                CHANNEL_ID, "Playback", NotificationManager.IMPORTANCE_LOW);
        channel.setDescription("Now playing");
        channel.setShowBadge(false);
        getSystemService(NotificationManager.class).createNotificationChannel(channel);

        session = new MediaSession(this, "HighTV");
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { nativeCommand("play"); }
            @Override public void onPause() { nativeCommand("pause"); }
            @Override public void onStop() { nativeCommand("stop"); }
            @Override public void onSeekTo(long positionMs) { nativeSeek(positionMs / 1000.0); }
        });
        session.setActive(true);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent != null ? intent.getAction() : null;
        if (ACTION_TOGGLE.equals(action)) {
            // Rust answers through update(), which reposts the notification.
            nativeCommand("toggle");
            return START_NOT_STICKY;
        }
        if (ACTION_STOP.equals(action)) {
            nativeCommand("stop");
            stopForeground(STOP_FOREGROUND_REMOVE);
            stopSelf();
            return START_NOT_STICKY;
        }
        if (intent != null && ACTION_UPDATE.equals(action)) {
            title = intent.getStringExtra(EXTRA_TITLE);
            if (title == null) title = "";
            playing = intent.getBooleanExtra(EXTRA_PLAYING, false);
            publish();
        }
        return START_NOT_STICKY;
    }

    private void publish() {
        session.setMetadata(new MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, "HighTV")
                .build());
        session.setPlaybackState(new PlaybackState.Builder()
                .setActions(PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE
                        | PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_STOP
                        | PlaybackState.ACTION_SEEK_TO)
                .setState(playing ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED,
                        PlaybackState.PLAYBACK_POSITION_UNKNOWN, 1.0f)
                .build());

        int flags = PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE;
        PendingIntent content = null;
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launch != null) {
            launch.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
            content = PendingIntent.getActivity(this, 0, launch, flags);
        }
        PendingIntent toggle = PendingIntent.getService(
                this, 1, new Intent(this, PlaybackService.class).setAction(ACTION_TOGGLE), flags);
        PendingIntent dismiss = PendingIntent.getService(
                this, 2, new Intent(this, PlaybackService.class).setAction(ACTION_STOP), flags);

        Notification.Action action = new Notification.Action.Builder(
                playing ? android.R.drawable.ic_media_pause : android.R.drawable.ic_media_play,
                playing ? "Pause" : "Play",
                toggle).build();

        Notification.Builder builder = new Notification.Builder(this, CHANNEL_ID)
                .setSmallIcon(playing ? android.R.drawable.ic_media_play
                        : android.R.drawable.ic_media_pause)
                .setContentTitle(title.isEmpty() ? "HighTV" : title)
                .setContentText(playing ? "Playing" : "Paused")
                .setContentIntent(content)
                .setDeleteIntent(dismiss)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setOngoing(playing)
                .addAction(action)
                .setStyle(new Notification.MediaStyle()
                        .setMediaSession(session.getSessionToken())
                        .setShowActionsInCompactView(0));
        Notification notification = builder.build();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIFICATION_ID, notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
        } else {
            startForeground(NOTIFICATION_ID, notification);
        }
    }

    @Override
    public void onDestroy() {
        if (session != null) {
            session.setActive(false);
            session.release();
            session = null;
        }
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}