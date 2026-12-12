package io.github.noffee25.lychee;

import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.media.AudioManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.Process;
import android.os.storage.StorageManager;
import android.os.storage.StorageVolume;
import android.provider.DocumentsContract;
import android.provider.Settings;
import android.view.View;
import android.view.Window;
import android.view.WindowInsetsController;

/**
 * Lychee's only Activity. NativeActivity loads liblychee.so (the Rust app, see
 * crates/lychee/src/android.rs) and runs it; this subclass adds what needs Java: permissions, the
 * folder picker, the system bars, and staying alive on Back.
 */
public final class MainActivity extends NativeActivity {
    private static final int REQUEST_MUSIC = 1;
    private static final int REQUEST_FOLDER = 2;

    private boolean awaitingSettings;
    private boolean awaitingAllFiles;
    private boolean knownMusicAccess;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // Set before the native code starts: it asks about permissions straight away.
        Bridge.app = getApplicationContext();
        Bridge.activity = this;
        knownMusicAccess = Access.hasMusic(this);
        // The system's light or dark mode until Lychee applies its own theme.
        int night = getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        Bridge.lightBars = night != Configuration.UI_MODE_NIGHT_YES;
        // The phone layout needs a phone's height, so phones stay upright; tablets turn freely.
        if (getResources().getConfiguration().smallestScreenWidthDp < 600) {
            setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT);
        }
        super.onCreate(savedInstanceState);
        // The volume keys change the music's volume, also while nothing plays (not the ringer's).
        setVolumeControlStream(AudioManager.STREAM_MUSIC);
        drawEdgeToEdge();
        applySystemBars();
    }

    /**
     * Draw behind the status and navigation bars; Lychee leaves room for them itself. Android 15 does
     * this for apps that target it (hence the deprecation); earlier versions need asking.
     */
    @SuppressWarnings("deprecation")
    private void drawEdgeToEdge() {
        Window window = getWindow();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false);
        } else {
            window.getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                    | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        boolean music = Access.hasMusic(this);
        if (awaitingSettings || music != knownMusicAccess) {
            // Back from the app's settings, or access changed while Lychee was in the background.
            awaitingSettings = false;
            knownMusicAccess = music;
            Bridge.event(Bridge.EVENT_MUSIC_ACCESS, music ? "granted" : "denied");
        }
        if (awaitingAllFiles) {
            awaitingAllFiles = false;
            Bridge.event(Bridge.EVENT_ALL_FILES, Access.hasAllFiles(this) ? "granted" : "denied");
        }
    }

    @Override
    protected void onDestroy() {
        // Returns once Lychee's native side has shut down, which saves the session and settings.
        super.onDestroy();
        if (Bridge.activity == this) {
            Bridge.activity = null;
        }
        Media.get().release();
        // Lychee's UI toolkit can only be set up once per process, so the next start needs a new one.
        Process.killProcess(Process.myPid());
    }

    /** Back with nothing left to close (Lychee handles the rest): keep playing in the background. */
    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        moveTaskToBack(true);
    }

    // ---------------------------------------------------------------------------------------------
    // Access to music

    void requestMusicAccess() {
        String permission = Access.musicPermission();
        if (checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) {
            Bridge.event(Bridge.EVENT_MUSIC_ACCESS, "granted");
            return;
        }
        SharedPreferences prefs = getSharedPreferences("lychee", Context.MODE_PRIVATE);
        if (prefs.getBoolean("asked-music", false) && !shouldShowRequestPermissionRationale(permission)) {
            // Turned down twice: Android won't ask again, but the app's settings page still can.
            awaitingSettings = true;
            openAppSettings();
            return;
        }
        prefs.edit().putBoolean("asked-music", true).apply();
        requestPermissions(new String[] {permission}, REQUEST_MUSIC);
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(requestCode, permissions, results);
        if (requestCode == REQUEST_MUSIC) {
            boolean granted = results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED;
            knownMusicAccess = granted;
            Bridge.event(Bridge.EVENT_MUSIC_ACCESS, granted ? "granted" : "denied");
        }
    }

    /** "All files access", for cover images and .lrc lyrics in the music folders (Android 11+). */
    void requestAllFilesAccess() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            Bridge.event(Bridge.EVENT_ALL_FILES, Access.hasAllFiles(this) ? "granted" : "denied");
            return;
        }
        awaitingAllFiles = true;
        try {
            startActivity(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                    Uri.parse("package:" + getPackageName())));
        } catch (ActivityNotFoundException e) {
            try {
                startActivity(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
            } catch (ActivityNotFoundException e2) {
                awaitingAllFiles = false;
                Bridge.event(Bridge.EVENT_ALL_FILES, "denied");
            }
        }
    }

    private void openAppSettings() {
        try {
            startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.fromParts("package", getPackageName(), null)));
        } catch (ActivityNotFoundException e) {
            awaitingSettings = false;
            Bridge.event(Bridge.EVENT_MUSIC_ACCESS, "denied");
        }
    }

    // ---------------------------------------------------------------------------------------------
    // The folder picker

    void pickFolder() {
        try {
            startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), REQUEST_FOLDER);
        } catch (ActivityNotFoundException e) {
            Bridge.event(Bridge.EVENT_FOLDER, null);
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQUEST_FOLDER) {
            Uri tree = resultCode == RESULT_OK && data != null ? data.getData() : null;
            Bridge.event(Bridge.EVENT_FOLDER, tree == null ? null : folderPath(tree));
        }
    }

    /**
     * The file system path of a folder chosen in the system picker, or null when it has none
     * (a cloud drive, say). Lychee reads music by path, which access to music allows.
     */
    @SuppressWarnings("deprecation") // getExternalStorageDirectory is still the primary volume's path.
    private String folderPath(Uri tree) {
        if (!"com.android.externalstorage.documents".equals(tree.getAuthority())) {
            return null;
        }
        String id = DocumentsContract.getTreeDocumentId(tree); // "primary:Music/Jazz", "1A2B-3C4D:Music"
        int colon = id.indexOf(':');
        if (colon < 0) {
            return null;
        }
        String volume = id.substring(0, colon);
        String rest = id.substring(colon + 1);
        String root = null;
        if ("primary".equalsIgnoreCase(volume)) {
            root = Environment.getExternalStorageDirectory().getAbsolutePath();
        } else {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                for (StorageVolume v : getSystemService(StorageManager.class).getStorageVolumes()) {
                    if (volume.equalsIgnoreCase(v.getUuid()) && v.getDirectory() != null) {
                        root = v.getDirectory().getAbsolutePath();
                        break;
                    }
                }
            }
            if (root == null) {
                root = "/storage/" + volume;
            }
        }
        return rest.isEmpty() ? root : root + "/" + rest;
    }

    // ---------------------------------------------------------------------------------------------

    /** Dark status and navigation bar icons on a light theme, light ones on a dark theme. */
    @SuppressWarnings("deprecation")
    void applySystemBars() {
        boolean light = Bridge.lightBars;
        Window window = getWindow();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsetsController controller = window.getInsetsController();
            if (controller != null) {
                int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                controller.setSystemBarsAppearance(light ? mask : 0, mask);
            }
        } else {
            View decor = window.getDecorView();
            int mask = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
            int flags = decor.getSystemUiVisibility();
            decor.setSystemUiVisibility(light ? flags | mask : flags & ~mask);
        }
    }
}
