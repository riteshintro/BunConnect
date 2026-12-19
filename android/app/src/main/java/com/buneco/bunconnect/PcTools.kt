package com.buneco.bunconnect

import android.Manifest
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Paint
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.text.DateFormat
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Header of a phone full screen: Back, title, optional line under it. */
@Composable
private fun TopBar(title: String, sub: String?, onBack: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        IconBtn(Lucide.ChevronLeft, "Back", onBack)
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 17.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            sub?.let { Muted(it, maxLines = 1) }
        }
    }
    HorizontalDivider(color = cs.outline)
}

private val DRIVE = Regex("^[A-Z]:\\\\?$", RegexOption.IGNORE_CASE)

/** Phone: browse a PC's folders and download files from it. */
@Composable
fun PcFiles(p: Peer) {
    val m = Model
    var at by remember { mutableStateOf<JSONObject?>(null) }
    var path by remember { mutableStateOf("") } // "": the PC's main folders and drives
    var err by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var picked by remember { mutableStateOf(setOf<String>()) }
    LaunchedEffect(p.id, path) {
        busy = true
        try {
            at = api("ext_request", "peer" to p.id, "v" to json("op" to "ls", "path" to path)) as JSONObject
            err = ""
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            err = e.message ?: "Error"
        }
        busy = false
    }
    val parent = at?.str("parent")
    val back = {
        if (parent != null) {
            path = parent
        } else {
            m.pcFilesFor = null
        }
    }
    fun toggle(x: String) {
        picked = if (x in picked) picked - x else picked + x
    }
    val shown = at?.str("path").orEmpty()
    val entries = at?.optJSONArray("entries").objects()
    FullScreen(back) {
        TopBar(shown.split('\\', '/').lastOrNull { it.isNotEmpty() } ?: shown.ifEmpty { p.name }, shown.ifEmpty { "Folders on the PC" }, back)
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(8.dp)) {
            if (err.isNotEmpty()) item { Text(err, Modifier.padding(16.dp), fontSize = 14.sp, color = cs.error) }
            if (err.isEmpty() && busy && at == null) item { Muted("Loading…", Modifier.padding(16.dp), size = 14.sp) }
            if (at != null && entries.isEmpty()) item { Muted("This folder is empty.", Modifier.padding(16.dp), size = 14.sp) }
            items(entries, key = { it.getString("path") }) { e ->
                val ep = e.getString("path")
                val dir = e.optBoolean("dir")
                val on = ep in picked
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 56.dp).clip(RoundedCornerShape(12.dp))
                        .background(if (on) cs.primary.copy(alpha = 0.1f) else androidx.compose.ui.graphics.Color.Transparent)
                        .combinedClickable(onLongClick = { toggle(ep) }) { if (dir) path = ep else toggle(ep) }
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Icon(if (!dir) Lucide.File else if (DRIVE.matches(ep)) Lucide.HardDrive else Lucide.Folder, null, Modifier.size(24.dp), tint = if (dir) cs.primary else cs.mutedFg)
                    Column(Modifier.weight(1f)) {
                        Text(e.optString("name"), fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        if (!e.optBoolean("place")) {
                            val mod = e.optLong("modified")
                            Muted((if (dir) "Folder" else fmtBytes(e.optLong("size"))) + if (mod > 0) " · ${DateFormat.getDateInstance(DateFormat.SHORT).format(Date(mod * 1000))}" else "")
                        }
                    }
                    if (on) Icon(Lucide.Check, null, Modifier.size(20.dp), tint = cs.primary)
                }
            }
        }
        HorizontalDivider(color = cs.outline)
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Muted(if (picked.isNotEmpty()) "${picked.size} picked" else "Tap files to pick them. Hold a folder to pick it whole.", Modifier.weight(1f))
            if (picked.isNotEmpty()) Btn("Clear", { picked = emptySet() }, kind = Kind.Ghost)
            Btn("Download", {
                m.act {
                    api("fetch_files", "peer" to p.id, "paths" to picked.toList())
                    m.toast("Downloading ${plural(picked.size, "item")} to Download › Bun Connect › ${p.name}", long = true)
                    picked = emptySet()
                }
            }, icon = Lucide.Download, enabled = picked.isNotEmpty())
        }
    }
}

// ---------------------------------------------------------------- doc scan

private const val MAX = 2000 // px, longest side: sharp to read, small to send

/** CSS grayscale(1) contrast(1.4) brightness(1.08): black text on white, like a scanner. */
private val PAPER = ColorMatrix().apply {
    val k = 1.4f * 1.08f
    val o = 1.08f * 127.5f * (1 - 1.4f)
    val row = floatArrayOf(0.2126f * k, 0.7152f * k, 0.0722f * k, 0f, o)
    set(row + row + row + floatArrayOf(0f, 0f, 0f, 1f, 0f))
}

private class Page(val jpeg: ByteArray, val w: Int, val h: Int, val thumb: ImageBitmap)

/** Phone: photograph pages, send them to a PC as one PDF. */
@Composable
fun DocScan(p: Peer) {
    val m = Model
    val ctx = LocalContext.current
    var pages by remember { mutableStateOf(listOf<Page>()) }
    var paper by remember { mutableStateOf(true) }
    // Local time, as 2026-12-13 14-36.
    var name by remember { mutableStateOf("Scan ${SimpleDateFormat("yyyy-MM-dd HH-mm", Locale.ROOT).format(Date())}") }
    var busy by remember { mutableStateOf(false) }
    val shot = remember { madeFile(ctx, "page.jpg") }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        if (ok) m.act {
            pages = pages + withContext(Dispatchers.Default) {
                val src = loadPicture(ctx, shot.path, MAX) ?: throw Exception("Couldn't read the photo")
                val bmp = if (!paper) src else Bitmap.createBitmap(src.width, src.height, Bitmap.Config.ARGB_8888).also {
                    Canvas(it).drawBitmap(src, 0f, 0f, Paint().apply { colorFilter = ColorMatrixColorFilter(PAPER) })
                }
                val jpg = ByteArrayOutputStream().also { bmp.compress(Bitmap.CompressFormat.JPEG, 85, it) }.toByteArray()
                val s = 360f / maxOf(bmp.width, bmp.height)
                Page(jpg, bmp.width, bmp.height, Bitmap.createScaledBitmap(bmp, (bmp.width * s).toInt(), (bmp.height * s).toInt(), true).asImageBitmap())
            }
            shot.delete()
        }
    }
    fun photo() = m.act {
        if (!ctx.need(Manifest.permission.CAMERA)) throw Exception("Allow camera access to take a photo.")
        camera.launch(providerUri(ctx, shot))
    }
    fun send() = m.act {
        busy = true
        try {
            val file = File(shot.parentFile, "${name.trim().ifEmpty { "Scan" }.replace(Regex("[\\\\/:*?\"<>|]"), "-")}.pdf")
            withContext(Dispatchers.IO) { file.writeBytes(jpegPdf(pages.map { JpegPage(it.jpeg, it.w, it.h) })) }
            api("send", "peer" to p.id, "paths" to listOf(file.path))
            m.toast("Sending ${plural(pages.size, "page")} to ${p.name}")
            m.docFor = null
        } finally {
            busy = false
        }
    }

    FullScreen({ m.docFor = null }) {
        TopBar("Scan to ${p.name}", null) { m.docFor = null }
        Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Field(name, { name = it }, Modifier.fillMaxWidth())
            SwitchRowPlain("Paper look", "Black text on white, for documents. Off for photos.", paper) { paper = it }
            if (pages.isEmpty()) Muted(
                "Lay the page flat in good light and take a photo. Add as many pages as you need.",
                Modifier.fillMaxWidth().padding(top = 48.dp).widthIn(max = 256.dp), size = 14.sp, align = TextAlign.Center,
            )
            for (row in pages.withIndex().chunked(3)) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((i, pg) in row) Box(Modifier.weight(1f).aspectRatio(3f / 4f)) {
                    Image(pg.thumb, "Page ${i + 1}", Modifier.fillMaxSize().clip(RoundedCornerShape(8.dp)).border(1.dp, cs.outline, RoundedCornerShape(8.dp)), contentScale = ContentScale.Crop)
                    Text("${i + 1}", Modifier.align(Alignment.BottomStart).padding(4.dp).clip(RoundedCornerShape(4.dp)).background(cs.background.copy(alpha = 0.8f)).padding(horizontal = 6.dp), fontSize = 12.sp)
                    IconBtn(
                        Lucide.X, "Remove page ${i + 1}", { pages = pages.filterIndexed { j, _ -> j != i } },
                        Modifier.align(Alignment.TopEnd).padding(4.dp), size = 28.dp, iconSize = 16.dp, background = cs.background.copy(alpha = 0.8f), shape = CircleShape,
                    )
                }
                repeat(3 - row.size) { Box(Modifier.weight(1f)) }
            }
        }
        HorizontalDivider(color = cs.outline)
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Btn(if (pages.isEmpty()) "Take a photo" else "Add page", { photo() }, Modifier.weight(1f), kind = Kind.Outline, icon = Lucide.Camera, height = 48.dp)
            Btn("Send PDF", { send() }, Modifier.weight(1f), icon = Lucide.FileText, height = 48.dp, enabled = pages.isNotEmpty() && !busy && p.online)
        }
    }
}

/** Title and line under it, with a switch at the end (outside a Group). */
@Composable
fun SwitchRowPlain(title: String, sub: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            Muted(sub)
        }
        BuncSwitch(checked, onChange)
    }
}
