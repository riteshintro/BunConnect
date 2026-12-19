package com.buneco.bunconnect

import android.Manifest
import android.content.Context
import android.content.Intent
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Files this app made to send (photos, scanned PDFs): sent from here, cleared by Android when short of space. */
fun madeFile(ctx: Context, name: String) = File(ctx.cacheDir, "made").apply { mkdirs() }.resolve(name)

fun providerUri(ctx: Context, f: File): Uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", f)

/** Every file in a picked folder, as links that carry their place in it (Bunc.openFd reads it). */
fun folderFiles(ctx: Context, tree: Uri): List<String> {
    val out = mutableListOf<String>()
    val cols = arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME, DocumentsContract.Document.COLUMN_MIME_TYPE)
    fun walk(doc: String, rel: String) {
        ctx.contentResolver.query(DocumentsContract.buildChildDocumentsUriUsingTree(tree, doc), cols, null, null, null)?.use { c ->
            while (c.moveToNext()) {
                val (id, name, mime) = Triple(c.getString(0), c.getString(1), c.getString(2))
                if (mime == DocumentsContract.Document.MIME_TYPE_DIR) walk(id, "$rel/$name")
                else out += DocumentsContract.buildDocumentUriUsingTree(tree, id).buildUpon().fragment("$rel/$name").build().toString()
            }
        }
    }
    val root = DocumentsContract.getTreeDocumentId(tree)
    val name = ctx.contentResolver.query(DocumentsContract.buildDocumentUriUsingTree(tree, root), cols, null, null, null)?.use { c ->
        if (c.moveToFirst()) c.getString(1) else null
    } ?: "Folder"
    walk(root, name)
    return out
}

/** Android's Files app at a folder under Download (where received files go). */
fun openFolder(ctx: Context, path: String): Boolean = try {
    val rel = path.removePrefix("/storage/emulated/0/")
    val uri = DocumentsContract.buildDocumentUri("com.android.externalstorage.documents", "primary:$rel")
    ctx.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, DocumentsContract.Document.MIME_TYPE_DIR).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    true
} catch (_: Exception) {
    false
}

/** A picture from a path or content:// link, at most `max` pixels on its longest side (null if it can't be read). */
fun loadPicture(ctx: Context, src: String, max: Int): android.graphics.Bitmap? = try {
    val source = if (src.startsWith("content:")) ImageDecoder.createSource(ctx.contentResolver, Uri.parse(src)) else ImageDecoder.createSource(File(src))
    ImageDecoder.decodeBitmap(source) { d, info, _ ->
        val s = minOf(1f, max.toFloat() / maxOf(info.size.width, info.size.height))
        d.setTargetSize(maxOf(1, (info.size.width * s).toInt()), maxOf(1, (info.size.height * s).toInt()))
        d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
    }
} catch (_: Exception) {
    null
}

@Composable
fun Picture(src: String, max: Int, modifier: Modifier = Modifier) {
    val ctx = LocalContext.current
    var bmp by remember(src) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(src) { bmp = withContext(Dispatchers.IO) { loadPicture(ctx, src, max)?.asImageBitmap() } }
    bmp?.let { Image(it, null, modifier, contentScale = ContentScale.Crop) }
}

private val STATE = mapOf("failed" to "Failed", "declined" to "Declined", "cancelled" to "Cancelled")

/** Phone: file sharing with one device: send, answer incoming files, follow progress, look back at history. */
@Composable
fun PhoneFiles(p: Peer) {
    val m = Model
    val ctx = LocalContext.current
    val transfers = m.transfers.filter { it.peer == p.id }
    val history = m.history.filter { it.peer == p.id }
    var filter by rememberSaveable { mutableStateOf("all") }
    val waiting = transfers.filter { it.incoming && it.state == "offered" }
    val moving = transfers.filter { !(it.incoming && it.state == "offered") }
    val shown = history.filter { filter == "all" || (filter == "in") == it.incoming }
    val groups = shown.groupBy { dayLabel(it.at) } // newest first, so the days stay in order

    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris -> m.sendTo(p, uris.map { it.toString() }) }
    val pickFolder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        if (tree != null) m.act {
            val files = withContext(Dispatchers.IO) { folderFiles(ctx, tree) }
            if (files.isEmpty()) m.toast("That folder is empty.") else m.sendTo(p, files)
        }
    }
    var photo by remember { mutableStateOf<File?>(null) }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        photo?.let { if (ok) m.sendTo(p, listOf(it.path)) else it.delete() }
    }
    fun takePhoto() = m.act {
        if (!ctx.need(Manifest.permission.CAMERA)) throw Exception("Allow camera access to take a photo.")
        // Sent as "Photo 2026-12-13 17.40.05.jpg".
        val f = madeFile(ctx, "Photo ${SimpleDateFormat("yyyy-MM-dd HH.mm.ss", Locale.ROOT).format(Date())}.jpg")
        photo = f
        camera.launch(providerUri(ctx, f))
    }

    FullScreen({ m.filesFor = null }) {
        Centered {
            LazyColumn(contentPadding = androidx.compose.foundation.layout.PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 16.dp)) {
                item { BackLink(p.name) { m.filesFor = null } }
                item {
                    Column(Modifier.padding(top = 8.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(24.dp)) {
                        Text("Files with ${p.name}", fontSize = 20.sp, fontWeight = FontWeight.SemiBold)
                        Group {
                            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                                Btn("Send files", { pickFiles.launch(arrayOf("*/*")) }, Modifier.fillMaxWidth(), icon = Lucide.ArrowUpFromLine, height = 48.dp, enabled = p.online, shape = RoundedCornerShape(12.dp))
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Btn("Send folder", { pickFolder.launch(null) }, Modifier.weight(1f), kind = Kind.Outline, icon = Lucide.FolderUp, height = 48.dp, enabled = p.online, shape = RoundedCornerShape(12.dp))
                                    Btn("Camera", { takePhoto() }, Modifier.weight(1f), kind = Kind.Outline, icon = Lucide.Camera, height = 48.dp, enabled = p.online, shape = RoundedCornerShape(12.dp))
                                }
                                Muted(if (!p.online) "${p.name} is offline." else "Pick files or a folder, or take a photo and send it.")
                            }
                        }
                        if (waiting.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            SectionLabel("Waiting for you")
                            for (t in waiting) Waiting(t)
                        }
                        if (moving.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            SectionLabel("In progress")
                            for (t in moving) TransferRow(t)
                        }
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            SectionLabel("History") {
                                if (history.isNotEmpty()) Btn("Clear history", { m.clearHistory() }, kind = Kind.Ghost, icon = Lucide.Trash2, height = 32.dp)
                            }
                            if (history.isNotEmpty()) Seg(listOf("all" to "All", "in" to "Received", "out" to "Sent"), filter, { filter = it }, Modifier.widthIn(max = 384.dp).fillMaxWidth())
                            if (shown.isEmpty()) Muted(
                                if (history.isNotEmpty()) "Nothing here yet." else "Files you send and receive show up here.",
                                Modifier.fillMaxWidth().dashed(cs.outline).padding(horizontal = 16.dp, vertical = 32.dp),
                                size = 14.sp, align = androidx.compose.ui.text.style.TextAlign.Center,
                            )
                        }
                    }
                }
                for ((day, items) in groups) item(key = "day $day") {
                    Column(Modifier.padding(bottom = 6.dp)) {
                        Text(day, Modifier.padding(start = 4.dp, top = 4.dp, bottom = 6.dp), color = cs.mutedFg, fontSize = 12.sp, fontWeight = FontWeight.Medium)
                        Group { items.forEachIndexed { i, h -> HistoryRow(h, i == 0) } }
                    }
                }
                item {
                    Muted("Files from ${p.name} are saved in ${m.info?.downloadDir ?: ""} › ${p.name}", Modifier.padding(top = 18.dp), maxLines = 2)
                }
            }
        }
    }
}


@Composable
private fun Waiting(t: Transfer) {
    val m = Model
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).border(1.dp, cs.primary.copy(alpha = 0.4f), RoundedCornerShape(16.dp)).background(cs.card).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Icon(Lucide.Inbox, null, Modifier.size(20.dp), tint = cs.mutedFg)
            Column(Modifier.weight(1f)) {
                Text(t.label, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Muted("From ${t.peerName} · ${plural(t.count, "file")} · ${fmtBytes(t.total)}")
            }
        }
        Row(Modifier.align(Alignment.End), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Btn("Decline", { m.answer(t, false) }, kind = Kind.Outline)
            Btn("Accept", { m.answer(t, true) })
        }
    }
}

private fun status(t: Transfer): String {
    val files = "${plural(t.count, "file")} · ${fmtBytes(t.total)}"
    return when (t.state) {
        "offered" -> "Waiting for you to accept"
        "waiting" -> "Waiting for ${t.peerName} to accept · $files"
        "active" -> "${fmtBytes(t.done)} of ${fmtBytes(t.total)}${if (t.speed > 0) " · ${fmtBytes(t.speed)}/s" else ""}"
        "done" -> if (t.incoming) "Saved · $files" else "Sent · $files"
        "declined" -> "Declined"
        else -> t.error ?: t.state
    }
}

@Composable
private fun TransferRow(t: Transfer) {
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).border(1.dp, cs.outline, RoundedCornerShape(16.dp)).background(cs.card).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(if (t.incoming) Lucide.ArrowDownToLine else Lucide.ArrowUpFromLine, null, Modifier.size(16.dp), tint = cs.mutedFg)
            Text(t.label, Modifier.weight(1f), fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Muted("${if (t.incoming) "from" else "to"} ${t.peerName}")
            if (!t.finished) IconBtn(Lucide.X, "Cancel ${t.label}", { Model.act { api("cancel", "peer" to t.peer, "job" to t.job) } }, size = 32.dp, iconSize = 16.dp)
        }
        if (t.state == "active" || t.state == "waiting") LinearProgressIndicator(
            { if (t.total > 0) (t.done.toFloat() / t.total).coerceIn(0f, 1f) else 1f },
            Modifier.fillMaxWidth().height(8.dp).clip(RoundedCornerShape(4.dp)),
            color = cs.primary, trackColor = cs.primary.copy(alpha = 0.2f), strokeCap = StrokeCap.Round, gapSize = 0.dp, drawStopIndicator = {},
        )
        Muted(
            status(t),
            color = when (t.state) {
                "failed", "cancelled" -> cs.error
                "done" -> cs.green
                else -> cs.mutedFg
            },
        )
    }
}

@Composable
private fun HistoryRow(h: HistoryItem, first: Boolean) {
    val m = Model
    val bad = STATE[h.state]
    // Tap: the file itself.
    val path = h.path.takeIf { h.state == "done" }
    Column(Modifier.fillMaxWidth()) {
        if (!first) HorizontalDivider(color = cs.outline)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f).clickable(enabled = path != null, onClickLabel = "Open", role = Role.Button) {
                    m.act { api("show_file", "path" to path) }
                }.padding(start = 14.dp, top = 12.dp, bottom = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(Modifier.size(36.dp).clip(RoundedCornerShape(12.dp)).background(cs.muted), contentAlignment = Alignment.Center) {
                    Icon(if (h.incoming) Lucide.ArrowDownToLine else Lucide.ArrowUpFromLine, null, Modifier.size(16.dp), tint = if (bad != null) cs.mutedFg else cs.onSurface)
                }
                Column(Modifier.weight(1f)) {
                    Text(h.label, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    // The state first: the end of this line is cut off.
                    val red = if (cs.dark) androidx.compose.ui.graphics.Color(0xFFFF6467) else Red600
                    Text(
                        buildAnnotatedString {
                            if (bad != null) withStyle(SpanStyle(color = red)) { append(if (h.error != null && h.state == "failed") "$bad: ${h.error}" else bad); append(" · ") }
                            append("${if (h.incoming) "From" else "To"} ${h.peerName} · ${plural(h.count, "file")} · ${fmtBytes(h.total)}")
                        },
                        color = cs.mutedFg, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
                Muted(clock(h.at))
            }
            IconBtn(Lucide.Trash2, "Delete ${h.label} from the history", { m.deleteHistory(h) }, Modifier.padding(horizontal = 6.dp), size = 32.dp, iconSize = 16.dp)
        }
    }
}
