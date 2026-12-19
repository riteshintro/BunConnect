package com.buneco.bunconnect

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The byte and text work in Formats.kt, on the PC: ./gradlew testDebugUnitTest */
class FormatsTest {
    @Test
    fun formats() {
        // Typing on the PC: what to delete, then what to type.
        assertEquals(0 to "lo", textDiff("hel", "hello"))
        assertEquals(2 to "p", textDiff("hello", "help"))
        assertEquals(3 to "", textDiff("abc", ""))

        // PDF: A4-wide pages as tall as their pictures, and an xref table that points at each object.
        val pdf = String(jpegPdf(listOf(JpegPage(byteArrayOf(1, 2, 3), 100, 200), JpegPage(byteArrayOf(4), 50, 50))), Charsets.ISO_8859_1)
        assertTrue(pdf.startsWith("%PDF-1.4\n") && pdf.endsWith("%%EOF\n"))
        assertTrue("/MediaBox [0 0 595 1190]" in pdf && "/MediaBox [0 0 595 595]" in pdf)
        pdf.substringAfter("xref\n0 9\n0000000000 65535 f \n").lines().take(8).forEachIndexed { i, l ->
            assertTrue(pdf.startsWith("${i + 1} 0 obj", l.take(10).toInt()))
        }
        assertTrue(pdf.startsWith("xref", pdf.substringAfter("startxref\n").substringBefore("\n").toInt()))

        // H.264: SPS and PPS out of a whole picture, 3- and 4-byte start codes.
        val d = byteArrayOf(0, 0, 0, 1, 0x67, 9, 0, 0, 1, 0x68, 8, 0, 0, 0, 1, 0x65, 7)
        assertEquals(listOf(7, 8, 5), nals(d).map { it.first })
        assertEquals(listOf(0, 0, 0, 1, 0x68, 8), nals(d)[1].second.map { it.toInt() })

        // WAV header for Gemini.
        val w = wav(ByteArray(10), 16000)
        assertEquals(54, w.size)
        assertEquals("RIFFWAVEfmt data", String(w, 0, 4) + String(w, 8, 8) + String(w, 36, 4))
    }
}
