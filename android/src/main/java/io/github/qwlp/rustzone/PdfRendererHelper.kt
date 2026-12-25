package io.github.qwlp.rustzone

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import android.util.Log
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Native Android PDF inspection and rasterization using [PdfRenderer].
 *
 * Avoids cross-compiling MuPDF C/C++ for Android while still supporting both native PDFs and
 * Office documents converted to PDF in-process by WordCraft / DeckCraft.
 */
object PdfRendererHelper {

    private var cachedPath: String? = null
    private var cachedLastModified: Long = -1L
    private var cachedPfd: ParcelFileDescriptor? = null
    private var cachedRenderer: PdfRenderer? = null

    private var staging: ByteBuffer? = null

    @Synchronized
    fun closeIfPath(path: String) { if (cachedPath == path) closeCachedLocked() }

    @Synchronized
    fun close() {
        closeCachedLocked()
        staging = null
    }

    private fun closeCachedLocked() {
        try {
            cachedRenderer?.close()
        } catch (_: Throwable) {
        }
        try {
            cachedPfd?.close()
        } catch (_: Throwable) {
        }
        cachedRenderer = null
        cachedPfd = null
        cachedPath = null
        cachedLastModified = -1L
        staging = null
    }

    private fun openOrReuseRendererLocked(path: String): PdfRenderer? {
        val file = File(path)
        if (!file.isFile) return null
        val mtime = file.lastModified()
        val existing = cachedRenderer
        if (existing != null && cachedPath == path && cachedLastModified == mtime) {
            return existing
        }
        closeCachedLocked()
        val pfd = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
        return try {
            val renderer = PdfRenderer(pfd)
            cachedPath = path
            cachedLastModified = mtime
            cachedPfd = pfd
            cachedRenderer = renderer
            renderer
        } catch (t: Throwable) {
            try {
                pfd.close()
            } catch (_: Throwable) {
            }
            throw t
        }
    }

    // Android 15 exposes text runs and link rectangles in PDF page coordinates.
    // Limit each JNI payload independently of the document-wide page budget.
    @Synchronized
    fun pageLayout(path: String, index: Int): String? {
        if (android.os.Build.VERSION.SDK_INT < 35) return null
        return try {
            readLayoutLocked(path, index)
        } catch (t: Throwable) {
            Log.e("RustZonePdf", "pageLayout($index) failed for $path", t)
            closeCachedLocked()
            null
        }
    }

    // textContents holds the page's text but usually no bounds, so ask for each word's box by
    // its character range.
    private fun readWords(page: PdfRenderer.Page): List<Pair<String, android.graphics.RectF>> =
        locateWords(page.textContents.map { it.text }) { start, word ->
            val parts = try {
                page.selectContent(
                    android.graphics.pdf.models.selection.SelectionBoundary(start),
                    android.graphics.pdf.models.selection.SelectionBoundary(start + word.length),
                )?.selectedTextContents
            } catch (_: RuntimeException) {
                // Past the end of the page's text. That's one word lost, not the page.
                null
            }
            // A hyphenated word can cover two lines, in one part or two. Its first box keeps
            // reading order intact.
            if (parts?.joinToString("") { it.text }?.filterNot(Char::isWhitespace) != word) null
            else parts.firstNotNullOfOrNull { part -> part.bounds.firstOrNull { !it.isEmpty } }
        }

    private fun readLayoutLocked(path: String, index: Int): String? {
        val renderer = openOrReuseRendererLocked(path) ?: return null
        if (index < 0 || index >= renderer.pageCount) return null
        return renderer.openPage(index).use { page ->
            val w = page.width.coerceAtLeast(1).toDouble()
            val h = page.height.coerceAtLeast(1).toDouble()
            fun box(r: android.graphics.RectF) = org.json.JSONObject()
                .put("x0", (r.left / w).coerceIn(0.0, 1.0))
                .put("x1", (r.right / w).coerceIn(0.0, 1.0))
                .put("y0", (r.top / h).coerceIn(0.0, 1.0))
                .put("y1", (r.bottom / h).coerceIn(0.0, 1.0))
            val text = org.json.JSONArray()
            for ((word, r) in readWords(page)) text.put(box(r).put("text", word))
            val links = org.json.JSONArray()
            for (link in page.linkContents.take(128)) {
                val uri = link.uri
                if (uri.scheme !in listOf("http", "https") || uri.toString().length > 2048) continue
                for (r in link.bounds.take(4)) {
                    links.put(box(r).put("uri", uri.toString()))
                }
            }
            for (link in page.gotoLinks.take(128)) {
                val dest = link.destination.pageNumber
                if (dest !in 0 until renderer.pageCount) continue
                for (r in link.bounds.take(4)) {
                    links.put(box(r).put("uri", "").put("dest_page", dest))
                }
            }
            org.json.JSONObject().put("aspect", (h / w).coerceIn(0.35, 2.5))
                .put("words", text).put("links", links).toString()
        }
    }

    @Synchronized
    fun inspectAspects(path: String): FloatArray? {
        return try {
            val renderer = openOrReuseRendererLocked(path) ?: return null
            val count = renderer.pageCount
            val aspects = FloatArray(count)
            if (count <= 0) return aspects
            // Opening every page in PdfRenderer parses every page's object tree and can take
            // seconds on large lecture decks. For >6 pages, inspect page 0 (cover) and page 1
            // (body) immediately; individual pages self-correct their aspect when rendered.
            if (count <= 6) {
                for (i in 0 until count) {
                    renderer.openPage(i).use { page ->
                        val w = page.width.coerceAtLeast(1).toFloat()
                        val h = page.height.coerceAtLeast(1).toFloat()
                        aspects[i] = (h / w).coerceIn(0.35f, 2.5f)
                    }
                }
            } else {
                val firstAspect = renderer.openPage(0).use { page ->
                    val w = page.width.coerceAtLeast(1).toFloat()
                    val h = page.height.coerceAtLeast(1).toFloat()
                    (h / w).coerceIn(0.35f, 2.5f)
                }
                val bodyAspect = renderer.openPage(1).use { page ->
                    val w = page.width.coerceAtLeast(1).toFloat()
                    val h = page.height.coerceAtLeast(1).toFloat()
                    (h / w).coerceIn(0.35f, 2.5f)
                }
                aspects[0] = firstAspect
                for (i in 1 until count) {
                    aspects[i] = bodyAspect
                }
            }
            aspects
        } catch (t: Throwable) {
            Log.e("RustZonePdf", "inspectAspects failed for $path", t)
            closeCachedLocked()
            null
        }
    }

    /**
     * Renders [pageIndex] at [targetWidthPx] into a direct [ByteBuffer] prefixed by two 32-bit
     * little-endian integers `(width, height)` followed by tight RGBA8888 pixel bytes.
     *
     * Using a direct [ByteBuffer] avoids allocating a multi-megabyte Java `ByteArray` and lets
     * Rust read directly via `GetDirectBufferAddress` with a single copy into `Pixels`.
     */
    @Synchronized
    fun renderPage(path: String, pageIndex: Int, targetWidthPx: Int): ByteBuffer? {
        return try {
            val renderer = openOrReuseRendererLocked(path) ?: return null
            if (pageIndex < 0 || pageIndex >= renderer.pageCount) return null
            renderer.openPage(pageIndex).use { page ->
                val srcW = page.width.coerceAtLeast(1)
                val srcH = page.height.coerceAtLeast(1)
                val aspect = srcH.toDouble() / srcW
                val dstW = minOf(targetWidthPx.coerceIn(128, 2400),
                    kotlin.math.sqrt(2_750_000.0 / aspect).toInt(),
                    (4096.0 / aspect).toInt()).coerceAtLeast(1)
                val dstH = ((dstW.toLong() * srcH.toLong()) / srcW.toLong())
                    .toInt()
                    .coerceIn(1, 4096)

                val bitmap = Bitmap.createBitmap(dstW, dstH, Bitmap.Config.ARGB_8888)
                try {
                    bitmap.eraseColor(Color.WHITE)
                    page.render(
                        bitmap,
                        null,
                        null,
                        PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY,
                    )

                    val pixelBytes = dstW * dstH * 4
                    val out = staging?.takeIf { it.capacity() >= 8 + pixelBytes }
                        ?: ByteBuffer.allocateDirect(8 + pixelBytes)
                            .order(ByteOrder.LITTLE_ENDIAN).also { staging = it }
                    out.clear()
                    out.putInt(dstW)
                    out.putInt(dstH)
                    bitmap.copyPixelsToBuffer(out)
                    out.rewind()
                    out
                } finally {
                    bitmap.recycle()
                }
            }
        } catch (t: Throwable) {
            Log.e("RustZonePdf", "renderPage($pageIndex, $targetWidthPx) failed for $path", t)
            closeCachedLocked()
            null
        }
    }
}

private val WORD = Regex("\\S+")

/** How far character ranges are searched for a word that isn't where it should be. */
private const val NEAR = 4
private const val FAR = 24

/** Words missed in a row before searching [FAR], and the extra lookups allowed per page. */
private const val LOST = 3
private const val MAX_PROBES = 600

/**
 * Finds the box of each word in a page's text. [boxAt] gives the box of the characters from an
 * offset if they are exactly that word.
 *
 * Offsets can drift from the text by a few characters part way down a page. The drift is
 * followed, since a wrong offset would lose every later word, but only on the evidence of words
 * that couldn't be mistaken for a neighbour. The others are looked for again once one of those
 * has shown where the text went. The lookups are slow, so a page has a limit on
 * them, past which words are only looked for where they should be.
 */
internal fun <T : Any> locateWords(
    blocks: List<String>,
    maxChars: Int = 32000,
    maxWords: Int = 2000,
    boxAt: (Int, String) -> T?,
): List<Pair<String, T>> {
    // Split block by block, so a block's last word isn't joined to the next one's first.
    val text = blocks.joinToString("").take(maxChars)
    val words = ArrayList<Pair<Int, String>>()
    var base = 0
    for (block in blocks) {
        for (match in WORD.findAll(block)) {
            val start = base + match.range.first
            if (start + match.value.length <= text.length) words.add(start to match.value)
        }
        base += block.length
        if (base >= text.length) break
    }

    var drift = 0
    var probes = 0
    var missed = 0
    fun lookAt(start: Int, word: String) = if (start < 0) null else boxAt(start, word)
    fun drifted(start: Int, word: String, from: Int, reach: Int): T? {
        for (step in from..reach) {
            for (by in intArrayOf(-step, step)) {
                if (++probes > MAX_PROBES) return null
                val box = lookAt(start + drift + by, word) ?: continue
                drift += by
                return box
            }
        }
        return null
    }
    fun alone(start: Int, word: String, reach: Int): Boolean {
        val near = text.substring(
            (start - reach).coerceAtLeast(0),
            (start + word.length + reach).coerceAtMost(text.length),
        )
        return near.indexOf(word) == near.lastIndexOf(word)
    }

    val boxes = arrayOfNulls<Any>(words.size)
    var count = 0
    // The first word that may have been missed because of the latest shift.
    var unsure = 0
    for ((at, entry) in words.withIndex()) {
        if (count >= maxWords) break
        val (start, word) = entry
        val before = drift
        var box = lookAt(start + drift, word)
        if (box == null && word.length > 1 && alone(start, word, NEAR)) {
            box = drifted(start, word, 1, NEAR)
            if (box == null && missed >= LOST && word.length > 3 && alone(start, word, FAR)) {
                box = drifted(start, word, NEAR + 1, FAR)
            }
        }
        if (box == null) {
            missed++
            continue
        }
        missed = 0
        boxes[at] = box
        count++
        if (drift != before) {
            for (back in unsure until at) {
                if (boxes[back] != null || ++probes > MAX_PROBES) continue
                boxes[back] = lookAt(words[back].first + drift, words[back].second) ?: continue
                count++
            }
            unsure = at + 1
        }
    }
    @Suppress("UNCHECKED_CAST")
    return words.indices.mapNotNull { at -> boxes[at]?.let { words[at].second to it as T } }
}
