package com.buneco.bunconnect

import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.roundToInt

// Plain byte and text work, no Android: FormatsTest checks it on the PC.

/** What changed from `prev` to `v` in a text box: how many characters went at the end, then what came. */
fun textDiff(prev: String, v: String): Pair<Int, String> {
    var i = 0
    while (i < prev.length && i < v.length && prev[i] == v[i]) i++
    return (prev.length - i) to v.substring(i)
}

class JpegPage(val jpeg: ByteArray, val w: Int, val h: Int)

/** A PDF with one JPEG picture per page, each page A4-wide and as tall as its picture. */
fun jpegPdf(pages: List<JpegPage>): ByteArray {
    val out = ByteArrayOutputStream()
    val n = pages.size
    val size = 3 + 3 * n
    val offsets = IntArray(size)
    fun push(s: String) = out.write(s.toByteArray(Charsets.ISO_8859_1))
    fun obj(i: Int, dict: String, stream: ByteArray? = null) {
        offsets[i] = out.size()
        push("$i 0 obj\n$dict\n")
        if (stream != null) {
            push("stream\n")
            out.write(stream)
            push("\nendstream\n")
        }
        push("endobj\n")
    }

    push("%PDF-1.4\n")
    // Objects: 1 catalog, 2 page list, then per page: page, its drawing, its picture.
    obj(1, "<< /Type /Catalog /Pages 2 0 R >>")
    obj(2, "<< /Type /Pages /Count $n /Kids [${(0 until n).joinToString(" ") { "${3 + 3 * it} 0 R" }}] >>")
    pages.forEachIndexed { i, p ->
        val page = 3 + 3 * i
        val w = 595 // A4 width in points
        val h = (w.toDouble() * p.h / p.w).roundToInt()
        val ops = "q $w 0 0 $h 0 0 cm /Im Do Q".toByteArray(Charsets.ISO_8859_1)
        obj(page, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 $w $h] /Resources << /XObject << /Im ${page + 2} 0 R >> >> /Contents ${page + 1} 0 R >>")
        obj(page + 1, "<< /Length ${ops.size} >>", ops)
        obj(page + 2, "<< /Type /XObject /Subtype /Image /Width ${p.w} /Height ${p.h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${p.jpeg.size} >>", p.jpeg)
    }
    val xref = out.size()
    push("xref\n0 $size\n0000000000 65535 f \n" + (1 until size).joinToString("") { "${offsets[it].toString().padStart(10, '0')} 00000 n \n" })
    push("trailer\n<< /Size $size /Root 1 0 R >>\nstartxref\n$xref\n%%EOF\n")
    return out.toByteArray()
}

/** 16-bit mono WAV (little-endian samples in `pcm`), a format Gemini takes. */
fun wav(pcm: ByteArray, rate: Int): ByteArray {
    val b = ByteBuffer.allocate(44 + pcm.size).order(ByteOrder.LITTLE_ENDIAN)
    b.put("RIFF".toByteArray()).putInt(36 + pcm.size).put("WAVEfmt ".toByteArray())
    b.putInt(16).putShort(1).putShort(1).putInt(rate).putInt(rate * 2).putShort(2).putShort(16) // PCM, mono
    b.put("data".toByteArray()).putInt(pcm.size).put(pcm)
    return b.array()
}

/** H.264 NAL units in Annex-B data: their type, and their bytes with a 4-byte start code. */
fun nals(d: ByteArray): List<Pair<Int, ByteArray>> {
    val starts = mutableListOf<Int>() // first byte after each 00 00 01
    var i = 0
    while (i + 3 <= d.size) {
        if (d[i] == 0.toByte() && d[i + 1] == 0.toByte() && d[i + 2] == 1.toByte()) {
            starts += i + 3
            i += 3
        } else i++
    }
    return starts.mapIndexed { n, s ->
        var end = if (n + 1 < starts.size) starts[n + 1] - 3 else d.size
        while (end > s && n + 1 < starts.size && d[end - 1] == 0.toByte()) end-- // the next one has a 4-byte start code
        (d[s].toInt() and 0x1f) to (byteArrayOf(0, 0, 0, 1) + d.copyOfRange(s, end))
    }
}
