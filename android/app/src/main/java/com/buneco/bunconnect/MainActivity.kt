package com.buneco.bunconnect

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.IntentCompat
import kotlinx.coroutines.suspendCancellableCoroutine
import org.json.JSONArray
import org.json.JSONObject
import kotlin.coroutines.resume

class MainActivity : ComponentActivity() {
    /** Permission requests waiting their turn: Android shows one at a time. */
    private val asks = ArrayDeque<Pair<Array<String>, (Boolean) -> Unit>>()
    private val askLauncher = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { r ->
        asks.removeFirstOrNull()?.second?.invoke(r.isNotEmpty() && r.values.all { it })
        asks.firstOrNull()?.let { next() }
    }

    private fun next() {
        askLauncher.launch(asks.first().first)
    }

    /** Ask for runtime permissions (main thread); `then` learns whether all were granted. */
    fun askPerms(perms: Array<String>, then: (Boolean) -> Unit) {
        if (perms.all { checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }) return then(true)
        asks.addLast(perms to then)
        if (asks.size == 1) next()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        Bunc.attach(this)
        if (getSharedPreferences("bunc", MODE_PRIVATE).getBoolean("bg", true)) {
            if (Build.VERSION.SDK_INT >= 33) askPerms(arrayOf(Manifest.permission.POST_NOTIFICATIONS)) {}
            BuncService.start(this)
        }
        Model.start()
        if (savedInstanceState == null) {
            share(intent)
            second(intent)
        }
        setContent { App() }
    }

    override fun onResume() {
        super.onResume()
        Bunc.visible = true
    }

    override fun onPause() {
        Bunc.visible = false
        super.onPause()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        share(intent)
        second(intent)
    }

    /** The notification of a PC that wants this device as its second screen (Bunc.kt `display_open`). */
    private fun second(i: Intent?) {
        i?.getStringExtra("second")?.let { Model.openSecond(it) }
    }

    /** "Send to PC" from another app's share sheet: the core keeps it, the UI takes it (take_share). */
    private fun share(i: Intent?) {
        val uris = when (i?.action) {
            Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(i, Intent.EXTRA_STREAM, Uri::class.java))
            Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(i, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            else -> return
        }
        val text = i.getStringExtra(Intent.EXTRA_TEXT) ?: ""
        if (uris.isEmpty() && text.isBlank()) return
        Bunc.fromAndroid(JSONObject().put("op", "share").put("uris", JSONArray(uris.map { it.toString() })).put("text", text).toString())
    }
}

/** Runtime permissions from a screen; false if refused (or there's no activity). */
suspend fun Context.need(vararg perms: String): Boolean {
    val a = this as? MainActivity ?: return false
    return suspendCancellableCoroutine { c -> a.askPerms(arrayOf(*perms)) { c.resume(it) } }
}
