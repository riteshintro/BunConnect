package com.buneco.bunconnect

import android.content.Context
import android.os.SystemClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

// ---------------------------------------------------------------- what the core sends (apps/app/src/lib/api.ts)

data class Info(val id: String, val name: String, val platform: String, val downloadDir: String)

data class Peer(
    val id: String, val name: String, val platform: String, val online: Boolean,
    val autoAccept: Boolean, val allow: List<String>, val unpaired: Boolean,
) {
    val phone get() = platform == "android" || platform == "ios"
}

data class Transfer(
    val job: Long, val peer: String, val peerName: String, val incoming: Boolean, val label: String,
    val count: Int, val total: Long, val done: Long, val state: String, val error: String?,
    val dir: String?, val path: String?, val speed: Double = 0.0,
) {
    val finished get() = state == "done" || state == "failed" || state == "declined" || state == "cancelled"
}

/** A finished transfer, kept on this device so the Files screen can show past sharing. */
data class HistoryItem(
    val job: Long, val peer: String, val peerName: String, val incoming: Boolean, val label: String,
    val count: Int, val total: Long, val state: String, val error: String?, val dir: String?, val path: String?, val at: Long,
)

/** `files`: names of files sent along (they travel as a normal transfer); `path`: a local copy to preview. */
data class ChatMsg(val id: Long?, val me: Boolean, val text: String, val at: Long, val files: List<String>, val path: String?)

data class Share(val uris: List<String>, val text: String)
data class PairAsk(val id: String, val name: String, val code: String)
data class Snack(val text: String, val long: Boolean, val action: String?, val onAction: (() -> Unit)?)

fun JSONObject.str(k: String): String? = if (has(k) && !isNull(k)) getString(k) else null
fun JSONArray?.strings(): List<String> = if (this == null) emptyList() else List(length()) { getString(it) }
fun JSONArray?.objects(): List<JSONObject> = if (this == null) emptyList() else List(length()) { getJSONObject(it) }

/** {"k": v, ...}; lists become arrays, null becomes JSON null. */
fun json(vararg kv: Pair<String, Any?>) = JSONObject().apply {
    for ((k, v) in kv) put(k, if (v is List<*>) JSONArray(v) else v ?: JSONObject.NULL)
}

fun peerOf(o: JSONObject) = Peer(
    o.getString("id"), o.getString("name"), o.optString("platform"), o.optBoolean("online"),
    o.optBoolean("auto_accept"), o.optJSONArray("allow").strings(), o.optBoolean("unpaired"),
)

fun transferOf(o: JSONObject) = Transfer(
    o.getLong("job"), o.getString("peer"), o.optString("peer_name"), o.optBoolean("incoming"), o.optString("label"),
    o.optInt("count"), o.optLong("total"), o.optLong("done"), o.optString("state"), o.str("error"), o.str("dir"), o.str("path"),
)

fun msgOf(o: JSONObject) = ChatMsg(
    if (o.has("id") && !o.isNull("id")) o.getLong("id") else null, o.optBoolean("me"), o.optString("text"),
    o.optLong("at", System.currentTimeMillis()), o.optJSONArray("files").strings(), o.str("path"),
)

/** A command of the core (api.ts names); `args` as "name" to value. Throws its error. */
suspend fun api(cmd: String, vararg args: Pair<String, Any?>): Any? = Bunc.call(cmd, json(*args))

/** A phone-only Kotlin op (Bunc.kt), off the main thread: some wait for the user or the network. */
suspend fun android(vararg args: Pair<String, Any?>): Any? = withContext(Dispatchers.IO) { Bunc.op(json(*args)) }

/** Messages to a PC's remote features, one at a time so clicks can't overtake moves. What's queued
 *  still goes after close(). Any thread. */
class Sender(private val peer: String) {
    private val q = Channel<JSONObject>(Channel.UNLIMITED)

    init {
        Model.scope.launch {
            for (v in q) runCatching { api("ext_send", "peer" to peer, "v" to v) }
        }
    }

    fun send(vararg kv: Pair<String, Any?>) {
        q.trySend(json(*kv))
    }

    fun close() {
        q.close()
    }
}

/** A Sender for as long as the calling screen shows. */
@Composable
fun rememberSender(peer: String): Sender {
    val s = remember(peer) { Sender(peer) }
    DisposableEffect(s) { onDispose { s.close() } }
    return s
}

// ---------------------------------------------------------------- the app's state (App.tsx, phone side)

/** Everything the screens show, kept for the whole process: events keep it current even while no
 *  screen is open (the background service runs the core). Main thread only. */
object Model {
    val scope = MainScope()
    private val app get() = Bunc.app
    val prefs get() = app.getSharedPreferences("bunc", Context.MODE_PRIVATE)

    var info by mutableStateOf<Info?>(null)
    var peers by mutableStateOf(emptyList<Peer>())
    /** Newest first. */
    var transfers by mutableStateOf(emptyList<Transfer>())
    // Loaded at once: events can finish transfers while no screen is open (the background service).
    var history by mutableStateOf(loadHistory())
    var chats by mutableStateOf(emptyMap<String, List<ChatMsg>>())
    var unread by mutableStateOf(emptyMap<String, Int>())
    /** A paired device wants a permission: (peer, what). */
    var asks by mutableStateOf(emptyList<Pair<String, String>>())
    var pairAsks by mutableStateOf(emptyList<PairAsk>())
    var share by mutableStateOf<Share?>(null)
    /** The PC whose sound plays here. */
    var listening by mutableStateOf<String?>(null)
    /** A newer version on GitHub, offered at the top. */
    var update by mutableStateOf<String?>(null)
    var theme by mutableStateOf(prefs.getString("theme", "system") ?: "system")
    var bg by mutableStateOf<Boolean?>(prefs.getBoolean("bg", true))
    var ask by mutableStateOf<Ask?>(null)
    val toasts = MutableSharedFlow<Snack>(extraBufferCapacity = 16)

    // What's open, newest on top (the React app's full-screen views and dialogs).
    var openDev by mutableStateOf<String?>(null)
    /** The device whose own settings are open (behind the row at the end of its screen). */
    var devSettings by mutableStateOf<String?>(null)
    var filesFor by mutableStateOf<String?>(null)
    var chat by mutableStateOf<String?>(null)
    var remote by mutableStateOf<Pair<String, String?>?>(null)
    var pcFilesFor by mutableStateOf<String?>(null)
    var docFor by mutableStateOf<String?>(null)
    var screenFor by mutableStateOf<String?>(null)
    /** The PC this device is a second screen of. */
    var secondFor by mutableStateOf<String?>(null)
    var powerFor by mutableStateOf<String?>(null)
    var clipFor by mutableStateOf<String?>(null)
    var clipText by mutableStateOf("")
    var settingsOpen by mutableStateOf(false)
    var pairOpen by mutableStateOf(false)
    var webOpen by mutableStateOf(false)

    fun peer(id: String?) = peers.firstOrNull { it.id == id }

    /** The PC sends one video at a time: the second screen's, or its own screen's. */
    fun openSecond(id: String) {
        screenFor = null
        secondFor = id
    }

    fun toast(text: String, long: Boolean = false, action: String? = null, onAction: (() -> Unit)? = null) {
        toasts.tryEmit(Snack(text, long, action, onAction))
    }

    /** Run `f` now; an error it throws becomes a toast. */
    fun act(f: suspend CoroutineScope.() -> Unit) = scope.launch {
        try {
            f()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            toast(e.message ?: e.javaClass.simpleName)
        }
    }

    class Ask(val title: String?, val text: String, val ok: String, val cancel: String, val danger: Boolean) {
        val result = CompletableDeferred<Boolean>()
        fun answer(yes: Boolean) {
            ask = null
            result.complete(yes)
        }
    }

    /** A yes/no question (Tauri's ask() in the React app). */
    suspend fun ask(text: String, title: String? = null, ok: String = "Yes", cancel: String = "No", danger: Boolean = false): Boolean {
        val a = Ask(title, text, ok, cancel, danger)
        ask?.answer(false)
        ask = a
        return a.result.await()
    }

    // ------------------------------------------------------------ start

    private var started = false

    /** Start the core (unless the background service already did) and load what the screens show. */
    fun start() {
        if (started) return
        started = true

        scope.launch {
            val dir = app.dataDir.absolutePath
            while (info == null) {
                withContext(Dispatchers.IO) { Bunc.startCore(dir) }
                try {
                    info = infoOf(api("info") as JSONObject)
                } catch (e: Exception) {
                    delay(2000) // "Bun Connect is still starting", or it failed: try again
                }
            }
            act { peers = (api("peers") as JSONArray).objects().map(::peerOf) }
            act { chats = (api("chat_recent", "limit" to SHOWN) as JSONObject).let { o -> o.keys().asSequence().associateWith { k -> o.getJSONArray(k).objects().map(::msgOf) } } }
            act { takeShare() }
            // Updates from GitHub: a minute after start, then every 6 hours.
            launch {
                delay(60_000)
                while (true) {
                    if (prefs.getBoolean("autoUpdate", true)) try {
                        update = (android("op" to "update", "step" to "check") as? JSONObject)?.getString("version")
                    } catch (_: Exception) {
                    }
                    delay(6 * 3600_000L)
                }
            }
        }
    }

    fun infoOf(o: JSONObject) = Info(o.getString("id"), o.getString("name"), o.optString("platform"), o.optString("download_dir"))

    suspend fun reloadInfo() {
        info = infoOf(api("info") as JSONObject)
    }

    private suspend fun takeShare() {
        (api("take_share") as? JSONObject)?.let { share = Share(it.optJSONArray("uris").strings(), it.optString("text")) }
    }

    // ------------------------------------------------------------ core events

    fun onEvent(e: JSONObject) {
        when (e.optString("type")) {
            "peers" -> peers = e.getJSONArray("peers").objects().map(::peerOf)
            "share" -> act { takeShare() }
            "ask" -> {
                val a = e.getString("peer") to e.getString("what")
                if (a !in asks) asks = asks + a
            }
            "pair_ask" -> {
                val a = PairAsk(e.getString("id"), e.getString("name"), e.getString("code"))
                pairAsks = pairAsks.filter { it.id != a.id } + a
                // The other device gives up after a minute; so do we.
                scope.launch {
                    delay(60_000)
                    pairAsks = pairAsks.filter { it.id != a.id }
                }
            }
            "chat_del" -> chats = e.str("peer")?.let { chats - it }
                ?: e.optLong("id").let { id -> chats.mapValues { (_, l) -> l.filter { it.id != id } } }
            "chat_me" -> {
                // Sent from here: answered, so read.
                val p = e.getString("peer")
                unread = unread + (p to 0)
                addMsg(p, msgOf(e.getJSONObject("msg")))
            }
            "chat" -> {
                val p = e.getString("peer")
                val files = e.optJSONArray("files").strings()
                val text = e.optString("text")
                val id = if (e.has("id") && !e.isNull("id")) e.getLong("id") else null
                addMsg(p, ChatMsg(id, false, text, e.optLong("at", System.currentTimeMillis()), files, null))
                if (chat != p) {
                    unread = unread + (p to (unread[p] ?: 0) + 1)
                    val name = peer(p)?.name ?: "Message"
                    val desc = text.ifEmpty { "Sending you ${plural(files.size, "file")}" }
                    toast("$name\n${desc.take(140)}", action = "Reply") { openChat(p) }
                }
            }
            "stream" -> if (e.optString("what") == "listen" && !e.optBoolean("on")) {
                if (listening == e.optString("peer")) listening = null
                e.str("err")?.let { toast("PC sound: $it") }
            }
            "display_closed" -> if (secondFor == e.optString("peer")) {
                secondFor = null
                toast("The second screen was stopped on ${peer(e.optString("peer"))?.name ?: "the PC"}.")
            }
            "transfer" -> onTransfer(transferOf(e))
        }
    }

    private const val SHOWN = 500

    private fun addMsg(peer: String, m: ChatMsg) {
        chats = chats + (peer to ((chats[peer] ?: emptyList()) + m).takeLast(SHOWN))
    }

    private class Last(val state: String, val done: Long, val at: Long, val speed: Double)
    private val last = HashMap<Long, Last>()

    private fun onTransfer(t0: Transfer) {
        val prev = last[t0.job]
        val now = SystemClock.elapsedRealtime()
        var speed = prev?.speed ?: 0.0
        if (prev != null && t0.state == "active" && now > prev.at) {
            val inst = (t0.done - prev.done) * 1000.0 / (now - prev.at)
            speed = if (speed != 0.0) speed * 0.7 + inst * 0.3 else inst // smooth the jumpy instant rate
        }
        last[t0.job] = Last(t0.state, t0.done, now, speed)
        val t = t0.copy(speed = speed)
        if (prev?.state != t.state) notify(t)
        if (t.finished) {
            // Done one way or another: it moves from "in progress" to the history.
            addHistory(t)
            transfers = transfers.filter { it.job != t.job }
            return
        }
        transfers = if (transfers.any { it.job == t.job }) transfers.map { if (it.job == t.job) t else it } else listOf(t) + transfers
    }

    private fun notify(t: Transfer) {
        val who = t.peerName
        when {
            t.state == "done" -> toast(if (t.incoming) "Received ${t.label} from $who" else "Sent ${t.label} to $who")
            t.state == "failed" -> toast("${t.label}: ${t.error ?: "failed"}")
            t.state == "declined" && !t.incoming -> toast("$who declined ${t.label}")
        }
    }

    // ------------------------------------------------------------ file history (history.json)

    private const val KEEP = 500
    private val historyFile get() = File(app.filesDir, "history.json")

    private fun loadHistory(): List<HistoryItem> = try {
        JSONArray(historyFile.readText()).objects().map {
            HistoryItem(
                it.getLong("job"), it.getString("peer"), it.optString("peer_name"), it.optBoolean("incoming"), it.optString("label"),
                it.optInt("count"), it.optLong("total"), it.optString("state"), it.str("error"), it.str("dir"), it.str("path"), it.optLong("at"),
            )
        }
    } catch (_: Exception) {
        emptyList()
    }

    fun saveHistory(list: List<HistoryItem>) {
        history = list.take(KEEP)
        val a = JSONArray()
        for (h in history) a.put(
            json(
                "job" to h.job, "peer" to h.peer, "peer_name" to h.peerName, "incoming" to h.incoming, "label" to h.label,
                "count" to h.count, "total" to h.total, "state" to h.state, "error" to h.error, "dir" to h.dir, "path" to h.path, "at" to h.at,
            ),
        )
        historyFile.writeText(a.toString())
    }

    private fun addHistory(t: Transfer) {
        if (history.any { it.job == t.job }) return
        saveHistory(listOf(HistoryItem(t.job, t.peer, t.peerName, t.incoming, t.label, t.count, t.total, t.state, t.error, t.dir, t.path, System.currentTimeMillis())) + history)
    }

    // ------------------------------------------------------------ actions (App.tsx)

    /** A device's conversation, full screen. */
    fun openChat(id: String) {
        chat = id
        unread = unread + (id to 0)
    }

    fun sendTo(p: Peer, paths: List<String>) {
        if (paths.isEmpty()) return
        act { api("send", "peer" to p.id, "paths" to paths) }
    }

    /** Keep a message sent from here (it then shows up through the `chat_me` event). */
    fun keepMine(peer: String, text: String, files: List<String> = emptyList(), path: String? = null) = act {
        val m = json("me" to true, "text" to text, "at" to System.currentTimeMillis())
        if (files.isNotEmpty()) m.put("files", JSONArray(files))
        if (path != null) m.put("path", path)
        api("chat_add", "peer" to peer, "msg" to m)
    }

    /** Chat: send files and show them in the conversation. */
    fun attachPaths(p: Peer, list: List<String>) {
        if (list.isEmpty()) return
        act {
            val files = (api("item_names", "paths" to list) as JSONArray).strings()
            api("send", "peer" to p.id, "paths" to list)
            api("ext_request", "peer" to p.id, "v" to json("op" to "chat", "text" to "", "files" to files))
            keepMine(p.id, "", files, if (list.size == 1) list[0] else null)
        }
    }

    /** Allow/deny a paired device something, and get the Android access it needs. */
    fun setPerm(p: Peer, what: String, on: Boolean) = act {
        api("set_allow", "id" to p.id, "what" to what, "on" to on)
        if (!on) return@act
        val st = android("op" to "status") as JSONObject
        if (what == "notifs" && !st.optBoolean("notif_access")) {
            toast("Turn on notification access for Bun Connect. If Android says it's restricted: App info → ⋮ → Allow restricted settings.", long = true)
            android("op" to "notif_settings")
        }
        if (what == "photos" && !st.optBoolean("photos")) android("op" to "ask_photos")
    }

    fun toggleListen(p: Peer) = act {
        val on = listening != p.id
        api("listen", "peer" to p.id, "on" to on)
        listening = if (on) p.id else null
    }

    fun forget(p: Peer) = act {
        if (ask("Remove ${p.name}? You will need to pair it again to reconnect.", danger = true)) api("forget", "id" to p.id)
    }

    fun answer(t: Transfer, accept: Boolean, always: Boolean = false) = act {
        if (accept && always) api("set_auto_accept", "id" to t.peer, "on" to true)
        api("respond", "peer" to t.peer, "job" to t.job, "accept" to accept)
    }

    fun clearChat(p: Peer) = act {
        if (ask("Delete this chat with ${p.name}? This only clears it on this device.", danger = true)) {
            try {
                api("chat_clear", "peer" to p.id) // shows up as `chat_del`
            } finally {
                chat = null
            }
        }
    }

    fun deleteMsg(m: ChatMsg) = act {
        val id = m.id ?: return@act
        if (ask("Delete this message from the chat?", "Delete", "Delete", "Cancel", danger = true)) api("chat_delete", "id" to id)
    }

    fun deleteHistory(h: HistoryItem) = act {
        if (ask("Delete this entry from the history?", "Delete", "Delete", "Cancel", danger = true)) saveHistory(history.filter { it != h })
    }

    fun clearHistory() = act {
        if (ask("Clear the file history on this device? The files themselves stay where they are.", danger = true)) saveHistory(emptyList())
    }

    fun saveTheme(t: String) {
        theme = t
        prefs.edit().putString("theme", t).apply()
    }
}
