package app.prosa

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.text.format.DateFormat
import android.text.format.DateUtils
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import java.util.Date

/** Pergunta antes de algo que não volta atrás. */
private var confirm by mutableStateOf<Pair<String, () -> Unit>?>(null)
/** De quem mostrar o código de segurança. */
private var checking by mutableStateOf<Person?>(null)
/** Janela de um campo só: título, dica e o que fazer com o texto. */
private var prompt by mutableStateOf<Triple<String, String, (String) -> Unit>?>(null)

@Composable
fun Screen() = Box(Modifier.fillMaxSize().background(BASE)) {
    val st = Prosa.state
    when {
        st == null -> Entry()
        Prosa.callOpen && Prosa.call != null -> CallPage(st)
        else -> Column(Modifier.safeDrawingPadding().imePadding()) {
            Status(st)
            Prosa.channel?.let { ChatPage(st, it) } ?: Home(st)
        }
    }
    st?.let { Ringing(it) }
    confirm?.let { (text, go) ->
        AlertDialog({ confirm = null }, { Button("Confirmar", Tone.Danger) { confirm = null; go() } }, dismissButton = { Button("Voltar", Tone.Quiet) { confirm = null } }, text = { Text(text) })
    }
    checking?.let { p ->
        val code = remember(p) { Native.code(p.id) }
        AlertDialog(
            { checking = null },
            {
                if (p.changed && code != null) Button("Confiar na chave nova", Tone.Accent) { checking = null; Prosa.request("_trust", "user" to p.id) }
                else Button("Fechar") { checking = null }
            },
            dismissButton = { if (p.changed && code != null) Button("Voltar", Tone.Quiet) { checking = null } },
            title = { Text("Código de segurança") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    if (p.changed) Text("A chave de ${p.name} mudou. Isso acontece quando a pessoa troca de aparelho ou outra pessoa pega o nome, mas também se quem criou a rede tentar se passar por ela.")
                    Text("Compare com ${p.name} por outro meio, como uma ligação comum. Se o código for igual nos dois aparelhos, ninguém está no meio.", color = DIM)
                    Text(code ?: "Essa pessoa ainda não entrou com a versão nova do Prosa.", fontSize = 20.sp, fontWeight = FontWeight.Bold)
                }
            },
        )
    }
    prompt?.let { (title, hint, go) ->
        var s by remember(title) { mutableStateOf("") }
        AlertDialog(
            { prompt = null }, { Button("Pronto", Tone.Accent) { if (s.isNotBlank()) { prompt = null; go(s.trim()) } } }, dismissButton = { Button("Voltar", Tone.Quiet) { prompt = null } },
            title = { Text(title) }, text = { Field("", s, hint = hint) { s = it } },
        )
    }
    Prosa.toast?.let { t ->
        LaunchedEffect(t) { delay(4500); if (Prosa.toast == t) Prosa.toast = null }
        Text(t, Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(20.dp, 90.dp).clip(RoundedCornerShape(14.dp)).background(LIFT).clickable { Prosa.toast = null }.padding(16.dp, 12.dp), fontSize = 15.sp)
    }
}

// ---- entrada ----

@Composable
private fun Entry() {
    var name by rememberSaveable { mutableStateOf("") }
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
        Arrangement.spacedBy(12.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        Column(Modifier.widthIn(max = 440.dp), Arrangement.spacedBy(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                Mark(52.dp)
                Title("Prosa", 38)
            }
            Spacer(Modifier.height(8.dp))
            if (Prosa.busy) {
                BackHandler { Prosa.leaveNetwork() }
                Title("Procurando a rede…", 22)
                Text("A primeira conexão pode levar alguns segundos.", color = DIM)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    CircularProgressIndicator(Modifier.size(28.dp), AMBER)
                    Button("Cancelar") { Prosa.leaveNetwork() }
                }
                return@Column
            }
            if (Prosa.saved.isNotEmpty()) {
                Title("Bom te ver de novo", 22)
                Prosa.saved.forEach { s ->
                    val dead = Prosa.dead == s.rede
                    Item(s.name, if (dead) "fora do ar" else "rede ${s.rede.take(6)}", if (dead) RED else DIM, { Face(s.name.sumOf { it.code }.toLong(), s.name, 40.dp) }, { Prosa.resume(s) }) {
                        IconButton(Ic.Trash, "Remover ${s.name} da lista") { confirm = "Tirar ${s.name} da lista? Este nome continua reservado: para voltar, você vai precisar do link e de outro nome." to { Prosa.forget(s) } }
                    }
                }
                Caption("Entrar em outra")
            } else {
                Title("Puxe uma cadeira", 26)
                Text("Entre na rede de um amigo com o link que ele mandou. Para usar a sua, copie o link em Pessoas, no Prosa do computador.", color = DIM)
            }
            Field("Link da rede", Prosa.link, hint = "prosa:?rede=…") { Prosa.link = it }
            Field("Seu nome", name) { name = it }
            Button("Entrar", Tone.Accent, Modifier.fillMaxWidth()) { Prosa.enter(Prosa.link, obj("op" to "enter", "name" to name)) }
        }
    }
}

// ---- moldura ----

@Composable
private fun Status(st: State) {
    if (!Prosa.online) Row(Modifier.fillMaxWidth().padding(16.dp, 6.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        CircularProgressIndicator(Modifier.size(16.dp), RED, 2.dp)
        Text("Reconectando", color = RED, fontSize = 14.sp)
    }
    Prosa.call?.let { c ->
        Row(
            Modifier.fillMaxWidth().padding(12.dp, 4.dp).clip(RoundedCornerShape(14.dp)).background(CARD).clickable { Prosa.callOpen = true }.padding(start = 14.dp),
            Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
        ) {
            Glyph(Ic.Voice, color = GREEN)
            Text("${if (c.ready) "Em chamada" else "Conectando…"}  ${st.name(c.channel)}", Modifier.weight(1f), GREEN, maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.SemiBold)
            IconButton(Ic.Hangup, "Sair da chamada", Tone.Danger) { Prosa.leaveCall() }
        }
    }
}

@Composable
private fun Home(st: State) {
    val ctx = LocalContext.current
    val server = st.servers.find { it.id == Prosa.server }
    if (server != null) BackHandler { Prosa.server = null }
    Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            Tab("Amigos", server == null, st.friends.any { it.status == "received" } || st.dms.any { it.id in Prosa.unread }) { Prosa.server = null }
            st.servers.forEach { s -> Tab(s.name, server == s, s.channels.any { it.id in Prosa.unread }) { Prosa.server = s.id } }
            Menu(Ic.Plus, "Criar ou entrar em um servidor") { close ->
                Entry("Criar um servidor", Ic.Plus) { close(); prompt = Triple("Criar um servidor", "Nome do servidor") { Prosa.openServer("server_create", "name" to it) } }
                Entry("Usar um convite", Ic.Link) { close(); prompt = Triple("Entrar em um servidor", "Convite") { Prosa.openServer("server_join", "invite" to it) } }
            }
        }
        Menu(Ic.More, "Opções da rede") { close ->
            Entry("Voltar à entrada", Ic.Back) { close(); Prosa.leaveNetwork() }
            Entry("Sair da conta de ${st.me.name}", Ic.Leave, true) { close(); confirm = "Sair da conta? O nome fica livre: outra pessoa pode entrar com ele nesta rede. Suas mensagens cifradas só abrem neste aparelho." to { Prosa.logout() } }
        }
    }
    Column(Modifier.fillMaxSize().padding(horizontal = 16.dp).verticalScroll(rememberScrollState()), Arrangement.spacedBy(6.dp)) {
        if (server == null) Friends(st, ctx) else ServerPage(st, server, ctx)
        Spacer(Modifier.height(24.dp))
    }
}

@Composable
private fun Tab(name: String, on: Boolean, news: Boolean, onClick: () -> Unit) = Row(
    Modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(14.dp)).background(if (on) CARD else Color.Transparent).clickable(onClick = onClick).padding(14.dp, 10.dp),
    Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
) {
    Text(name, color = if (on) TEXT else DIM, fontWeight = FontWeight.SemiBold)
    if (news) Box(Modifier.size(8.dp).background(AMBER, CircleShape))
}

@Composable
private fun Menu(icon: Ic, label: String, items: @Composable ColumnScope.(() -> Unit) -> Unit) = Box {
    var open by remember { mutableStateOf(false) }
    IconButton(icon, label) { open = true }
    DropdownMenu(open, { open = false }) { items { open = false } }
}

@Composable
private fun Entry(label: String, icon: Ic, danger: Boolean = false, onClick: () -> Unit) =
    DropdownMenuItem({ Text(label, color = if (danger) RED else TEXT) }, onClick, leadingIcon = { Glyph(icon, 20.dp, if (danger) RED else DIM) })

@Composable
private fun Item(name: String, note: String, noteColor: Color, lead: @Composable () -> Unit, onClick: () -> Unit, trail: @Composable RowScope.() -> Unit = {}) = Row(
    Modifier.fillMaxWidth().heightIn(min = 60.dp).clip(RoundedCornerShape(16.dp)).background(SURFACE).clickable(onClick = onClick).padding(12.dp, 8.dp),
    Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
) {
    lead()
    Column(Modifier.weight(1f)) {
        Text(name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (note.isNotEmpty()) Text(note, color = noteColor, fontSize = 13.sp)
    }
    trail()
}

private fun copy(ctx: Context, s: String, said: String) {
    ctx.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Prosa", s))
    Prosa.toast = said
}

// ---- amigos e servidores ----

@Composable
private fun Friends(st: State, ctx: Context) {
    val mic = LocalMic.current
    var name by remember { mutableStateOf("") }
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Title("Pessoas", modifier = Modifier.weight(1f))
        Button("Mandar meu link", Tone.Accent, icon = Ic.Link) {
            ctx.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, Prosa.inviteLink()), null))
        }
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Field("", name, Modifier.weight(1f), "Adicionar alguém pelo nome") { name = it }
        IconButton(Ic.Befriend, "Adicionar", Tone.Plain, 54.dp) {
            if (name.isNotBlank()) Prosa.request("friend_add", "name" to name.trim())
            name = ""
        }
    }
    val received = st.friends.filter { it.status == "received" }
    if (received.isNotEmpty()) Caption("Querem ser seus amigos")
    received.forEach { f ->
        Item(f.name, "Enviou um pedido", DIM, { Face(f.id, f.name, 44.dp) }, {}) {
            IconButton(Ic.Close, "Recusar pedido de ${f.name}") { Prosa.request("friend_remove", "user" to f.id) }
            IconButton(Ic.Check, "Aceitar ${f.name}", Tone.Accent) { Prosa.request("friend_accept", "user" to f.id) }
        }
    }
    val friends = st.friends.filter { it.status == "friend" }
    if (friends.isNotEmpty()) Caption("Amigos")
    friends.forEach { f ->
        val dm = st.dms.find { it.user.id == f.id }
        val busy = dm != null && st.peers(dm.id).isNotEmpty()
        val (note, color) = when {
            dm != null && dm.id in Prosa.unread -> "Mensagem nova" to AMBER
            busy -> "Em chamada" to GREEN
            else -> (if (f.on) "Por aqui" else "Fora agora") to DIM
        }
        Item(f.name, note, color, { Face(f.id, f.name, 44.dp, f.on) }, { Prosa.openDm(f.id, false) }) {
            IconButton(Ic.Call, "Ligar para ${f.name}", Tone.Go) { mic { Prosa.openDm(f.id, true) } }
            Menu(Ic.More, "Mais sobre ${f.name}") { close ->
                if (dm != null) DeleteDm(dm, close)
                Entry("Desfazer amizade", Ic.Unfriend, true) { close(); confirm = "Desfazer a amizade com ${f.name}?" to { Prosa.request("friend_remove", "user" to f.id) } }
            }
        }
    }
    val sent = st.friends.filter { it.status == "sent" }
    if (sent.isNotEmpty()) Caption("Esperando resposta")
    sent.forEach { f ->
        Item(f.name, "Pedido enviado", DIM, { Face(f.id, f.name, 44.dp) }, {}) { IconButton(Ic.Close, "Cancelar pedido a ${f.name}") { Prosa.request("friend_remove", "user" to f.id) } }
    }
    if (st.friends.isEmpty()) Empty(Ic.Wave, "Ninguém por aqui ainda", "Mande seu link ou adicione alguém desta rede pelo nome.")
}

@Composable
private fun ServerPage(st: State, s: Server, ctx: Context) {
    val mic = LocalMic.current
    val owner = s.owner == st.me.id
    Row(verticalAlignment = Alignment.CenterVertically) {
        Title(s.name, modifier = Modifier.weight(1f))
        Menu(Ic.More, "Opções do servidor") { close ->
            Entry("Copiar convite", Ic.Copy) { close(); copy(ctx, s.invite, "Convite copiado. Quem está nesta rede usa no botão +.") }
            if (owner) {
                Entry("Criar canal de texto", Ic.Text) { close(); prompt = Triple("Criar canal de texto", "Nome do canal") { Prosa.request("channel_create", "server" to s.id, "name" to it, "kind" to "text") } }
                Entry("Criar canal de voz", Ic.Voice) { close(); prompt = Triple("Criar canal de voz", "Nome do canal") { Prosa.request("channel_create", "server" to s.id, "name" to it, "kind" to "voice") } }
                Entry("Apagar servidor", Ic.Trash, true) { close(); confirm = "Apagar ${s.name} com todos os canais e mensagens?" to { Prosa.request("server_delete", "server" to s.id) } }
            } else Entry("Sair do servidor", Ic.Leave, true) { close(); confirm = "Sair de ${s.name}?" to { Prosa.request("server_leave", "server" to s.id) } }
        }
    }
    listOf(false to "Texto", true to "Voz e vídeo").forEach { (voice, title) ->
        Caption(title)
        s.channels.filter { it.voice == voice }.forEach { c ->
            val peers = st.peers(c.id)
            val news = c.id in Prosa.unread
            Item(
                c.name, if (news) "Mensagem nova" else peers.joinToString { it.name }, if (news) AMBER else GREEN, { Glyph(if (voice) Ic.Voice else Ic.Text, 24.dp, AMBER) },
                { if (!voice) Prosa.openChannel(c.id) else if (Prosa.call?.channel == c.id) Prosa.callOpen = true else mic { Prosa.joinCall(c.id) } },
            ) {
                if (owner) Menu(Ic.More, "Opções de ${c.name}") { close ->
                    Entry("Apagar canal", Ic.Trash, true) { close(); confirm = "Apagar o canal ${c.name}?" to { Prosa.request("channel_delete", "channel" to c.id) } }
                }
            }
        }
    }
    listOf(true to "Por aqui", false to "Fora").forEach { (on, title) ->
        val list = s.members.filter { it.on == on }
        if (list.isNotEmpty()) Caption("$title  ${list.size}")
        list.forEach { m ->
            val friend = st.friends.find { it.id == m.id }
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Face(m.id, m.name, 34.dp, m.on, BASE)
                Text(m.name, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (m.id == s.owner) Glyph(Ic.Crown, 18.dp, AMBER)
                if (m.id != st.me.id && (friend == null || owner)) Menu(Ic.More, "Mais sobre ${m.name}") { close ->
                    if (friend == null) Entry("Adicionar como amigo", Ic.Befriend) { close(); Prosa.request("friend_add", "name" to m.name) }
                    if (owner) Entry("Expulsar", Ic.Unfriend, true) { close(); confirm = "Expulsar ${m.name}? O convite do servidor será trocado." to { Prosa.request("member_kick", "server" to s.id, "user" to m.id) } }
                }
            }
        }
    }
}

@Composable
private fun Empty(icon: Ic, title: String, text: String, modifier: Modifier = Modifier) = Column(modifier.fillMaxWidth().padding(24.dp, 48.dp), Arrangement.spacedBy(8.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
    Glyph(icon, 44.dp, AMBER)
    Title(title, 20)
    Text(text, color = DIM, textAlign = TextAlign.Center)
}

// ---- conversa ----

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ColumnScope.ChatPage(st: State, ch: Long) {
    val (ctx, mic) = LocalContext.current to LocalMic.current
    var draft by rememberSaveable(ch) { mutableStateOf("") }
    val dm = st.dm(ch)
    val owner = st.server(ch)?.owner == st.me.id
    BackHandler { Prosa.openChannel(null) }
    Row(Modifier.fillMaxWidth().padding(4.dp, 4.dp, 12.dp, 4.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        IconButton(Ic.Back, "Voltar") { Prosa.openChannel(null) }
        if (dm != null) Face(dm.user.id, dm.user.name, 36.dp, dm.user.on, BASE) else Glyph(Ic.Text, color = AMBER)
        Text(st.name(ch), Modifier.weight(1f), fontSize = 19.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (dm != null && Prosa.call?.channel != ch) {
            val calling = st.peers(ch).isNotEmpty()
            if (calling) Button("Entrar", Tone.Go, icon = Ic.Call) { mic { Prosa.joinCall(ch) } } else IconButton(Ic.Call, "Ligar", Tone.Go) { mic { Prosa.joinCall(ch) } }
            Menu(Ic.More, "Opções da conversa") { close ->
                Entry("Código de segurança", Ic.Shield) { close(); checking = dm.user }
                DeleteDm(dm, close)
            }
        }
    }
    st.changed(ch).forEach { p ->
        Row(Modifier.fillMaxWidth().padding(12.dp, 4.dp).clip(RoundedCornerShape(14.dp)).background(CARD).padding(14.dp, 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Text("A chave de segurança de ${p.name} mudou. Até você conferir, nada do que você mandar será aberto por essa pessoa.", Modifier.weight(1f), fontSize = 14.sp)
            Button("Conferir", Tone.Accent) { checking = p }
        }
    }
    val list = Prosa.messages[ch]
    if (list != null && list.isEmpty()) Empty(Ic.Chat, "Nada por aqui ainda", "Mande a primeira mensagem e comece a prosa. Ela sai cifrada de ponta a ponta.", Modifier.weight(1f)) else {
        val scroll = rememberLazyListState()
        val all = list.orEmpty()
        // Mensagem nova: desce até ela, a não ser que a pessoa esteja lendo as antigas.
        LaunchedEffect(all.lastOrNull()?.id) { if (scroll.firstVisibleItemIndex <= 1 || all.lastOrNull()?.user == st.me.id) scroll.scrollToItem(0) }
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), scroll, reverseLayout = true) {
            items(all.size, { all[all.lastIndex - it].id }) { n ->
                val i = all.lastIndex - n
                val m = all[i]
                val old = all.getOrNull(i - 1)
                val newDay = old == null || day(old.ts, ctx) != day(m.ts, ctx)
                val same = !newDay && old!!.user == m.user && m.ts - old.ts < 300_000
                var menu by remember { mutableStateOf(false) }
                Column {
                    if (newDay) Text(if (DateUtils.isToday(m.ts)) "Hoje" else day(m.ts, ctx), Modifier.fillMaxWidth().padding(top = 16.dp, bottom = 4.dp), DIM, fontSize = 13.sp, textAlign = TextAlign.Center)
                    Row(Modifier.fillMaxWidth().combinedClickable(onLongClickLabel = "Opções da mensagem", onLongClick = { menu = true }) {}.padding(16.dp, if (same) 2.dp else 8.dp, 16.dp, 2.dp), Arrangement.spacedBy(12.dp)) {
                        if (same) Spacer(Modifier.width(38.dp)) else Face(m.user, m.name, 38.dp)
                        Column {
                            if (!same) Row(Modifier, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                                Text(m.name, color = tint(m.user).first, fontWeight = FontWeight.Bold, fontSize = 15.sp)
                                Text(DateFormat.getTimeFormat(ctx).format(Date(m.ts)), color = DIM, fontSize = 12.sp)
                            }
                            Text(m.text, color = if (m.seal == "closed") DIM else TEXT)
                            if (m.seal == "plain") Text("Sem cifra de ponta a ponta", color = DIM, fontSize = 12.sp)
                        }
                        DropdownMenu(menu, { menu = false }) {
                            Entry("Copiar", Ic.Copy) { menu = false; copy(ctx, m.text, "Mensagem copiada.") }
                            if (m.user == st.me.id || owner) Entry("Apagar", Ic.Trash, true) { menu = false; confirm = "Apagar esta mensagem para todos?" to { Prosa.request("msg_delete", "msg" to m.id) } }
                        }
                    }
                }
            }
            if (list != null && ch !in Prosa.complete) item { Box(Modifier.fillMaxWidth(), Alignment.Center) { Button("Ver mensagens mais antigas", Tone.Quiet) { Prosa.history(ch, all.first().id) } } }
        }
    }
    Row(Modifier.fillMaxWidth().padding(12.dp, 8.dp), Arrangement.spacedBy(8.dp), Alignment.Bottom) {
        Field("", draft, Modifier.weight(1f), "Escreva para ${st.name(ch)}", single = false) { draft = it }
        val ok = draft.isNotBlank() && Prosa.online
        IconButton(Ic.Send, "Enviar mensagem", if (ok) Tone.Accent else Tone.Plain, 54.dp) {
            if (ok) {
                val text = draft.trim()
                draft = ""
                Prosa.request("send", "channel" to ch, "text" to text, fail = { if (draft.isEmpty()) draft = text })
            }
        }
    }
}

@Composable
private fun DeleteDm(dm: Dm, close: () -> Unit) = Entry("Excluir conversa", Ic.Trash, true) {
    close()
    confirm = "Excluir a conversa com ${dm.user.name}? As mensagens somem para você; a outra pessoa continua com as dela." to { Prosa.request("dm_delete", "channel" to dm.id) }
}

private fun day(ts: Long, ctx: Context) = DateFormat.getDateFormat(ctx).format(Date(ts))

// ---- alguém ligando ----

@Composable
private fun Ringing(st: State) {
    val (ch, from) = Prosa.ringing ?: return
    val mic = LocalMic.current
    val name = st.dm(ch)?.user?.name ?: "Alguém"
    AlertDialog(
        {}, { Button("Atender", Tone.Go, icon = Ic.Call) { mic { Prosa.joinCall(ch) } } }, dismissButton = { Button("Recusar", Tone.Danger, icon = Ic.Hangup) { Prosa.decline() } },
        title = { Text("$name está ligando") }, icon = { Face(from, name, 72.dp) },
    )
}
