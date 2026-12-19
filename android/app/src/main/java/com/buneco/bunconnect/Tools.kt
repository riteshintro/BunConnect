package com.buneco.bunconnect

import android.Manifest
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Matrix
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.SystemClock
import android.util.Base64
import android.util.Size
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape

import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleOwner
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlin.math.abs

fun b64(b: ByteArray): String = Base64.encodeToString(b, Base64.NO_WRAP)

/** Scan one QR code or barcode with the phone camera (Google's scanner screen). null if the user backed out. */
suspend fun scanCode(ctx: Context, qrOnly: Boolean = false): String? = try {
    suspendCancellableCoroutine { c ->
        val opts = GmsBarcodeScannerOptions.Builder().apply { if (qrOnly) setBarcodeFormats(Barcode.FORMAT_QR_CODE) }.build()
        GmsBarcodeScanning.getClient(ctx, opts).startScan()
            .addOnSuccessListener { c.resume(it.rawValue) }
            .addOnCanceledListener { c.resume(null) }
            .addOnFailureListener { c.resumeWithException(it) }
    }
} catch (e: Exception) {
    android.util.Log.w("Bunc", "Scan failed", e) // the screen shows only the message
    throw e
}

/** Keep the screen on while something streams from this screen. */
private fun keepOn(on: Boolean) {
    Model.scope.launch { runCatching { android("op" to "keep_on", "on" to on) } }
}

@Composable
private fun History(list: List<String>, mono: Boolean, again: (String) -> Unit, modifier: Modifier) {
    LazyColumn(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        items(list) { t ->
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(6.dp)).border(1.dp, cs.outline, RoundedCornerShape(6.dp)).padding(start = 12.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(t, Modifier.weight(1f), fontSize = 14.sp, fontFamily = if (mono) FontFamily.Monospace else null, maxLines = if (mono) 1 else Int.MAX_VALUE, overflow = TextOverflow.Ellipsis)
                Btn("Send again", { again(t) }, kind = Kind.Ghost, height = 32.dp)
            }
        }
    }
}

// ---------------------------------------------------------------- scan

/** Scan to PC: each code is typed into whatever window is active on the PC. */
@Composable
fun Scan(send: Sender) {
    val m = Model
    val ctx = LocalContext.current
    var enter by remember { mutableStateOf(m.prefs.getBoolean("scanEnter", true)) }
    var again by remember { mutableStateOf(m.prefs.getBoolean("scanAgain", false)) }
    var history by remember { mutableStateOf(listOf<String>()) }
    var err by remember { mutableStateOf<String?>(null) }
    val enterNow by rememberUpdatedState(enter)
    val againNow by rememberUpdatedState(again)
    fun type(code: String) {
        send.send("op" to "text", "s" to code, "paste" to true)
        if (enterNow) send.send("op" to "key", "k" to "enter")
    }
    fun run() = m.scope.launch {
        err = null
        try {
            while (true) {
                val code = scanCode(ctx) ?: break
                type(code)
                history = (listOf(code) + history).take(30)
                if (!againNow) break
                delay(700) // don't read the same label twice
            }
        } catch (e: Exception) {
            err = e.message ?: "Couldn't scan"
        }
    }
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Btn("Scan", { run() }, Modifier.fillMaxWidth(), icon = Lucide.ScanLine, height = 64.dp, fontSize = 16.sp)
        Muted("Click where the code should go on the PC first (a form, a spreadsheet cell).", Modifier.fillMaxWidth(), align = TextAlign.Center)
        LabeledSwitch("Press Enter after each code", enter, {
            enter = it
            m.prefs.edit().putBoolean("scanEnter", it).apply()
        })
        LabeledSwitch("Keep scanning (Back to stop)", again, {
            again = it
            m.prefs.edit().putBoolean("scanAgain", it).apply()
        })
        err?.let { Text(it, fontSize = 14.sp, color = cs.error) }
        History(history, true, ::type, Modifier.weight(1f))
    }
}

// ---------------------------------------------------------------- voice

// ponytail: Flash-Lite is fast and has the biggest free quota; swap for gemini-flash-latest if quality falls short.
private const val GEMINI = "https://generativelanguage.googleapis.com/v1beta/models/gemini-flash-lite-latest:generateContent"
private const val PROMPT =
    "Transcribe this dictation into clean, ready-to-send text. Fix punctuation, capitalization and grammar, remove filler " +
        "words (um, uh, like) and false starts, and apply the speaker's own corrections (\"no, I mean...\"). Keep their " +
        "language, words and meaning; don't add anything or answer it. Output only the text, nothing else. No speech: output nothing."


private suspend fun transcribe(key: String, audio: String): String = withContext(Dispatchers.IO) {
    val c = URL(GEMINI).openConnection() as HttpURLConnection
    c.requestMethod = "POST"
    c.doOutput = true
    c.connectTimeout = 15_000
    c.readTimeout = 60_000
    c.setRequestProperty("Content-Type", "application/json")
    c.setRequestProperty("x-goog-api-key", key)
    val parts = JSONArray().put(JSONObject().put("text", PROMPT)).put(JSONObject().put("inline_data", JSONObject().put("mime_type", "audio/wav").put("data", audio)))
    c.outputStream.use { it.write(JSONObject().put("contents", JSONArray().put(JSONObject().put("parts", parts))).toString().toByteArray()) }
    val code = c.responseCode
    val j = runCatching { JSONObject((if (code < 400) c.inputStream else c.errorStream).bufferedReader().use { it.readText() }) }.getOrDefault(JSONObject())
    if (code >= 400) throw Exception(j.optJSONObject("error")?.optString("message")?.ifEmpty { null } ?: "Gemini answered $code")
    j.optJSONArray("candidates")?.optJSONObject(0)?.optJSONObject("content")?.optJSONArray("parts").objects()
        .joinToString("") { it.optString("text") }.trim()
}

/** Records 16-bit mono PCM from the microphone (echo and noise reduced) until stop(); `onChunk` gets each piece. */
private class Mic(rate: Int) {
    private val running = AtomicBoolean(true)
    val rec = AudioRecord(
        MediaRecorder.AudioSource.VOICE_COMMUNICATION, rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT,
        maxOf(AudioRecord.getMinBufferSize(rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT), 8192),
    )

    fun stop() = running.set(false)

    /** Blocks until stop(); the loudest recent level (0 to 1) goes to `level`. */
    fun run(chunk: Int, level: (Float) -> Unit, onChunk: (ByteArray) -> Unit) {
        if (rec.state != AudioRecord.STATE_INITIALIZED) throw Exception("The microphone is busy or missing")
        val buf = ShortArray(chunk)
        var peak = 0f
        var shown = 0L
        rec.startRecording()
        try {
            while (running.get()) {
                val n = rec.read(buf, 0, buf.size)
                if (n <= 0) break
                val bytes = ByteBuffer.allocate(n * 2).order(ByteOrder.LITTLE_ENDIAN)
                for (i in 0 until n) {
                    bytes.putShort(buf[i])
                    peak = maxOf(peak * 0.999f, abs(buf[i] / 32768f))
                }
                onChunk(bytes.array())
                val now = SystemClock.elapsedRealtime()
                if (now - shown > 100) {
                    shown = now
                    level(peak)
                }
            }
        } finally {
            rec.stop()
            rec.release()
        }
    }
}

/** Dictate to PC: speak on the phone, the text is typed into whatever has focus on the PC. Uses the
 *  phone's own speech recognition (free, no key), or Gemini with a key, which also cleans it up. */
@Composable
fun Voice(send: Sender) {
    val m = Model
    val ctx = LocalContext.current
    var key by remember { mutableStateOf(m.prefs.getString("geminiKey", "") ?: "") }
    var editKey by remember { mutableStateOf(false) }
    var enter by remember { mutableStateOf(m.prefs.getBoolean("voiceEnter", false)) }
    var state by remember { mutableStateOf("idle") } // idle, rec, busy
    var level by remember { mutableFloatStateOf(0f) }
    var history by remember { mutableStateOf(listOf<String>()) }
    var failed by remember { mutableStateOf<String?>(null) } // last recording, kept so a failed call can be retried
    val stop = remember { arrayOfNulls<(Boolean) -> Unit>(1) }
    DisposableEffect(Unit) { onDispose { stop[0]?.invoke(false) } }
    val enterNow by rememberUpdatedState(enter)

    fun type(t: String, log: Boolean = true) {
        send.send("op" to "text", "s" to if (enterNow) t else "$t ", "paste" to true)
        if (enterNow) send.send("op" to "key", "k" to "enter")
        if (log) history = (listOf(t) + history).take(30)
    }

    /** Phone recognition: one phrase per call, ending when the speaker pauses; keeps going until
     *  stopped, typing each phrase as it's done. */
    fun listen() = m.scope.launch {
        var on = true
        var keep = true
        stop[0] = { k ->
            on = false
            keep = k
            stop[0] = null
            m.scope.launch { runCatching { android("op" to "stt_stop") } }
        }
        state = "rec"
        keepOn(true)
        try {
            while (on) {
                val t = (android("op" to "stt") as? String ?: "").trim()
                if (t.isNotEmpty() && keep) type(t)
            }
        } catch (e: Exception) {
            stop[0] = null
            if (keep) m.toast("Voice: ${e.message}")
        }
        keepOn(false)
        if (keep) state = "idle"
    }

    fun run(audio: String) = m.scope.launch {
        state = "busy"
        failed = null
        try {
            val t = transcribe(key, audio)
            if (t.isNotEmpty()) type(t) else m.toast("Didn't catch any speech")
        } catch (e: Exception) {
            failed = audio
            m.toast("Voice: ${e.message}")
        }
        state = "idle"
    }

    /** Gemini: record until tapped again, then send it all at once. */
    fun record() = m.scope.launch {
        try {
            if (!ctx.need(Manifest.permission.RECORD_AUDIO)) throw Exception("Permission denied")
            val rate = 16000 // speech needs no more; keeps uploads small
            val mic = Mic(rate)
            val out = ByteArrayOutputStream()
            var keep = false
            stop[0] = { k ->
                keep = k
                stop[0] = null
                mic.stop()
            }
            state = "rec"
            keepOn(true)
            try {
                withContext(Dispatchers.IO) { mic.run(1600, { v -> m.scope.launch { level = v } }) { out.write(it) } }
            } finally {
                keepOn(false)
                level = 0f
            }
            if (keep && out.size() > 0) run(b64(wav(out.toByteArray(), rate))) else state = "idle"
        } catch (e: Exception) {
            stop[0] = null
            state = "idle"
            m.toast("Microphone: ${e.message}")
        }
    }

    if (editKey) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically), horizontalAlignment = Alignment.CenterHorizontally) {
            Column(Modifier.widthIn(max = 384.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Clean up with Gemini (optional)", fontWeight = FontWeight.Medium)
                Text(
                    buildAnnotatedString {
                        append("Without a key, the phone's own speech recognition types what you say as it is. With a free Google Gemini key it also fixes punctuation, drops \"um\"s and applies your corrections. Get one at ")
                        withStyle(SpanStyle(fontFamily = FontFamily.Monospace, color = cs.onSurface)) { append("aistudio.google.com/apikey") }
                        append(". Your recordings then go to Google; the key stays on this phone.")
                    },
                    fontSize = 14.sp, color = cs.mutedFg, lineHeight = 20.sp,
                )
                Field(
                    key, { key = it.trim() }, Modifier.fillMaxWidth(), placeholder = "Gemini API key", keyboard = RawKeys,
                    textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace, fontSize = 15.sp),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Btn("No key", {
                        m.prefs.edit().remove("geminiKey").apply()
                        key = ""
                        editKey = false
                    }, Modifier.weight(1f), kind = Kind.Outline)
                    Btn("Save", {
                        m.prefs.edit().putString("geminiKey", key).apply()
                        editKey = false
                    }, Modifier.weight(1f), enabled = key.isNotEmpty())
                }
            }
        }
        return
    }

    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        val rec = state == "rec"
        val ring = if (rec) (if (key.isNotEmpty()) minOf(24f, level * 60) else 12f).dp else 0.dp
        Box(Modifier.padding(top = 16.dp).align(Alignment.CenterHorizontally).size(160.dp + 48.dp), contentAlignment = Alignment.Center) {
            if (rec) Box(Modifier.size(160.dp + ring * 2).clip(CircleShape).background(cs.error.copy(alpha = 0.3f)))
            Column(
                Modifier.size(160.dp).clip(CircleShape).background(if (rec) cs.error else cs.primary)
                    .clickable(enabled = state != "busy", role = Role.Button, onClickLabel = if (rec) "Stop" else "Start speaking") {
                        when {
                            rec -> stop[0]?.invoke(true)
                            key.isNotEmpty() -> record()
                            else -> listen()
                        }
                    }.alpha(if (state == "busy") 0.6f else 1f),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterVertically),
            ) {
                val fg = if (rec) Color.White else cs.onPrimary
                when (state) {
                    "busy" -> Spinner(48.dp, fg)
                    "rec" -> Icon(Lucide.Square, null, Modifier.size(48.dp), tint = fg)
                    else -> Icon(Lucide.Mic, null, Modifier.size(48.dp), tint = fg)
                }
                Text(
                    when {
                        state == "busy" -> "Typing…"
                        rec -> if (key.isNotEmpty()) "Tap to type" else "Listening… tap to stop"
                        else -> "Tap to speak"
                    },
                    fontSize = 14.sp, fontWeight = FontWeight.Medium, color = fg,
                )
            }
        }
        Muted(
            "Click where the text should go on the PC first. " +
                if (key.isNotEmpty()) "Typed when you tap again, cleaned up by Gemini." else "Each sentence is typed when you pause.",
            Modifier.fillMaxWidth(), align = TextAlign.Center,
        )
        val retry = failed
        if (retry != null && state == "idle") Btn("Try again", { run(retry) }, Modifier.fillMaxWidth(), kind = Kind.Outline, icon = Lucide.RefreshCw)
        Row(verticalAlignment = Alignment.CenterVertically) {
            LabeledSwitch("Press Enter after", enter, {
                enter = it
                m.prefs.edit().putBoolean("voiceEnter", it).apply()
            }, Modifier.weight(1f))
            Btn(if (key.isNotEmpty()) "Gemini: on" else "Gemini cleanup", { editKey = true }, kind = Kind.Ghost, height = 32.dp, enabled = state == "idle")
        }
        History(history, false, { type(it, false) }, Modifier.weight(1f))
    }
}

/** Loader2, turning. */
@Composable
fun Spinner(size: androidx.compose.ui.unit.Dp, tint: Color = cs.mutedFg) {
    val turn by rememberInfiniteTransition("spin").animateFloat(0f, 360f, infiniteRepeatable(tween(1000, easing = LinearEasing), RepeatMode.Restart), "turn")
    Icon(Lucide.Loader2, null, Modifier.size(size).rotate(turn), tint = tint)
}

// ---------------------------------------------------------------- cam & mic

/** The phone's mic and camera for the PC. Runs while this screen is open. */
@Composable
fun CamMic(p: Peer) {
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        MicCard(p)
        CamCard(p)
    }
}

@Composable
private fun Card(icon: androidx.compose.ui.graphics.vector.ImageVector, title: String, on: Boolean, start: () -> Unit, stop: () -> Unit, content: @Composable () -> Unit) {
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).border(1.dp, cs.outline, RoundedCornerShape(10.dp)).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(icon, null, Modifier.size(20.dp), tint = cs.mutedFg)
            Text(title, Modifier.weight(1f), fontWeight = FontWeight.Medium)
            if (on) Btn("Stop", stop, kind = Kind.Destructive, icon = Lucide.Square, height = 32.dp)
            else Btn("Start", start, height = 32.dp)
        }
        content()
    }
}

@Composable
private fun MicCard(p: Peer) {
    val m = Model
    val ctx = LocalContext.current
    var on by remember { mutableStateOf(false) }
    var level by remember { mutableFloatStateOf(0f) }
    val mic = remember { arrayOfNulls<Mic>(1) }
    DisposableEffect(Unit) { onDispose { mic[0]?.stop() } }

    fun start() = m.scope.launch {
        try {
            if (!ctx.need(Manifest.permission.RECORD_AUDIO)) throw Exception("Permission denied")
            val rate = 48000
            val s = Sender(p.id)
            val r = Mic(rate)
            mic[0] = r
            on = true
            keepOn(true)
            try {
                // ~43 ms pieces
                withContext(Dispatchers.IO) { r.run(2048, { v -> m.scope.launch { level = v } }) { s.send("op" to "mic", "r" to rate, "d" to b64(it)) } }
            } finally {
                s.send("op" to "mic", "end" to true)
                s.close()
                keepOn(false)
                mic[0] = null
                on = false
            }
        } catch (e: Exception) {
            m.toast("Microphone: ${e.message}")
        }
    }

    Card(Lucide.Mic, "Phone as microphone", on, { start() }, { mic[0]?.stop() }) {
        if (on) Box(Modifier.fillMaxWidth(minOf(1f, level * 1.4f)).height(6.dp).clip(RoundedCornerShape(3.dp)).background(cs.primary))
        Muted("Plays on the PC. To use it as a mic in Zoom or Teams, install the free VB-Cable on the PC and pick \"CABLE Input\" in Bun Connect there.")
    }
}

private suspend fun cameras(ctx: Context): ProcessCameraProvider = suspendCancellableCoroutine { c ->
    val f = ProcessCameraProvider.getInstance(ctx)
    f.addListener({ runCatching { f.get() }.onSuccess { c.resume(it) }.onFailure { c.resumeWithException(it) } }, ContextCompat.getMainExecutor(ctx))
}

@Composable
private fun CamCard(p: Peer) {
    val m = Model
    val ctx = LocalContext.current
    var on by remember { mutableStateOf(false) }
    var back by remember { mutableStateOf(true) }
    var hd by remember { mutableStateOf(false) }
    val preview = remember { PreviewView(ctx).apply { scaleType = PreviewView.ScaleType.FIT_CENTER } }
    val run = remember { AtomicInteger(0) } // bumps on every start/stop so old frames stop
    val live = remember { AtomicBoolean(false) }
    val worker = remember { Executors.newSingleThreadExecutor() }

    fun end() {
        live.set(false)
        run.incrementAndGet()
        m.scope.launch { runCatching { cameras(ctx).unbindAll() } }
        on = false
        keepOn(false)
        m.scope.launch { runCatching { api("ext_request", "peer" to p.id, "v" to json("op" to "cam", "d" to null)) } }
    }

    fun start(facingBack: Boolean = back, big: Boolean = hd) = m.scope.launch {
        val id = run.incrementAndGet()
        try {
            if (!ctx.need(Manifest.permission.CAMERA)) throw Exception("Permission denied")
            val cams = cameras(ctx)
            cams.unbindAll()
            if (run.get() != id) return@launch
            val h = if (big) 720 else 480
            val size = ResolutionSelector.Builder()
                .setAspectRatioStrategy(AspectRatioStrategy.RATIO_16_9_FALLBACK_AUTO_STRATEGY)
                .setResolutionStrategy(ResolutionStrategy(Size(h * 16 / 9, h), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
                .build()
            val shown = Preview.Builder().setResolutionSelector(size).build().also { it.setSurfaceProvider(preview.surfaceProvider) }
            val frames = ImageAnalysis.Builder().setResolutionSelector(size)
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .setOutputImageFormat(ImageAnalysis.OUTPUT_IMAGE_FORMAT_RGBA_8888)
                .build()
            val inFlight = AtomicBoolean(false)
            var last = 0L
            frames.setAnalyzer(worker) { img ->
                val now = SystemClock.elapsedRealtime()
                // One frame in flight: the PC's answer paces us to what the link can carry. At most 24 a second.
                if (run.get() != id || inFlight.get() || now - last < 1000 / 24) return@setAnalyzer img.close()
                last = now
                val rot = img.imageInfo.rotationDegrees
                val raw = img.use { it.toBitmap() }
                val bmp = if (rot == 0) raw else Bitmap.createBitmap(raw, 0, 0, raw.width, raw.height, Matrix().apply { postRotate(rot.toFloat()) }, true)
                val jpg = ByteArrayOutputStream().also { bmp.compress(Bitmap.CompressFormat.JPEG, 70, it) }.toByteArray()
                inFlight.set(true)
                m.scope.launch {
                    try {
                        api("ext_request", "peer" to p.id, "v" to json("op" to "cam", "d" to b64(jpg)))
                    } catch (e: Exception) {
                        if (run.get() == id) {
                            m.toast("Camera: ${e.message}")
                            end()
                        }
                    } finally {
                        inFlight.set(false)
                    }
                }
            }
            on = true
            cams.bindToLifecycle(ctx as LifecycleOwner, if (facingBack) CameraSelector.DEFAULT_BACK_CAMERA else CameraSelector.DEFAULT_FRONT_CAMERA, shown, frames)
            live.set(true)
            keepOn(true)
        } catch (e: Exception) {
            if (run.get() == id) {
                m.toast("Camera: ${e.message}")
                end()
            }
        }
    }

    // Leaving the tab ends the stream, so the PC closes its camera view.
    DisposableEffect(Unit) {
        onDispose {
            if (live.get()) end()
            worker.shutdown()
        }
    }

    Card(Lucide.Camera, "Phone as camera", on, { start() }, ::end) {
        if (on) AndroidView({ preview }, Modifier.fillMaxWidth().height(320.dp).clip(RoundedCornerShape(6.dp)).background(Color.Black))
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Btn(if (back) "Back camera" else "Front camera", {
                back = !back
                if (on) start(back, hd)
            }, kind = Kind.Outline, icon = Lucide.RefreshCw, height = 32.dp)
            LabeledSwitch("HD", hd, {
                hd = it
                if (on) start(back, it)
            })
        }
        Muted("Shows in a window on the PC. Keep this screen open while streaming.")
    }
}

