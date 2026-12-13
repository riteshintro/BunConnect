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
import android.media.RingtoneManager
import android.net.wifi.WifiManager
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

/** JSON bridge to the Rust side (src-tauri/src/android.rs). */
object Bunc {
    init {
        System.loadLibrary("bun_connect_lib")
        init()
    }

    @JvmStatic private external fun init()
    @JvmStatic external fun fromAndroid(json: String)
    /** Start the Rust core with no screen (the background service does this). */
    @JvmStatic external fun startCore(dataDir: String)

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
        "received" -> {
            nm().cancel(o.getString("job").hashCode())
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
        "photos" -> photos(o)
        "thumb" -> thumb(o.getString("uri"))
        "notif_reply" -> BuncNotifs.reply(o.getString("key"), o.getString("text"))
        "notify" -> { if (!visible) notify(o.getString("title"), o.getString("text")); null }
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
        "print_settings" -> open(Intent(Settings.ACTION_PRINT_SETTINGS))
        "printers" -> { BuncPrint.found(o.getJSONArray("list"), o.getJSONArray("errs")); null }
        "print_done" -> { BuncPrint.done(o.getString("job"), if (o.isNull("err")) null else o.getString("err")); null }
        else -> throw IllegalArgumentException("Unknown request: $op")
    }

    private fun nm() = app.getSystemService(NotificationManager::class.java)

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
        val u = Uri.parse(uri)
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
        return JSONObject().put("fd", pfd.detachFd()).put("name", name).put("size", size)
    }

    private fun notify(title: String, text: String) {
        val nm = app.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("chat", "Messages", NotificationManager.IMPORTANCE_HIGH))
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val open = PendingIntent.getActivity(app, 2, Intent(app, MainActivity::class.java), flags)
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

private const val UPDATES = "https://github.com/riteshintro/BunConnect/releases/latest/download/latest.json"
