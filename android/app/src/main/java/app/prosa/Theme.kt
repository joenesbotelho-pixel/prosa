package app.prosa

import android.content.res.AssetManager
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.util.Locale

// As cores de `theme.rs`: do fundo para a frente, cada camada é mais clara.
val BASE = Color(0xFF091214)
val SURFACE = Color(0xFF111F22)
val CARD = Color(0xFF192C30)
val LIFT = Color(0xFF243D42)
val TEXT = Color(0xFFEEF4F0)
val DIM = Color(0xFF8FA9A5)
val INK = Color(0xFF141816)
val AMBER = Color(0xFFFFC062)
val EMBER = Color(0xFFF09234)
val RED = Color(0xFFF26D62)
val GREEN = Color(0xFF63D69E)

private val TINTS = listOf(
    0xFF5BB8C9 to 0xFF2F7489, 0xFFE58F70 to 0xFFB3543F, 0xFF9CC46B to 0xFF5C8A3B, 0xFFE0B254 to 0xFFA87424,
    0xFFA895DB to 0xFF6B569F, 0xFFE088A8 to 0xFFA54A70, 0xFF6FC3A4 to 0xFF357F66, 0xFF86A5DE to 0xFF4967A3,
).map { (a, b) -> Color(a) to Color(b) }

fun tint(id: Long) = TINTS[Math.floorMod(id, TINTS.size)]

/** Ícones Phosphor, os mesmos de `icons.rs`. */
enum class Ic(code: Int) {
    Mic(0xe326), MicOff(0xe328), Phones(0xe2a6), Camera(0xe4da), Screen(0xe58a), Call(0xe3b8), Hangup(0xe3bc),
    Plus(0xe3d4), People(0xe68e), Chat(0xe16c), Send(0xe398), Text(0xe2a2), Voice(0xe802), Link(0xe2e6), Check(0xe182),
    Close(0xe4f6), More(0xe1fe), Unfriend(0xe4ce), Befriend(0xe4d0), Copy(0xe1ca), Leave(0xe42a), Expand(0xe1d0),
    Hidden(0xe224), Trash(0xe4a6), Crown(0xe614), Wave(0xe580), Back(0xe058), Speaker(0xe44a), Ear(0xe70c), Shield(0xe40c);

    val glyph = String(Character.toChars(code))
}

private lateinit var icons: FontFamily
private lateinit var figtree: FontFamily

@Composable
fun Theme(content: @Composable () -> Unit) {
    val assets: AssetManager = LocalContext.current.assets
    if (!::icons.isInitialized) {
        figtree = FontFamily(Font("Figtree-Medium.ttf", assets, FontWeight.Normal), Font("Figtree-SemiBold.ttf", assets, FontWeight.SemiBold), Font("Figtree-Bold.ttf", assets, FontWeight.Bold))
        icons = FontFamily(Font("Phosphor-Fill.ttf", assets, FontWeight.Normal), Font("Phosphor-Bold.ttf", assets, FontWeight.Bold))
    }
    val colors = darkColorScheme(
        primary = AMBER, onPrimary = INK, background = BASE, onBackground = TEXT, surface = SURFACE, onSurface = TEXT, onSurfaceVariant = DIM,
        surfaceContainer = CARD, surfaceContainerHigh = SURFACE, surfaceContainerHighest = CARD, outline = LIFT, error = RED, inverseSurface = LIFT, inverseOnSurface = TEXT,
    )
    val t = TextStyle(fontFamily = figtree, fontSize = 16.sp, color = TEXT)
    val type = Typography(bodyLarge = t, bodyMedium = t.copy(fontSize = 15.sp), bodySmall = t.copy(fontSize = 13.sp), labelLarge = t.copy(fontWeight = FontWeight.SemiBold, fontSize = 15.sp), headlineSmall = t.copy(fontWeight = FontWeight.Bold, fontSize = 22.sp))
    MaterialTheme(colors, typography = type, content = content)
}

@Composable
fun Title(s: String, size: Int = 26, modifier: Modifier = Modifier) = Text(s, modifier, fontSize = size.sp, fontWeight = FontWeight.Bold)

@Composable
fun Caption(s: String) = Text(s, Modifier.padding(top = 14.dp, bottom = 2.dp), color = DIM, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)

@Composable
fun Glyph(i: Ic, size: Dp = 22.dp, color: Color = TEXT) {
    // Cheios, estes viram caixas e perdem o desenho.
    val line = i in setOf(Ic.Link, Ic.Voice, Ic.Text, Ic.Check, Ic.Close, Ic.Plus, Ic.Expand, Ic.More, Ic.Leave, Ic.Back)
    val sp = with(LocalDensity.current) { size.toSp() }
    Text(i.glyph, Modifier.clearAndSetSemantics {}, color = color, fontSize = sp, lineHeight = sp, fontFamily = icons, fontWeight = if (line) FontWeight.Bold else FontWeight.Normal)
}

enum class Tone(val top: Color, val bottom: Color, val ink: Color) {
    Quiet(Color.Transparent, Color.Transparent, DIM),
    Plain(LIFT, LIFT, TEXT),
    Accent(AMBER, EMBER, INK),
    Go(Color(0xFF7BE3B0), Color(0xFF46BC83), INK),
    Danger(Color(0xFFF98579), Color(0xFFDB5148), Color.White),
    Off(Color(0xFF4A2A2C), Color(0xFF4A2A2C), Color(0xFFFF9187)),
}

@Composable
fun Button(label: String, tone: Tone = Tone.Plain, modifier: Modifier = Modifier, icon: Ic? = null, onClick: () -> Unit) {
    Row(
        modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(14.dp)).background(Brush.verticalGradient(listOf(tone.top, tone.bottom))).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 18.dp, vertical = 12.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        icon?.let { Glyph(it, 20.dp, tone.ink) }
        Text(label, color = tone.ink, fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
    }
}

@Composable
fun IconButton(i: Ic, label: String, tone: Tone = Tone.Quiet, size: Dp = 48.dp, slash: Boolean = false, onClick: () -> Unit) {
    Box(
        Modifier.size(size).clip(RoundedCornerShape(size * 0.36f)).background(Brush.verticalGradient(listOf(tone.top, tone.bottom))).clickable(role = Role.Button, onClick = onClick).semantics { contentDescription = label },
        Alignment.Center,
    ) { if (slash) PhonesOff(size * 0.46f, tone.ink) else Glyph(i, size * 0.46f, tone.ink) }
}

/** Fone riscado, que o Phosphor não tem. */
@Composable
fun PhonesOff(size: Dp, color: Color = RED) = Box(Modifier.size(size), Alignment.Center) {
    Glyph(Ic.Phones, size, color)
    Box(Modifier.size(size).drawBehind { drawLine(color, Offset(this.size.width * 0.05f, this.size.height * 0.05f), Offset(this.size.width * 0.95f, this.size.height * 0.95f), this.size.width * 0.1f, StrokeCap.Round) })
}

@Composable
fun Face(id: Long, name: String, size: Dp, on: Boolean? = null, back: Color = SURFACE, talking: Boolean = false) {
    val (a, b) = tint(id)
    Box(Modifier.size(size).clearAndSetSemantics {}) {
        val shape = RoundedCornerShape(size * 0.36f)
        Box(
            Modifier.size(size).then(if (talking) Modifier.border(3.dp, GREEN, shape) else Modifier).clip(shape).background(Brush.verticalGradient(listOf(a, b))),
            Alignment.Center,
        ) { Text(name.take(1).uppercase(Locale.ROOT), color = Color.White, fontWeight = FontWeight.Bold, fontSize = with(LocalDensity.current) { (size * 0.44f).toSp() }) }
        if (on != null) Box(Modifier.align(Alignment.BottomEnd).offset(3.dp, 3.dp).size(15.dp).background(back, CircleShape).padding(3.dp).then(if (on) Modifier.background(GREEN, CircleShape) else Modifier.border(2.dp, DIM, CircleShape)))
    }
}

/** Marca do Prosa: ondas de voz sobre âmbar. */
@Composable
fun Mark(size: Dp) = Box(Modifier.size(size).clip(RoundedCornerShape(size * 0.32f)).background(Brush.verticalGradient(listOf(AMBER, EMBER))).drawBehind {
    listOf(0.32f, 0.66f, 1f, 0.58f, 0.32f).forEachIndexed { i, h ->
        val (w, x) = this.size.width to this.size.width * (0.22f + 0.14f * i)
        val half = w * 0.27f * h - w * 0.039f
        drawLine(INK, Offset(x, w / 2 - half), Offset(x, w / 2 + half), w * 0.078f, StrokeCap.Round)
    }
})

@Composable
fun Field(label: String, value: String, modifier: Modifier = Modifier, hint: String = "", single: Boolean = true, onChange: (String) -> Unit) = TextField(
    value, onChange, modifier.fillMaxWidth(), label = if (label.isEmpty()) null else ({ Text(label) }), placeholder = { Text(hint, color = DIM) }, singleLine = single, maxLines = if (single) 1 else 5,
    shape = RoundedCornerShape(14.dp),
    colors = TextFieldDefaults.colors(focusedContainerColor = CARD, unfocusedContainerColor = CARD, unfocusedIndicatorColor = Color.Transparent, focusedIndicatorColor = Color.Transparent),
)
