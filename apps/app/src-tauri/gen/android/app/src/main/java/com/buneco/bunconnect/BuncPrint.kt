package com.buneco.bunconnect

import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.print.PrintAttributes
import android.print.PrinterCapabilitiesInfo
import android.print.PrinterId
import android.print.PrinterInfo
import android.printservice.PrintJob
import android.printservice.PrintService
import android.printservice.PrinterDiscoverySession
import android.widget.Toast
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import kotlin.concurrent.thread

/**
 * "Bun Connect" in Android's print dialog: lists the printers of paired PCs and sends the
 * job's PDF to the PC, which prints it. The user turns it on once in Settings > Printing.
 */
class BuncPrint : PrintService() {
    companion object {
        private val main = Handler(Looper.getMainLooper())
        private var session: Session? = null
        private val jobs = HashMap<String, PrintJob>()

        /** Rust found these printers: [{peer, pc, name, default}]. */
        fun found(list: JSONArray, errs: JSONArray) = main.post {
            val s = session ?: return@post
            val out = (0 until list.length()).map { i ->
                val p = list.getJSONObject(i)
                val id = s.svc.generatePrinterId(p.getString("peer") + "\n" + p.getString("name"))
                PrinterInfo.Builder(id, p.getString("name"), PrinterInfo.STATUS_IDLE)
                    .setDescription("on " + p.getString("pc"))
                    .setCapabilities(caps(id))
                    .build()
            }
            s.addPrinters(out)
            if (errs.length() > 0) Toast.makeText(s.svc, errs.getString(0), Toast.LENGTH_LONG).show()
        }

        fun done(job: String, err: String?) = main.post {
            val j = jobs.remove(job) ?: return@post
            if (err == null) j.complete() else j.fail(err)
        }

        // ponytail: fixed paper sizes; the PC scales each page to fit the real printer's paper.
        private fun caps(id: PrinterId) = PrinterCapabilitiesInfo.Builder(id)
            .addMediaSize(PrintAttributes.MediaSize.ISO_A4, true)
            .addMediaSize(PrintAttributes.MediaSize.NA_LETTER, false)
            .addMediaSize(PrintAttributes.MediaSize.NA_LEGAL, false)
            .addResolution(PrintAttributes.Resolution("300", "300 dpi", 300, 300), true)
            .setColorModes(PrintAttributes.COLOR_MODE_COLOR or PrintAttributes.COLOR_MODE_MONOCHROME, PrintAttributes.COLOR_MODE_COLOR)
            .setMinMargins(PrintAttributes.Margins.NO_MARGINS)
            .build()
    }

    override fun onCreatePrinterDiscoverySession(): PrinterDiscoverySession = Session(this).also { session = it }

    override fun onRequestCancelPrintJob(job: PrintJob) {
        jobs.remove(job.id.toString())
        job.cancel()
    }

    override fun onPrintJobQueued(job: PrintJob) {
        val info = job.info
        val parts = info.printerId?.localId?.split("\n", limit = 2)
        val fd: ParcelFileDescriptor? = job.document.data
        if (parts?.size != 2 || fd == null) {
            job.fail("Pick a printer from a paired PC")
            return
        }
        job.start()
        val id = job.id.toString()
        jobs[id] = job
        thread {
            try {
                val file = File(cacheDir, "print-${System.nanoTime()}.pdf")
                ParcelFileDescriptor.AutoCloseInputStream(fd).use { i -> file.outputStream().use { i.copyTo(it) } }
                Bunc.fromAndroid(JSONObject()
                    .put("op", "print")
                    .put("job", id)
                    .put("peer", parts[0])
                    .put("printer", parts[1])
                    .put("copies", info.copies)
                    .put("path", file.path)
                    .toString())
            } catch (e: Exception) {
                done(id, e.message ?: "Could not read the document")
            }
        }
    }

    class Session(val svc: BuncPrint) : PrinterDiscoverySession() {
        override fun onStartPrinterDiscovery(priorityList: MutableList<PrinterId>) {
            // The link to the PCs runs in the background service; start it if printing woke us up.
            Bunc.attachContext(svc)
            BuncService.start(svc)
            android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({ Bunc.fromAndroid("""{"op":"printers"}""") }, 1500)
        }
        override fun onStopPrinterDiscovery() {}
        override fun onValidatePrinters(printerIds: MutableList<PrinterId>) {}
        override fun onStartPrinterStateTracking(printerId: PrinterId) {}
        override fun onStopPrinterStateTracking(printerId: PrinterId) {}
        override fun onDestroy() {
            if (session === this) session = null
        }
    }
}
