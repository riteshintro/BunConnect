package com.buneco.bunconnect

import android.app.Activity
import android.content.Context
import android.content.pm.ActivityInfo
import android.net.wifi.WifiManager
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** Where a picture of `w`x`h` goes in a box: as big as fits, centered (left, top, width, height). */
internal fun fitted(box: IntSize, w: Int, h: Int): FloatArray {
    if (w <= 0 || h <= 0) return floatArrayOf(0f, 0f, 0f, 0f)
    val k = minOf(box.width.toFloat() / w, box.height.toFloat() / h)
    return floatArrayOf((box.width - w * k) / 2, (box.height - h * k) / 2, w * k, h * k)
}

/** This phone or tablet as an extra screen of PC `p`: the whole display, lying down, with real touch.
 *  The PC makes the screen when it is asked for the video, and takes it off when this closes. */
@Composable
fun SecondScreen(p: Peer) {
    val m = Model
    val activity = LocalActivity.current
    val send = rememberSender(p.id)
    val surfaces = remember { MutableStateFlow<Surface?>(null) }
    var size by remember { mutableStateOf(IntSize.Zero) } // the video's
    var box by remember { mutableStateOf(IntSize.Zero) }
    var err by remember { mutableStateOf("") }
    var sharp by remember { mutableStateOf(m.prefs.getBoolean("secondSharp", false)) }
    var bar by remember { mutableStateOf(true) }
    val close = { m.secondFor = null }
    BackHandler(onBack = close)
    DisposableEffect(activity) {
        val undo = activity?.let { takeOver(it) }
        onDispose { undo?.invoke() }
    }
    // Before `send` closes: the PC takes the screen off now instead of waiting for us to come back.
    DisposableEffect(p.id) { onDispose { send.send("op" to "display_off") } }
    LaunchedEffect(bar, err, size) {
        if (bar && err.isEmpty() && size.width > 0) {
            delay(5000)
            bar = false
        }
    }

    val started = remember { booleanArrayOf(true) } // opened by hand: also if it was stopped on the PC before
    val life = LocalLifecycleOwner.current
    LaunchedEffect(p.id, sharp) {
        // Not while another app is in front: after a moment the PC puts its windows back.
        life.repeatOnLifecycle(Lifecycle.State.STARTED) {
            val b = (activity ?: return@repeatOnLifecycle).windowManager.currentWindowMetrics.bounds
            val (w, h) = maxOf(b.width(), b.height()) to minOf(b.width(), b.height()) // lying down
            val ask = JSONObject().put("sharp", sharp).put("sw", w).put("sh", h)
            if (started[0]) ask.put("start", true)
            withContext(Dispatchers.Default) {
                val ok = video(p.id, playable(w, h), surfaces, ask, { vw, vh ->
                    size = IntSize(vw, vh)
                    started[0] = false
                }) { err = it }
                if (!ok) err = "This device can't play the video."
            }
        }
    }

    val at by rememberUpdatedState(fitted(box, size.width, size.height))
    BuncTheme(dark = true) {
        Box(
            Modifier.fillMaxSize().background(Color.Black).onSizeChanged { box = it }.pointerInput(p.id) {
                // Every finger as it is, except on the bar; Windows knows what they mean.
                val down = HashSet<Long>()
                fun finger(c: PointerInputChange, s: String): JSONObject {
                    val (l, t, w, h) = at
                    return json("id" to c.id.value, "x" to ((c.position.x - l) / w).coerceIn(0f, 1f).toDouble(), "y" to ((c.position.y - t) / h).coerceIn(0f, 1f).toDouble(), "s" to s)
                }
                awaitPointerEventScope {
                    while (true) {
                        val list = JSONArray()
                        for (c in awaitPointerEvent(PointerEventPass.Main).changes) {
                            val id = c.id.value
                            if (c.pressed && !c.previousPressed) {
                                if (c.isConsumed || at[2] <= 0f) continue
                                down += id
                                list.put(finger(c, "down"))
                            } else if (id in down) {
                                if (!c.pressed) {
                                    down -= id
                                    list.put(finger(c, "up"))
                                } else if (c.position != c.previousPosition) list.put(finger(c, "move"))
                            }
                            c.consume()
                        }
                        if (list.length() > 0) send.send("op" to "touch", "p" to list)
                    }
                }
            },
        ) {
            val (l, t, w, h) = at
            val d = LocalDensity.current
            // Before the first picture too: the decoder waits for a place to draw.
            Box(
                Modifier.offset { IntOffset(l.toInt(), t.toInt()) }
                    .size(with(d) { w.coerceAtLeast(2f).toDp() }, with(d) { h.coerceAtLeast(2f).toDp() }),
            ) { DirectSurface(surfaces) }
            if (err.isNotEmpty() || size.width == 0) Overlay(
                err.ifEmpty { "Starting the second screen of ${p.name}…" },
                Modifier.align(Alignment.Center).widthIn(max = 420.dp), 15.sp,
            )
            if (bar) Row(
                Modifier.align(Alignment.TopCenter).padding(top = 8.dp).clip(RoundedCornerShape(12.dp)).background(Color.Black.copy(alpha = 0.75f)).padding(horizontal = 6.dp, vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Btn(if (sharp) "Smoother" else "Sharper", {
                    sharp = !sharp
                    m.prefs.edit().putBoolean("secondSharp", sharp).apply()
                }, kind = Kind.Ghost, height = 40.dp, color = Color.White)
                Btn("Close", close, kind = Kind.Ghost, height = 40.dp, color = Color.White)
            } else Box( // a small handle brings the bar back
                Modifier.align(Alignment.TopCenter).size(72.dp, 24.dp).clickable(role = Role.Button, onClickLabel = "Show the buttons") { bar = true },
                contentAlignment = Alignment.Center,
            ) { Box(Modifier.size(40.dp, 5.dp).clip(RoundedCornerShape(3.dp)).background(Color.White.copy(alpha = 0.35f))) }
        }
    }
}

/** Where the decoder draws, straight to the display: a frame or two sooner than through the app's own
 *  drawing (VideoSurface), which PC screen needs to zoom. */
@Composable
private fun DirectSurface(surfaces: MutableStateFlow<Surface?>) = AndroidView({ ctx ->
    SurfaceView(ctx).apply {
        holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(h: SurfaceHolder) {
                surfaces.value = h.surface
            }

            override fun surfaceChanged(h: SurfaceHolder, format: Int, w: Int, hh: Int) {}

            override fun surfaceDestroyed(h: SurfaceHolder) {
                surfaces.value = null
            }
        })
    }
}, Modifier.fillMaxSize())

/** The whole display, lying down, awake and at its fastest, and a Wi-Fi that doesn't doze between pictures; the
 *  returned function gives all of it back. */
private fun takeOver(a: Activity): () -> Unit {
    val was = a.requestedOrientation
    a.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
    a.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    // At 90 or 120 Hz a picture waits less for the display, and 60 a second don't fall between its frames.
    fun mode(id: Int) { a.window.attributes = a.window.attributes.apply { preferredDisplayModeId = id } }
    a.display?.let { d ->
        d.supportedModes.filter { it.physicalWidth == d.mode.physicalWidth && it.physicalHeight == d.mode.physicalHeight }
            .maxByOrNull { it.refreshRate }?.let { mode(it.modeId) }
    }
    val bars = WindowCompat.getInsetsController(a.window, a.window.decorView)
    bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
    bars.hide(WindowInsetsCompat.Type.systemBars())
    val wifi = (a.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager)
        .createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "bunc:screen").apply { runCatching { acquire() } }
    return {
        a.requestedOrientation = was
        a.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        mode(0)
        bars.show(WindowInsetsCompat.Type.systemBars())
        runCatching { wifi.release() }
    }
}
