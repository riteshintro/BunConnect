package com.buneco.bunconnect

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo

/** Keeps the app (and its links to paired devices) alive while it's in the background. */
class BuncService : Service() {
    companion object {
        fun start(ctx: Context) {
            ctx.startForegroundService(Intent(ctx, BuncService::class.java))
        }

        fun stop(ctx: Context) {
            ctx.stopService(Intent(ctx, BuncService::class.java))
        }
    }

    override fun onBind(intent: Intent?) = null

    override fun onCreate() {
        super.onCreate()
        // The core runs here too, so devices reach the phone even if the app screen never opens.
        Bunc.attachContext(this)
        val dir = dataDir.absolutePath // same folder the app screen uses (Tauri's app_data_dir on Android)
        kotlin.concurrent.thread { Bunc.startCore(dir) }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == "stop") {
            getSharedPreferences("bunc", MODE_PRIVATE).edit().putBoolean("bg", false).apply()
            stopSelf()
            return START_NOT_STICKY
        }
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("link", "Background connection", NotificationManager.IMPORTANCE_MIN))
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), flags)
        val stop = PendingIntent.getService(this, 1, Intent(this, BuncService::class.java).setAction("stop"), flags)
        val n = Notification.Builder(this, "link")
            .setSmallIcon(R.drawable.ic_stat_bunc)
            .setContentTitle("Bun Connect is ready")
            .setContentText("Paired devices can reach this phone")
            .setContentIntent(open)
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .setOngoing(true)
            .build()
        startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        // Sticky: if Android kills the app, the service comes back and starts the core again.
        return START_STICKY
    }
}
