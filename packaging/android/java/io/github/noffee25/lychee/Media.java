package io.github.noffee25.lychee;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Shader;
import android.graphics.drawable.Drawable;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Build;
import android.os.Bundle;
import android.os.PowerManager;
import android.os.SystemClock;
import android.util.Log;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Lychee's presence outside its window, on Android's main thread: the media session (the lock
 * screen, Quick Settings' player, Bluetooth and headset buttons, watches), the playback
 * notification, the foreground service that keeps Lychee playing in the background, audio focus,
 * "headphones unplugged" and the wake lock.
 *
 * <p>Lychee's Rust side tells this what's playing (through {@link Bridge}); the buttons come back to
 * it as media actions. The service runs, in the foreground, only while music plays. Paused, the
 * notification stays but can be swiped away.
 */
final class Media {
    static final String CHANNEL = "playback";
    static final int NOTIFICATION_ID = 1;

    // The notification's buttons (MediaButtons receives them).
    static final String ACTION_PREVIOUS = "io.github.noffee25.lychee.PREVIOUS";
    static final String ACTION_PLAY = "io.github.noffee25.lychee.PLAY";
    static final String ACTION_PAUSE = "io.github.noffee25.lychee.PAUSE";
    static final String ACTION_NEXT = "io.github.noffee25.lychee.NEXT";
    static final String ACTION_LIKE = "io.github.noffee25.lychee.LIKE";
    static final String ACTION_DISMISS = "io.github.noffee25.lychee.DISMISS";

    // The session's own buttons, shown by Android 13 and later beside the usual ones.
    private static final String CUSTOM_LIKE = "like";
    private static final String CUSTOM_SHUFFLE = "shuffle";

    private static final int STOPPED = 0;
    private static final int PLAYING = 1;
    private static final int PAUSED = 2;

    // Album art is decoded off the main thread, no larger than this.
    private static final int ART_SIZE = 720;
    // The cover drawn for an album without one.
    private static final int PLACEHOLDER_SIZE = 512;

    private static Media instance;

    static Media get() {
        if (instance == null) {
            instance = new Media(Bridge.app);
        }
        return instance;
    }

    /** Whether Lychee's native side is running and has told us something. */
    static boolean alive;

    private final Context context;
    private final NotificationManager notifications;
    private final AudioManager audio;
    private final ExecutorService decoder = Executors.newSingleThreadExecutor();

    private MediaSession session;
    private PlaybackService service;
    private boolean starting;
    private boolean foreground;
    private boolean dismissed;
    // Nothing is shown for a song Lychee restored at startup until it's played.
    private boolean played;

    private String title = "";
    private String artist = "";
    private String album = "";
    private String artPath = "";
    private Bitmap art;
    // The album `art` was drawn for, when it's a placeholder.
    private String placeholderAlbum;
    private long duration;
    private boolean hasTrack;
    private boolean liked;
    private boolean shuffle;
    private int repeat;
    private int accent = 0xFFFF6B7D;
    private int state = STOPPED;
    // The position at `positionAt` (SystemClock.elapsedRealtime); it moves on while playing.
    private long position;
    private long positionAt;

    private AudioFocusRequest focusRequest;
    private boolean hasFocus;
    private boolean resumeOnGain;
    private boolean noisyRegistered;
    private PowerManager.WakeLock wakeLock;

    private final BroadcastReceiver noisy = new BroadcastReceiver() {
        @Override
        public void onReceive(Context c, Intent intent) {
            // Headphones unplugged, or a Bluetooth headset gone: don't carry on through the speaker.
            if (state == PLAYING) {
                Bridge.action(Bridge.PAUSE, 0);
            }
        }
    };

    private Media(Context context) {
        this.context = context;
        notifications = context.getSystemService(NotificationManager.class);
        audio = context.getSystemService(AudioManager.class);
        NotificationChannel channel = new NotificationChannel(
                CHANNEL, context.getString(R.string.channel_playback), NotificationManager.IMPORTANCE_LOW);
        channel.setDescription(context.getString(R.string.channel_playback_description));
        channel.setShowBadge(false);
        channel.setLockscreenVisibility(Notification.VISIBILITY_PUBLIC);
        notifications.createNotificationChannel(channel);
    }

    // ---------------------------------------------------------------------------------------------
    // From Lychee

    void setMetadata(String title, String artist, String album, long durationMs, String artPath, boolean liked) {
        alive = true;
        this.title = title;
        this.artist = artist;
        this.album = album;
        this.duration = durationMs;
        this.liked = liked;
        hasTrack = true;
        if (!artPath.equals(this.artPath) || (artPath.isEmpty() && !album.equals(placeholderAlbum))) {
            this.artPath = artPath;
            art = artPath.isEmpty() ? placeholder(album) : null;
            decodeArt(artPath);
        }
        publishMetadata();
        publishState();
        update();
    }

    void clearMetadata() {
        alive = true;
        hasTrack = false;
        title = artist = album = artPath = "";
        art = null;
        placeholderAlbum = null;
        if (session != null) {
            session.setMetadata(null);
            session.setActive(false);
        }
        update();
    }

    void setPlayback(int newState) {
        alive = true;
        if (newState == state) {
            return;
        }
        position = currentPosition();
        positionAt = SystemClock.elapsedRealtime();
        state = newState;
        if (state == PLAYING) {
            played = true;
            dismissed = false;
            resumeOnGain = false;
            requestFocus();
            registerNoisy(true);
            holdWakeLock(true);
        } else {
            registerNoisy(false);
            holdWakeLock(false);
            if (state == STOPPED) {
                abandonFocus();
            }
        }
        publishState();
        update();
    }

    /** A regular update only corrects drift; a seek is published at once. */
    void setPosition(long ms, boolean seeked) {
        long drift = Math.abs(ms - currentPosition());
        position = ms;
        positionAt = SystemClock.elapsedRealtime();
        if (seeked || drift > 1500) {
            publishState();
        }
    }

    void setShuffle(boolean on) {
        shuffle = on;
        publishState();
    }

    void setRepeat(int mode) {
        repeat = mode;
    }

    void setLiked(boolean on) {
        if (liked != on) {
            liked = on;
            publishState();
            update();
        }
    }

    void setAccent(int argb) {
        if (accent != argb) {
            accent = argb;
            update();
        }
    }

    /** Lychee is shutting down: end everything. Safe to call more than once. */
    void release() {
        alive = false;
        state = STOPPED;
        hasTrack = false;
        registerNoisy(false);
        holdWakeLock(false);
        abandonFocus();
        if (service != null) {
            service.stopForeground(Service.STOP_FOREGROUND_REMOVE);
            service.stopSelf();
        }
        foreground = false;
        notifications.cancel(NOTIFICATION_ID);
        if (session != null) {
            session.setActive(false);
            session.release();
            session = null;
        }
    }

    // ---------------------------------------------------------------------------------------------
    // From the notification (MediaButtons) and the service

    void dismissed() {
        // Swiped away while paused: keep it away until something plays again.
        dismissed = true;
        if (service != null && state != PLAYING) {
            service.stopSelf();
        }
    }

    void serviceCreated(PlaybackService s) {
        service = s;
    }

    /** The service was started for playback: Android wants it in the foreground straight away. */
    void serviceStarted(PlaybackService s) {
        service = s;
        starting = false;
        // Android insists on startForeground after startForegroundService, whatever happened since.
        goForeground(build());
        if (!hasTrack || state == STOPPED) {
            s.stopForeground(Service.STOP_FOREGROUND_REMOVE);
            s.stopSelf();
            foreground = false;
        } else if (state != PLAYING) {
            s.stopForeground(Service.STOP_FOREGROUND_DETACH);
            foreground = false;
        }
    }

    void serviceDestroyed(PlaybackService s) {
        if (service == s) {
            service = null;
            foreground = false;
        }
    }

    // ---------------------------------------------------------------------------------------------

    /** Show what's playing: in the foreground while playing, a dismissible notification when paused. */
    private void update() {
        if (!hasTrack || state == STOPPED || !played) {
            if (service != null) {
                service.stopForeground(Service.STOP_FOREGROUND_REMOVE);
                service.stopSelf();
            }
            foreground = false;
            notifications.cancel(NOTIFICATION_ID);
            return;
        }
        Notification notification = build();
        if (state == PLAYING) {
            if (service == null) {
                if (!starting) {
                    starting = true;
                    try {
                        context.startForegroundService(new Intent(context, PlaybackService.class));
                    } catch (RuntimeException e) {
                        // Android 12+ may refuse from the background; the music plays on regardless.
                        starting = false;
                        Log.w(Bridge.TAG, "couldn't start the playback service", e);
                        notifications.notify(NOTIFICATION_ID, notification);
                    }
                }
            } else if (!foreground) {
                goForeground(notification);
            } else {
                notifications.notify(NOTIFICATION_ID, notification);
            }
        } else {
            // Paused notification first, then out of the foreground. The other way round, Android can
            // post the copy it kept from startForeground (the playing one) after this update, and the
            // notification stays stuck on Pause (as Media3 found, androidx/media#192).
            if (!dismissed) {
                notifications.notify(NOTIFICATION_ID, notification);
            }
            if (service != null && foreground) {
                service.stopForeground(Service.STOP_FOREGROUND_DETACH);
                foreground = false;
            }
        }
    }

    private void goForeground(Notification notification) {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                service.startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            } else {
                service.startForeground(NOTIFICATION_ID, notification);
            }
            foreground = true;
        } catch (RuntimeException e) {
            Log.w(Bridge.TAG, "couldn't move the playback service to the foreground", e);
            notifications.notify(NOTIFICATION_ID, notification);
        }
    }

    private MediaSession session() {
        if (session == null) {
            session = new MediaSession(context, "Lychee");
            session.setCallback(new MediaSession.Callback() {
                @Override
                public void onPlay() {
                    Bridge.action(Bridge.PLAY, 0);
                }

                @Override
                public void onPause() {
                    Bridge.action(Bridge.PAUSE, 0);
                }

                @Override
                public void onSkipToNext() {
                    Bridge.action(Bridge.NEXT, 0);
                }

                @Override
                public void onSkipToPrevious() {
                    Bridge.action(Bridge.PREVIOUS, 0);
                }

                @Override
                public void onSeekTo(long pos) {
                    Bridge.action(Bridge.SEEK, pos);
                }

                @Override
                public void onStop() {
                    Bridge.action(Bridge.STOP, 0);
                }

                @Override
                public void onCustomAction(String action, Bundle extras) {
                    if (CUSTOM_LIKE.equals(action)) {
                        Bridge.action(Bridge.LIKE, 0);
                    } else if (CUSTOM_SHUFFLE.equals(action)) {
                        Bridge.action(Bridge.SHUFFLE, shuffle ? 0 : 1);
                    }
                }
            }, Bridge.main);
            session.setSessionActivity(openApp());
        }
        return session;
    }

    private void publishMetadata() {
        MediaMetadata.Builder b = new MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
                .putString(MediaMetadata.METADATA_KEY_ALBUM, album)
                .putLong(MediaMetadata.METADATA_KEY_DURATION, duration);
        if (art != null) {
            b.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, art);
        }
        MediaSession s = session();
        s.setMetadata(b.build());
        s.setActive(true);
    }

    private void publishState() {
        if (!hasTrack && session == null) {
            return;
        }
        int playbackState;
        float speed = 0f;
        switch (state) {
            case PLAYING:
                playbackState = PlaybackState.STATE_PLAYING;
                speed = 1f;
                break;
            case PAUSED:
                playbackState = PlaybackState.STATE_PAUSED;
                break;
            default:
                playbackState = hasTrack ? PlaybackState.STATE_STOPPED : PlaybackState.STATE_NONE;
        }
        PlaybackState.Builder b = new PlaybackState.Builder()
                .setActions(PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE
                        | PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SKIP_TO_PREVIOUS
                        | PlaybackState.ACTION_SEEK_TO | PlaybackState.ACTION_STOP)
                .setState(playbackState, position, speed, positionAt)
                .addCustomAction(new PlaybackState.CustomAction.Builder(
                        CUSTOM_LIKE,
                        context.getString(liked ? R.string.unlike : R.string.like),
                        liked ? R.drawable.ic_action_heart_filled : R.drawable.ic_action_heart).build())
                .addCustomAction(new PlaybackState.CustomAction.Builder(
                        CUSTOM_SHUFFLE,
                        context.getString(shuffle ? R.string.shuffle_off : R.string.shuffle_on),
                        shuffle ? R.drawable.ic_action_shuffle_on : R.drawable.ic_action_shuffle).build());
        session().setPlaybackState(b.build());
    }

    private Notification build() {
        Notification.Builder b = new Notification.Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.ic_stat_lychee)
                .setContentTitle(title)
                .setContentText(artist)
                .setSubText(album.isEmpty() ? null : album)
                .setLargeIcon(art)
                .setContentIntent(openApp())
                .setDeleteIntent(button(ACTION_DISMISS, 5))
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setCategory(Notification.CATEGORY_TRANSPORT)
                .setOnlyAlertOnce(true)
                .setShowWhen(false)
                .setOngoing(state == PLAYING)
                .setColor(accent)
                .setColorized(true)
                .addAction(action(R.drawable.ic_action_previous, R.string.previous, ACTION_PREVIOUS, 0))
                .addAction(state == PLAYING
                        ? action(R.drawable.ic_action_pause, R.string.pause, ACTION_PAUSE, 1)
                        : action(R.drawable.ic_action_play, R.string.play, ACTION_PLAY, 1))
                .addAction(action(R.drawable.ic_action_next, R.string.next, ACTION_NEXT, 2))
                .addAction(action(liked ? R.drawable.ic_action_heart_filled : R.drawable.ic_action_heart,
                        liked ? R.string.unlike : R.string.like, ACTION_LIKE, 3))
                .setStyle(new Notification.MediaStyle()
                        .setMediaSession(session().getSessionToken())
                        .setShowActionsInCompactView(0, 1, 2));
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            b.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        }
        return b.build();
    }

    private Notification.Action action(int icon, int label, String what, int request) {
        return new Notification.Action.Builder(
                android.graphics.drawable.Icon.createWithResource(context, icon),
                context.getString(label),
                button(what, request)).build();
    }

    private PendingIntent button(String what, int request) {
        Intent intent = new Intent(what).setClass(context, MediaButtons.class);
        return PendingIntent.getBroadcast(context, request, intent,
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    private PendingIntent openApp() {
        Intent intent = new Intent(context, MainActivity.class)
                .setAction(Intent.ACTION_MAIN)
                .addCategory(Intent.CATEGORY_LAUNCHER)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        return PendingIntent.getActivity(context, 0, intent,
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    private long currentPosition() {
        if (state != PLAYING) {
            return position;
        }
        long now = position + (SystemClock.elapsedRealtime() - positionAt);
        return duration > 0 ? Math.min(now, duration) : now;
    }

    private void decodeArt(String path) {
        if (path.isEmpty()) {
            return;
        }
        decoder.execute(() -> {
            Bitmap bitmap = null;
            try {
                BitmapFactory.Options bounds = new BitmapFactory.Options();
                bounds.inJustDecodeBounds = true;
                BitmapFactory.decodeFile(path, bounds);
                BitmapFactory.Options opts = new BitmapFactory.Options();
                opts.inSampleSize = 1;
                while (Math.max(bounds.outWidth, bounds.outHeight) / (opts.inSampleSize * 2) >= ART_SIZE) {
                    opts.inSampleSize *= 2;
                }
                bitmap = BitmapFactory.decodeFile(path, opts);
            } catch (RuntimeException | OutOfMemoryError e) {
                Log.w(Bridge.TAG, "couldn't read the cover " + path, e);
            }
            Bitmap decoded = bitmap;
            Bridge.main.post(() -> {
                if (path.equals(artPath)) {
                    art = decoded != null ? decoded : placeholder(album);
                    publishMetadata();
                    update();
                }
            });
        });
    }

    /**
     * The cover Lychee shows for an album without one (Cover in crates/lychee/ui/widgets.slint): a
     * diagonal gradient of the album's own colour with a music note, so the notification, the lock
     * screen and Quick Settings' player look like the app rather than an empty grey card.
     */
    private Bitmap placeholder(String album) {
        placeholderAlbum = album;
        int size = PLACEHOLDER_SIZE;
        Bitmap bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(bitmap);
        int seed = seedColor(album);
        Paint paint = new Paint();
        paint.setShader(new LinearGradient(0, 0, size, size, scaleValue(seed, 1.25f), scaleValue(seed, 1 / 1.45f),
                Shader.TileMode.CLAMP));
        canvas.drawRect(0, 0, size, size, paint);
        Drawable note = context.getDrawable(R.drawable.art_note);
        if (note != null) {
            int n = Math.round(size * 0.34f);
            int at = (size - n) / 2;
            note.setBounds(at, at, at + n, at + n);
            note.draw(canvas);
        }
        return bitmap;
    }

    /** An album's colour, from its title: seed_color in crates/lychee/src/app.rs. Keep them in step. */
    static int seedColor(String text) {
        int h = 0x811c9dc5;
        for (byte b : text.getBytes(StandardCharsets.UTF_8)) {
            h ^= b & 0xff;
            h *= 0x01000193;
        }
        return hsl((h & 0xffffffffL) % 360, 0.32f, 0.36f);
    }

    private static int hsl(float h, float s, float l) {
        float c = (1 - Math.abs(2 * l - 1)) * s;
        float hp = (h % 360) / 60;
        float x = c * (1 - Math.abs(hp % 2 - 1));
        float r, g, b;
        switch ((int) hp) {
            case 0: r = c; g = x; b = 0; break;
            case 1: r = x; g = c; b = 0; break;
            case 2: r = 0; g = c; b = x; break;
            case 3: r = 0; g = x; b = c; break;
            case 4: r = x; g = 0; b = c; break;
            default: r = c; g = 0; b = x;
        }
        float m = l - c / 2;
        return Color.rgb(r + m, g + m, b + m);
    }

    /** Slint's `brighter(f)` (factor 1 + f) and `darker(f)` (factor 1 / (1 + f)): the HSV value scaled. */
    private static int scaleValue(int color, float factor) {
        float[] hsv = new float[3];
        Color.colorToHSV(color, hsv);
        hsv[2] = Math.min(1f, hsv[2] * factor);
        return Color.HSVToColor(hsv);
    }

    // ---------------------------------------------------------------------------------------------
    // Audio focus, "becoming noisy" and the wake lock

    private void requestFocus() {
        if (hasFocus) {
            return;
        }
        if (focusRequest == null) {
            focusRequest = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                    .setAudioAttributes(new AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_MEDIA)
                            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                            .build())
                    .setWillPauseWhenDucked(false)
                    .setOnAudioFocusChangeListener(this::focusChanged, Bridge.main)
                    .build();
        }
        int result = audio.requestAudioFocus(focusRequest);
        hasFocus = result == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
        if (result == AudioManager.AUDIOFOCUS_REQUEST_FAILED) {
            // A phone call, for example.
            Bridge.action(Bridge.PAUSE, 0);
        }
    }

    private void abandonFocus() {
        if (focusRequest != null && hasFocus) {
            audio.abandonAudioFocusRequest(focusRequest);
        }
        hasFocus = false;
        resumeOnGain = false;
    }

    private void focusChanged(int change) {
        switch (change) {
            case AudioManager.AUDIOFOCUS_GAIN:
                hasFocus = true;
                if (resumeOnGain && state == PAUSED) {
                    Bridge.action(Bridge.PLAY, 0);
                }
                resumeOnGain = false;
                break;
            case AudioManager.AUDIOFOCUS_LOSS:
                // Another app plays now: stop for good.
                hasFocus = false;
                resumeOnGain = false;
                if (state == PLAYING) {
                    Bridge.action(Bridge.PAUSE, 0);
                }
                break;
            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                // A call or a voice assistant: pause, and carry on afterwards.
                if (state == PLAYING) {
                    Bridge.action(Bridge.PAUSE, 0);
                    resumeOnGain = true;
                }
                break;
            default:
                // AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK: Android lowers the volume itself.
                break;
        }
    }

    private void registerNoisy(boolean on) {
        if (on == noisyRegistered) {
            return;
        }
        if (on) {
            IntentFilter filter = new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                context.registerReceiver(noisy, filter, Context.RECEIVER_NOT_EXPORTED);
            } else {
                context.registerReceiver(noisy, filter);
            }
        } else {
            context.unregisterReceiver(noisy);
        }
        noisyRegistered = on;
    }

    private void holdWakeLock(boolean on) {
        if (wakeLock == null) {
            PowerManager power = context.getSystemService(PowerManager.class);
            wakeLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "lychee:playback");
            wakeLock.setReferenceCounted(false);
        }
        if (on) {
            wakeLock.acquire();
        } else if (wakeLock.isHeld()) {
            wakeLock.release();
        }
    }
}
