package com.lmchat.mobile;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;

/**
 * Keeps LM Chat connected while the user waits for a reply in another app or with the screen off.
 * Without it, Android cuts off apps that are not visible after a few seconds.
 */
public final class ReplyService extends Service {
    private static final String CHANNEL = "replies";
    private static final long LONGEST_WAIT = 15 * 60 * 1000L;

    private PowerManager.WakeLock wakeLock;

    /** Has to be called while the app is visible or right after. */
    public static void start(Context context) {
        try {
            context.startService(new Intent(context, ReplyService.class));
        } catch (IllegalStateException e) {
            // Too late. The reply goes on for as long as Android allows.
        }
    }

    public static void stop(Context context) {
        context.stopService(new Intent(context, ReplyService.class));
    }

    @Override
    public void onCreate() {
        wakeLock = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "LmChat:reply");
        wakeLock.setReferenceCounted(false);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(1, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
            } else {
                startForeground(1, notification());
            }
            wakeLock.acquire(LONGEST_WAIT);
        } catch (IllegalStateException e) {
            stopSelf();
        }
        return START_NOT_STICKY;
    }

    /** It says nothing about the chat, because it can be read on the lock screen. */
    private Notification notification() {
        NotificationChannel channel = new NotificationChannel(CHANNEL, "Waiting for replies", NotificationManager.IMPORTANCE_LOW);
        getSystemService(NotificationManager.class).createNotificationChannel(channel);
        Intent open = new Intent(this, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
        return new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_notification)
                .setContentTitle("Waiting for a reply")
                .setContentIntent(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE))
                .setOngoing(true)
                .build();
    }

    /** Android limits how long such a service can run each day. */
    @Override
    public void onTimeout(int startId, int type) {
        stopSelf();
    }

    @Override
    public void onDestroy() {
        wakeLock.release();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
