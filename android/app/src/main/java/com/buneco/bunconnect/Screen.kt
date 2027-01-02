package com.buneco.bunconnect

import android.graphics.BitmapFactory
import android.graphics.SurfaceTexture
import android.media.MediaCodec
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Base64
import android.view.Surface
import android.view.TextureView
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.changedToDownIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.nio.ByteBuffer
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.hypot

private const val HOLD_MS = 550L // hold this long without moving: right click

/** A picture of the PC screen: `jpg` for phones that can't play the video, else the video plays. */
private class Frame(val w: Int, val h: Int, val jpg: ImageBitmap?)

/** Zoom and shift of the picture on the phone. */
private data class ScreenView(val z: Float = 1f, val x: Float = 0f, val y: Float = 0f)

private class Two(val d: Float, val mid: Offset, var last: Offset, val view: ScreenView, var mode: String = "", var sy: Float = 0f)

private fun dist(a: Offset, b: Offset) = hypot(a.x - b.x, a.y - b.y)
private fun mid(a: Offset, b: Offset) = Offset((a.x + b.x) / 2, (a.y + b.y) / 2)


/** The phone's own H.264 decoder, drawing straight onto `surface`. `onOut`: the picture of this stream time is done. */
private class Decoder(val surface: Surface, w: Int, h: Int, sps: ByteArray, pps: ByteArray, private val onOut: (Long) -> Unit) {
    private val thread = HandlerThread("video").apply { start() }
    private val free = LinkedBlockingQueue<Int>()
    @Volatile var failed = false
    /** Stream time of the last picture shown (or of the last whole picture fed). */
    @Volatile private var shownT = 0L
    @Volatile private var fedT = -1L
    @Volatile private var outT = -1L
    /** It still has the last picture it was given. */
    val holding get() = fedT != outT
    private val codec: MediaCodec = try {
        // Some decoders refuse one wish or the other.
        runCatching { open(w, h, sps, pps, 2) }.recoverCatching { open(w, h, sps, pps, 1) }.getOrElse { open(w, h, sps, pps, 0) }
    } catch (e: Exception) {
        thread.quitSafely()
        throw e
    }

    private fun open(w: Int, h: Int, sps: ByteArray, pps: ByteArray, wishes: Int): MediaCodec {
        val c = MediaCodec.createDecoderByType("video/avc")
        try {
            c.setCallback(object : MediaCodec.Callback() {
                override fun onInputBufferAvailable(c: MediaCodec, i: Int) {
                    free.put(i)
                }

                override fun onOutputBufferAvailable(c: MediaCodec, i: Int, info: MediaCodec.BufferInfo) {
                    shownT = info.presentationTimeUs
                    outT = shownT
                    runCatching { c.releaseOutputBuffer(i, true) }
                    onOut(shownT)
                }

                override fun onError(c: MediaCodec, e: MediaCodec.CodecException) {
                    failed = true
                }

                override fun onOutputFormatChanged(c: MediaCodec, f: MediaFormat) {}
            }, Handler(thread.looper))
            val f = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h).apply {
                setByteBuffer("csd-0", ByteBuffer.wrap(sps))
                setByteBuffer("csd-1", ByteBuffer.wrap(pps))
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, maxOf(w * h, 1 shl 20))
                if (wishes > 0) setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                if (wishes > 1) {
                    setInteger("vendor.qti-ext-dec-low-latency.enable", 1) // Qualcomm's own, for phones without the above
                    setInteger(MediaFormat.KEY_PRIORITY, 0)
                    setInteger(MediaFormat.KEY_OPERATING_RATE, Short.MAX_VALUE.toInt()) // at full speed, not just at 60 a second
                }
            }
            c.configure(f, surface, null, 0)
            c.start()
            return c
        } catch (e: Exception) {
            c.release()
            throw e
        }
    }

    /** Fell behind: pictures more than ~4 frames old still waiting. */
    fun behind(t: Long) = t - shownT > 150_000

    /** False if the decoder can't take it now. */
    fun feed(data: ByteArray, t: Long, key: Boolean): Boolean = try {
        val i = free.poll(if (key) 500 else 40, TimeUnit.MILLISECONDS)
        val buf = i?.let { codec.getInputBuffer(it) }
        if (i == null || buf == null || data.size > buf.capacity()) {
            if (i != null) codec.queueInputBuffer(i, 0, 0, t, 0)
            false
        } else {
            buf.clear()
            buf.put(data)
            fedT = t
            if (key) shownT = t // a fresh start: nothing before it matters
            codec.queueInputBuffer(i, 0, data.size, t, if (key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
            true
        }
    } catch (_: Exception) {
        failed = true // the decoder broke: made again at the next whole picture
        false
    }

    fun release() {
        runCatching { codec.stop() }
        runCatching { codec.release() }
        thread.quitSafely()
    }
}

/** The widest picture of this shape (at most `w` wide) that the device's own video chip plays at 60 a second.
 *  Anything bigger would go to Android's software decoder: many frames late. */
internal fun playable(w: Int, h: Int): Int {
    val chip = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
        .firstOrNull { !it.isEncoder && it.isHardwareAccelerated && "video/avc" in it.supportedTypes && !it.name.endsWith(".secure") }
        ?.getCapabilitiesForType("video/avc")?.videoCapabilities ?: return w
    return widest(w, h) { a, b -> chip.areSizeAndRateSupported(a, b, 60.0) }
}

internal fun widest(w: Int, h: Int, ok: (Int, Int) -> Boolean): Int =
    (sequenceOf(w) + (w / 16 * 16 downTo 640 step 16)).firstOrNull { ok(it and 1.inv(), (it.toLong() * h / w).toInt() and 1.inv()) } ?: w

/** Live video of the PC screen, played by the phone's own decoder. The PC sends it as it is made,
 *  and each picture is answered; an older PC is asked again and again instead. `second`: what to
 *  ask with for the PC's extra screen (SecondScreen.kt). False: this phone can't play it. */
internal suspend fun video(
    peer: String, width: Int, surfaces: MutableStateFlow<Surface?>, second: JSONObject? = null,
    onSize: (Int, Int) -> Unit, onErr: (String) -> Unit,
): Boolean {
    var dec: Decoder? = null
    var key = true // ask for a whole picture: at the start, and after anything goes wrong
    var fails = 0
    var skip = false // fell behind: wait for the next whole picture
    // Each pushed picture is answered when it is decoded: a phone that can't decode them all gets fewer,
    // instead of ever older ones. At once for a decoder that keeps the last ones to itself.
    var atOnce = false
    var pushed = false // not by an older PC, which doesn't know answers
    val answers = Sender(peer)
    fun answer(t: Long, key: Boolean) = answers.send("op" to "video_ack", "t" to t, "key" to key)
    var w = 0
    var h = 0

    fun size(nw: Int, nh: Int) {
        if (nw <= 0 || (nw == w && nh == h)) return
        w = nw
        h = nh
        onSize(w, h)
        dec?.release() // a new size: start again at the next whole picture
        dec = null
    }

    /** One picture, whole or not (`k`), into the decoder. False: this phone can't play the video. */
    suspend fun play(data: ByteArray, k: Boolean, t: Long): Boolean {
        dec?.let {
            if (it.failed || it.surface !== surfaces.value) {
                if (it.failed) fails++
                it.release()
                dec = null
            }
        }
        // A slow phone skips ahead to the next whole picture instead of falling further behind.
        if (k) skip = false
        else if (dec?.behind(t) == true) skip = true
        if (skip || (dec == null && !k)) {
            key = true // can't start in the middle: wait for a whole picture
            return true
        }
        val d = dec ?: run {
            if (fails >= 3) return false
            val ps = nals(data)
            val sps = ps.firstOrNull { it.first == 7 }?.second ?: return false
            val pps = ps.firstOrNull { it.first == 8 }?.second ?: return false
            val s = surfaces.value ?: surfaces.filterNotNull().first()
            try {
                Decoder(s, w.takeIf { it > 0 } ?: 1920, h.takeIf { it > 0 } ?: 1080, sps, pps) { if (pushed) answer(it, false) }
            } catch (_: Exception) {
                return false
            }
        }
        dec = d
        if (!d.feed(data, t, k)) {
            skip = true
            key = true
        }
        return true
    }

    val q = LinkedBlockingQueue<ByteArray>()
    Bunc.video = peer to q
    try {
        while (true) {
            if (key) q.clear()
            val r = try {
                val v = (second ?: JSONObject()).put("op", if (second == null) "video" else "display").put("key", key).put("push", true).put("w", width)
                api("ext_request", "peer" to peer, "v" to v) as JSONObject
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // An app there that doesn't know second screens.
                val old = second != null && e.message == "Not supported by this version"
                onErr(if (old) "Update Bun Connect on the PC first." else e.message ?: "Error")
                key = true
                delay(2000)
                continue
            }
            key = false
            second?.remove("start") // only opening it by hand starts one that was stopped on the PC
            onErr("")
            pushed = r.optBoolean("push")
            if (!pushed) { // an older PC: the video made since the last time
                size(r.optInt("w"), r.optInt("h"))
                for (c in r.optJSONArray("chunks").objects()) {
                    if (!play(Base64.decode(c.getString("d"), Base64.DEFAULT), c.optBoolean("k"), c.optLong("t"))) return false
                }
                continue
            }
            // A silent second means nothing moved, or the PC is gone: asking again tells which.
            while (true) {
                val p = runInterruptible(Dispatchers.IO) { q.poll(1, TimeUnit.SECONDS) }
                if (p == null) {
                    if (dec?.holding == true && !atOnce) {
                        atOnce = true
                        key = true
                    }
                    break
                }
                if (p.size < 13) continue
                val b = ByteBuffer.wrap(p)
                val k = b.get().toInt() != 0
                val t = b.long
                size(b.short.toInt() and 0xffff, b.short.toInt() and 0xffff)
                if (!play(p.copyOfRange(b.position(), p.size), k, t)) return false
                if (key || atOnce) answer(t, key) // not decoded, if `key`
                key = false
            }
        }
    } finally {
        if (Bunc.video?.second === q) Bunc.video = null
        dec?.release()
        answers.close()
    }
}

/** Phone: the PC screen, live, used like the PC itself: tap to click, drag to drag or draw (with
 *  the PC app's own pens), hold to right click, pinch to zoom in, two fingers to scroll. */
@Composable
fun PcScreen(p: Peer) {
    val m = Model
    val send = rememberSender(p.id)
    val haptic = LocalHapticFeedback.current
    var frame by remember { mutableStateOf<Frame?>(null) }
    var err by remember { mutableStateOf("") }
    var box by remember { mutableStateOf(IntSize.Zero) }
    var view by remember { mutableStateOf(ScreenView()) }
    var keys by remember { mutableStateOf(false) }
    var hint by remember { mutableStateOf(true) }
    var text by remember { mutableStateOf("") }
    val surfaces = remember { MutableStateFlow<Surface?>(null) }

    // The picture fills the space, keeping its shape.
    val f = frame
    val s = if (f != null && f.w > 0 && f.h > 0) minOf(box.width.toFloat() / f.w, box.height.toFloat() / f.h) else 0f
    val fitW = floor((f?.w ?: 0) * s)
    val fitH = floor((f?.h ?: 0) * s)
    val left = (box.width - fitW) / 2
    val top = (box.height - fitH) / 2
    val geo by rememberUpdatedState(floatArrayOf(fitW, fitH, left, top))
    fun setView(v: ScreenView) {
        val (w, h) = geo
        val z = v.z.coerceIn(1f, 5f)
        view = ScreenView(z, v.x.coerceIn(w * (1 - z), 0f), v.y.coerceIn(h * (1 - z), 0f))
    }

    /** Where a finger is, as a spot of the PC screen (0 to 1 each way). */
    fun to(pt: Offset) {
        val (w, h, l, t) = geo
        val v = view
        if (w <= 0 || h <= 0) return
        send.send("op" to "to", "x" to ((pt.x - l - v.x) / (w * v.z)).coerceIn(0f, 1f).toDouble(), "y" to ((pt.y - t - v.y) / (h * v.z)).coerceIn(0f, 1f).toDouble())
    }

    LaunchedEffect(box) { view = ScreenView() } // turned the phone: start from the whole screen

    // Live video of the PC screen; JPEG pictures one after another if this phone can't play it.
    val px = LocalContext.current.resources.displayMetrics
    LaunchedEffect(p.id) {
        withContext(Dispatchers.Default) {
            val w = maxOf(1920, px.widthPixels, px.heightPixels) // more than a small phone shows, for zooming in
            // ponytail: as if every PC screen were 16:9; the PC would have to take a height too for the others
            val ok = video(p.id, playable(w, w * 9 / 16), surfaces, onSize = { w, h -> frame = Frame(w, h, null) }) { err = it }
            if (ok) return@withContext
            while (true) {
                try {
                    val r = api("ext_request", "peer" to p.id, "v" to json("op" to "screen", "w" to 2560)) as JSONObject
                    val jpg = Base64.decode(r.getString("jpg"), Base64.DEFAULT)
                    val bmp = BitmapFactory.decodeByteArray(jpg, 0, jpg.size) ?: throw Exception("Couldn't show the picture")
                    frame = Frame(r.getInt("w"), r.getInt("h"), bmp.asImageBitmap())
                    err = ""
                    delay(60)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    err = e.message ?: "Error"
                    delay(2000)
                }
            }
        }
    }

    BuncTheme(dark = true) {
        FullScreen({ m.screenFor = null }, background = Color.Black) {
            Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                IconBtn(Lucide.ChevronLeft, "Back", { m.screenFor = null }, tint = Color.White)
                Text(p.name, Modifier.weight(1f), color = Color.White, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (view.z > 1) Btn("Whole screen", { setView(ScreenView()) }, kind = Kind.Ghost, icon = Lucide.Minimize2, height = 36.dp, color = Color.White)
            }
            Box(
                Modifier.weight(1f).fillMaxWidth().clipToBounds().onSizeChanged { box = it }
                    .pointerInput(Unit) {
                        val slop = 8.dp.toPx() // a finger may wander this far and still tap
                        val notch = 24.dp.toPx() // ~24 px of finger per wheel notch
                        awaitEachGesture {
                            val first = awaitFirstDown(requireUnconsumed = false)
                            hint = false
                            val pts = LinkedHashMap<PointerId, Offset>()
                            pts[first.id] = first.position
                            val start = first.position
                            val downAt = first.uptimeMillis
                            var drag = false
                            var done = false
                            var two: Two? = null
                            while (pts.isNotEmpty()) {
                                val waitHold = pts.size == 1 && !drag && !done
                                val ev = if (!waitHold) awaitPointerEvent()
                                else withTimeoutOrNull(maxOf(1L, HOLD_MS - (SystemClock.uptimeMillis() - downAt))) { awaitPointerEvent() }
                                if (ev == null) { // held still: right click
                                    to(start)
                                    send.send("op" to "btn", "b" to "right")
                                    done = true
                                    haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                    continue
                                }
                                for (c in ev.changes) {
                                    c.consume()
                                    if (c.changedToDownIgnoreConsumed()) {
                                        pts[c.id] = c.position
                                        if (pts.size == 2) {
                                            if (drag) send.send("op" to "btn", "d" to "up") // a second finger ends a drag
                                            drag = false
                                            done = true
                                            val (a, b) = pts.values.toList()
                                            two = Two(dist(a, b), mid(a, b), mid(a, b), view)
                                        }
                                        continue
                                    }
                                    if (c.id !in pts) continue
                                    if (!c.pressed) {
                                        pts.remove(c.id)
                                        if (pts.isNotEmpty()) {
                                            two = null // the other finger does nothing until both are up
                                            continue
                                        }
                                        if (drag) {
                                            to(c.position)
                                            send.send("op" to "btn", "d" to "up")
                                        } else if (!done) {
                                            to(start)
                                            send.send("op" to "btn")
                                        }
                                        continue
                                    }
                                    pts[c.id] = c.position
                                    val t = two
                                    if (pts.size == 1 && !done) {
                                        if (!drag && dist(c.position, start) > slop) {
                                            drag = true
                                            to(start)
                                            send.send("op" to "btn", "d" to "down")
                                        }
                                        if (drag) to(c.position)
                                    } else if (pts.size == 2 && t != null) {
                                        val (a, b) = pts.values.toList()
                                        val d = dist(a, b)
                                        val mm = mid(a, b)
                                        // Pinching, or moving a zoomed-in picture, zooms; moving both fingers together scrolls.
                                        if (t.mode == "" && (abs(d - t.d) > 3 * slop || (t.view.z > 1 && dist(mm, t.mid) > 1.5f * slop))) t.mode = "zoom"
                                        else if (t.mode == "" && dist(mm, t.mid) > 1.5f * slop) {
                                            t.mode = "scroll"
                                            to(t.mid)
                                        }
                                        if (t.mode == "zoom") {
                                            val (_, _, l, tp) = geo
                                            val z = (t.view.z * d / t.d).coerceIn(1f, 5f)
                                            // The spot first under the fingers stays under them.
                                            val cx = (t.mid.x - l - t.view.x) / t.view.z
                                            val cy = (t.mid.y - tp - t.view.y) / t.view.z
                                            setView(ScreenView(z, mm.x - l - cx * z, mm.y - tp - cy * z))
                                        } else if (t.mode == "scroll") {
                                            t.sy -= mm.y - t.last.y
                                            val n = (t.sy / notch).toInt()
                                            if (n != 0) send.send("op" to "scroll", "x" to 0, "y" to n)
                                            t.sy -= n * notch
                                        }
                                        t.last = mm
                                    }
                                }
                            }
                        }
                    },
            ) {
                if (f != null && fitW > 0) {
                    val d = LocalDensity.current
                    Box(
                        Modifier.offset { IntOffset(left.toInt(), top.toInt()) }
                            .size(with(d) { fitW.toDp() }, with(d) { fitH.toDp() })
                            .graphicsLayer {
                                transformOrigin = TransformOrigin(0f, 0f)
                                translationX = view.x
                                translationY = view.y
                                scaleX = view.z
                                scaleY = view.z
                            },
                    ) {
                        if (f.jpg != null) Image(f.jpg, null, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds)
                        else VideoSurface(surfaces)
                    }
                }
                if (f == null || err.isNotEmpty()) Overlay(err.ifEmpty { "Connecting to ${p.name}…" }, Modifier.align(Alignment.TopCenter).padding(top = 8.dp).widthIn(max = 288.dp), 14.sp)
                if (f != null && hint) Overlay(
                    "Tap to click · drag to drag or draw · hold to right-click · pinch to zoom · two fingers to scroll",
                    Modifier.align(Alignment.BottomCenter).padding(bottom = 8.dp).widthIn(max = 320.dp), 12.sp,
                )
            }
            if (keys) {
                val focus = remember { FocusRequester() }
                LaunchedEffect(Unit) { focus.requestFocus() }
                Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    Field(
                        text, { v ->
                            send.typed(text, v)
                            text = v
                        },
                        Modifier.weight(1f).focusRequester(focus),
                        placeholder = "Type on the PC",
                        keyboard = RawKeys.copy(imeAction = ImeAction.Send),
                        actions = KeyboardActions(onSend = {
                            send.send("op" to "key", "k" to "enter")
                            text = ""
                        }),
                    )
                    IconBtn(Lucide.Delete, "Backspace", { send.send("op" to "key", "k" to "backspace") }, tint = Color.White)
                    IconBtn(Lucide.CornerDownLeft, "Enter", { send.send("op" to "key", "k" to "enter") }, tint = Color.White)
                }
            }
            Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally)) {
                IconBtn(Lucide.Keyboard, "Keyboard", { keys = !keys }, tint = Color.White, background = if (keys) Color.White.copy(alpha = 0.2f) else Color.Transparent)
                IconBtn(Lucide.Undo2, "Undo (Ctrl+Z)", { send.send("op" to "combo", "keys" to "ctrl+z") }, tint = Color.White)
                IconBtn(Lucide.ZoomOut, "Zoom out in the app (Ctrl+−)", { send.send("op" to "combo", "keys" to "ctrl+-") }, tint = Color.White)
                IconBtn(Lucide.ZoomIn, "Zoom in in the app (Ctrl+=)", { send.send("op" to "combo", "keys" to "ctrl+=") }, tint = Color.White)
                Btn("Esc", { send.send("op" to "key", "k" to "esc") }, kind = Kind.Ghost, height = 44.dp, color = Color.White)
            }
        }
    }
}

/** Where the decoder draws. */
@Composable
internal fun VideoSurface(surfaces: MutableStateFlow<Surface?>) = AndroidView({ ctx ->
    TextureView(ctx).apply {
        surfaceTextureListener = object : TextureView.SurfaceTextureListener {
            override fun onSurfaceTextureAvailable(st: SurfaceTexture, w: Int, h: Int) {
                surfaces.value = Surface(st)
            }

            override fun onSurfaceTextureSizeChanged(st: SurfaceTexture, w: Int, h: Int) {}

            override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
                surfaces.value?.release()
                surfaces.value = null
                return true
            }

            override fun onSurfaceTextureUpdated(st: SurfaceTexture) {}
        }
    }
}, Modifier.fillMaxSize())

@Composable
internal fun Overlay(text: String, modifier: Modifier, size: androidx.compose.ui.unit.TextUnit) = Text(
    text,
    modifier.clip(RoundedCornerShape(4.dp)).background(Color.Black.copy(alpha = 0.7f)).padding(horizontal = 10.dp, vertical = 5.dp),
    color = Color.White.copy(alpha = 0.85f), fontSize = size, textAlign = TextAlign.Center,
)
