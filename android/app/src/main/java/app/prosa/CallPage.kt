package app.prosa

import android.content.pm.ActivityInfo
import android.graphics.SurfaceTexture
import android.view.Surface
import android.view.TextureView
import android.view.WindowInsets
import android.view.WindowInsetsController
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.delay

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun CallPage(st: State) {
    val call = Prosa.call ?: return
    val peers = st.peers(call.channel)
    var chosen by remember { mutableStateOf<Key?>(null) }
    var full by remember { mutableStateOf(false) }
    val videos = peers.filter { it.conn != Prosa.conn }.flatMap { p -> listOfNotNull(if (p.screen) Key(p.conn, SCREEN) else null, if (p.cam) Key(p.conn, CAMERA) else null) }
    val shown = videos.filter { it !in Prosa.hidden }
    // Sem escolha, a tela que alguém está mostrando ganha o destaque.
    val focus = chosen?.takeIf { it in shown } ?: shown.minByOrNull { if (it.kind == SCREEN) 0 else 1 }
    val whole = full && focus != null
    val talking = talking(peers)

    BackHandler { if (whole) full = false else Prosa.callOpen = false }
    FullScreen(whole)
    Column(Modifier.fillMaxSize().background(if (whole) Color.Black else BASE).then(if (whole) Modifier else Modifier.safeDrawingPadding())) {
        if (!whole) Row(Modifier.fillMaxWidth().padding(4.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            IconButton(Ic.Back, "Voltar às conversas") { Prosa.callOpen = false }
            Column(Modifier.weight(1f)) {
                Text(st.name(call.channel), fontSize = 19.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(if (!call.ready) "Conectando…" else if (peers.size < 2) "Só você por enquanto" else "${peers.size} pessoas", color = if (call.ready) DIM else AMBER, fontSize = 13.sp)
            }
            // No canal de um servidor não há conversa escrita junto.
            if (st.dm(call.channel) != null) IconButton(Ic.Chat, "Abrir a conversa") { Prosa.openChannel(call.channel); Prosa.callOpen = false }
        }
        if (focus != null) {
            // Fica no mesmo lugar da árvore em tela cheia, para o vídeo não recomeçar.
            Box(Modifier.weight(1f).fillMaxWidth().padding(if (whole) 0.dp else 8.dp)) {
                key(focus) { Video(focus, Modifier.fillMaxSize().clickable(onClickLabel = if (whole) "Sair da tela cheia" else "Tela cheia") { full = !full }) }
                if (!whole) {
                    Tag(label(peers, focus), Modifier.align(Alignment.BottomStart))
                    Row(Modifier.align(Alignment.TopEnd)) {
                        IconButton(Ic.Hidden, "Parar de assistir", Tone.Plain) { Prosa.hidden.add(focus) }
                        Box(Modifier.width(8.dp))
                        IconButton(Ic.Expand, "Tela cheia", Tone.Plain) { full = true }
                    }
                }
            }
        }
        if (!whole) {
            if (focus != null) Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(8.dp, 4.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                videos.filter { it != focus }.forEach { k ->
                    key(k) {
                        Box(Modifier.height(90.dp).aspectRatio(16f / 9).clip(RoundedCornerShape(12.dp)).background(CARD).clickable { Prosa.hidden.remove(k); chosen = k }, Alignment.Center) {
                            if (k in Prosa.hidden) Glyph(Ic.Hidden, 28.dp, DIM) else Video(k, Modifier.fillMaxSize())
                            Tag(label(peers, k), Modifier.align(Alignment.BottomStart))
                        }
                    }
                }
                peers.filter { p -> videos.none { it == Key(p.conn, CAMERA) } }.forEach { Someone(it, 56, it.conn in talking) }
            } else Box(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp), Alignment.Center) {
                Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(24.dp)) {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterHorizontally), verticalArrangement = Arrangement.spacedBy(20.dp)) {
                        peers.forEach { Someone(it, 104, it.conn in talking) }
                    }
                    videos.forEach { k -> Button("Ver ${label(peers, k).replaceFirstChar(Char::lowercase)}", icon = if (k.kind == SCREEN) Ic.Screen else Ic.Camera) { Prosa.hidden.remove(k); chosen = k } }
                }
            }
            Row(Modifier.fillMaxWidth().padding(16.dp), Arrangement.spacedBy(14.dp, Alignment.CenterHorizontally)) {
                val muted = Prosa.muted || Prosa.deaf
                IconButton(if (muted) Ic.MicOff else Ic.Mic, if (muted) "Ligar o microfone" else "Silenciar o microfone", if (muted) Tone.Off else Tone.Plain, 60.dp) { Prosa.toggleMute() }
                IconButton(Ic.Phones, if (Prosa.deaf) "Voltar a ouvir" else "Parar de ouvir", if (Prosa.deaf) Tone.Off else Tone.Plain, 60.dp, slash = Prosa.deaf) { Prosa.toggleDeaf() }
                val loud = Prosa.sound.speaker
                IconButton(if (loud) Ic.Speaker else Ic.Ear, if (loud) "Tirar do alto-falante" else "Usar o alto-falante", Tone.Plain, 60.dp) { Prosa.sound.route(!loud) }
                IconButton(Ic.Hangup, "Sair da chamada", Tone.Danger, 60.dp) { Prosa.leaveCall() }
            }
        }
    }
}

private fun label(peers: List<Peer>, k: Key): String {
    val name = peers.find { it.conn == k.conn }?.name.orEmpty()
    return if (k.kind == SCREEN) "Tela de $name" else "Câmera de $name"
}

@Composable
private fun Tag(s: String, modifier: Modifier) = Text(s, modifier.padding(6.dp).clip(RoundedCornerShape(12.dp)).background(Color(0x99000000)).padding(10.dp, 4.dp), fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)

@Composable
private fun Someone(p: Peer, size: Int, talking: Boolean) = Column(Modifier.width((size + 16).dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
    Face(p.user, p.name, size.dp, talking = talking)
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
        if (p.deaf) PhonesOff(14.dp) else if (p.muted) Glyph(Ic.MicOff, 14.dp, RED)
        Text(if (p.conn == Prosa.conn) "Você" else p.name, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** Conexões que estão falando agora. */
@Composable
private fun talking(peers: List<Peer>): Set<Int> {
    val on = remember { mutableStateMapOf<Int, Boolean>() }
    LaunchedEffect(peers) {
        on.keys.retainAll(peers.map { it.conn }.toSet())
        while (true) {
            for (p in peers) {
                val loud = !p.muted && !p.deaf && Native.level(if (p.conn == Prosa.conn) 0 else p.conn) > 0.03f
                if (loud) on[p.conn] = true else on.remove(p.conn)
            }
            delay(100)
        }
    }
    return on.keys.toSet()
}

@Composable
private fun FullScreen(on: Boolean) {
    val a = LocalActivity.current ?: return
    DisposableEffect(on) {
        if (on) {
            a.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_FULL_USER
            if (android.os.Build.VERSION.SDK_INT >= 30) a.window.insetsController?.let {
                it.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                it.hide(WindowInsets.Type.systemBars())
            }
        }
        onDispose {
            if (on) {
                a.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                if (android.os.Build.VERSION.SDK_INT >= 30) a.window.insetsController?.show(WindowInsets.Type.systemBars())
            }
        }
    }
}

@Composable
private fun Video(k: Key, modifier: Modifier) {
    var shape by remember { mutableStateOf<Float?>(null) }
    Box(modifier.clip(RoundedCornerShape(12.dp)).background(Color.Black), Alignment.Center) {
        AndroidView({ ctx ->
            TextureView(ctx).apply {
                keepScreenOn = true
                surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                    private var surface: Surface? = null
                    override fun onSurfaceTextureAvailable(t: SurfaceTexture, w: Int, h: Int) {
                        surface = Surface(t).also { s -> Prosa.attach(k, s) { vw, vh -> shape = vw.toFloat() / vh } }
                    }
                    override fun onSurfaceTextureDestroyed(t: SurfaceTexture): Boolean {
                        Prosa.detach(k)
                        surface?.release()
                        return true
                    }
                    override fun onSurfaceTextureSizeChanged(t: SurfaceTexture, w: Int, h: Int) {}
                    override fun onSurfaceTextureUpdated(t: SurfaceTexture) {}
                }
            }
        }, Modifier.aspectRatio(shape ?: (16f / 9)))
        if (shape == null) CircularProgressIndicator(color = AMBER)
    }
}
