package com.buneco.bunconnect

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.ContentResolver
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.media.MediaPlayer
import android.media.MediaScannerConnection
import android.media.RingtoneManager
import android.net.wifi.WifiManager
import android.net.wifi.p2p.WifiP2pConfig
import android.net.wifi.p2p.WifiP2pGroup
import android.net.wifi.p2p.WifiP2pManager
import android.net.wifi.p2p.nsd.WifiP2pDnsSdServiceInfo
import android.net.wifi.p2p.nsd.WifiP2pDnsSdServiceRequest
import android.media.MediaMetadata
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.net.Uri
import android.os.BatteryManager
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.StatFs
import android.os.PowerManager
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Base64
import android.util.Size
import android.view.KeyEvent
import android.view.WindowManager
import android.widget.Toast
import androidx.core.content.FileProvider
import androidx.core.app.NotificationManagerCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.lang.ref.WeakReference

/** JSON bridge to the Rust side (shell/src/android.rs). */
object Bunc {
    init {
        System.loadLibrary("bunc_shell")
        init()
    }

    @JvmStatic private external fun init()
    @JvmStatic external fun fromAndroid(json: String)
    /** Start the Rust core (once per process; later calls return at once). Blocks while it starts. */
    @JvmStatic external fun startCore(dataDir: String)
    /** Run a shell command; the answer comes back as the "result" op. */
    @JvmStatic private external fun invoke(id: Long, cmd: String, args: String)

    private val ids = java.util.concurrent.atomic.AtomicLong()
    private val pending = java.util.concurrent.ConcurrentHashMap<Long, kotlinx.coroutines.CompletableDeferred<Any?>>()

    /** A command of the Rust shell, names and arguments as apps/app/src/lib/api.ts. Throws its error. */
    suspend fun call(cmd: String, args: JSONObject = JSONObject()): Any? {
        val id = ids.incrementAndGet()
        val answer = kotlinx.coroutines.CompletableDeferred<Any?>()
        pending[id] = answer
        try {
            invoke(id, cmd, args.toString())
            return answer.await()
        } finally {
            pending.remove(id)
        }
    }

    /** One of the ops below, from Kotlin (it may block: call it off the main thread). */
    fun op(o: JSONObject): Any? = handle(o)

    lateinit var app: Context
    var activity: WeakReference<Activity>? = null
    /** The app is on screen (chat skips the notification then; opening it stops a ring). */
    @Volatile var visible = false
        set(v) {
            field = v
            if (v && ringer != null) ring(false)
        }

    fun attach(a: Activity) {
        app = a.applicationContext
        activity = WeakReference(a)
        watchBattery()
    }

    /** For services and receivers, which run without the activity. */
    fun attachContext(ctx: Context) {
        if (!::app.isInitialized) app = ctx.applicationContext
        watchBattery()
    }

    /** Where live video goes while a PC's screen is open: which PC, and its pictures (Screen.kt). */
    @Volatile var video: Pair<String, java.util.concurrent.LinkedBlockingQueue<ByteArray>>? = null

    /** Called from Rust for each picture of live video, on the connection's thread: only queued here. */
    @JvmStatic
    fun onVideo(peer: String, data: ByteArray) {
        val (from, q) = video ?: return
        if (from == peer && q.size < 60) q.put(data) // the PC keeps to 4: more is a PC gone wrong
    }

    /** Called from Rust. Never throws: errors come back as {"err": "..."}. */
    @JvmStatic
    fun toAndroid(json: String): String = try {
        JSONObject().put("ok", handle(JSONObject(json)) ?: JSONObject.NULL).toString()
    } catch (e: Throwable) {
        JSONObject().put("err", e.message ?: e.javaClass.simpleName).toString()
    }

    private fun handle(o: JSONObject): Any? = when (val op = o.getString("op")) {
        "status" -> JSONObject()
            .put("notif_access", notifAccess())
            .put("photos", hasPhotos())
            .put("background", prefs().getBoolean("bg", true))
            .put("battery_free", app.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(app.packageName))
        "phone_status" -> phoneStatus()
        "clip_set" -> clipSet(o)
        "clip_get" -> clipText()
        // The name the phone has in Android's settings (About phone, "realme 9"), else its maker and model.
        "device_name" -> Settings.Global.getString(app.contentResolver, Settings.Global.DEVICE_NAME)?.trim()?.takeIf { it.isNotEmpty() }
            ?: "${Build.MANUFACTURER} ${Build.MODEL}".trim()
        "quick_get" -> quickGet()
        "torch" -> { cams().setTorchMode(torchId() ?: throw Exception("This phone has no flashlight"), o.getBoolean("on")); null }
        "volume" -> quiet { am().setStreamVolume(STREAMS[o.getString("stream")] ?: throw Exception("Unknown sound"), o.getInt("level"), 0) }
        "ringer" -> quiet { am().ringerMode = if (o.getString("mode") == "vibrate") AudioManager.RINGER_MODE_VIBRATE else AudioManager.RINGER_MODE_NORMAL }
        "photo_png" -> photoPng(o.getString("uri"))
        "toast" -> { Handler(Looper.getMainLooper()).post { Toast.makeText(app, o.getString("text"), Toast.LENGTH_LONG).show() }; null }
        "ring" -> ring(o.optBoolean("on", true))
        "battery" -> open(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${app.packageName}")))
        "open_fd" -> openFd(o.getString("uri"))
        "open_file" -> {
            val f = java.io.File(o.getString("path"))
            val uri = FileProvider.getUriForFile(app, "${app.packageName}.fileprovider", f)
            val mime = android.webkit.MimeTypeMap.getSingleton().getMimeTypeFromExtension(f.extension.lowercase()) ?: "*/*"
            try {
                open(Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
            } catch (e: android.content.ActivityNotFoundException) {
                throw Exception("No app on this phone opens ${f.name}")
            }
        }
        "offer" -> { if (!visible) offer(o); null }
        "offer_clear" -> { nm().cancel(o.getString("job").hashCode()); null }
        "busy" -> { busy(o.getBoolean("on")); null }
        "received" -> {
            nm().cancel(o.getString("job").hashCode())
            // Saved by path, so Gallery and Files don't know them until scanned. The whole folder:
            // it holds every file of the job (and any older ones never scanned).
            // ponytail: walks all of this device's received files each time; scan the job's own paths if that folder grows huge.
            if (!o.isNull("dir")) MediaScannerConnection.scanFile(app, arrayOf(o.getString("dir")), null, null)
            if (!visible) notify("Received from ${o.getString("name")}", o.getString("label"))
            null
        }
        "background" -> {
            val on = o.getBoolean("on")
            prefs().edit().putBoolean("bg", on).apply()
            if (on) BuncService.start(app) else BuncService.stop(app)
            null
        }
        "notif_settings" -> open(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
        "app_settings" -> open(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${app.packageName}")))
        "ask_photos" -> {
            val a = activity?.get() ?: throw Exception("Open Bun Connect on the phone first")
            a.runOnUiThread { a.requestPermissions(photoPerms(), 7) }
            null
        }
        "media_get" -> mediaNow()
        "media" -> media(o.getString("action"))
        "update" -> update(o.getString("step"))
        "direct_start" -> directStart(o.getString("name"))
        "direct_poll" -> directPoll()
        "direct_join" -> directJoin(o.getString("ssid"))
        "direct_stop" -> { directStop(); directPoll() }
        "direct_idle" -> { directIdle(); null }
        "photos" -> photos(o)
        "thumb" -> thumb(o.getString("uri"))
        "notif_reply" -> BuncNotifs.reply(o.getString("key"), o.getString("text"))
        "notify" -> { if (!visible) notify(o.getString("title"), o.getString("text")); null }
        // "Second screen" clicked on a PC: here it is, or a notification that opens it.
        "display_open" -> {
            val peer = o.getString("peer")
            if (visible) Handler(Looper.getMainLooper()).post { Model.openSecond(peer) }
            else notify("Second screen for ${o.getString("name")}", "Tap to use this device as its screen.", peer)
            null
        }
        "keep_on" -> {
            val on = o.getBoolean("on")
            activity?.get()?.let { a ->
                a.runOnUiThread {
                    if (on) a.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    else a.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }
            }
            null
        }
        "bars" -> {
            val dark = o.getBoolean("dark")
            activity?.get()?.let { a ->
                a.runOnUiThread {
                    val c = androidx.core.view.WindowCompat.getInsetsController(a.window, a.window.decorView)
                    c.isAppearanceLightStatusBars = !dark
                    c.isAppearanceLightNavigationBars = !dark
                }
            }
            null
        }
        "pcm" -> pcm(o)
        "pcm_stop" -> { pcmStop(); null }
        "stt" -> listen()
        "stt_stop" -> { Handler(Looper.getMainLooper()).post { stt?.stopListening() }; null }
        "print_settings" -> open(Intent(Settings.ACTION_PRINT_SETTINGS))
        "printers" -> { BuncPrint.found(o.getJSONArray("list"), o.getJSONArray("errs")); null }
        "print_done" -> { BuncPrint.done(o.getString("job"), if (o.isNull("err")) null else o.getString("err")); null }
        // Answers to `call` and core events, from android.rs.
        "result" -> {
            pending.remove(o.getLong("id"))?.let {
                if (o.has("err")) it.completeExceptionally(Exception(o.optString("err")))
                else it.complete(o.opt("ok").takeUnless { v -> v == JSONObject.NULL })
            }
            null
        }
        "event" -> {
            val e = o.getJSONObject("e")
            Handler(Looper.getMainLooper()).post { Model.onEvent(e) }
            null
        }
        "open_url" -> open(Intent(Intent.ACTION_VIEW, Uri.parse(o.getString("url"))))
        else -> throw IllegalArgumentException("Unknown request: $op")
    }

    private fun nm() = app.getSystemService(NotificationManager::class.java)

    /** While files move (lib.rs `stay_awake`): the CPU stays awake and Wi-Fi out of power save,
     *  so a big transfer keeps its speed with the screen off. Rust repeats "on" every minute;
     *  both let go 3 minutes after the last one. Android 14+ swaps the Wi-Fi lock for a
     *  low-latency one, which only works while the app is on screen. */
    private const val BUSY_MS = 180_000L
    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val idle = Runnable { busy(false) }
    private val cpuLock by lazy {
        app.getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bunc:transfer").apply { setReferenceCounted(false) }
    }
    @Suppress("DEPRECATION")
    private val wifiLock by lazy {
        app.getSystemService(WifiManager::class.java)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "bunc:transfer").apply { setReferenceCounted(false) }
    }

    @Synchronized private fun busy(on: Boolean) {
        main.removeCallbacks(idle)
        if (on) {
            cpuLock.acquire(BUSY_MS)
            wifiLock.acquire()
            main.postDelayed(idle, BUSY_MS)
        } else {
            if (cpuLock.isHeld) cpuLock.release()
            if (wifiLock.isHeld) wifiLock.release()
        }
    }

    /** "X wants to send you files" with Accept / Decline, for when the app isn't on screen. */
    private fun offer(o: JSONObject) {
        val job = o.getString("job")
        val nm = nm()
        nm.createNotificationChannel(NotificationChannel("files", "Incoming files", NotificationManager.IMPORTANCE_HIGH))
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        fun answer(accept: Boolean) = PendingIntent.getBroadcast(app, (job + accept).hashCode(),
            Intent(app, BuncActions::class.java).putExtra("peer", o.getString("peer")).putExtra("job", job).putExtra("accept", accept), flags)
        val count = o.getInt("count")
        val size = android.text.format.Formatter.formatShortFileSize(app, o.getLong("total"))
        nm.notify(job.hashCode(), Notification.Builder(app, "files")
            .setSmallIcon(R.drawable.ic_stat_bunc)
            .setContentTitle("${o.getString("name")} wants to send you files")
            .setContentText("${o.getString("label")} · $count file${if (count == 1) "" else "s"} · $size")
            .setContentIntent(PendingIntent.getActivity(app, 3, Intent(app, MainActivity::class.java), flags))
            .addAction(Notification.Action.Builder(null, "Decline", answer(false)).build())
            .addAction(Notification.Action.Builder(null, "Accept", answer(true)).build())
            .setAutoCancel(true)
            .build())
    }

    /** A picked or shared file as a raw descriptor for Rust, with its real name and size. */
    private fun openFd(uri: String): JSONObject {
        // A file of a picked folder carries its place in it ("Trip/day 1/a.jpg") as the #fragment.
        val inFolder = Uri.parse(uri).fragment
        val u = Uri.parse(uri).buildUpon().fragment(null).build()
        val pfd = app.contentResolver.openFileDescriptor(u, "r") ?: throw Exception("Can't open this file")
        var name = ""
        var size = -1L
        app.contentResolver.query(u, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
            if (c.moveToFirst()) {
                name = c.getString(0) ?: ""
                if (!c.isNull(1)) size = c.getLong(1)
            }
        }
        if (size < 0) size = pfd.statSize
        return JSONObject().put("fd", pfd.detachFd()).put("name", inFolder ?: name).put("size", size)
    }

    /** `second`: the PC whose second screen a tap opens. */
    private fun notify(title: String, text: String, second: String? = null) {
        val nm = app.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("chat", "Messages", NotificationManager.IMPORTANCE_HIGH))
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val open = PendingIntent.getActivity(app, if (second == null) 2 else 4, Intent(app, MainActivity::class.java).putExtra("second", second), flags)
        nm.notify(title.hashCode(), Notification.Builder(app, "chat")
            .setSmallIcon(R.drawable.ic_stat_bunc)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(Notification.BigTextStyle().bigText(text))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build())
    }

    // ------------------------------------------------------------ phone status, ring

    private var batteryWatched = false
    private var lastBattery = ""

    /** Battery changes go to the PCs: they show it and warn at 15% and when full. */
    @Synchronized private fun watchBattery() {
        if (batteryWatched) return
        batteryWatched = true
        app.registerReceiver(object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                val s = runCatching { phoneStatus(i) }.getOrNull() ?: return // never take the app down for a status
                val key = "${s.getInt("battery")} ${s.getBoolean("charging")}"
                if (key == lastBattery) return // the broadcast also fires for voltage and heat
                lastBattery = key
                fromAndroid(s.put("op", "status").toString())
            }
        }, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
    }

    private fun phoneStatus(b: Intent? = app.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))): JSONObject {
        val level = b?.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) ?: -1
        val scale = b?.getIntExtra(BatteryManager.EXTRA_SCALE, 100) ?: 100
        val fs = StatFs(Environment.getDataDirectory().path)
        @Suppress("DEPRECATION") val wi = runCatching { app.getSystemService(WifiManager::class.java)?.connectionInfo }.getOrNull()
        @Suppress("DEPRECATION") val wifi = if (wi == null || wi.rssi <= -127) -1 else WifiManager.calculateSignalLevel(wi.rssi, 5)
        return JSONObject()
            .put("battery", if (level < 0 || scale <= 0) -1 else level * 100 / scale)
            .put("charging", (b?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0)
            .put("storage_free", fs.availableBytes)
            .put("storage_total", fs.totalBytes)
            .put("wifi", wifi)
    }

    private const val RING_ID = 7301
    private var ringer: MediaPlayer? = null
    private var ringVol = -1
    private var ringSeq = 0

    /** Find my phone: the alarm sound at full volume for 30 s, even on silent. */
    @Synchronized private fun ring(on: Boolean): Any? {
        ringer?.run { runCatching { stop() }; release() }
        ringer = null
        val am = app.getSystemService(AudioManager::class.java)
        if (ringVol >= 0) runCatching { am.setStreamVolume(AudioManager.STREAM_ALARM, ringVol, 0) }
        ringVol = -1
        nm().cancel(RING_ID)
        if (!on) return null
        ringVol = am.getStreamVolume(AudioManager.STREAM_ALARM)
        runCatching { am.setStreamVolume(AudioManager.STREAM_ALARM, am.getStreamMaxVolume(AudioManager.STREAM_ALARM), 0) }
        val attrs = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ALARM).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build()
        ringer = listOf(RingtoneManager.TYPE_ALARM, RingtoneManager.TYPE_RINGTONE).firstNotNullOfOrNull { type ->
            runCatching {
                MediaPlayer().apply {
                    setAudioAttributes(attrs)
                    setDataSource(app, RingtoneManager.getDefaultUri(type))
                    isLooping = true
                    prepare()
                    start()
                }
            }.getOrNull()
        } ?: throw Exception("This phone has no ringtone to play")
        val stop = PendingIntent.getBroadcast(app, RING_ID, Intent(app, BuncActions::class.java).putExtra("ring_stop", true),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        nm().createNotificationChannel(NotificationChannel("ring", "Find my phone", NotificationManager.IMPORTANCE_HIGH))
        nm().notify(RING_ID, Notification.Builder(app, "ring")
            .setSmallIcon(R.drawable.ic_stat_bunc)
            .setContentTitle("Ringing from your PC")
            .setContentText("Tap to stop")
            .setContentIntent(stop)
            .setDeleteIntent(stop)
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .build())
        val me = ++ringSeq
        Handler(Looper.getMainLooper()).postDelayed({ if (me == ringSeq) ring(false) }, 30_000)
        return null
    }

    fun stopRing() { ring(false) }

    // ------------------------------------------------------------ shared clipboard

    private fun cm() = app.getSystemService(ClipboardManager::class.java)

    /** Text or a picture from a PC. Pictures go through our file provider so any app can paste them. */
    private fun clipSet(o: JSONObject): Any? {
        if (o.has("text")) {
            cm().setPrimaryClip(ClipData.newPlainText("Bun Connect", o.getString("text")))
            return null
        }
        val bytes = Base64.decode(o.getString("img"), Base64.DEFAULT)
        val dir = java.io.File(app.cacheDir, "clip").apply { mkdirs(); listFiles()?.forEach { it.delete() } }
        val file = java.io.File(dir, "picture-${System.currentTimeMillis()}.png")
        if (o.optString("mime") == "image/png") file.writeBytes(bytes)
        else {
            val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: throw Exception("Can't read this picture")
            file.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
        val uri = FileProvider.getUriForFile(app, "${app.packageName}.fileprovider", file)
        cm().setPrimaryClip(ClipData.newUri(app.contentResolver, "Picture", uri))
        return null
    }

    /** The clipboard's text, while the app is on screen (Android hides it otherwise). */
    private fun clipText(): String = cm().primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(app)?.toString() ?: ""

    /** Called by ClipActivity, which Android lets read the clipboard. Pictures are sent as PNG, at most 2560 px. */
    fun sendClipboard(ctx: Context) {
        val clip = cm().primaryClip
        val item = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)
        val msg = JSONObject().put("op", "clip_send")
        when {
            item == null -> return toast("The clipboard is empty")
            clip.description.extras?.getBoolean("android.content.extra.IS_SENSITIVE") == true -> return toast("Not sent: that copy is marked private")
            item.uri != null && ctx.contentResolver.getType(item.uri)?.startsWith("image/") == true -> {
                val png = runCatching { pngOf(item.uri) }.getOrElse { return toast(it.message ?: "Can't read that picture") }
                msg.put("img", png).put("mime", "image/png")
            }
            else -> msg.put("text", item.coerceToText(ctx).toString().ifBlank { return toast("The clipboard is empty") })
        }
        fromAndroid(msg.toString())
    }

    private fun toast(text: String) = Toast.makeText(app, text, Toast.LENGTH_LONG).show()

    /** A picture as base64 PNG for a PC's clipboard, at most 2560 px and 10 MB. */
    private fun pngOf(uri: Uri): String {
        val src = app.contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it) } ?: throw Exception("Can't read that picture")
        val scale = minOf(1f, 2560f / maxOf(src.width, src.height))
        val bmp = if (scale < 1f) Bitmap.createScaledBitmap(src, (src.width * scale).toInt(), (src.height * scale).toInt(), true) else src
        val out = ByteArrayOutputStream()
        bmp.compress(Bitmap.CompressFormat.PNG, 100, out)
        if (out.size() > 10 shl 20) throw Exception("That picture is too big to copy")
        return Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
    }

    private fun photoPng(uri: String) = JSONObject().put("img", pngOf(Uri.parse(uri))).put("mime", "image/png")

    // ------------------------------------------------------------ quick actions from a PC

    private fun am() = app.getSystemService(AudioManager::class.java)
    private fun cams() = app.getSystemService(android.hardware.camera2.CameraManager::class.java)
    private fun torchId() = cams().cameraIdList.firstOrNull {
        cams().getCameraCharacteristics(it).get(android.hardware.camera2.CameraCharacteristics.FLASH_INFO_AVAILABLE) == true
    }
    private val STREAMS = mapOf("media" to AudioManager.STREAM_MUSIC, "ring" to AudioManager.STREAM_RING, "alarm" to AudioManager.STREAM_ALARM)
    @Volatile private var torchOn = false
    private var torchWatched = false

    /** Flashlight, ring mode and volumes, for the PC's Quick actions. */
    @Synchronized private fun quickGet(): JSONObject {
        if (!torchWatched) {
            torchWatched = true
            cams().registerTorchCallback(object : android.hardware.camera2.CameraManager.TorchCallback() {
                override fun onTorchModeChanged(id: String, enabled: Boolean) { torchOn = enabled }
            }, Handler(Looper.getMainLooper()))
        }
        val vol = JSONObject()
        STREAMS.forEach { (k, s) -> vol.put(k, JSONArray().put(am().getStreamVolume(s)).put(am().getStreamMaxVolume(s))) }
        return JSONObject()
            .put("torch", torchOn)
            .put("has_torch", torchId() != null)
            .put("ringer", when (am().ringerMode) {
                AudioManager.RINGER_MODE_VIBRATE -> "vibrate"
                AudioManager.RINGER_MODE_SILENT -> "silent"
                else -> "normal"
            })
            .put("vol", vol)
    }

    /** Ring and volume changes are refused while Do not disturb is on. */
    private fun quiet(f: () -> Unit): Any? = try { f(); null } catch (e: SecurityException) {
        throw Exception("Do not disturb is on, so the phone won't change this")
    }

    // ------------------------------------------------------------ PC sound

    private var track: AudioTrack? = null
    private var trackFmt = ""

    /** 16-bit PCM from the PC. Writes never block: if we fall behind, the extra is dropped. */
    @Synchronized private fun pcm(o: JSONObject): Any? {
        val rate = o.getInt("r")
        val ch = o.optInt("c", 2)
        if (track == null || trackFmt != "$rate/$ch") {
            pcmStop()
            val mask = if (ch == 1) AudioFormat.CHANNEL_OUT_MONO else AudioFormat.CHANNEL_OUT_STEREO
            val min = AudioTrack.getMinBufferSize(rate, mask, AudioFormat.ENCODING_PCM_16BIT)
            track = AudioTrack.Builder()
                .setAudioAttributes(AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build())
                .setAudioFormat(AudioFormat.Builder()
                    .setSampleRate(rate)
                    .setChannelMask(mask)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .build())
                .setBufferSizeInBytes(maxOf(min, rate * ch * 2 / 4)) // 250 ms
                .setTransferMode(AudioTrack.MODE_STREAM)
                .build()
                .also { it.play() }
            trackFmt = "$rate/$ch"
        }
        val b = Base64.decode(o.getString("d"), Base64.DEFAULT)
        track?.write(b, 0, b.size, AudioTrack.WRITE_NON_BLOCKING)
        return null
    }

    @Synchronized private fun pcmStop() {
        track?.release()
        track = null
    }

    private fun prefs() = app.getSharedPreferences("bunc", Context.MODE_PRIVATE)

    private fun open(i: Intent): Any? {
        app.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        return null
    }

    // ------------------------------------------------------------ Wi-Fi Direct (no shared Wi-Fi)
    // A phone in Pair → No shared Wi-Fi hosts a Wi-Fi Direct network and announces it; nearby
    // phones list it and join with a tap, a PC sees it in its Wi-Fi scan. The password comes from
    // the network's name (Rust: bun_connect_core::direct_pass), so nobody types anything.

    private var p2pMan: WifiP2pManager? = null
    private var p2pCh: WifiP2pManager.Channel? = null
    private var listening = false
    /** The No shared Wi-Fi screen is open (stay visible even with nobody connected). */
    @Volatile private var shown = false
    @Volatile private var watching = false
    /** Networks other phones announced: name -> last seen. */
    private val nearNets = java.util.concurrent.ConcurrentHashMap<String, Long>()

    private fun p2p(): Pair<WifiP2pManager, WifiP2pManager.Channel> {
        val m = p2pMan ?: app.getSystemService(WifiP2pManager::class.java)?.also { p2pMan = it }
            ?: throw Exception("This phone doesn't support Wi-Fi Direct.")
        val c = p2pCh ?: m.initialize(app, Looper.getMainLooper()) { p2pCh = null }.also { p2pCh = it }
        return m to c
    }

    /** Run a Wi-Fi Direct call and wait for its answer. */
    private fun p2pDo(f: (WifiP2pManager, WifiP2pManager.Channel, WifiP2pManager.ActionListener) -> Unit) {
        val (m, c) = p2p()
        val done = java.util.concurrent.CountDownLatch(1)
        var err: Int? = null
        f(m, c, object : WifiP2pManager.ActionListener {
            override fun onSuccess() = done.countDown()
            override fun onFailure(r: Int) { err = r; done.countDown() }
        })
        done.await(15, java.util.concurrent.TimeUnit.SECONDS)
        err?.let { throw Exception(if (it == WifiP2pManager.P2P_UNSUPPORTED) "This phone doesn't support Wi-Fi Direct." else "Wi-Fi Direct is busy. If this phone's hotspot is on, turn it off (they can't run together), then try again.") }
    }

    private fun group(): WifiP2pGroup? {
        val (m, c) = p2p()
        val done = java.util.concurrent.CountDownLatch(1)
        var g: WifiP2pGroup? = null
        m.requestGroupInfo(c) { g = it; done.countDown() }
        done.await(5, java.util.concurrent.TimeUnit.SECONDS)
        return g?.takeIf { it.networkName?.startsWith(DIRECT) == true }
    }

    private fun directPass(ssid: String) = java.security.MessageDigest.getInstance("SHA-256")
        .digest("bunc-direct\n$ssid".toByteArray()).take(8).joinToString("") { "%02x".format(it) }

    private fun directReady() {
        if (Build.VERSION.SDK_INT >= 33) {
            needPerms(arrayOf(Manifest.permission.NEARBY_WIFI_DEVICES), "Allow Nearby devices so Bun Connect can find devices without Wi-Fi")
        } else {
            needPerms(arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION),
                "Allow location so Bun Connect can find devices without Wi-Fi. Android asks for it; Bun Connect doesn't use your location.")
            if (!app.getSystemService(android.location.LocationManager::class.java).isLocationEnabled) {
                open(Intent(Settings.ACTION_LOCATION_SOURCE_SETTINGS))
                throw Exception("Turn on Location, then try again. Android needs it for this; Bun Connect doesn't use your location.")
            }
        }
        if (!app.getSystemService(WifiManager::class.java).isWifiEnabled) {
            open(Intent(Settings.Panel.ACTION_WIFI))
            throw Exception("Turn on Wi-Fi (no network needed), then try again.")
        }
    }

    /** Be visible to nearby devices: host a network (unless already on one) and announce it. */
    private fun directStart(name: String): JSONObject {
        shown = true
        directReady()
        var g = group()
        if (g == null) {
            val clean = name.filter { (it.isLetterOrDigit() && it.code < 128) || it == ' ' || it == '-' }.trim().take(16)
            val ssid = DIRECT + clean.ifEmpty { "Phone" } + " %04x".format(java.util.Random().nextInt(0x10000))
            val cfg = WifiP2pConfig.Builder().setNetworkName(ssid).setPassphrase(directPass(ssid)).build()
            p2pDo { m, c, l -> m.createGroup(c, cfg, l) }
            g = group()
        }
        val (m, c) = p2p()
        if (!listening) {
            m.setDnsSdResponseListeners(c, { _, _, _ -> }) { _, txt, _ ->
                txt["s"]?.takeIf { it.startsWith(DIRECT) }?.let { nearNets[it] = System.currentTimeMillis() }
            }
            listening = true
        }
        runCatching { p2pDo { m2, c2, l -> m2.clearLocalServices(c2, l) } }
        if (g?.isGroupOwner == true) {
            val info = WifiP2pDnsSdServiceInfo.newInstance("Bun Connect", "_bunc._tcp", mapOf("s" to g.networkName))
            p2pDo { m2, c2, l -> m2.addLocalService(c2, info, l) }
        }
        return directPoll()
    }

    /** Look again, and say what this phone hosts or joined and which networks are around. */
    private fun directPoll(): JSONObject {
        val o = JSONObject()
        if (p2pCh == null) return o.put("near", JSONArray())
        runCatching {
            p2pDo { m, c, l -> m.clearServiceRequests(c, l) }
            p2pDo { m, c, l -> m.addServiceRequest(c, WifiP2pDnsSdServiceRequest.newInstance("_bunc._tcp"), l) }
            p2pDo { m, c, l -> m.discoverServices(c, l) }
        }
        val g = runCatching { group() }.getOrNull()
        if (g != null) {
            if (g.isGroupOwner) o.put("hosting", g.networkName).put("clients", g.clientList.size)
            else o.put("joined", g.networkName)
        }
        val now = System.currentTimeMillis()
        nearNets.entries.removeIf { now - it.value > 60_000 }
        return o.put("near", JSONArray(nearNets.keys.filter { it != g?.networkName }.sorted()))
    }

    /** Join another phone's network (it must be showing No shared Wi-Fi). */
    private fun directJoin(ssid: String): JSONObject {
        directReady()
        if (group() != null) p2pDo { m, c, l -> m.removeGroup(c, l) }
        runCatching { p2pDo { m, c, l -> m.clearLocalServices(c, l) } }
        val cfg = WifiP2pConfig.Builder().setNetworkName(ssid).setPassphrase(directPass(ssid)).build()
        p2pDo { m, c, l -> m.connect(c, cfg, l) }
        val end = System.currentTimeMillis() + 30_000
        while (System.currentTimeMillis() < end) {
            Thread.sleep(700)
            val g = group()
            if (g != null && !g.isGroupOwner && g.networkName == ssid) return directPoll()
        }
        runCatching { p2pDo { m, c, l -> m.cancelConnect(c, l) } }
        throw Exception("Couldn't connect. Check the other phone still shows No shared Wi-Fi, then try again.")
    }

    /** Stop hosting or leave, and stop announcing and looking. */
    private fun directStop() {
        if (p2pCh == null) return
        if (group() != null) runCatching { p2pDo { m, c, l -> m.removeGroup(c, l) } }
        runCatching { p2pDo { m, c, l -> m.clearLocalServices(c, l) } }
        runCatching { p2pDo { m, c, l -> m.clearServiceRequests(c, l) } }
        runCatching { p2pDo { m, c, l -> m.stopPeerDiscovery(c, l) } }
        nearNets.clear()
    }

    /** The screen closed: stop now, or once the last device connected over the network leaves. */
    private fun directIdle() {
        shown = false
        if (p2pCh == null) return
        val g = group()
        if (g == null || (g.isGroupOwner && g.clientList.isEmpty())) return directStop()
        if (!g.isGroupOwner || watching) return
        watching = true
        Thread {
            try {
                while (true) {
                    Thread.sleep(20_000)
                    if (shown) continue
                    val h = runCatching { group() }.getOrNull() ?: break
                    if (h.isGroupOwner && h.clientList.isEmpty()) { directStop(); break }
                }
            } finally { watching = false }
        }.start()
    }

    /** Ask for runtime permissions and wait for the answer. */
    private fun needPerms(perms: Array<String>, why: String) {
        if (perms.all { app.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }) return
        val a = activity?.get() as? MainActivity ?: throw Exception("Open Bun Connect on the phone first")
        val done = java.util.concurrent.CountDownLatch(1)
        var ok = false
        a.runOnUiThread { a.askPerms(perms) { granted -> ok = granted; done.countDown() } }
        done.await(2, java.util.concurrent.TimeUnit.MINUTES)
        if (!ok) throw Exception(why)
    }

    // ------------------------------------------------------------ voice typing

    private var stt: android.speech.SpeechRecognizer? = null

    /** One phrase from the phone's own speech recognition (Google's, free, no key): blocks until the
     *  speaker pauses or "stt_stop", then returns what was heard ("" for nothing). */
    private fun listen(): String {
        needPerms(arrayOf(Manifest.permission.RECORD_AUDIO), "Voice typing needs the microphone")
        if (!android.speech.SpeechRecognizer.isRecognitionAvailable(app))
            throw Exception("This phone has no speech recognition. Install or update the Google app.")
        val done = java.util.concurrent.CountDownLatch(1)
        var text = ""
        var err: String? = null
        var rec: android.speech.SpeechRecognizer? = null
        val main = Handler(Looper.getMainLooper())
        main.post {
            stt?.destroy()
            val r = android.speech.SpeechRecognizer.createSpeechRecognizer(app)
            rec = r
            stt = r
            r.setRecognitionListener(object : android.speech.RecognitionListener {
                override fun onResults(b: Bundle?) {
                    text = b?.getStringArrayList(android.speech.SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull() ?: ""
                    done.countDown()
                }
                override fun onError(e: Int) {
                    err = sttError(e)
                    done.countDown()
                }
                override fun onReadyForSpeech(p: Bundle?) {}
                override fun onBeginningOfSpeech() {}
                override fun onRmsChanged(v: Float) {}
                override fun onBufferReceived(b: ByteArray?) {}
                override fun onEndOfSpeech() {}
                override fun onPartialResults(b: Bundle?) {}
                override fun onEvent(t: Int, b: Bundle?) {}
            })
            r.startListening(Intent(android.speech.RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                .putExtra(android.speech.RecognizerIntent.EXTRA_LANGUAGE_MODEL, android.speech.RecognizerIntent.LANGUAGE_MODEL_FREE_FORM))
        }
        done.await(2, java.util.concurrent.TimeUnit.MINUTES)
        main.post { rec?.destroy(); if (stt == rec) stt = null }
        err?.let { throw Exception(it) }
        return text
    }

    /** Null for "heard nothing" (silence, or stopped before any speech): the caller just listens again. */
    private fun sttError(e: Int): String? = when (e) {
        android.speech.SpeechRecognizer.ERROR_NO_MATCH, android.speech.SpeechRecognizer.ERROR_SPEECH_TIMEOUT,
        android.speech.SpeechRecognizer.ERROR_CLIENT -> null
        android.speech.SpeechRecognizer.ERROR_NETWORK, android.speech.SpeechRecognizer.ERROR_NETWORK_TIMEOUT ->
            "Speech recognition needs the internet on this phone (or download its offline language in the Google app)"
        android.speech.SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "Voice typing needs the microphone"
        android.speech.SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> "The microphone is busy in another app"
        12, 13 -> "Speech recognition doesn't support this phone's language" // ERROR_LANGUAGE_NOT_SUPPORTED / _UNAVAILABLE (Android 12+)
        else -> "Speech recognition failed (error $e)"
    }

    // ------------------------------------------------------------ updates

    /** Updates from GitHub Releases: the latest.json the PC reads too. "check" returns {version, notes}
     *  or null; "install" downloads the APK and opens Android's installer, which only accepts an APK
     *  signed with the same key as this app. */
    private fun update(step: String): Any? {
        val m = JSONObject(web(UPDATES).bufferedReader().use { it.readText() })
        val v = m.getString("version")
        if (!newer(v, app.packageManager.getPackageInfo(app.packageName, 0).versionName ?: "0")) return null
        if (step == "check") return JSONObject().put("version", v).put("notes", m.optString("notes"))
        if (!app.packageManager.canRequestPackageInstalls()) {
            open(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${app.packageName}")))
            throw Exception("Allow Bun Connect to install apps, then tap Install again")
        }
        val f = java.io.File(app.cacheDir, "update.apk")
        web(m.getJSONObject("android").getString("url")).use { i -> f.outputStream().use { i.copyTo(it) } }
        val uri = FileProvider.getUriForFile(app, "${app.packageName}.fileprovider", f)
        return open(Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
    }

    private fun web(url: String) = (java.net.URL(url).openConnection() as java.net.HttpURLConnection)
        .apply { connectTimeout = 15_000; readTimeout = 30_000 }.inputStream

    /** Is version a newer than b? ("0.1.10" > "0.1.9") */
    private fun newer(a: String, b: String): Boolean {
        val x = a.split('.').map { it.toIntOrNull() ?: 0 }
        val y = b.split('.').map { it.toIntOrNull() ?: 0 }
        for (i in 0 until maxOf(x.size, y.size)) {
            val d = x.getOrElse(i) { 0 } - y.getOrElse(i) { 0 }
            if (d != 0) return d > 0
        }
        return false
    }

    private fun notifAccess() = NotificationManagerCompat.getEnabledListenerPackages(app).contains(app.packageName)

    // ------------------------------------------------------------ media

    private fun mediaNow(): Any? {
        if (!notifAccess()) throw Exception("Turn on notification access for Bun Connect on the phone to see what's playing")
        val msm = app.getSystemService(MediaSessionManager::class.java)
        val c = msm.getActiveSessions(ComponentName(app, BuncNotifs::class.java)).firstOrNull() ?: return null
        val md = c.metadata
        return JSONObject()
            .put("title", md?.getString(MediaMetadata.METADATA_KEY_TITLE) ?: "")
            .put("artist", md?.getString(MediaMetadata.METADATA_KEY_ARTIST) ?: "")
            .put("app", label(c.packageName))
            .put("playing", c.playbackState?.state == PlaybackState.STATE_PLAYING)
    }

    /** Media keys go to whatever is playing; no special access needed. */
    private fun media(action: String): Any? {
        val am = app.getSystemService(AudioManager::class.java)
        val key = when (action) {
            "toggle" -> KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE
            "next" -> KeyEvent.KEYCODE_MEDIA_NEXT
            "prev" -> KeyEvent.KEYCODE_MEDIA_PREVIOUS
            "vol_up", "vol_down", "mute" -> {
                val dir = mapOf("vol_up" to AudioManager.ADJUST_RAISE, "vol_down" to AudioManager.ADJUST_LOWER)[action]
                    ?: AudioManager.ADJUST_TOGGLE_MUTE
                am.adjustStreamVolume(AudioManager.STREAM_MUSIC, dir, AudioManager.FLAG_SHOW_UI)
                return null
            }
            else -> throw IllegalArgumentException("Unknown media action")
        }
        am.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, key))
        am.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_UP, key))
        return null
    }

    fun label(pkg: String): String = try {
        val pm = app.packageManager
        pm.getApplicationLabel(pm.getApplicationInfo(pkg, 0)).toString()
    } catch (e: Exception) {
        pkg.substringAfterLast('.').replaceFirstChar { it.uppercase() }
    }

    // ------------------------------------------------------------ photos

    private fun photoPerms() = if (Build.VERSION.SDK_INT >= 33)
        arrayOf(Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.READ_MEDIA_VIDEO)
    else arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)

    private fun granted(p: String) = app.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED

    private fun hasPhotos() = photoPerms().any(::granted) ||
        (Build.VERSION.SDK_INT >= 34 && granted(Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED))

    private const val MEDIA = "(media_type=1 OR media_type=3)" // images and videos

    private fun photos(o: JSONObject): JSONObject {
        if (!hasPhotos()) throw Exception("Allow photo access in Bun Connect on the phone first")
        val album = o.optString("album", "")
        val offset = o.optInt("offset", 0).coerceAtLeast(0)
        val limit = o.optInt("limit", 60).coerceIn(1, 200)
        val files = MediaStore.Files.getContentUri("external")
        val args = Bundle().apply {
            putString(ContentResolver.QUERY_ARG_SQL_SELECTION, if (album.isEmpty()) MEDIA else "$MEDIA AND bucket_display_name=?")
            if (album.isNotEmpty()) putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, arrayOf(album))
            putStringArray(ContentResolver.QUERY_ARG_SORT_COLUMNS, arrayOf(MediaStore.MediaColumns.DATE_MODIFIED))
            putInt(ContentResolver.QUERY_ARG_SORT_DIRECTION, ContentResolver.QUERY_SORT_DIRECTION_DESCENDING)
            putInt(ContentResolver.QUERY_ARG_LIMIT, limit)
            putInt(ContentResolver.QUERY_ARG_OFFSET, offset)
        }
        val cols = arrayOf("_id", "_display_name", "_size", "date_modified", "media_type")
        val items = JSONArray()
        app.contentResolver.query(files, cols, args, null)?.use { c ->
            while (c.moveToNext()) {
                val id = c.getLong(0)
                val video = c.getInt(4) == 3
                val base = if (video) MediaStore.Video.Media.EXTERNAL_CONTENT_URI else MediaStore.Images.Media.EXTERNAL_CONTENT_URI
                items.put(JSONObject()
                    .put("uri", ContentUris.withAppendedId(base, id).toString())
                    .put("name", c.getString(1) ?: "$id")
                    .put("size", c.getLong(2))
                    .put("date", c.getLong(3))
                    .put("video", video))
            }
        }
        val out = JSONObject().put("items", items)
        if (offset == 0) out.put("albums", albums())
        return out
    }

    private fun albums(): JSONArray {
        val counts = LinkedHashMap<String, Int>()
        app.contentResolver.query(MediaStore.Files.getContentUri("external"), arrayOf("bucket_display_name"),
            MEDIA, null, "date_modified DESC")?.use { c ->
            while (c.moveToNext()) {
                val b = c.getString(0) ?: continue
                counts[b] = (counts[b] ?: 0) + 1
            }
        }
        return JSONArray(counts.map { JSONObject().put("name", it.key).put("count", it.value) })
    }

    private fun thumb(uri: String): String {
        require(uri.startsWith("content://media/")) { "Bad request" }
        val bmp = app.contentResolver.loadThumbnail(Uri.parse(uri), Size(256, 256), null)
        val out = ByteArrayOutputStream()
        bmp.compress(Bitmap.CompressFormat.JPEG, 70, out)
        bmp.recycle()
        return Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
    }
}

/** Accept / Decline on an incoming-files notification. */
class BuncActions : android.content.BroadcastReceiver() {
    override fun onReceive(ctx: Context, i: Intent) {
        Bunc.attachContext(ctx)
        if (i.getBooleanExtra("ring_stop", false)) return Bunc.stopRing()
        val job = i.getStringExtra("job") ?: return
        Bunc.fromAndroid(JSONObject()
            .put("op", "respond")
            .put("peer", i.getStringExtra("peer"))
            .put("job", job)
            .put("accept", i.getBooleanExtra("accept", false))
            .toString())
        ctx.getSystemService(NotificationManager::class.java).cancel(job.hashCode())
    }
}

/** Quick setting tile: send what's on the phone's clipboard to the PCs that share it. */
class BuncClipTile : android.service.quicksettings.TileService() {
    override fun onClick() {
        val i = Intent(this, ClipActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (Build.VERSION.SDK_INT >= 34)
            startActivityAndCollapse(PendingIntent.getActivity(this, 0, i, PendingIntent.FLAG_IMMUTABLE))
        else @Suppress("DEPRECATION") startActivityAndCollapse(i)
    }
}

/** Invisible: Android lets an app read the clipboard only while it has focus. */
class ClipActivity : Activity() {
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus) return
        Bunc.attachContext(this)
        runCatching { Bunc.sendClipboard(this) }
        finish()
    }
}

/** After the phone restarts or the app updates: reconnect in the background, if the user wants. */
class BuncBoot : android.content.BroadcastReceiver() {
    override fun onReceive(ctx: Context, i: Intent) {
        if (ctx.getSharedPreferences("bunc", Context.MODE_PRIVATE).getBoolean("bg", true)) BuncService.start(ctx)
    }
}

private const val DIRECT = "DIRECT-bc-" // Rust: bun_connect_core::DIRECT_PREFIX
private const val UPDATES = "https://github.com/riteshintro/BunConnect/releases/latest/download/latest.json"
