package com.buneco.bunconnect

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.LifecycleOwner
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
private fun Section(title: String, content: @Composable ColumnScope.() -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel(title)
        Group(content = content)
    }
}

/** A row with an icon, title and line under it, and something at the end. */
@Composable
private fun InfoRow(title: String, sub: String?, icon: ImageVector? = null, first: Boolean = false, modifier: Modifier = Modifier, mono: Boolean = false, end: @Composable () -> Unit = {}) {
    GroupRow(first, modifier) {
        icon?.let { Icon(it, null, Modifier.size(20.dp), tint = cs.mutedFg) }
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            sub?.let { Text(it, fontSize = 12.sp, lineHeight = 17.sp, color = cs.mutedFg, fontFamily = if (mono) FontFamily.Monospace else null) }
        }
        end()
    }
}

/** A tappable row that opens something (an Android settings screen). */
@Composable
private fun LinkRow(icon: ImageVector, title: String, sub: String, first: Boolean = false, onClick: () -> Unit) =
    InfoRow(title, sub, icon, first, Modifier.clickable(role = Role.Button, onClick = onClick)) {
        Icon(Lucide.ChevronRight, null, Modifier.size(18.dp), tint = cs.mutedFg)
    }

/** App settings, full screen. */
@Composable
fun Settings() {
    val m = Model
    val ctx = LocalContext.current
    val info = m.info
    val close = { m.settingsOpen = false }
    var name by remember { mutableStateOf(info?.name ?: "") }
    var batteryFree by remember { mutableStateOf<Boolean?>(null) }
    var checking by remember { mutableStateOf(false) }
    var autoUp by remember { mutableStateOf(m.prefs.getBoolean("autoUpdate", true)) }
    val ver = remember { ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName ?: "" }
    fun android(vararg kv: Pair<String, Any?>) = m.act { com.buneco.bunconnect.android(*kv) }

    // Whether Android may limit the background link; again when back from Android's battery screen.
    DisposableEffect(ctx) {
        val owner = ctx as LifecycleOwner
        val o = LifecycleEventObserver { _, e ->
            if (e == Lifecycle.Event.ON_RESUME) m.scope.launch {
                runCatching { batteryFree = (com.buneco.bunconnect.android("op" to "status") as JSONObject).optBoolean("battery_free") }
            }
        }
        owner.lifecycle.addObserver(o)
        onDispose { owner.lifecycle.removeObserver(o) }
    }

    fun checkNow() {
        checking = true
        m.scope.launch {
            try {
                val u = com.buneco.bunconnect.android("op" to "update", "step" to "check") as? JSONObject
                if (u == null) m.toast("Bun Connect $ver is the latest version")
                else {
                    m.update = u.getString("version")
                    m.toast("Bun Connect ${u.getString("version")} is ready", long = true, action = "Install") { android("op" to "update", "step" to "install") }
                }
            } catch (e: Exception) {
                m.toast("Couldn't check for updates: ${e.message}")
            }
            checking = false
        }
    }

    FullScreen(close) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            IconBtn(Lucide.ChevronLeft, "Back", close)
            Text("Settings", fontSize = 18.sp, fontWeight = FontWeight.SemiBold)
        }
        Centered(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
            Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(20.dp)) {
                Section("Appearance") {
                    Seg(
                        listOf("system" to "System", "light" to "Light", "dark" to "Dark"), m.theme, m::saveTheme,
                        Modifier.fillMaxWidth().padding(8.dp), height = 40.dp,
                        icons = mapOf("system" to Lucide.Monitor, "light" to Lucide.Sun, "dark" to Lucide.Moon),
                    )
                }

                Section("This device") {
                    fun save() = m.act {
                        api("set_name", "name" to name)
                        m.reloadInfo()
                        m.toast("Name saved. Paired devices see it the next time they connect.")
                    }
                    val can = name.isNotBlank() && name.trim() != info?.name
                    Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("Name", fontSize = 14.sp, fontWeight = FontWeight.Medium)
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Field(
                                name, { name = it.take(40) }, Modifier.weight(1f),
                                keyboard = KeyboardOptions(imeAction = ImeAction.Done), actions = KeyboardActions(onDone = { if (can) save() }),
                            )
                            Btn("Save", { save() }, enabled = can, height = 48.dp)
                        }
                        Muted("Shown on your other devices when they pair or connect.")
                    }
                }

                Section("Received files") {
                    InfoRow("Saved to", "${info?.downloadDir ?: ""}\nEach device gets its own folder inside.", Lucide.FolderOpen, first = true)
                    GroupRow { Muted("Android keeps received files in your Download folder, where every app can find them: one folder per device.") }
                }

                Section("Phone") {
                    val bg = m.bg
                    if (bg != null) SwitchRow(
                        "Stay connected in background",
                        if (bg) "Your PC reaches this phone even with the app closed, and after a restart. Uses a little battery."
                        else "Off: connects only while the app is open. Saves battery.",
                        bg,
                        { on -> m.act { com.buneco.bunconnect.android("op" to "background", "on" to on); m.bg = on } },
                        first = true, icon = Lucide.Wifi,
                    )
                    val free = batteryFree
                    if (bg == true && free != null) LinkRow(
                        Lucide.BatteryCharging,
                        if (free) "Battery: no limits" else "Battery: limited by Android",
                        if (free) "The background link stays on." else "Android may stop the background link. Tap to allow it.",
                    ) { android("op" to "battery") }
                    LinkRow(Lucide.Printer, "Print from any app", "Turn on Bun Connect under Print services", first = bg == null) { android("op" to "print_settings") }
                    LinkRow(Lucide.Bell, "Notification access", "Lets your PC show this phone's notifications") { android("op" to "notif_settings") }
                    LinkRow(Lucide.ShieldCheck, "App permissions", "Camera, microphone, photos") { android("op" to "app_settings") }
                }

                Section("About") {
                    InfoRow("Bun Connect", "Version $ver", first = true) {
                        Btn("Check for updates", { checkNow() }, kind = Kind.Outline, icon = Lucide.RefreshCw, enabled = !checking, height = 32.dp, fontSize = 13.sp)
                    }
                    SwitchRow(
                        "Update automatically",
                        if (autoUp) "Checks GitHub for new versions and asks before installing." else "Off: never checks. Use Check for updates.",
                        autoUp,
                        { on ->
                            autoUp = on
                            m.prefs.edit().putBoolean("autoUpdate", on).apply()
                        },
                    )
                    InfoRow("Website and guide", "How to install, pair and use each feature") {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Btn("Guide", { m.act { api("open_site", "section" to "install") } }, kind = Kind.Outline, height = 32.dp, fontSize = 13.sp)
                            Btn("Website", { m.act { api("open_site") } }, kind = Kind.Outline, height = 32.dp, fontSize = 13.sp)
                        }
                    }
                    InfoRow("Device ID", info?.id?.take(16)?.chunked(4)?.joinToString(" ") ?: "", mono = true)
                    GroupRow { Muted("Works on your Wi-Fi only. No account, no cloud, nothing leaves your network. The only internet use is the update check.") }
                }
            }
        }
    }
}
