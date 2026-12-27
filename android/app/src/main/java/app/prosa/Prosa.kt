package app.prosa

import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.Ringtone
import android.media.RingtoneManager
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.os.Handler
import android.os.Looper
import android.view.Surface
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread

const val CAMERA = 1
const val SCREEN = 2

/** Um vídeo da chamada: de quem (conexão) e o quê (câmera ou tela). */
data class Key(val conn: Int, val kind: Int)
data class Call(val channel: Long, val epoch: Long, val ready: Boolean = false)

fun obj(vararg p: Pair<String, Any?>) = JSONObject().apply { p.forEach { (k, v) -> put(k, v ?: JSONObject.NULL) } }

/** Estado do app e reação aos eventos, como `app.rs` no PC. Só a thread principal mexe aqui. */
object Prosa {
    private lateinit var ctx: Context
    private val main = Handler(Looper.getMainLooper())
    private val prefs by lazy { ctx.getSharedPreferences("prosa", Context.MODE_PRIVATE) }

    // entrada
    var saved by mutableStateOf(listOf<Saved>()); private set
    var link by mutableStateOf("")
    var busy by mutableStateOf(false); private set
    var dead by mutableStateOf<String?>(null); private set
    var toast by mutableStateOf<String?>(null)

    // rede
    private var counter = 0L
    private var epoch = 0L
    private var rede = ""
    private var creds = JSONObject()
    private var addFriend: String? = null
    private val pending = HashMap<Long, Pair<(Any?) -> Unit, (String) -> Unit>>()
    var online by mutableStateOf(false); private set
    var state by mutableStateOf<State?>(null); private set
    var conn = 0; private set

    // conversa
    var server by mutableStateOf<Long?>(null)
    var channel by mutableStateOf<Long?>(null); private set
    val messages = mutableStateMapOf<Long, List<Msg>>()
    val complete = mutableStateMapOf<Long, Boolean>()
    val unread = mutableStateMapOf<Long, Boolean>()

    // chamada
    var call by mutableStateOf<Call?>(null); private set
    var callOpen by mutableStateOf(false)
    var ringing by mutableStateOf<Pair<Long, Long>?>(null); private set
    var muted by mutableStateOf(false); private set
    var deaf by mutableStateOf(false); private set
    val hidden = mutableStateListOf<Key>()
    lateinit var sound: Sound; private set
    private var ringtone: Ringtone? = null
    private val players = ConcurrentHashMap<Key, Player>()
    private var foreground = true

    fun init(context: Context) {
        if (::ctx.isInitialized) return
        ctx = context.applicationContext
        Native.start(ctx, ctx.filesDir.path)
        sound = Sound(ctx)
        saved = JSONArray(prefs.getString("redes", "[]")).map { Saved(it.getString("rede"), it.getString("name"), it.getString("token")) }
        pushFlags()
        thread(name = "avisos") {
            while (true) {
                val e = JSONObject(Native.event() ?: break)
                main.post { onEvent(e) }
            }
        }
        thread(name = "quadros") {
            while (true) {
                val p = Native.video() ?: break
                val from = (0..3).fold(0) { a, i -> a or ((p[i].toInt() and 255) shl (8 * i)) }
                players[Key(from, p[4].toInt())]?.push(p, p[5].toInt() == 1)
            }
        }
        ctx.getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onLinkPropertiesChanged(n: Network, p: LinkProperties) = Native.networkChanged()
            override fun onLost(n: Network) = Native.networkChanged()
        })
    }

    private fun save(list: List<Saved>) {
        saved = list
        prefs.edit().putString("redes", JSONArray(list.map { obj("rede" to it.rede, "name" to it.name, "token" to it.token) }).toString()).apply()
    }

    fun forget(s: Saved) = save(saved - s)

    // ---- entrar em uma rede ----

    fun resume(s: Saved) = enter("prosa:?rede=${s.rede}", obj("op" to "resume", "token" to s.token))

    fun enter(target: String, c: JSONObject) {
        val l = Native.parse(target)?.let(::JSONObject)
        if (l == null) {
            toast = "Esse link não é válido. Ele começa com prosa:?rede="
            return
        }
        leaveNetwork()
        dead = null
        creds = c
        rede = l.getString("rede")
        addFriend = if (l.isNull("amigo")) null else l.getString("amigo")
        epoch = ++counter
        busy = true
        Native.join(epoch, rede, addFriend.orEmpty(), if (l.isNull("chave")) "" else l.getString("chave"))
    }

    fun leaveNetwork() {
        endCall()
        epoch = 0
        Native.leave()
        state = null
        online = false
        busy = false
        pending.clear()
        messages.clear()
        complete.clear()
        unread.clear()
        channel = null
        server = null
        addFriend = null
        ring(null)
    }

    fun logout() {
        request("logout", "token" to creds.optString("token"))
        save(saved.filter { it.rede != rede })
        leaveNetwork()
    }

    /** Link para mandar a um amigo; já leva o pedido de amizade. */
    fun inviteLink() = "prosa:?rede=$rede&amigo=${state?.me?.name.orEmpty()}" + Native.mark()?.let { "&chave=$it" }.orEmpty()

    // ---- pedidos ----

    fun request(op: String, vararg p: Pair<String, Any?>, fail: (String) -> Unit = {}, then: (Any?) -> Unit = {}) = ask(obj("op" to op, *p), fail, then)

    private fun ask(v: JSONObject, fail: (String) -> Unit, then: (Any?) -> Unit) {
        val id = ++counter
        pending[id] = then to fail
        Native.send(JSONObject(v.toString()).put("id", id).toString())
    }

    fun openChannel(id: Long?) {
        channel = id
        if (id == null) return
        unread.remove(id)
        if (id !in messages) history(id, null)
    }

    fun history(id: Long, before: Long?) = request("history", "channel" to id, "before" to before) { d ->
        val list = (d as? JSONArray).map(::msg)
        if (list.size < 50) complete[id] = true
        messages[id] = if (before == null) list else list + messages[id].orEmpty()
    }

    fun openDm(user: Long, andCall: Boolean) = request("dm_open", "user" to user) { d ->
        val id = (d as Number).toLong()
        openChannel(id)
        if (andCall) joinCall(id)
    }

    fun openServer(op: String, vararg p: Pair<String, Any?>) = request(op, *p) { d ->
        openChannel(null)
        server = (d as Number).toLong()
    }

    // ---- eventos ----

    private fun onEvent(e: JSONObject) {
        val ep = e.getLong("epoch")
        val c = call
        if (e.getString("kind") == "media_down") {
            if (c != null && c.epoch == ep && online) {
                toast = "A chamada caiu. Reconectando…"
                joinCall(c.channel)
            }
            return
        }
        if (ep != epoch) return
        when (e.getString("kind")) {
            "dead" -> failed(e.getString("v"))
            "up" -> ask(creds, ::refused, ::entered)
            "down" -> {
                online = false
                pending.clear()
                if (state == null) failed("Não consegui conectar: ${e.getString("v")}.")
                else call = c?.copy(ready = false) // volta sozinha ao reconectar
            }
            "msg" -> {
                val v = e.getJSONObject("v")
                if (v.isNull("re")) return onPush(v)
                val (then, fail) = pending.remove(v.getLong("re")) ?: return
                if (v.has("error")) {
                    toast = v.getString("error")
                    fail(v.getString("error"))
                } else then(v.opt("data"))
            }
        }
    }

    private fun failed(why: String) {
        dead = rede
        leaveNetwork()
        toast = why
    }

    private fun refused(@Suppress("UNUSED_PARAMETER") why: String) {
        // Sessão que não vale mais: volta para a entrada com o link pronto.
        if (creds.getString("op") == "resume") {
            save(saved.filter { it.rede != rede })
            link = "prosa:?rede=$rede"
        }
        leaveNetwork()
    }

    private fun entered(d: Any?) {
        d as JSONObject
        val st = state(d.getJSONObject("state"))
        conn = d.getInt("conn")
        state = st
        creds = obj("op" to "resume", "token" to d.getString("token"))
        save(listOf(Saved(rede, st.me.name, d.getString("token"))) + saved.filter { it.rede != rede })
        online = true
        busy = false
        link = ""
        messages.clear() // pode ter chegado coisa enquanto estava fora
        complete.clear()
        channel?.let(::openChannel)
        call?.let { joinCall(it.channel) }
        addFriend?.let { f ->
            addFriend = null
            if (st.me.name != f && st.friends.none { it.name == f }) request("friend_add", "name" to f) { toast = "Pedido de amizade enviado para $f." }
        }
    }

    private fun onPush(v: JSONObject) {
        val ch = v.optLong("channel")
        val st = state ?: return
        when (v.optString("ev")) {
            "sync" -> {
                val s = state(v.getJSONObject("state"))
                state = s
                if (s.servers.none { it.id == server }) server = null
                channel?.let { if (s.dm(it) == null && s.channel(it) == null) channel = null }
                // Conversa excluída: se voltar, o histórico vem de novo do servidor.
                (messages.keys + unread.keys).filter { s.dm(it) == null && s.channel(it) == null }.forEach { messages.remove(it); unread.remove(it); complete.remove(it) }
            }
            // Chave nova confirmada: o que ela assinou agora pode ser aberto.
            "trusted" -> {
                val id = v.getLong("user")
                fun fix(p: Person) = if (p.id == id) p.copy(changed = false) else p
                state = st.copy(
                    friends = st.friends.map(::fix),
                    servers = st.servers.map { it.copy(members = it.members.map(::fix)) },
                    dms = st.dms.map { it.copy(user = fix(it.user)) },
                )
                messages.clear()
                complete.clear()
                channel?.let(::openChannel)
            }
            "presence" -> {
                val (id, on) = v.getLong("user") to v.getBoolean("on")
                fun fix(p: Person) = if (p.id == id) p.copy(on = on) else p
                state = st.copy(
                    friends = st.friends.map(::fix),
                    servers = st.servers.map { it.copy(members = it.members.map(::fix)) },
                    dms = st.dms.map { it.copy(user = fix(it.user)) },
                )
            }
            "voice" -> {
                val peers = v.getJSONArray("peers").map(::peer)
                if (ringing?.first == ch && (peers.isEmpty() || peers.any { it.user == st.me.id })) ring(null)
                state = st.copy(voice = st.voice + (ch to peers))
                syncCall()
            }
            "ring" -> if (call?.channel != ch) ring(ch to v.getLong("from"))
            "declined" -> if (call?.channel == ch && st.peers(ch).size < 2) {
                leaveCall()
                toast = "A pessoa não pode atender agora."
            }
            "voice_out" -> {
                endCall()
                toast = v.optString("why", "Você saiu da chamada.")
            }
            "msg" -> {
                val m = msg(v.getJSONObject("msg"))
                if (channel != m.channel && m.user != st.me.id) unread[m.channel] = true
                messages[m.channel]?.let { l -> if (l.none { it.id >= m.id }) messages[m.channel] = l + m }
            }
            "msg_gone" -> messages[ch]?.let { l -> messages[ch] = l.filter { it.id != v.getLong("id") } }
        }
    }

    private fun ring(r: Pair<Long, Long>?) {
        ringing = r
        ringtone?.stop()
        ringtone = if (r == null) null else RingtoneManager.getRingtone(ctx, RingtoneManager.getActualDefaultRingtoneUri(ctx, RingtoneManager.TYPE_RINGTONE))?.apply {
            audioAttributes = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE).build()
            isLooping = true
            play()
        }
    }

    fun decline() {
        ringing?.let { request("call_decline", "channel" to it.first) }
        ring(null)
    }

    // ---- chamadas ----

    fun joinCall(ch: Long) {
        val fresh = call?.channel != ch
        if (fresh) {
            endCall()
            callOpen = true
            // Agora, com o app na frente: em segundo plano o Android não deixa abrir o microfone.
            ctx.startService(Intent(ctx, CallService::class.java))
            sound.start()
        }
        val ep = ++counter
        call = Call(ch, ep)
        if (ringing?.first == ch) ring(null)
        request("voice_join", "channel" to ch, "muted" to muted, "deaf" to deaf, "cam" to false, "screen" to false, fail = { endCall() }) { t ->
            if (call?.epoch == ep) {
                Native.call(ep, t as String)
                call = Call(ch, ep, true)
                watchAll(foreground)
                syncCall()
            }
        }
    }

    private fun endCall() {
        if (call == null) return
        call = null
        callOpen = false
        hidden.clear()
        Native.hangup()
        sound.stop()
        ctx.stopService(Intent(ctx, CallService::class.java))
    }

    fun leaveCall() {
        if (call != null) request("voice_leave")
        endCall()
    }

    private fun syncCall() {
        val peers = state?.peers(call?.channel ?: return) ?: return
        Native.people(peers.map { it.conn }.toIntArray())
        hidden.removeAll { k -> peers.none { it.conn == k.conn && if (k.kind == SCREEN) it.screen else it.cam } }
    }

    private fun pushFlags() {
        Native.flags(muted, deaf, !sound.suppressesNoise)
        if (call != null) request("voice_state", "muted" to muted, "deaf" to deaf, "cam" to false, "screen" to false)
    }

    fun toggleMute() {
        muted = !(muted || deaf)
        deaf = false
        pushFlags()
    }

    fun toggleDeaf() {
        deaf = !deaf
        pushFlags()
    }

    // ---- vídeo ----

    /** Só pedimos o vídeo que está na tela: cada um gasta a internet de quem criou a rede. */
    fun attach(k: Key, surface: Surface, onSize: (Int, Int) -> Unit) {
        players.put(k, Player(surface) { w, h -> main.post { onSize(w, h) } })?.stop()
        if (call?.ready == true && foreground) Native.watch(k.conn, k.kind, true)
    }

    fun detach(k: Key) {
        players.remove(k)?.stop()
        Native.watch(k.conn, k.kind, false)
    }

    private fun watchAll(on: Boolean) = players.keys.forEach { Native.watch(it.conn, it.kind, on) }

    fun visible(on: Boolean) {
        foreground = on
        watchAll(on)
    }
}
