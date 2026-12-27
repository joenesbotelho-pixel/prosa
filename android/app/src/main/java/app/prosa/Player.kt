package app.prosa

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.view.Surface
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

private const val HEAD = 6 // origem, tipo e é-quadro-chave, antes do H.264

/** Decodifica um H.264 direto na superfície. O Android faz isso em um processo próprio, isolado. */
class Player(private val surface: Surface, private val onSize: (Int, Int) -> Unit) {
    private class Frame(val data: ByteArray, val key: Boolean)

    private val queue = ArrayBlockingQueue<Frame>(30)
    @Volatile private var alive = true
    private var waitKey = true // só a thread que entrega os quadros usa
    private val worker = thread(name = "vídeo") {
        while (alive) {
            try {
                decode()
            } catch (e: IllegalStateException) {
                // Quadro corrompido ou superfície perdida: recomeça no próximo quadro-chave.
                android.util.Log.w("Prosa", "vídeo", e)
                if (alive) Thread.sleep(200)
            }
        }
    }

    fun push(data: ByteArray, key: Boolean) {
        if (waitKey && !key) return
        waitKey = !queue.offer(Frame(data, key))
    }

    /** Espera terminar: a superfície deixa de existir logo depois. */
    fun stop() {
        alive = false
        worker.join(1000)
    }

    private fun decode() {
        val codec = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        try {
            // O tamanho verdadeiro vem dentro do próprio vídeo, em cada quadro-chave.
            val f = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, 1920, 1080)
            f.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 4 shl 20)
            if (Build.VERSION.SDK_INT >= 30) f.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
            codec.configure(f, surface, null, 0)
            codec.start()
            val info = MediaCodec.BufferInfo()
            var synced = false
            var time = 0L
            while (alive) {
                val p = queue.poll(8, TimeUnit.MILLISECONDS)
                if (p != null && (synced || p.key)) {
                    var i = -1
                    while (alive && i < 0) {
                        i = codec.dequeueInputBuffer(5_000)
                        drain(codec, info)
                    }
                    if (i < 0) break
                    val b = codec.getInputBuffer(i)!!
                    val n = p.data.size - HEAD
                    synced = n <= b.capacity()
                    if (synced) b.put(p.data, HEAD, n)
                    time += 1_000
                    codec.queueInputBuffer(i, 0, if (synced) n else 0, time, 0)
                }
                drain(codec, info)
            }
        } finally {
            codec.release()
        }
    }

    private fun drain(codec: MediaCodec, info: MediaCodec.BufferInfo) {
        while (true) {
            val i = codec.dequeueOutputBuffer(info, 0)
            if (i >= 0) {
                codec.releaseOutputBuffer(i, true)
            } else if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                val f = codec.outputFormat
                fun side(a: String, b: String, all: String) = if (f.containsKey(a) && f.containsKey(b)) f.getInteger(b) - f.getInteger(a) + 1 else f.getInteger(all)
                onSize(side("crop-left", "crop-right", MediaFormat.KEY_WIDTH), side("crop-top", "crop-bottom", MediaFormat.KEY_HEIGHT))
            } else return
        }
    }
}
