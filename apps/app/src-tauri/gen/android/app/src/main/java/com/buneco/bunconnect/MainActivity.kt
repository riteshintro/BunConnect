package com.buneco.bunconnect

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.enableEdgeToEdge
import org.json.JSONArray
import org.json.JSONObject

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    Bunc.attach(this)
    if (getSharedPreferences("bunc", MODE_PRIVATE).getBoolean("bg", true)) {
      if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
        requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
      }
      BuncService.start(this)
    }
    if (savedInstanceState == null) share(intent)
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
  }

  /** "Send to PC" from another app's share sheet: hand the files/text to the UI. */
  @Suppress("DEPRECATION")
  private fun share(i: Intent?) {
    val uris = when (i?.action) {
      Intent.ACTION_SEND -> listOfNotNull(i.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
      Intent.ACTION_SEND_MULTIPLE -> i.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
      else -> return
    }
    val text = i.getStringExtra(Intent.EXTRA_TEXT) ?: ""
    if (uris.isEmpty() && text.isBlank()) return
    Bunc.fromAndroid(JSONObject()
      .put("op", "share")
      .put("uris", JSONArray(uris.map { it.toString() }))
      .put("text", text)
      .toString())
  }
}
