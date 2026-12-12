package io.github.noffee25.lychee;

import android.app.NotificationManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * The playback notification's buttons (Android 12 and earlier draw them; later versions use the
 * media session instead), and its being swiped away.
 */
public final class MediaButtons extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        String what = intent.getAction();
        if (what == null) {
            return;
        }
        if (Bridge.app == null) {
            Bridge.app = context.getApplicationContext();
        }
        if (Media.ACTION_DISMISS.equals(what)) {
            if (Media.alive) {
                Media.get().dismissed();
            }
            return;
        }
        int action;
        switch (what) {
            case Media.ACTION_PREVIOUS:
                action = Bridge.PREVIOUS;
                break;
            case Media.ACTION_PLAY:
                action = Bridge.PLAY;
                break;
            case Media.ACTION_PAUSE:
                action = Bridge.PAUSE;
                break;
            case Media.ACTION_NEXT:
                action = Bridge.NEXT;
                break;
            case Media.ACTION_LIKE:
                action = Bridge.LIKE;
                break;
            default:
                return;
        }
        // A notification left behind by a Lychee that has since quit: there's nothing to control.
        if (!Media.alive || !Bridge.action(action, 0)) {
            context.getSystemService(NotificationManager.class).cancel(Media.NOTIFICATION_ID);
        }
    }
}
