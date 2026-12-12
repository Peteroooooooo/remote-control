package com.rc.android.state

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import com.rc.android.BuildConfig
import com.rc.android.MainActivity
import com.rc.android.R
import com.rc.android.nativebridge.RcNative
import kotlin.concurrent.thread

/**
 * Runs only while a control session exists. Android blocks a background app's network
 * unless it has a foreground service; with this one the session stays up while the user
 * is in another app (the computer pauses the picture), and the engine ends it after
 * 3 minutes in the background. Shows "正在控制 X" with a 断开 action.
 *
 * Type `connectedDevice`: a network connection to the user's own computer, no time limit
 * (`dataSync` stops after 6 h on Android 15+, `specialUse` needs a store justification);
 * it needs one of the listed permissions, here CHANGE_WIFI_MULTICAST_STATE (LAN discovery).
 */
class SessionService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        if (!startedHere) {
            // Android brought the service back in a new process after killing the app (ColorOS
            // does this when a locked card is swiped away): no session lives here. The system
            // re-posts the old notification itself and may never call onStartCommand.
            Log.i(TAG, "started in a process without a session: stopping")
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_DISCONNECT) {
            val cb = onDisconnect
            if (cb != null) {
                // The view model ends the session and stops this service a moment later, so
                // the close reaches the computer before Android blocks the background network.
                cb()
            } else {
                // The app was swiped away and the session went on without a screen: end it
                // here, and stop a moment later for the same reason.
                thread(name = "rc-disconnect") { RcNative.nativeDisconnect() }
                stopOrphaned(this)
            }
            return START_NOT_STICKY
        }
        val name = intent?.getStringExtra(EXTRA_NAME).orEmpty()
        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                notification(name),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE,
            )
        } catch (e: Exception) {
            Log.w(TAG, "startForeground failed: ${e.message}")
            stopSelf()
        }
        if (!startedHere) {
            // The same restart with its start delivered (see onCreate). Stopping only after
            // startForeground, as a start that asked for one must get it first.
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        // User swiped the app away from Recents: actively close the remote session so the host
        // receives a clean disconnect (`viewer disconnected`) immediately instead of waiting for
        // the 3-minute background timer or QUIC idle timeout.
        Log.i(TAG, "task removed: disconnecting active session")
        val cb = onDisconnect
        if (cb != null) {
            cb()
        } else {
            thread(name = "rc-disconnect") { RcNative.nativeDisconnect() }
            stopOrphaned(this)
        }
        super.onTaskRemoved(rootIntent)
    }

    private fun notification(name: String): Notification {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (nm.getNotificationChannel(CHANNEL_ID) == null) {
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_ID, "正在控制的电脑", NotificationManager.IMPORTANCE_LOW),
            )
        }
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val disconnect = PendingIntent.getService(
            this,
            1,
            Intent(this, SessionService::class.java).setAction(ACTION_DISCONNECT),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_brand)
            .setContentTitle(if (name.isEmpty()) "正在控制电脑" else "正在控制 $name")
            .setContentText("在后台超过 3 分钟会自动断开")
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(open)
            .addAction(0, "断开", disconnect)
            .build()
    }

    companion object {
        private const val TAG = "SessionService"
        private const val CHANNEL_ID = "session"
        private const val NOTIFICATION_ID = 7843
        private const val EXTRA_NAME = "name"
        private val ACTION_DISCONNECT = "${BuildConfig.APPLICATION_ID}.DISCONNECT"

        /** How long the network stays after a session ends, so its close reaches the computer. */
        const val STOP_DELAY_MS = 1000L

        /** Set by the live view model: what 断开 in the notification does; null once it is gone. */
        @Volatile
        var onDisconnect: (() -> Unit)? = null

        /** Whether this process started a session; false in a process Android started for the service alone. */
        @Volatile
        private var startedHere = false

        fun start(context: Context, name: String) {
            startedHere = true
            val i = Intent(context, SessionService::class.java).putExtra(EXTRA_NAME, name)
            try {
                context.startForegroundService(i)
            } catch (e: Exception) {
                // Not allowed from the background (Android 12+): the session goes on without it.
                Log.w(TAG, "startForegroundService failed: ${e.message}")
            }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, SessionService::class.java))
        }

        /**
         * Stops a moment later for a session no view model shows any more (the app was
         * swiped away), unless a new view model has taken the service over by then.
         */
        fun stopOrphaned(context: Context) {
            val appCtx = context.applicationContext
            Handler(Looper.getMainLooper()).postDelayed({
                if (onDisconnect == null) stop(appCtx)
            }, STOP_DELAY_MS)
        }
    }
}
