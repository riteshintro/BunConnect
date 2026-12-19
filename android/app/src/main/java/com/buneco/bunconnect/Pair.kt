package com.buneco.bunconnect

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

/** "a **b** c": b in bold, for the React texts with <b>. */
@Composable
private fun Rich(text: String, modifier: Modifier = Modifier, align: TextAlign? = null) {
    val parts = text.split("**")
    Text(
        buildAnnotatedString {
            parts.forEachIndexed { i, s -> if (i % 2 == 1) withStyle(SpanStyle(fontWeight = FontWeight.SemiBold, color = cs.onSurface)) { append(s) } else append(s) }
        },
        modifier, color = cs.mutedFg, fontSize = 14.sp, lineHeight = 20.sp, textAlign = align,
    )
}

@Composable
private fun Looking(text: String) {
    Row(Modifier.fillMaxWidth().padding(vertical = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
        Spinner(16.dp)
        Rich(text, align = TextAlign.Center)
    }
}

@Composable
private fun DeviceRow(phone: Boolean, name: String, action: @Composable () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).border(1.dp, cs.outline, RoundedCornerShape(10.dp)).padding(12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Icon(if (phone) Lucide.Smartphone else Lucide.Monitor, null, Modifier.size(20.dp), tint = cs.mutedFg)
        Text(name, Modifier.weight(1f), fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        action()
    }
}

private fun msg(e: Exception) = e.message ?: e.javaClass.simpleName

/** Shows a typed code as "123 456". Only the display changes: putting the space in the text itself left the
 *  cursor before the 4th digit, so the next digits went in ahead of it (246361 became "246 613"). */
private val Group3 = VisualTransformation { t ->
    val s = t.text
    TransformedText(AnnotatedString(if (s.length > 3) "${s.take(3)} ${s.drop(3)}" else s), object : OffsetMapping {
        override fun originalToTransformed(offset: Int) = if (offset > 3) offset + 1 else offset
        override fun transformedToOriginal(offset: Int) = if (offset > 3) offset - 1 else offset
    })
}

/** Pair a device: Nearby, My code (6 digits or QR), Enter code (or scan), No shared Wi-Fi. */
@Composable
fun PairDialog() {
    val m = Model
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val close = { m.pairOpen = false }
    var mode by remember { mutableStateOf("near") }
    var near by remember { mutableStateOf<List<JSONObject>?>(null) }
    var asking by remember { mutableStateOf<Pair<String, String>?>(null) } // name, code
    var code by remember { mutableStateOf<JSONObject?>(null) }
    var input by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var err by remember { mutableStateOf<String?>(null) }
    var showQr by remember { mutableStateOf(false) }
    val known = remember { m.peers.map { it.id }.toSet() }

    // A fresh one-time code, renewed before the 3-minute expiry.
    suspend fun load() {
        try {
            code = api("pair_code") as JSONObject
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            err = msg(e)
        }
    }
    LaunchedEffect(Unit) {
        while (true) {
            load()
            delay(150_000)
        }
    }
    // Stop being visible over Wi-Fi Direct once closed, unless a device connected over it.
    androidx.compose.runtime.DisposableEffect(Unit) { onDispose { m.scope.launch { runCatching { android("op" to "direct_idle") } } } }
    // Look for devices every few seconds while Nearby shows.
    LaunchedEffect(mode) {
        if (mode != "near") return@LaunchedEffect
        while (true) {
            try {
                near = (api("nearby") as JSONArray).objects()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                err = msg(e)
            }
            delay(3000)
        }
    }
    // The other device scanned or typed our code: close.
    LaunchedEffect(m.peers) {
        m.peers.firstOrNull { it.id !in known }?.let {
            m.toast("Paired with ${it.name}")
            close()
        }
    }

    fun pairNear(n: JSONObject) = scope.launch {
        err = null
        try {
            asking = n.getString("name") to (api("confirm_code", "id" to n.getString("id")) as String)
            val p = api("pair_nearby", "device" to n) as JSONObject
            m.toast("Paired with ${p.getString("name")}")
            close()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            err = msg(e)
        } finally {
            asking = null
        }
    }

    /** A scanned QR (bunc://...) or the 6 digits typed from the other device's screen. */
    fun pair(text: String) = scope.launch {
        busy = true
        err = null
        try {
            val t = text.trim()
            val p = (if (t.startsWith("bunc://")) api("pair_with", "code" to t) else api("pair_with_code", "code" to t)) as JSONObject
            m.toast("Paired with ${p.getString("name")}")
            close()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            err = msg(e)
        } finally {
            busy = false
        }
    }

    fun scanQr() = scope.launch {
        err = null
        try {
            scanCode(ctx, qrOnly = true)?.let { pair(it) }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            err = msg(e)
        }
    }

    Modal(close, "Pair a device", "Both devices must be on the same Wi-Fi or hotspot.") {
        Seg(listOf("near" to "Nearby", "show" to "My code", "enter" to "Enter code"), mode, {
            mode = it
            err = null
        }, Modifier.fillMaxWidth(), height = 32.dp)

        when (mode) {
            "near" -> {
                val a = asking
                if (a != null) Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Muted("Check that ${a.first} shows this code, then tap Allow there.", size = 14.sp, align = TextAlign.Center)
                    Mono(a.second, 36.sp)
                    Spinner(24.dp)
                } else Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    val list = near
                    when {
                        list == null -> Looking("Looking for devices…")
                        list.isEmpty() -> Rich(
                            "No devices found yet. Open Bun Connect on the other device. If it never shows up, the Wi-Fi may block this: use **My code** instead.",
                            Modifier.fillMaxWidth().padding(vertical = 12.dp), TextAlign.Center,
                        )
                        else -> for (n in list) DeviceRow(n.optString("platform") in setOf("android", "ios"), n.optString("name")) {
                            val paired = n.optBoolean("paired")
                            Btn(if (paired) "Paired" else "Pair", { pairNear(n) }, enabled = !paired, height = 32.dp)
                        }
                    }
                    Text(
                        "No shared Wi-Fi?",
                        Modifier.align(Alignment.CenterHorizontally).clip(RoundedCornerShape(6.dp)).clickable { mode = "net" }.padding(8.dp),
                        fontSize = 13.sp, color = cs.mutedFg, textDecoration = androidx.compose.ui.text.style.TextDecoration.Underline,
                    )
                }
            }
            "net" -> NoWifi { mode = "near" }
            "show" -> Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Rich("On the other device open **Pair** → **Enter code** and type:", align = TextAlign.Center)
                val c = code
                if (c != null) Mono(c.optString("code"), 44.sp, spacing = 6.sp)
                else Box(Modifier.width(224.dp).height(48.dp).clip(RoundedCornerShape(8.dp)).background(cs.muted))
                Muted("Works once, for 3 minutes.")
                Text(
                    "Or scan a QR code",
                    Modifier.clip(RoundedCornerShape(6.dp)).clickable { showQr = !showQr }.padding(4.dp),
                    fontSize = 12.sp, color = cs.mutedFg,
                )
                if (showQr && c != null) Qr(c.optString("svg"), Modifier.size(176.dp))
                Btn("New code", { scope.launch { load() } }, kind = Kind.Ghost, height = 32.dp)
            }
            else -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Btn("Scan QR code", { scanQr() }, Modifier.fillMaxWidth(), icon = Lucide.ScanLine, height = 48.dp, enabled = !busy)
                Rich("Type the 6-digit code shown on the other device under **Pair** → **My code**.", Modifier.fillMaxWidth(), TextAlign.Center)
                Field(
                    input, { raw ->
                        val v = raw.filter { it.isDigit() }.take(6)
                        input = v
                        if (v.length == 6 && !busy) pair(v)
                    },
                    Modifier.fillMaxWidth(),
                    placeholder = "000 000",
                    keyboard = KeyboardOptions(keyboardType = KeyboardType.NumberPassword, imeAction = ImeAction.Done),
                    actions = KeyboardActions(onDone = { if (input.length == 6 && !busy) pair(input) }),
                    visual = Group3,
                    textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace, fontSize = 28.sp, textAlign = TextAlign.Center, letterSpacing = 5.sp),
                )
                Btn("Pair", { pair(input) }, Modifier.fillMaxWidth(), height = 48.dp, enabled = !busy && input.length == 6)
            }
        }
        err?.let { Text(it, fontSize = 14.sp, color = cs.error) }
    }
}

/** "DIRECT-bc-Pixel 7 1a2b" → "Pixel 7" */
private fun nameOf(ssid: String) = ssid.drop(10).replace(Regex(" [0-9a-f]{4}$"), "").ifEmpty { "Phone" }

/**
 * Pair → "No shared Wi-Fi?". This phone hosts a Wi-Fi Direct network and lists nearby phones doing
 * the same (a PC lists them from its Wi-Fi scan). Tap one to connect: nothing to type. Then pair
 * under Nearby as usual.
 */
@Composable
private fun NoWifi(onNearby: () -> Unit) {
    val m = Model
    val scope = rememberCoroutineScope()
    var st by remember { mutableStateOf<JSONObject?>(null) }
    var busy by remember { mutableStateOf<String?>(null) }
    var err by remember { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }

    // Become visible, then keep looking.
    LaunchedEffect(retry) {
        err = null
        try {
            st = android("op" to "direct_start", "name" to (m.info?.name ?: "")) as JSONObject
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            err = msg(e)
            return@LaunchedEffect
        }
        while (true) {
            delay(3000)
            runCatching { st = android("op" to "direct_poll") as JSONObject }
        }
    }

    fun run(label: String, thenNearby: Boolean, vararg op: Pair<String, Any?>) = scope.launch {
        busy = label
        err = null
        try {
            st = android(*op) as JSONObject
            if (thenNearby) onNearby()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            err = msg(e)
        } finally {
            busy = null
        }
    }

    val s = st
    if (s == null) {
        val e = err
        if (e != null) Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(e, fontSize = 14.sp, color = cs.error)
            Btn("Try again", { retry++ }, Modifier.fillMaxWidth(), kind = Kind.Outline)
        } else Box(Modifier.fillMaxWidth().padding(vertical = 24.dp), contentAlignment = Alignment.Center) { Spinner(24.dp) }
        return
    }
    val joined = s.str("joined")
    val hosting = s.str("hosting")
    val near = s.optJSONArray("near").strings().filter { it != joined }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (joined != null) Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).border(1.dp, cs.outline, RoundedCornerShape(10.dp)).padding(12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Rich("Connected to **${nameOf(joined)}**.", Modifier.weight(1f))
            Btn("Leave", { run("leave", false, "op" to "direct_stop") }, kind = Kind.Outline, height = 32.dp, enabled = busy == null)
        } else if (hosting != null) {
            val n = s.optInt("clients")
            Rich("Visible to nearby devices as **${nameOf(hosting)}**${if (n > 0) " · $n connected" else ""}. Keep this open until the other device connects.", Modifier.fillMaxWidth(), TextAlign.Center)
        }
        if (near.isEmpty()) Looking("Looking… On the other phone open **Pair** → **No shared Wi-Fi?** too.")
        else for (ssid in near) DeviceRow(true, nameOf(ssid)) {
            if (busy == ssid) Spinner(16.dp)
            else Btn("Connect", { run(ssid, true, "op" to "direct_join", "ssid" to ssid) }, height = 32.dp, enabled = busy == null)
        }
        Rich(
            "For devices with no Wi-Fi in common, like phones on mobile data. Uses Wi-Fi Direct: no internet or data needed. A PC finds this phone under the same button. Once connected, pair under **Nearby**.",
            Modifier.fillMaxWidth(), TextAlign.Center,
        )
        err?.let { Text(it, fontSize = 14.sp, color = cs.error) }
    }
}

/** Browser fallback for phones without the app: they scan the QR, then send files here and download
 *  the ones picked. Runs only while this dialog is open. */
@Composable
fun WebDialog() {
    val m = Model
    var share by remember { mutableStateOf<JSONObject?>(null) }
    var files by remember { mutableStateOf(listOf<String>()) }
    var err by remember { mutableStateOf("") }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) {
            files = uris.map { it.toString() }
            m.toast("Sharing ${plural(uris.size, "file")}. The page shows them after a refresh.")
        }
    }
    // Stop when closed; changing the shared files keeps the same link.
    androidx.compose.runtime.DisposableEffect(Unit) { onDispose { m.scope.launch { runCatching { api("web_stop") } } } }
    LaunchedEffect(files) {
        try {
            share = api("web_start", "paths" to files) as JSONObject
            err = ""
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            err = msg(e)
        }
    }
    Modal({ m.webOpen = false }, "Share with a browser", "For phones without Bun Connect. On the same Wi-Fi, scan this with the camera and open the link.") {
        val s = share
        when {
            err.isNotEmpty() -> Text(err, fontSize = 14.sp, color = cs.error)
            s != null -> Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Qr(s.optString("svg"), Modifier.width(224.dp))
                for (u in s.optJSONArray("urls").strings()) androidx.compose.foundation.text.selection.SelectionContainer {
                    Text(u, Modifier.clip(RoundedCornerShape(4.dp)).background(cs.muted).padding(horizontal = 8.dp, vertical = 4.dp), fontSize = 12.sp, fontFamily = FontFamily.Monospace)
                }
                Muted("Files they send are saved to your Bun Connect folder. The link stops working when you close this.", align = TextAlign.Center)
            }
            else -> Muted("Starting…", size = 14.sp)
        }
        Btn(
            if (files.isNotEmpty()) "Sharing ${plural(files.size, "file")} · change" else "Share files with them too",
            { pick.launch(arrayOf("*/*")) }, Modifier.fillMaxWidth(), kind = Kind.Outline,
        )
    }
}
