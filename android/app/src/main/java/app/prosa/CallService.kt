package app.prosa

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.Build
import android.os.PowerManager

/** Mantém a chamada com a tela apagada ou em outro app. */
class CallService : Service() {
    private var wake: PowerManager.WakeLock? = null

    override fun onBind(i: Intent?) = null

    override fun onStartCommand(i: Intent?, flags: Int, id: Int): Int {
        if (i?.action == "sair") Prosa.leaveCall()
        if (Prosa.call == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel("chamada", "Chamada em andamento", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val out = PendingIntent.getService(this, 1, Intent(this, CallService::class.java).setAction("sair"), PendingIntent.FLAG_IMMUTABLE)
        val n = Notification.Builder(this, "chamada")
            .setSmallIcon(R.drawable.aviso)
            .setContentTitle("Em chamada")
            .setContentText(Prosa.call?.let { Prosa.state?.name(it.channel) })
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(Icon.createWithResource(this, R.drawable.aviso), "Sair da chamada", out).build())
            .build()
        val mic = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        when {
            Build.VERSION.SDK_INT >= 30 -> startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK or if (mic) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0)
            else -> startForeground(1, n)
        }
        if (wake == null) {
            @android.annotation.SuppressLint("WakelockTimeout") // solto em onDestroy
            wake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "prosa:chamada").apply { acquire() }
        }
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(i: Intent?) = Prosa.leaveCall()

    override fun onDestroy() {
        wake?.release()
        super.onDestroy()
    }
}
