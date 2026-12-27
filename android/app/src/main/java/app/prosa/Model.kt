package app.prosa

import org.json.JSONArray
import org.json.JSONObject

data class Person(val id: Long, val name: String, val on: Boolean, val status: String, val changed: Boolean)
data class Channel(val id: Long, val name: String, val voice: Boolean)
data class Server(val id: Long, val name: String, val owner: Long, val invite: String, val channels: List<Channel>, val members: List<Person>)
data class Dm(val id: Long, val user: Person)
data class Peer(val conn: Int, val user: Long, val name: String, val muted: Boolean, val deaf: Boolean, val cam: Boolean, val screen: Boolean)
data class Msg(val id: Long, val channel: Long, val user: Long, val name: String, val text: String, val ts: Long, val seal: String)
data class Saved(val rede: String, val name: String, val token: String)

data class State(val me: Person, val friends: List<Person>, val servers: List<Server>, val dms: List<Dm>, val voice: Map<Long, List<Peer>>) {
    fun peers(channel: Long) = voice[channel].orEmpty()
    fun dm(channel: Long) = dms.find { it.id == channel }
    /** Quem deste canal trocou de chave e ainda não foi confirmado. */
    fun changed(channel: Long) = (dm(channel)?.let { listOf(it.user) } ?: server(channel)?.members.orEmpty()).filter { it.changed }
    fun server(channel: Long) = servers.find { s -> s.channels.any { it.id == channel } }
    fun channel(id: Long) = servers.firstNotNullOfOrNull { s -> s.channels.find { it.id == id } }
    fun name(channel: Long) = dm(channel)?.user?.name ?: channel(channel)?.name.orEmpty()
}

fun <T> JSONArray?.map(f: (JSONObject) -> T): List<T> = if (this == null) emptyList() else List(length()) { f(getJSONObject(it)) }

fun person(o: JSONObject) = Person(o.getLong("id"), o.getString("name"), o.optBoolean("on"), o.optString("status"), o.optBoolean("changed"))
fun peer(o: JSONObject) = Peer(o.getInt("conn"), o.getLong("user"), o.getString("name"), o.optBoolean("muted"), o.optBoolean("deaf"), o.optBoolean("cam"), o.optBoolean("screen"))
fun msg(o: JSONObject) = Msg(o.getLong("id"), o.getLong("channel"), o.getLong("user"), o.getString("name"), o.getString("text"), o.getLong("ts"), o.optString("seal"))

fun state(o: JSONObject): State {
    val voice = o.getJSONObject("voice")
    return State(
        person(o.getJSONObject("me")),
        o.getJSONArray("friends").map(::person),
        o.getJSONArray("servers").map { s ->
            Server(
                s.getLong("id"), s.getString("name"), s.getLong("owner"), s.getString("invite"),
                s.getJSONArray("channels").map { Channel(it.getLong("id"), it.getString("name"), it.getString("kind") == "voice") },
                s.getJSONArray("members").map(::person),
            )
        },
        o.getJSONArray("dms").map { Dm(it.getLong("id"), person(it.getJSONObject("user"))) },
        voice.keys().asSequence().associate { it.toLong() to voice.getJSONArray(it).map(::peer) },
    )
}
