package io.github.noffee25.lychee;

import android.app.Service;
import android.content.Intent;
import android.os.IBinder;

/**
 * Keeps Lychee running while music plays with the screen off or another app in front: Android
 * freezes or ends apps in the background unless they have a foreground service. {@link Media}
 * starts it when playback starts and decides what it shows.
 */
public final class PlaybackService extends Service {
    @Override
    public void onCreate() {
        super.onCreate();
        Media.get().serviceCreated(this);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        Media.get().serviceStarted(this);
        // Lychee restarts it itself; a service brought back without the app would have nothing to play.
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        Media.get().serviceDestroyed(this);
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
