package com.buneco.bunconnect

import android.content.ClipData
import android.content.ClipboardManager
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.rememberSliderState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.changedToDownIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.abs

/** The remote's tools in the groups the PC's screen shows them in (Home.kt groupsFor): a tool opens
 *  with the rest of its group above it. */
private val GROUPS = listOf(
    "Control the PC" to listOf(
        Triple("pad", "Touchpad", Lucide.MousePointer2), Triple("keys", "Keyboard", Lucide.Keyboard),
        Triple("voice", "Voice", Lucide.AudioLines), Triple("screen", "Screen", Lucide.MonitorSmartphone),
    ),
    "Present & play" to listOf(
        Triple("present", "Slides", Lucide.Presentation), Triple("media", "Media", Lucide.Music),
        Triple("deck", "Deck", Lucide.LayoutGrid), Triple("sound", "PC sound", Lucide.Volume2),
    ),
    "Phone as a tool" to listOf(Triple("cam", "Cam & mic", Lucide.Camera), Triple("scan", "Scan codes", Lucide.ScanLine)),
)

/** Full-screen phone remote for a PC, opened on `initial` (else the last tool used). */
@Composable
fun Remote(p: Peer, initial: String?) {
    val m = Model
    var tab by rememberSaveable(p.id) { mutableStateOf(initial ?: m.prefs.getString("tab", null) ?: "pad") }
    LaunchedEffect(tab) { m.prefs.edit().putString("tab", tab).apply() }
    var state by remember { mutableStateOf("wait") }
    var tries by remember { mutableIntStateOf(0) }
    LaunchedEffect(p.id, tries) {
        state = "wait"
        state = try {
            api("ext_request", "peer" to p.id, "v" to json("op" to "control"))
            "ok"
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            e.message ?: "Error"
        }
    }
    val send = rememberSender(p.id)
    val close = { m.remote = null }
    val (group, tools) = GROUPS.firstOrNull { (_, t) -> t.any { it.first == tab } } ?: GROUPS[0]
    FullScreen(close) {
        TopBar(group, if (p.online) p.name else "${p.name} · Offline", close)
        Row(
            Modifier.padding(start = 12.dp, end = 12.dp, top = 12.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp))
                .border(1.dp, cs.outline, RoundedCornerShape(16.dp)).background(cs.card).padding(4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            for ((id, label, icon) in tools) {
                val on = tab == id
                Column(
                    Modifier.weight(1f).clip(RoundedCornerShape(12.dp)).background(if (on) cs.primary else Color.Transparent)
                        .selectable(on, role = Role.Tab) {
                            if (id != "screen") tab = id
                            else { // the PC screen is a screen of its own
                                m.remote = null
                                m.screenFor = p.id
                            }
                        }
                        .padding(vertical = 8.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    val c = if (on) cs.onPrimary else cs.onSurface
                    Icon(icon, null, Modifier.size(18.dp), tint = c)
                    Text(label, fontSize = 12.sp, fontWeight = FontWeight.Medium, color = c, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
        Column(Modifier.weight(1f).fillMaxWidth().padding(12.dp)) {
            if (state != "ok") Column(
                Modifier.fillMaxSize(),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
            ) {
                Muted(if (state == "wait") "Connecting…" else state, Modifier.widthIn(max = 320.dp), size = 14.sp, align = TextAlign.Center)
                if (state != "wait") Btn("Try again", { tries++ })
            } else when (tab) {
                "keys" -> Keys(send)
                "voice" -> Voice(send)
                "media" -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { MediaPanel(p.id, Modifier.widthIn(max = 320.dp)) }
                "present" -> Slides(send)
                "deck" -> Deck(send, p.id)
                "sound" -> PcSound(p)
                "scan" -> Scan(send)
                "cam" -> CamMic(p)
                else -> Touchpad(send)
            }
        }
    }
}

/** The PC's sound on this phone (also a tile on the PC's screen). */
@Composable
private fun PcSound(p: Peer) {
    val on = Model.listening == p.id
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically)) {
        Icon(Lucide.Volume2, null, Modifier.size(48.dp), tint = if (on) cs.blue else cs.mutedFg)
        Muted(if (on) "The PC's sound is playing on this phone." else "Hear what the PC plays on this phone.", Modifier.widthIn(max = 320.dp), size = 14.sp, align = TextAlign.Center)
        Btn(if (on) "Stop" else "Play it here", { Model.toggleListen(p) }, kind = if (on) Kind.Outline else Kind.Primary, height = 48.dp)
    }
}

// ---------------------------------------------------------------- touchpad

private const val DEG = 57.29578f

/**
 * One finger moves, tap = click, two-finger tap = right click, two-finger drag = scroll.
 * "Air mouse" moves the pointer with the phone's gyroscope instead.
 */
@Composable
private fun ColumnScope.Touchpad(send: Sender) {
    val m = Model
    val ctx = LocalContext.current
    var speed by remember { mutableFloatStateOf(m.prefs.getFloat("speed", 1.6f)) }
    var air by remember { mutableStateOf(false) }
    var hold by remember { mutableStateOf(false) }
    val speedNow by rememberUpdatedState(speed)
    val holdNow by rememberUpdatedState(hold)
    val acc = remember { FloatArray(3) } // moves and scrolling not sent yet (under a pixel or a notch)
    fun push(dx: Float, dy: Float, scroll: Float = 0f) {
        acc[0] += dx
        acc[1] += dy
        acc[2] += scroll
        val x = acc[0].toInt()
        val y = acc[1].toInt()
        if (x != 0 || y != 0) send.send("op" to "mv", "x" to x, "y" to y)
        acc[0] -= x
        acc[1] -= y
        val s = (acc[2] / 24).toInt() // ~24 px of finger per wheel notch
        if (s != 0) send.send("op" to "scroll", "x" to 0, "y" to s)
        acc[2] -= s * 24
    }

    // Air mouse: turn the phone left/right and tilt it up/down, top edge pointing at the screen.
    DisposableEffect(air) {
        val sm = ctx.getSystemService(SensorManager::class.java)
        val gyro = sm.getDefaultSensor(Sensor.TYPE_GYROSCOPE)
        if (!air) return@DisposableEffect onDispose {}
        if (gyro == null) {
            m.toast("This phone doesn't report motion here, so air mouse can't work.")
            air = false
            return@DisposableEffect onDispose {}
        }
        var last = 0L
        val l = object : SensorEventListener {
            override fun onSensorChanged(e: SensorEvent) {
                val dt = if (last == 0L) 0.016f else ((e.timestamp - last) / 1e9f).coerceIn(0f, 0.1f)
                last = e.timestamp
                val k = speedNow * 14
                push(-(e.values[2] * DEG) * dt * k, -(e.values[0] * DEG) * dt * k)
            }

            override fun onAccuracyChanged(s: Sensor?, a: Int) {}
        }
        sm.registerListener(l, gyro, SensorManager.SENSOR_DELAY_GAME)
        onDispose { sm.unregisterListener(l) }
    }

    // Release a held button when leaving.
    DisposableEffect(Unit) { onDispose { if (holdNow) send.send("op" to "btn", "b" to "left", "d" to "up") } }

    Box(
        Modifier.weight(1f).fillMaxWidth().clip(RoundedCornerShape(16.dp)).border(1.dp, cs.outline, RoundedCornerShape(16.dp))
            .background(cs.muted.copy(alpha = 0.4f))
            .pointerInput(Unit) {
                awaitEachGesture {
                    val first = awaitFirstDown(requireUnconsumed = false)
                    val start = first.uptimeMillis
                    val pts = HashMap<PointerId, Offset>()
                    pts[first.id] = first.position
                    var maxPts = 1
                    var moved = 0f
                    while (pts.isNotEmpty()) {
                        val ev = awaitPointerEvent()
                        for (c in ev.changes) {
                            c.consume()
                            if (c.changedToDownIgnoreConsumed()) {
                                pts[c.id] = c.position
                                maxPts = maxOf(maxPts, pts.size)
                                continue
                            }
                            val prev = pts[c.id] ?: continue
                            if (!c.pressed) {
                                pts.remove(c.id)
                                if (pts.isEmpty() && moved < 12 && c.uptimeMillis - start < 300)
                                    send.send("op" to "btn", "b" to if (maxPts >= 2) "right" else "left", "d" to "click")
                                continue
                            }
                            val d = (c.position - prev) / density // as on a web page: px of 1/160 inch
                            pts[c.id] = c.position
                            moved += abs(d.x) + abs(d.y)
                            if (pts.size == 1) {
                                val k = speedNow * (if (d.getDistance() > 8) 1.6f else 1f) // a little acceleration
                                push(d.x * k, d.y * k)
                            } else if (pts.size == 2) push(0f, 0f, -d.y / 2) // both fingers report; natural scrolling
                        }
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Muted(if (air) "Point and turn the phone to move" else "Move · tap to click · 2 fingers: right click, scroll", Modifier.padding(16.dp), size = 14.sp, align = TextAlign.Center)
    }
    Gap(12.dp)
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Btn("Left", { send.send("op" to "btn", "b" to "left", "d" to "click") }, Modifier.weight(1f), kind = Kind.Outline, height = 56.dp)
        Btn(if (hold) "Release" else "Hold", {
            send.send("op" to "btn", "b" to "left", "d" to if (hold) "up" else "down")
            hold = !hold
        }, Modifier.weight(1f), kind = if (hold) Kind.Primary else Kind.Outline, height = 56.dp)
        Btn("Right", { send.send("op" to "btn", "b" to "right", "d" to "click") }, Modifier.weight(1f), kind = Kind.Outline, height = 56.dp)
    }
    Gap(12.dp)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        LabeledSwitch("Air mouse", air, { air = it })
        Text("Speed", fontSize = 14.sp)
        val slider = rememberSliderState(speed, steps = 34, trackRange = 0.5f..4f)
        Slider(slider, {
            slider.value = it
            speed = it
            m.prefs.edit().putFloat("speed", it).apply()
        }, Modifier.weight(1f))
    }
}

// ---------------------------------------------------------------- keys

private val MODS = listOf("ctrl", "alt", "shift", "win")
private val KEYS = listOf(
    "Esc" to "esc", "Tab" to "tab", "⌫" to "backspace", "Del" to "delete",
    "Home" to "home", "↑" to "up", "End" to "end", "PgUp" to "pageup",
    "←" to "left", "↓" to "down", "→" to "right", "PgDn" to "pagedown",
)
private val SHORTCUTS = listOf(
    "Copy" to "ctrl+c", "Paste" to "ctrl+v", "Cut" to "ctrl+x", "Undo" to "ctrl+z",
    "Select all" to "ctrl+a", "Alt+Tab" to "alt+tab", "Start" to "win", "Close" to "alt+f4",
)


/** Type what changed in a text box on the PC (phone keyboards don't send real key presses).
 *  Returns a single new character instead when `combo` is on, to press with held keys. */
fun Sender.typed(prev: String, v: String, combo: Boolean = false): String? {
    val (gone, add) = textDiff(prev, v)
    repeat(gone) { send("op" to "key", "k" to "backspace") }
    if (combo && add.length == 1) return add
    if (add.isNotEmpty()) send("op" to "text", "s" to add)
    return null
}

/** Rows of equal buttons. */
@Composable
private fun <T> Grid(items: List<T>, cols: Int, gap: Int = 8, cell: @Composable (T, Modifier) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(gap.dp)) {
        for (row in items.chunked(cols)) Row(horizontalArrangement = Arrangement.spacedBy(gap.dp)) {
            for (it in row) cell(it, Modifier.weight(1f))
            repeat(cols - row.size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

@Composable
private fun Keys(send: Sender) {
    var mods by remember { mutableStateOf(listOf<String>()) }
    var fn by remember { mutableStateOf(false) }
    var value by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    fun press(k: String) {
        send.send("op" to "combo", "keys" to (mods + k).joinToString("+"))
        mods = emptyList()
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Field(
            value, { v ->
                send.typed(value, v, mods.isNotEmpty())?.let { press(it) }
                value = v
            },
            Modifier.fillMaxWidth().focusRequester(focus),
            placeholder = "Type here to type on the PC",
            keyboard = RawKeys.copy(imeAction = ImeAction.Send),
            actions = KeyboardActions(onSend = {
                press("enter")
                value = ""
            }),
        )
        Grid(MODS, 4) { k, mod -> Btn(k.replaceFirstChar { it.uppercase() }, { mods = if (k in mods) mods - k else mods + k }, mod, kind = if (k in mods) Kind.Primary else Kind.Outline) }
        Grid(KEYS, 4) { (label, k), mod -> Btn(label, { press(k) }, mod, kind = Kind.Secondary) }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Btn("Space", { press("space") }, Modifier.weight(3f), kind = Kind.Secondary)
            Btn("Enter", { press("enter") }, Modifier.weight(1f), kind = Kind.Secondary)
        }
        Btn(if (fn) "Hide F1–F12" else "Show F1–F12", { fn = !fn }, Modifier.fillMaxWidth(), kind = Kind.Ghost, height = 32.dp)
        if (fn) Grid((1..12).toList(), 6) { i, mod -> Btn("F$i", { press("f$i") }, mod, kind = Kind.Outline, height = 32.dp, fontSize = 13.sp) }
        Grid(SHORTCUTS, 4) { (label, keys), mod -> Btn(label, { send.send("op" to "combo", "keys" to keys) }, mod, kind = Kind.Outline, height = 32.dp, fontSize = 13.sp) }
    }
}

// ---------------------------------------------------------------- slides

/** Presentation clicker (PowerPoint, Google Slides, PDF viewers). */
@Composable
private fun Slides(send: Sender) {
    val key = { k: String -> send.send("op" to "combo", "keys" to k) }
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Btn("Next ›", { key("right") }, Modifier.weight(2f).fillMaxWidth(), fontSize = 18.sp)
        Btn("‹ Previous", { key("left") }, Modifier.weight(1f).fillMaxWidth(), kind = Kind.Secondary, fontSize = 18.sp)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Btn("Start", { key("f5") }, Modifier.weight(1f), kind = Kind.Outline)
            Btn("Black", { key("b") }, Modifier.weight(1f), kind = Kind.Outline)
            Btn("End", { key("esc") }, Modifier.weight(1f), kind = Kind.Outline)
        }
    }
}

// ---------------------------------------------------------------- deck

data class DeckItem(val label: String, val kind: String, val value: String)
data class DeckPage(val name: String, val items: List<DeckItem>)

private fun k(label: String, value: String) = DeckItem(label, "keys", value)
private val DEFAULT_DECK = listOf(
    k("Task Manager", "ctrl+shift+esc"), k("Desktop", "win+d"), k("Screenshot", "win+shift+s"), k("Explorer", "win+e"),
    k("Settings", "win+i"), k("Search", "win+s"), k("Mute", "mute"), k("Close window", "alt+f4"),
)

/** Ready-made pages; each can be edited like your own. */
private val READY = listOf(
    DeckPage("Media", listOf(k("Play / pause", "play"), k("Previous", "prev"), k("Next", "next"), k("Volume down", "voldown"), k("Volume up", "volup"), k("Mute", "mute"))),
    DeckPage(
        "Meetings",
        listOf(
            k("Teams: mic", "ctrl+shift+m"), k("Teams: camera", "ctrl+shift+o"), k("Teams: raise hand", "ctrl+shift+k"),
            k("Zoom: mic", "alt+a"), k("Zoom: camera", "alt+v"), k("Zoom: share", "alt+s"),
            k("Meet: mic", "ctrl+d"), k("Meet: camera", "ctrl+e"), k("Meet: hand", "ctrl+alt+h"),
        ),
    ),
    DeckPage(
        "Browser",
        listOf(
            k("New tab", "ctrl+t"), k("Close tab", "ctrl+w"), k("Reopen tab", "ctrl+shift+t"), k("Next tab", "ctrl+tab"),
            k("Back", "alt+left"), k("Reload", "f5"), k("Full screen", "f11"), k("Zoom in", "ctrl+="), k("Zoom out", "ctrl+-"),
        ),
    ),
    DeckPage(
        "Windows",
        listOf(
            k("Lock", "win+l"), k("Task view", "win+tab"), k("Snap left", "win+left"), k("Snap right", "win+right"),
            k("Clipboard", "win+v"), k("Emoji", "win+."), k("Project", "win+p"), k("New desktop", "win+ctrl+d"), k("Next desktop", "win+ctrl+right"),
        ),
    ),
)
/** Icons of the ready-made pages; your own get the grid. */
private val PAGE_ICON = mapOf("Media" to Lucide.Music, "Meetings" to Lucide.Users, "Browser" to Lucide.Globe, "Windows" to Lucide.Monitor)
private val KIND_HINT = mapOf(
    "keys" to "Keys, joined with + (ctrl+shift+esc, win+d, alt+f4)",
    "open" to "A web address or a file/app path on the PC",
    "text" to "Text to type",
)

private fun pageJson(p: DeckPage) = JSONObject().put("name", p.name).put(
    "items",
    JSONArray(p.items.map { JSONObject().put("label", it.label).put("kind", it.kind).put("value", it.value) }),
)

/** A shared page, as text: {"name", "items"} with only known kinds. */
fun parsePage(text: String): DeckPage? = try {
    val o = JSONObject(text.trim())
    val items = o.optJSONArray("items").objects().filter {
        it.opt("label") is String && it.optString("kind") in KIND_HINT && it.opt("value") is String
    }.map { DeckItem(it.getString("label"), it.getString("kind"), it.getString("value")) }
    val name = o.opt("name")
    if (name is String && items.isNotEmpty()) DeckPage(name.take(40), items.take(60)) else null
} catch (_: Exception) {
    null
}

private fun loadPages(): List<DeckPage> {
    val saved = try {
        JSONArray(Model.prefs.getString("deck.pages", "")).objects().map { parsePage(it.toString()) ?: DeckPage(it.getString("name"), emptyList()) }
    } catch (_: Exception) {
        emptyList()
    }
    return saved.ifEmpty { listOf(DeckPage("My buttons", DEFAULT_DECK)) + READY }
}

private class Form(val i: Int, val label: String, val kind: String, val value: String)

/** Pages of your own buttons: key combos, open a link/file/app on the PC, or type a snippet. */
@Composable
private fun Deck(send: Sender, peer: String) {
    val m = Model
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var pages by remember { mutableStateOf(loadPages()) }
    var page by remember { mutableIntStateOf(m.prefs.getInt("deck.page", 0).coerceIn(0, pages.size - 1)) }
    var editing by remember { mutableStateOf(false) }
    var form by remember { mutableStateOf<Form?>(null) }
    var pageForm by remember { mutableStateOf<Pair<String, String>?>(null) }
    val items = pages.getOrNull(page)?.items ?: emptyList()
    fun savePages(next: List<DeckPage>, at: Int = page) {
        pages = next
        page = at
        m.prefs.edit().putString("deck.pages", JSONArray(next.map(::pageJson)).toString()).putInt("deck.page", at).apply()
    }
    fun save(next: List<DeckItem>) = savePages(pages.mapIndexed { i, p -> if (i == page) p.copy(items = next) else p })
    fun run(d: DeckItem) = when (d.kind) {
        "keys" -> send.send("op" to "combo", "keys" to d.value)
        "text" -> send.send("op" to "text", "s" to d.value)
        else -> {
            scope.launch {
                try {
                    api("ext_request", "peer" to peer, "v" to json("op" to "open", "target" to d.value))
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    m.toast(e.message ?: "Error")
                }
            }
            Unit
        }
    }
    fun share() {
        ctx.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Deck page", pageJson(pages[page]).toString()))
        m.toast("Page copied. Paste it into Import page on another phone.")
    }
    fun addPage(name: String, text: String) {
        val shared = if (text.isNotBlank()) parsePage(text) else null
        if (text.isNotBlank() && shared == null) return m.toast("That isn't a Deck page. Copy one with Share page.")
        savePages(pages + (shared ?: DeckPage(name.trim(), emptyList())), pages.size)
        pageForm = null
        if (shared == null) editing = true
    }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionLabel("Deck pages") { Btn("New page", { pageForm = "" to "" }, kind = Kind.Ghost, icon = Lucide.Plus, height = 32.dp, fontSize = 13.sp) }
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            pages.forEachIndexed { i, p ->
                val on = i == page
                Column(
                    Modifier.width(124.dp).height(96.dp).clip(RoundedCornerShape(16.dp))
                        .border(if (on) 2.dp else 1.dp, if (on) cs.primary else cs.outline, RoundedCornerShape(16.dp))
                        .background(cs.card).selectable(on, role = Role.Tab) { savePages(pages, i) }.padding(12.dp),
                    verticalArrangement = Arrangement.SpaceBetween,
                ) {
                    Box(Modifier.size(32.dp).clip(RoundedCornerShape(10.dp)).background(cs.muted), contentAlignment = Alignment.Center) {
                        Icon(PAGE_ICON[p.name] ?: Lucide.LayoutGrid, null, Modifier.size(18.dp))
                    }
                    Column {
                        Text(p.name, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Muted(if (p.items.size == 1) "1 button" else "${p.items.size} buttons", maxLines = 1)
                    }
                }
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(pages.getOrNull(page)?.name ?: "", Modifier.weight(1f), fontSize = 17.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Btn(if (editing) "Done" else "Edit buttons", { editing = !editing }, kind = if (editing) Kind.Primary else Kind.Outline, height = 36.dp, fontSize = 13.sp, shape = RoundedCornerShape(50))
        }
        Grid(items.indices.toList() + listOf(-1), 3) { i, mod ->
            if (i < 0) Btn("Add", { form = Form(-1, "", "keys", "") }, mod.dashed(cs.outline, 10.dp), kind = Kind.Ghost, icon = Lucide.Plus, height = 80.dp)
            else {
                val d = items[i]
                Btn(d.label, { if (editing) form = Form(i, d.label, d.kind, d.value) else run(d) }, mod, kind = if (editing) Kind.Outline else Kind.Secondary, icon = if (editing) Lucide.Pencil else null, height = 80.dp)
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally)) {
            if (!editing) Btn("Share page", ::share, kind = Kind.Ghost, height = 32.dp)
            if (editing && pages.size > 1) Btn("Delete page", {
                savePages(pages.filterIndexed { i, _ -> i != page }, maxOf(0, page - 1))
                editing = false
            }, kind = Kind.Ghost, height = 32.dp, color = cs.error)
        }
    }

    pageForm?.let { (name, text) ->
        Modal({ pageForm = null }, "New page") {
            Field(name, { pageForm = it to text }, Modifier.fillMaxWidth(), placeholder = "Name")
            Muted("Or import one: paste a page copied with Share page.")
            Field(text, { pageForm = name to it }, Modifier.fillMaxWidth(), placeholder = "Paste a shared page", singleLine = false, minLines = 3, maxLines = 3)
            Btn(if (text.isNotBlank()) "Import" else "Add page", { addPage(name, text) }, Modifier.fillMaxWidth(), enabled = name.isNotBlank() || text.isNotBlank())
        }
    }

    form?.let { f ->
        val set = { label: String, kind: String, value: String -> form = Form(f.i, label, kind, value) }
        Modal({ form = null }, if (f.i < 0) "New button" else "Edit button") {
            Field(f.label, { set(it, f.kind, f.value) }, Modifier.fillMaxWidth(), placeholder = "Label")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((kind, label) in listOf("keys" to "Keys", "open" to "Open", "text" to "Type"))
                    Btn(label, { set(f.label, kind, f.value) }, Modifier.weight(1f), kind = if (f.kind == kind) Kind.Primary else Kind.Outline)
            }
            Field(f.value, { set(f.label, f.kind, it) }, Modifier.fillMaxWidth(), placeholder = KIND_HINT[f.kind] ?: "", keyboard = RawKeys)
            Muted(KIND_HINT[f.kind] ?: "")
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (f.i >= 0) Btn("Delete", {
                    save(items.filterIndexed { j, _ -> j != f.i })
                    form = null
                }, kind = Kind.Ghost, icon = Lucide.Trash2, color = cs.error)
                Spacer(Modifier.weight(1f))
                Btn("Save", {
                    val d = DeckItem(f.label, f.kind, f.value)
                    save(if (f.i < 0) items + d else items.mapIndexed { j, x -> if (j == f.i) d else x })
                    form = null
                }, enabled = f.label.isNotBlank() && f.value.isNotBlank())
            }
        }
    }
}

// ---------------------------------------------------------------- media

/** What's playing on another device, with controls. Polls while shown. */
@Composable
fun MediaPanel(peer: String, modifier: Modifier = Modifier) {
    // undefined (Loading…) until the first answer; then the media, or null for nothing playing
    var media by remember { mutableStateOf<JSONObject?>(null) }
    var loaded by remember { mutableStateOf(false) }
    var err by remember { mutableStateOf("") }
    val scope = rememberCoroutineScope()
    suspend fun refresh() {
        try {
            media = api("ext_request", "peer" to peer, "v" to json("op" to "media_get")) as? JSONObject
            loaded = true
            err = ""
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            err = e.message ?: "Error"
        }
    }
    LaunchedEffect(peer) {
        while (true) {
            refresh()
            delay(2000)
        }
    }
    fun act(action: String) = scope.launch {
        try {
            api("ext_request", "peer" to peer, "v" to json("op" to "media", "action" to action))
            delay(400)
            refresh()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Model.toast(e.message ?: "Error")
        }
    }
    Column(modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Box(Modifier.size(64.dp).clip(RoundedCornerShape(16.dp)).background(cs.muted), contentAlignment = Alignment.Center) {
            Icon(Lucide.Music, null, Modifier.size(32.dp), tint = cs.mutedFg)
        }
        Column(Modifier.fillMaxWidth().heightIn(min = 48.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            val now = media
            if (now != null) {
                Text(now.optString("title").ifEmpty { "Unknown title" }, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Muted(listOf(now.optString("artist"), now.optString("app")).filter { it.isNotEmpty() }.joinToString(" · "), size = 14.sp, maxLines = 1)
            } else Muted(err.ifEmpty { if (loaded) "Nothing playing" else "Loading…" }, size = 14.sp, align = TextAlign.Center)
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            IconBtn(Lucide.SkipBack, "Previous", { act("prev") }, Modifier.border(1.dp, cs.outline, RoundedCornerShape(10.dp)), size = 40.dp)
            IconBtn(
                if (media?.optBoolean("playing") == true) Lucide.Pause else Lucide.Play, "Play or pause", { act("toggle") },
                size = 56.dp, tint = cs.onPrimary, background = cs.primary, shape = CircleShape,
            )
            IconBtn(Lucide.SkipForward, "Next", { act("next") }, Modifier.border(1.dp, cs.outline, RoundedCornerShape(10.dp)), size = 40.dp)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            IconBtn(Lucide.Volume1, "Volume down", { act("vol_down") }, size = 40.dp)
            IconBtn(Lucide.VolumeX, "Mute", { act("mute") }, size = 40.dp)
            IconBtn(Lucide.Volume2, "Volume up", { act("vol_up") }, size = 40.dp)
        }
    }
}

