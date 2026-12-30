package com.buneco.bunconnect

import android.content.ClipData
import android.content.ClipboardManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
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

import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private val PICTURE = Regex("\\.(jpe?g|png|gif|webp|bmp|avif)$", RegexOption.IGNORE_CASE)

/** Files sent in a chat: names, a preview for one picture, and where they went. */
@Composable
private fun FileCard(m: ChatMsg, p: Peer) {
    val ctx = LocalContext.current
    val dir = Model.info?.downloadDir?.let { "$it/${p.name}" }
    val local = if (m.me) m.path else if (dir != null && m.files.size == 1) "$dir/${m.files[0]}" else null
    val shape = RoundedCornerShape(16.dp, 16.dp, if (m.me) 6.dp else 16.dp, if (m.me) 16.dp else 6.dp)
    Column(Modifier.width(256.dp).border(1.dp, cs.outline, shape).padding(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (local != null && m.files.size == 1 && PICTURE.containsMatchIn(m.files[0]))
            Picture(local, 720, Modifier.fillMaxWidth().heightIn(max = 256.dp).clip(RoundedCornerShape(12.dp)))
        for (f in m.files.take(5)) Row(Modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(Lucide.File, null, Modifier.size(16.dp), tint = cs.mutedFg)
            Text(f, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (m.files.size > 5) Muted("and ${m.files.size - 5} more", Modifier.padding(horizontal = 4.dp))
        if (!m.me) Btn("Open folder", {
            if (dir == null || !openFolder(ctx, dir)) Model.toast("Files from ${p.name} are saved in Download › Bun Connect › ${p.name}")
        }, kind = Kind.Ghost, icon = Lucide.FolderOpen, height = 32.dp)
    }
}

/** Phone: one conversation, full screen: messages by day, copy, and the message box. */
@Composable
fun Conversation(p: Peer) {
    val m = Model
    val ctx = LocalContext.current
    val msgs = m.chats[p.id] ?: emptyList()
    var text by rememberSaveable(p.id) { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    val list = rememberLazyListState()
    LaunchedEffect(msgs.size, p.id) { if (msgs.isNotEmpty()) list.scrollToItem(msgs.size - 1) }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris -> m.attachPaths(p, uris.map { it.toString() }) }

    fun send() {
        val t = text.trim()
        if (t.isEmpty() || busy) return
        busy = true
        m.act {
            try {
                api("ext_request", "peer" to p.id, "v" to json("op" to "chat", "text" to t))
                m.keepMine(p.id, t)
                text = ""
            } finally {
                busy = false
            }
        }
    }

    fun copy(t: String) {
        ctx.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Message", t))
        m.toast("Copied")
    }

    FullScreen({ m.chat = null }) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            IconBtn(Lucide.ChevronLeft, "Back", { m.chat = null })
            DeviceIcon(p)
            Column(Modifier.weight(1f)) {
                Text(p.name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Status(p)
            }
            if (msgs.isNotEmpty()) IconBtn(Lucide.Trash2, "Delete this chat", { m.clearChat(p) })
        }
        HorizontalDivider(color = cs.outline)
        Box(Modifier.weight(1f).fillMaxWidth()) {
            if (msgs.isEmpty()) Muted("Say hi. Messages stay on your devices.", Modifier.align(Alignment.Center).widthIn(max = 240.dp), size = 14.sp, align = TextAlign.Center)
            LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(horizontal = 12.dp, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                itemsIndexed(msgs) { i, msg ->
                    val day = dayLabel(msg.at)
                    Column(Modifier.fillMaxWidth()) {
                        if (i == 0 || dayLabel(msgs[i - 1].at) != day) Text(
                            day,
                            Modifier.align(Alignment.CenterHorizontally).padding(vertical = 8.dp).clip(CircleShape).background(cs.muted).padding(horizontal = 12.dp, vertical = 2.dp),
                            fontSize = 12.sp, color = cs.mutedFg,
                        )
                        Box(Modifier.fillMaxWidth(0.85f).align(if (msg.me) Alignment.End else Alignment.Start), contentAlignment = if (msg.me) Alignment.BottomEnd else Alignment.BottomStart) {
                        Row(verticalAlignment = Alignment.Bottom) {
                            // Copy and Delete beside the bubble (on its inner side), always shown on a phone.
                            val tools = @Composable {
                                Row(Modifier.padding(bottom = 20.dp)) {
                                    val copyBtn = @Composable { if (msg.text.isNotEmpty()) IconBtn(Lucide.Copy, "Copy message", { copy(msg.text) }, size = 32.dp, iconSize = 16.dp, tint = cs.mutedFg) }
                                    val delBtn = @Composable { if (msg.id != null) IconBtn(Lucide.Trash2, "Delete message", { m.deleteMsg(msg) }, size = 32.dp, iconSize = 16.dp, tint = cs.mutedFg) }
                                    if (msg.me) { delBtn(); copyBtn() } else { copyBtn(); delBtn() }
                                }
                            }
                            if (msg.me) tools()
                            Column(Modifier.weight(1f, fill = false), horizontalAlignment = if (msg.me) Alignment.End else Alignment.Start) {
                                if (msg.files.isNotEmpty()) FileCard(msg, p)
                                if (msg.text.isNotEmpty()) {
                                    val shape = RoundedCornerShape(16.dp, 16.dp, if (msg.me) 6.dp else 16.dp, if (msg.me) 16.dp else 6.dp)
                                    SelectionContainer {
                                        Text(
                                            msg.text,
                                            Modifier.clip(shape).background(if (msg.me) cs.primary else cs.muted).padding(horizontal = 12.dp, vertical = 8.dp),
                                            color = if (msg.me) cs.onPrimary else cs.onSurface, fontSize = 14.sp, lineHeight = 20.sp,
                                        )
                                    }
                                }
                                Text(clock(msg.at), Modifier.padding(start = 4.dp, end = 4.dp, top = 2.dp), fontSize = 11.sp, color = cs.mutedFg)
                            }
                            if (!msg.me) tools()
                        }
                        }
                    }
                }
            }
        }
        HorizontalDivider(color = cs.outline)
        Row(Modifier.fillMaxWidth().padding(12.dp), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            IconBtn(Lucide.Paperclip, "Send files", { pick.launch(arrayOf("*/*")) }, enabled = p.online, shape = CircleShape)
            Field(
                text, { text = it }, Modifier.weight(1f),
                placeholder = if (p.online) "Message ${p.name}" else "${p.name} is offline",
                singleLine = false, maxLines = 5,
                // Enter starts a new line, as in other chat apps (a phone keyboard has no Shift+Enter); the button sends.
                keyboard = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                textStyle = androidx.compose.material3.MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp),
                shape = RoundedCornerShape(22.dp),
            )
            FilledIconButton(
                onClick = { send() },
                enabled = !busy && p.online && text.isNotBlank(),
                colors = IconButtonDefaults.filledIconButtonColors(
                    containerColor = cs.primary,
                    contentColor = cs.onPrimary,
                    disabledContainerColor = cs.surfaceVariant,
                    disabledContentColor = cs.onSurfaceVariant,
                ),
            ) {
                Icon(Lucide.Send, "Send", Modifier.size(20.dp))
            }
        }
    }
}
