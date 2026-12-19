package com.buneco.bunconnect

import android.app.Activity
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import kotlinx.coroutines.launch

/** The whole app: home, the full-screen views over it (newest on top) and the dialogs. */
@Composable
fun App() {
    val m = Model
    val dark = when (m.theme) {
        "dark" -> true
        "light" -> false
        else -> isSystemInDarkTheme()
    }
    // The app draws under Android's status and navigation bars: their icons must contrast with it.
    val view = LocalView.current
    SideEffect {
        (view.context as? Activity)?.window?.let { w ->
            WindowCompat.getInsetsController(w, view).run {
                isAppearanceLightStatusBars = !dark
                isAppearanceLightNavigationBars = !dark
            }
        }
    }
    BuncTheme(dark) {
        val snack = remember { SnackbarHostState() }
        LaunchedEffect(Unit) {
            m.toasts.collect { t ->
                snack.currentSnackbarData?.dismiss() // the newest one shows
                launch {
                    val r = snack.showSnackbar(t.text, t.action, duration = if (t.long) SnackbarDuration.Long else SnackbarDuration.Short)
                    if (r == SnackbarResult.ActionPerformed) t.onAction?.invoke()
                }
            }
        }
        Box(Modifier.fillMaxSize().background(cs.background)) {
            Home()
            m.peer(m.openDev)?.let { DeviceScreen(it) }
            m.peer(m.filesFor)?.let { PhoneFiles(it) }
            m.peer(m.chat)?.let { Conversation(it) }
            m.peer(m.pcFilesFor)?.let { PcFiles(it) }
            m.peer(m.docFor)?.let { DocScan(it) }
            m.peer(m.screenFor)?.let { PcScreen(it) }
            m.remote?.let { (id, tab) -> m.peer(id)?.let { Remote(it, tab) } }
            if (m.settingsOpen) Settings()
            SnackbarHost(snack, Modifier.align(Alignment.TopCenter).windowInsetsPadding(WindowInsets.safeDrawing).padding(8.dp))
            Dialogs()
        }
    }
}

private val invert = ColorFilter.colorMatrix(
    ColorMatrix(floatArrayOf(-1f, 0f, 0f, 0f, 255f, 0f, -1f, 0f, 0f, 255f, 0f, 0f, -1f, 0f, 255f, 0f, 0f, 0f, 1f, 0f)),
)

@Composable
fun Logo(height: Dp, modifier: Modifier = Modifier) =
    Image(painterResource(R.drawable.logo), null, modifier.height(height), colorFilter = if (cs.dark) invert else null)

fun Modifier.dashed(color: Color, radius: Dp = 16.dp) = drawBehind {
    drawRoundRect(color, cornerRadius = CornerRadius(radius.toPx()), style = Stroke(1.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 4.dp.toPx()))))
}

/** Phone and tablet: one column, centered on wide screens. */
@Composable
fun Centered(modifier: Modifier = Modifier, content: @Composable () -> Unit) =
    Box(modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) { Box(Modifier.widthIn(max = 672.dp).fillMaxWidth()) { content() } }

@Composable
private fun Home() {
    val m = Model
    Column(Modifier.fillMaxSize()) {
        Column(Modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))) {
            Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Logo(32.dp)
                Column(Modifier.weight(1f)) {
                    Text("Bun Connect", fontSize = 17.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
                    Muted(m.info?.name ?: "Starting…", maxLines = 1)
                }
                IconBtn(Lucide.Globe, "Share with a browser", { m.webOpen = true })
                IconBtn(Lucide.Settings, "Settings", { m.settingsOpen = true })
            }
            HorizontalDivider(color = cs.outline)
        }
        Centered(Modifier.weight(1f).verticalScroll(rememberScrollState()).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal))) {
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(20.dp)) {
                m.update?.let { UpdateCard(it) }
                if (m.peers.isEmpty()) {
                    Column(
                        Modifier.fillMaxWidth().dashed(cs.outline).padding(horizontal = 16.dp, vertical = 48.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Logo(56.dp, Modifier.alpha(0.6f))
                        Muted("No devices yet. Pair your phone or another PC on the same Wi-Fi.", Modifier.widthIn(max = 320.dp), size = 14.sp, align = TextAlign.Center)
                        Btn("Pair a device", { m.pairOpen = true }, icon = Lucide.Plus)
                    }
                } else Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionLabel("Devices") { Btn("Pair", { m.pairOpen = true }, kind = Kind.Ghost, icon = Lucide.Plus, height = 36.dp) }
                    for (p in m.peers) DeviceCard(p)
                }
            }
        }
    }
}

/** A found update: the phone opens Android's installer. */
@Composable
private fun UpdateCard(version: String) {
    val m = Model
    Group {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Bun Connect $version is ready", fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
            Muted("Tap Install, then Update on Android's screen.")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Btn("Install", { m.act { android("op" to "update", "step" to "install") } })
                Btn("Later", { m.update = null }, kind = Kind.Ghost)
            }
        }
    }
}

private val KIND = mapOf("windows" to "Windows PC", "macos" to "Mac", "linux" to "Linux PC", "android" to "Android phone", "ios" to "iPhone")

@Composable
fun DeviceIcon(p: Peer, size: Dp = 40.dp, iconSize: Dp = 20.dp, radius: Dp = 12.dp) {
    Box(Modifier.size(size).clip(RoundedCornerShape(radius)).background(cs.muted), contentAlignment = Alignment.Center) {
        Icon(if (p.phone) Lucide.Smartphone else Lucide.Monitor, null, Modifier.size(iconSize), tint = if (p.online) cs.onSurface else cs.mutedFg)
    }
}

@Composable
fun Status(p: Peer, kind: Boolean = false) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.size(8.dp).clip(CircleShape).background(if (p.online) Green500 else cs.mutedFg.copy(alpha = 0.4f)))
        val s = if (p.online) "Connected" else if (p.unpaired) "Not paired there anymore. Pair again." else "Offline, reconnecting…"
        Muted(s + if (kind && p.online) " · ${KIND[p.platform] ?: p.platform}" else "")
    }
}

/** Home: one small card per device. Tapping it opens the device; the chips are shortcuts. */
@Composable
private fun DeviceCard(p: Peer) {
    val m = Model
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).border(1.dp, cs.outline, RoundedCornerShape(16.dp)).background(cs.card).padding(6.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable(onClickLabel = "Open ${p.name}") { m.openDev = p.id }.padding(10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            DeviceIcon(p, 44.dp)
            Column(Modifier.weight(1f)) {
                Text(p.name, fontWeight = FontWeight.SemiBold, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, color = if (p.online) cs.onSurface else cs.mutedFg)
                Status(p)
            }
            Icon(Lucide.ChevronRight, null, Modifier.size(20.dp), tint = cs.mutedFg)
        }
        // Files and Chat open the saved history even while the device is offline.
        Row(Modifier.padding(start = 6.dp, end = 6.dp, bottom = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Chip("Files", Lucide.ArrowUpFromLine) { m.filesFor = p.id }
            Chip("Chat", Lucide.MessageSquare, m.unread[p.id]) { m.openChat(p.id) }
            if (!p.phone && p.online) Chip("Remote", Lucide.MousePointer2) { m.remote = p.id to null }
        }
        if (m.listening == p.id) Row(
            Modifier.padding(start = 6.dp, end = 6.dp, bottom = 6.dp).fillMaxWidth().clip(RoundedCornerShape(12.dp))
                .background(Blue500.copy(alpha = 0.15f)).padding(start = 12.dp, end = 6.dp, top = 6.dp, bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(Lucide.Volume2, null, Modifier.size(16.dp), tint = cs.blue)
            Text("Playing PC sound here", Modifier.weight(1f), fontSize = 13.sp, color = cs.blue)
            Btn("Stop", { m.toggleListen(p) }, kind = Kind.Ghost, height = 32.dp, color = cs.blue)
        }
    }
}

@Composable
private fun androidx.compose.foundation.layout.RowScope.Chip(label: String, icon: ImageVector, badge: Int? = null, onClick: () -> Unit) {
    Row(
        Modifier.weight(1f).height(44.dp).clip(RoundedCornerShape(12.dp)).background(cs.muted).clickable(role = Role.Button, onClick = onClick),
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, null, Modifier.size(16.dp))
        Text(label, fontSize = 13.sp, fontWeight = FontWeight.Medium)
        Badge(badge)
    }
}

// ---------------------------------------------------------------- a device's own screen

class Tile(
    val label: String, val sub: String, val icon: ImageVector, val badge: Int? = null,
    /** Running right now (PC sound playing, …). */
    val active: Boolean = false,
    /** Still useful while the device is offline (its saved files and messages). */
    val offline: Boolean = false,
    val onClick: () -> Unit,
)

/** What this phone can do with `p`, as tiles on its screen. */
private fun tilesFor(p: Peer): List<Tile> {
    val m = Model
    val n = m.unread[p.id] ?: 0
    val chat = Tile("Chat", if (n > 0) "$n new" else "Messages", Lucide.MessageSquare, n, offline = true) { m.openChat(p.id) }
    val w = m.transfers.count { it.incoming && it.state == "offered" && it.peer == p.id }
    val files = Tile("Files", if (w > 0) "$w waiting" else "Send and history", Lucide.Files, w, offline = true) { m.filesFor = p.id }
    if (p.phone) return listOf(files, chat) // phone and phone
    fun rem(tab: String): () -> Unit = { m.remote = p.id to tab }
    val on = m.listening == p.id
    return listOf(
        files,
        chat,
        Tile("Remote", "Mouse, keys, slides", Lucide.MousePointer2, onClick = rem("pad")),
        Tile("PC sound", if (on) "Playing here" else "Play it here", Lucide.Volume2, active = on) { m.toggleListen(p) },
        Tile("Scan", "Type codes on PC", Lucide.ScanLine, onClick = rem("scan")),
        Tile("Cam & mic", "Use them on the PC", Lucide.Camera, onClick = rem("cam")),
        Tile("Media", "Play, skip, volume", Lucide.Music, onClick = rem("media")),
        Tile("Clipboard", "Copy text to PC", Lucide.ClipboardCopy) {
            m.clipFor = p.id
            // Start with what's on the phone's clipboard (readable now: the app is on screen).
            m.scope.launch { runCatching { (android("op" to "clip_get") as? String)?.takeIf { it.isNotEmpty() }?.let { m.clipText = it } } }
        },
        Tile("Print", "On its printers", Lucide.Printer) {
            m.toast("Turn on Bun Connect under Print services. Then print from any app and pick your PC's printer.", long = true)
            m.act { android("op" to "print_settings") }
        },
        Tile("PC files", "Browse and download", Lucide.FolderOpen) { m.pcFilesFor = p.id },
        Tile("Doc scan", "Pages to PDF on PC", Lucide.FileText) { m.docFor = p.id },
        Tile("PC screen", "See and use it", Lucide.MonitorSmartphone) { m.screenFor = p.id },
        Tile("Power", if (p.online) "Lock, sleep, shut down" else "Wake it up", Lucide.Power, offline = true) { m.powerFor = p.id },
    )
}

private val PERMS = listOf(
    "control" to "Control media, volume and flashlight on this phone",
    "notifs" to "Show this phone's notifications on it",
    "photos" to "Browse photos on this phone",
    "clipboard" to "Share clipboard (send yours with the “Send clipboard” quick setting)",
)

@Composable
private fun DeviceScreen(p: Peer) {
    val m = Model
    FullScreen({ m.openDev = null }) {
        Centered(Modifier.verticalScroll(rememberScrollState())) {
            Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                BackLink("Devices") { m.openDev = null }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    DeviceIcon(p, 56.dp, 24.dp, 16.dp)
                    Column(Modifier.weight(1f)) {
                        Text(p.name, fontSize = 20.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Status(p, kind = true)
                    }
                }
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionLabel(if (p.phone) "Use the phone" else "Use the PC")
                    TileGrid(tilesFor(p), p.online)
                }
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionLabel("Settings")
                    Group {
                        SwitchRow("Accept files without asking", null, p.autoAccept, { on -> m.act { api("set_auto_accept", "id" to p.id, "on" to on) } }, first = true)
                        if (!p.phone) for ((what, label) in PERMS) SwitchRow(label, null, what in p.allow, { on -> m.setPerm(p, what, on) })
                        GroupRow(modifier = Modifier.clickable(role = Role.Button) { m.forget(p) }) {
                            Text("Remove device", fontSize = 14.sp, fontWeight = FontWeight.Medium, color = cs.error)
                        }
                    }
                }
            }
        }
    }
}

/** "‹ Devices": back to where this was opened. */
@Composable
fun BackLink(label: String, onClick: () -> Unit) =
    Btn(label, onClick, Modifier.padding(start = 0.dp), kind = Kind.Ghost, icon = Lucide.ChevronLeft, height = 44.dp, fontSize = 15.sp, color = cs.mutedFg)

@Composable
private fun TileGrid(tiles: List<Tile>, online: Boolean) {
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        for (row in tiles.chunked(3)) Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            for (t in row) {
                val enabled = online || t.offline
                Box(
                    Modifier.weight(1f).fillMaxHeight().heightIn(min = 96.dp).clip(RoundedCornerShape(16.dp))
                        .border(1.dp, if (t.active) Blue500 else cs.outline, RoundedCornerShape(16.dp))
                        .background(if (t.active) Blue500.copy(alpha = 0.1f) else cs.card)
                        .clickable(enabled = enabled, role = Role.Button, onClick = t.onClick)
                        .alpha(if (enabled) 1f else 0.45f)
                        .padding(12.dp),
                ) {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Box(
                            Modifier.size(36.dp).clip(RoundedCornerShape(10.dp)).background(if (t.active) Blue500.copy(alpha = 0.2f) else cs.muted),
                            contentAlignment = Alignment.Center,
                        ) { Icon(t.icon, null, Modifier.size(18.dp), tint = if (t.active) cs.blue else cs.onSurface) }
                        Column {
                            Text(t.label, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(t.sub, fontSize = 11.sp, lineHeight = 15.sp, color = if (t.active) cs.blue else cs.mutedFg)
                        }
                    }
                    Badge(t.badge, Modifier.align(Alignment.TopEnd))
                }
            }
            repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

// ---------------------------------------------------------------- dialogs (App.tsx)

private val ASK_TEXT = mapOf(
    "control" to "control media, volume and the flashlight on this phone",
    "photos" to "browse the photos and videos on this phone",
    "notifs" to "answer notifications on this phone",
    "print" to "print on this PC's printers",
    "clipboard" to "share clipboards with this device. Turn on “Share clipboard” for it on both devices",
    "files" to "browse and download files on this PC",
)

@Composable
private fun Dialogs() {
    val m = Model
    if (m.pairOpen) PairDialog()
    if (m.webOpen) WebDialog()
    m.peer(m.powerFor)?.let { PowerDialog(it) }

    // Files offered (not while that device's Files screen shows them).
    val offer = m.transfers.firstOrNull { it.incoming && it.state == "offered" }
    if (offer != null && m.filesFor != offer.peer) {
        var always by remember(offer.job) { mutableStateOf(false) }
        Modal({ m.answer(offer, false) }, "${offer.peerName} wants to send you files", "${offer.label} · ${plural(offer.count, "file")} · ${fmtBytes(offer.total)}") {
            LabeledSwitch("Always accept from ${offer.peerName}", always, { always = it })
            ModalButtons {
                Btn("Accept", { m.answer(offer, true, always) }, Modifier.fillMaxWidth())
                Btn("Decline", { m.answer(offer, false) }, Modifier.fillMaxWidth(), kind = Kind.Outline)
            }
        }
    }

    m.asks.firstOrNull()?.let { (id, what) ->
        val p = m.peer(id)
        val next = { m.asks = m.asks.drop(1) }
        Modal(next, "Allow ${p?.name ?: "this device"}?", "It wants to ${ASK_TEXT[what] ?: what}. You can change this later under the device.") {
            ModalButtons {
                Btn("Allow", {
                    p?.let { m.setPerm(it, what, true) }
                    next()
                }, Modifier.fillMaxWidth())
                Btn("Not now", next, Modifier.fillMaxWidth(), kind = Kind.Outline)
            }
        }
    }

    m.share?.let { s -> ShareDialog(s) }

    m.pairAsks.firstOrNull()?.let { a ->
        fun answer(accept: Boolean) {
            m.act { api("answer_pair", "id" to a.id, "accept" to accept) }
            m.pairAsks = m.pairAsks.drop(1)
        }
        Modal({ answer(false) }, "Pair with ${a.name}?", "Allow only if ${a.name} shows the same code.") {
            Mono(a.code, 36.sp, Modifier.fillMaxWidth())
            ModalButtons {
                Btn("Allow", { answer(true) }, Modifier.fillMaxWidth())
                Btn("Deny", { answer(false) }, Modifier.fillMaxWidth(), kind = Kind.Outline)
            }
        }
    }

    m.peer(m.clipFor)?.let { p ->
        Modal({ m.clipFor = null }, "Copy to ${p.name}", "The text goes on the PC's clipboard, ready to paste.") {
            Field(m.clipText, { m.clipText = it }, Modifier.fillMaxWidth(), singleLine = false, minLines = 4, maxLines = 8)
            Btn("Copy to PC", {
                m.act {
                    api("ext_request", "peer" to p.id, "v" to json("op" to "clip", "text" to m.clipText))
                    m.toast("Copied to ${p.name}")
                    m.clipFor = null
                    m.clipText = ""
                }
            }, Modifier.fillMaxWidth(), icon = Lucide.ClipboardCopy, enabled = m.clipText.isNotBlank() && p.online)
        }
    }

    m.ask?.let { AskDialog(it) }
}

/** "Send to PC" from another app's share sheet. */
@Composable
private fun ShareDialog(s: Share) {
    val m = Model
    val url = Regex("https?://\\S+").find(s.text)?.value
    fun shareTo(p: Peer, how: String) {
        m.share = null
        m.act {
            when (how) {
                "files" -> api("send", "peer" to p.id, "paths" to s.uris)
                "open" -> {
                    api("ext_request", "peer" to p.id, "v" to json("op" to "open", "target" to url))
                    m.toast("Opened on ${p.name}")
                }
                else -> {
                    api("ext_request", "peer" to p.id, "v" to json("op" to "clip", "text" to s.text))
                    m.toast("Copied to ${p.name}")
                }
            }
        }
    }
    Modal({ m.share = null }, "Send to PC", if (s.uris.isNotEmpty()) plural(s.uris.size, "item") else (url ?: s.text).take(200)) {
        val online = m.peers.filter { it.online }
        if (online.isEmpty()) Muted("No device is connected. Open Bun Connect on your PC, on the same Wi-Fi.", size = 14.sp)
        for (p in online) Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).border(1.dp, cs.outline, RoundedCornerShape(10.dp)).padding(12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(p.name, Modifier.weight(1f), fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (s.uris.isNotEmpty()) Btn("Send", { shareTo(p, "files") }, height = 32.dp)
            if (s.uris.isEmpty() && url != null && !p.phone) Btn("Open link", { shareTo(p, "open") }, height = 32.dp)
            if (s.uris.isEmpty() && !p.phone) Btn("Copy", { shareTo(p, "clip") }, kind = Kind.Outline, height = 32.dp)
        }
    }
}

/** Phone: lock, sleep, restart or shut down a PC, and wake it while it's off. */
@Composable
private fun PowerDialog(p: Peer) {
    val m = Model
    val key = "macs.${p.id}"
    var macs by remember(p.id) { mutableStateOf(m.prefs.getString(key, null)?.let { org.json.JSONArray(it).strings() } ?: emptyList()) }
    var busy by remember { mutableStateOf("") }
    // Learn the PC's network addresses while it's on, for waking it later.
    LaunchedEffect(p.id, p.online) {
        if (!p.online) return@LaunchedEffect
        runCatching { api("ext_request", "peer" to p.id, "v" to json("op" to "macs")) as org.json.JSONArray }.getOrNull()?.let {
            m.prefs.edit().putString(key, it.toString()).apply()
            macs = it.strings()
        }
    }
    val actions = listOf(
        Triple("lock", "Lock", Lucide.Lock) to null,
        Triple("sleep", "Sleep", Lucide.Moon) to null,
        Triple("restart", "Restart", Lucide.RotateCcw) to "Restart ${p.name} now? Anything not saved there will be lost.",
        Triple("shutdown", "Shut down", Lucide.Power) to "Shut down ${p.name} now? Anything not saved there will be lost.",
    )
    fun run(what: String, label: String, confirm: String?) = m.act {
        if (confirm != null && !m.ask(confirm, label, label, "Cancel", danger = true)) return@act
        busy = what
        try {
            api("ext_request", "peer" to p.id, "v" to json("op" to "power", "what" to what))
            m.toast("${p.name}: ${label.lowercase()} done")
            m.powerFor = null
        } finally {
            busy = ""
        }
    }
    Modal(
        { m.powerFor = null }, "Power: ${p.name}",
        if (p.online) "Restart and Shut down ask first." else "The PC is off or asleep. Wake works when it's on a cable, or its Wi-Fi supports waking.",
    ) {
        if (p.online) {
            for (pair in actions.chunked(2)) Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                for ((a, confirm) in pair) {
                    val (what, label, icon) = a
                    Column(
                        Modifier.weight(1f).height(80.dp).clip(RoundedCornerShape(16.dp)).border(1.dp, cs.outline, RoundedCornerShape(16.dp))
                            .clickable(enabled = busy.isEmpty(), role = Role.Button) { run(what, label, confirm) }.alpha(if (busy.isEmpty()) 1f else 0.5f),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterVertically),
                    ) {
                        Icon(icon, null, Modifier.size(24.dp))
                        Text(label, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                    }
                }
            }
        } else {
            Btn("Wake ${p.name}", {
                busy = "wake"
                m.act {
                    try {
                        api("wake", "macs" to macs)
                        m.toast("Wake signal sent. ${p.name} connects when it's up, usually within a minute.", long = true)
                    } finally {
                        busy = ""
                    }
                }
            }, Modifier.fillMaxWidth(), icon = Lucide.Sunrise, height = 56.dp, enabled = busy.isEmpty() && macs.isNotEmpty(), shape = RoundedCornerShape(16.dp))
            if (macs.isEmpty()) Muted("Open Power once while the PC is on, so this phone learns how to wake it.")
        }
    }
}

