package io.github.noffee25.lychee;

import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.net.Uri;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;

/**
 * What Lychee's Rust code calls (crates/lychee-platform/src/android.rs), and the two native methods
 * it registers when it starts.
 *
 * <p>Rust calls these static methods on its own UI thread. Anything that touches the Activity, the
 * media session or the notification is handed to Android's main thread, and the call returns at
 * once. What Android reports goes back through {@link #action} and {@link #event}.
 */
public final class Bridge {
    static final String TAG = "lychee";

    // Media actions (Bridge.nativeAction's first argument; see native_action in android.rs).
    static final int PLAY = 0;
    static final int PAUSE = 1;
    static final int PLAY_PAUSE = 2;
    static final int NEXT = 3;
    static final int PREVIOUS = 4;
    static final int SEEK = 5;
    static final int STOP = 6;
    static final int LIKE = 7;
    static final int SHUFFLE = 8;
    static final int REPEAT = 9;

    // Events (Bridge.nativeEvent's first argument).
    static final int EVENT_MUSIC_ACCESS = 0;
    static final int EVENT_FOLDER = 1;
    static final int EVENT_ALL_FILES = 2;

    static final Handler main = new Handler(Looper.getMainLooper());

    /** The Application, set before Lychee's native code starts. */
    static volatile Context app;
    /** The running Activity, or null between one and the next. */
    static volatile MainActivity activity;
    /** Whether the last theme asked for dark system bar icons; a new Activity starts with it. */
    static volatile boolean lightBars;

    private Bridge() {}

    // Registered by lychee_platform::android::init.
    private static native void nativeAction(int what, long arg);

    private static native void nativeEvent(int what, String text);

    /** Send a media action to Lychee. False when its native side isn't running. */
    static boolean action(int what, long arg) {
        try {
            nativeAction(what, arg);
            return true;
        } catch (UnsatisfiedLinkError e) {
            return false;
        }
    }

    static void event(int what, String text) {
        try {
            nativeEvent(what, text);
        } catch (UnsatisfiedLinkError e) {
            Log.w(TAG, "event " + what + " arrived while Lychee wasn't running");
        }
    }

    // ---------------------------------------------------------------------------------------------
    // The Activity: access to music, the folder picker, links, the system bars.

    static boolean hasMusicAccess() {
        return Access.hasMusic(app);
    }

    static void requestMusicAccess() {
        main.post(() -> {
            MainActivity a = activity;
            if (a != null) {
                a.requestMusicAccess();
            }
        });
    }

    static boolean hasAllFilesAccess() {
        return Access.hasAllFiles(app);
    }

    static void requestAllFilesAccess() {
        main.post(() -> {
            MainActivity a = activity;
            if (a != null) {
                a.requestAllFilesAccess();
            }
        });
    }

    static void pickFolder() {
        main.post(() -> {
            MainActivity a = activity;
            if (a != null) {
                a.pickFolder();
            } else {
                event(EVENT_FOLDER, null);
            }
        });
    }

    static void openUrl(String url) {
        main.post(() -> {
            Context c = activity != null ? activity : app;
            try {
                c.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            } catch (ActivityNotFoundException e) {
                Log.w(TAG, "nothing can open " + url);
            }
        });
    }

    static void moveToBack() {
        main.post(() -> {
            MainActivity a = activity;
            if (a != null) {
                a.moveTaskToBack(true);
            }
        });
    }

    /**
     * Whether the system is in dark mode. Asked on every configuration change: the copy of the
     * configuration android-activity keeps isn't refreshed when the theme changes while Lychee runs.
     */
    static boolean isNightMode() {
        Context c = activity != null ? activity : app;
        int night = c.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        return night == Configuration.UI_MODE_NIGHT_YES;
    }

    static void setLightSystemBars(boolean light) {
        lightBars = light;
        main.post(() -> {
            MainActivity a = activity;
            if (a != null) {
                a.applySystemBars();
            }
        });
    }

    @SuppressWarnings("deprecation") // The public Music folder is still where music lives.
    static String musicFolder() {
        return Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC).getAbsolutePath();
    }

    // ---------------------------------------------------------------------------------------------
    // The media session, the notification and the playback service (see Media).

    static void setMetadata(String title, String artist, String album, long durationMs, String artPath, boolean liked) {
        main.post(() -> Media.get().setMetadata(title, artist, album, durationMs, artPath, liked));
    }

    static void clearMetadata() {
        main.post(() -> Media.get().clearMetadata());
    }

    /** 0 stopped, 1 playing, 2 paused. */
    static void setPlayback(int state) {
        main.post(() -> Media.get().setPlayback(state));
    }

    static void setPosition(long ms) {
        main.post(() -> Media.get().setPosition(ms, false));
    }

    static void seekedTo(long ms) {
        main.post(() -> Media.get().setPosition(ms, true));
    }

    static void setShuffle(boolean on) {
        main.post(() -> Media.get().setShuffle(on));
    }

    /** 0 off, 1 all, 2 one. */
    static void setRepeat(int mode) {
        main.post(() -> Media.get().setRepeat(mode));
    }

    static void setLiked(boolean liked) {
        main.post(() -> Media.get().setLiked(liked));
    }

    static void setAccent(int argb) {
        main.post(() -> Media.get().setAccent(argb));
    }

    /** Lychee is shutting down. */
    static void release() {
        main.post(() -> Media.get().release());
    }
}
