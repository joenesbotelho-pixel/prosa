package app.prosa

import android.content.Context

/** Rede e voz em Rust; veja `android/native/src/lib.rs`. */
object Native {
    init { System.loadLibrary("prosa_android") }

    @JvmStatic external fun start(context: Context, dir: String)
    @JvmStatic external fun parse(link: String): String?
    @JvmStatic external fun join(epoch: Long, rede: String, friend: String, mark: String)
    @JvmStatic external fun mark(): String?
    @JvmStatic external fun code(user: Long): String?
    @JvmStatic external fun leave()
    @JvmStatic external fun networkChanged()
    @JvmStatic external fun send(v: String)
    @JvmStatic external fun event(): String?
    @JvmStatic external fun video(): ByteArray?

    @JvmStatic external fun call(epoch: Long, ticket: String)
    @JvmStatic external fun hangup()
    @JvmStatic external fun watch(conn: Int, kind: Int, on: Boolean)
    @JvmStatic external fun people(conns: IntArray)
    @JvmStatic external fun flags(muted: Boolean, deaf: Boolean, denoise: Boolean)
    @JvmStatic external fun level(conn: Int): Float
    @JvmStatic external fun mic(pcm: FloatArray, n: Int)
    @JvmStatic external fun play(out: FloatArray)
}
