package app.prosa

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.NoiseSuppressor
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.concurrent.thread

private const val RATE = 48_000
private const val BLOCK = RATE / 100 // 10 ms

private val HEADSETS = setOf(
    AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_HEARING_AID,
    AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES, AudioDeviceInfo.TYPE_USB_HEADSET,
)

/** Microfone e alto-falante durante a chamada, com o cancelamento de eco do aparelho. */
class Sound(private val ctx: Context) {
    private val am = ctx.getSystemService(AudioManager::class.java)
    private var session: Session? = null
    val suppressesNoise = NoiseSuppressor.isAvailable()
    var speaker by mutableStateOf(true); private set

    private class Session { @Volatile var alive = true }

    private val attrs = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT).setAudioAttributes(attrs).setOnAudioFocusChangeListener {}.build()

    private val plugs = object : AudioDeviceCallback() {
        // Chamado também ao registrar, com o que já está ligado.
        override fun onAudioDevicesAdded(d: Array<AudioDeviceInfo>) = route(headset() == null)
        override fun onAudioDevicesRemoved(d: Array<AudioDeviceInfo>) = route(headset() == null)
    }

    private fun outputs(): List<AudioDeviceInfo> =
        if (Build.VERSION.SDK_INT >= 31) am.availableCommunicationDevices else am.getDevices(AudioManager.GET_DEVICES_OUTPUTS).toList()

    private fun headset() = outputs().find { it.type in HEADSETS }

    /** Alto-falante, ou o fone; sem fone, o som sai no ouvido como em um telefonema. */
    fun route(loud: Boolean) {
        speaker = loud
        if (Build.VERSION.SDK_INT >= 31) {
            val want = if (loud) AudioDeviceInfo.TYPE_BUILTIN_SPEAKER else headset()?.type ?: AudioDeviceInfo.TYPE_BUILTIN_EARPIECE
            outputs().find { it.type == want }?.let(am::setCommunicationDevice)
        } else {
            @Suppress("DEPRECATION")
            am.isSpeakerphoneOn = loud
            @Suppress("DEPRECATION")
            if (!loud && headset()?.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO) am.startBluetoothSco() else am.stopBluetoothSco()
        }
    }

    fun start() {
        stop()
        val s = Session()
        session = s
        am.requestAudioFocus(focus)
        am.mode = AudioManager.MODE_IN_COMMUNICATION
        am.registerAudioDeviceCallback(plugs, Handler(Looper.getMainLooper()))
        thread(name = "fone") { guard("fone") { play(s) } }
        if (ctx.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            thread(name = "microfone") { guard("microfone") { record(s) } }
        }
    }

    fun stop() {
        val s = session ?: return
        session = null
        s.alive = false
        am.unregisterAudioDeviceCallback(plugs)
        if (Build.VERSION.SDK_INT >= 31) am.clearCommunicationDevice() else {
            @Suppress("DEPRECATION")
            am.stopBluetoothSco()
            @Suppress("DEPRECATION")
            am.isSpeakerphoneOn = false
        }
        am.mode = AudioManager.MODE_NORMAL
        am.abandonAudioFocusRequest(focus)
    }

    private fun guard(what: String, run: () -> Unit) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        try {
            run()
        } catch (e: RuntimeException) {
            Log.e("Prosa", what, e)
            Handler(Looper.getMainLooper()).post { Prosa.toast = "Não consegui abrir o $what." }
        }
    }

    private fun play(s: Session) {
        val fmt = AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_FLOAT).setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build()
        val min = AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_FLOAT)
        val t = AudioTrack.Builder().setAudioAttributes(attrs).setAudioFormat(fmt).setBufferSizeInBytes(maxOf(min, BLOCK * 4 * 8)).setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY).build()
        val b = FloatArray(BLOCK * 2)
        try {
            t.play()
            while (s.alive) {
                Native.play(b)
                check(t.write(b, 0, b.size, AudioTrack.WRITE_BLOCKING) >= 0) { "o som parou" }
            }
        } finally {
            t.release()
        }
    }

    @android.annotation.SuppressLint("MissingPermission") // conferida em start()
    private fun record(s: Session) {
        val fmt = AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_FLOAT).setChannelMask(AudioFormat.CHANNEL_IN_MONO).build()
        val min = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_FLOAT)
        val r = AudioRecord.Builder().setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION).setAudioFormat(fmt).setBufferSizeInBytes(maxOf(min, BLOCK * 4 * 8)).build()
        val echo = if (AcousticEchoCanceler.isAvailable()) AcousticEchoCanceler.create(r.audioSessionId) else null
        val noise = if (suppressesNoise) NoiseSuppressor.create(r.audioSessionId) else null
        echo?.enabled = true
        noise?.enabled = true
        val b = FloatArray(BLOCK)
        try {
            r.startRecording()
            while (s.alive) {
                val n = r.read(b, 0, b.size, AudioRecord.READ_BLOCKING)
                check(n >= 0) { "o microfone parou" }
                if (n > 0) Native.mic(b, n)
            }
        } finally {
            Native.mic(b, 0)
            echo?.release()
            noise?.release()
            r.release()
        }
    }
}
