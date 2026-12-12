package io.github.noffee25.lychee;

import android.Manifest;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Environment;

/** Which storage permissions Lychee has. */
final class Access {
    private Access() {}

    /** "Music and audio" from Android 13 on; storage before that. */
    static String musicPermission() {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                ? Manifest.permission.READ_MEDIA_AUDIO
                : Manifest.permission.READ_EXTERNAL_STORAGE;
    }

    static boolean hasMusic(Context context) {
        return context != null && context.checkSelfPermission(musicPermission()) == PackageManager.PERMISSION_GRANTED;
    }

    /**
     * Whether Lychee can read every file in shared storage, which covers the cover images and .lrc
     * lyrics beside the songs. From Android 11 on that's "All files access"; before it, reading
     * storage covers it.
     */
    static boolean hasAllFiles(Context context) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            return Environment.isExternalStorageManager();
        }
        return hasMusic(context);
    }
}
