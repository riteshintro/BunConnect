package com.buneco.bunconnect

import android.app.Notification
import android.app.RemoteInput
import android.content.Intent
import android.os.Bundle
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import org.json.JSONObject

/**
 * Passes new notifications to the Rust side, which forwards them only to paired PCs the user
 * allowed ("Mirror notifications"). Also what lets us read media sessions and send replies.
 */
class BuncNotifs : NotificationListenerService() {
    companion object {
        @Volatile private var me: BuncNotifs? = null

        fun reply(key: String, text: String): Any? {
            val s = me ?: throw Exception("Notification access is off on the phone")
            val sbn = s.getActiveNotifications(arrayOf(key))?.firstOrNull() ?: throw Exception("That notification is gone")
            val action = sbn.notification.actions?.firstOrNull { !it.remoteInputs.isNullOrEmpty() }
                ?: throw Exception("This notification can't be answered")
            val results = Bundle()
            action.remoteInputs.forEach { results.putCharSequence(it.resultKey, text) }
            val intent = Intent()
            RemoteInput.addResultsToIntent(action.remoteInputs, intent, results)
            action.actionIntent.send(s, 0, intent)
            return null
        }
    }

    override fun onListenerConnected() { me = this }
    override fun onListenerDisconnected() { me = null }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        val n = sbn.notification
        if (sbn.packageName == packageName || sbn.isOngoing || n.flags and Notification.FLAG_GROUP_SUMMARY != 0) return
        val e = n.extras
        val title = e.getCharSequence(Notification.EXTRA_TITLE)?.toString() ?: ""
        val text = (e.getCharSequence(Notification.EXTRA_BIG_TEXT) ?: e.getCharSequence(Notification.EXTRA_TEXT))?.toString() ?: ""
        if (title.isBlank() && text.isBlank()) return
        val canReply = n.actions?.any { !it.remoteInputs.isNullOrEmpty() } == true
        Bunc.fromAndroid(JSONObject()
            .put("op", "notif")
            .put("key", sbn.key)
            .put("pkg", sbn.packageName)
            .put("app", Bunc.label(sbn.packageName))
            .put("title", title.take(200))
            .put("text", text.take(1000))
            .put("reply", canReply)
            .put("when", sbn.postTime)
            .toString())
    }
}
