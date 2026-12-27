package app.prosa

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.staticCompositionLocalOf

/** Pede o microfone, se ainda faltar, e então segue para a chamada. */
val LocalMic = staticCompositionLocalOf<((() -> Unit) -> Unit)> { error("sem atividade") }

class MainActivity : ComponentActivity() {
    private var next: (() -> Unit)? = null
    private val ask = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { r ->
        if (r[Manifest.permission.RECORD_AUDIO] == false) Prosa.toast = "Sem o microfone você só vai ouvir. Dá para liberar nos ajustes do Android."
        next?.invoke()
        next = null
    }

    private fun withMic(then: () -> Unit) {
        val want = listOfNotNull(Manifest.permission.RECORD_AUDIO, if (Build.VERSION.SDK_INT >= 33) Manifest.permission.POST_NOTIFICATIONS else null)
        val missing = want.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        if (Manifest.permission.RECORD_AUDIO !in missing) return then()
        next = then
        ask.launch(missing.toTypedArray())
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
        Prosa.init(this)
        if (savedInstanceState == null) open(intent)
        setContent { androidx.compose.runtime.CompositionLocalProvider(LocalMic provides ::withMic) { Theme { Screen() } } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        open(intent)
    }

    private fun open(i: Intent) {
        val link = i.data?.toString() ?: return
        Prosa.link = link
        if (Prosa.state != null) Prosa.toast = "Para usar esse link, saia desta rede primeiro."
    }

    override fun onStart() {
        super.onStart()
        Prosa.visible(true)
    }

    override fun onStop() {
        super.onStop()
        Prosa.visible(false)
    }
}
