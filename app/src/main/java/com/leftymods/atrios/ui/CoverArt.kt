package com.leftymods.atrios.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.ConcurrentHashMap

data class ExtractedAuraColors(val c1: Color, val c2: Color, val c3: Color)

object CoverArtCache {
    private val cache = LruCache<String, ImageBitmap>(160)
    private val colorCache = LruCache<String, ExtractedAuraColors>(160)

    fun get(url: String): ImageBitmap? {
        val key = url.trim()
        return if (key.isBlank()) null else cache.get(key)
    }
    fun getColors(url: String): ExtractedAuraColors? {
        val key = url.trim()
        return if (key.isBlank()) null else colorCache.get(key)
    }

    private fun extractColors(bmp: Bitmap): ExtractedAuraColors {
        val w = bmp.width
        val h = bmp.height
        val stepX = (w / 10).coerceAtLeast(1)
        val stepY = (h / 10).coerceAtLeast(1)
        val hsv = FloatArray(3)
        val picks = mutableListOf<Pair<Float, Int>>()
        var y = stepY / 2
        while (y < h) {
            var x = stepX / 2
            while (x < w) {
                val px = bmp.getPixel(x, y)
                android.graphics.Color.colorToHSV(px, hsv)
                val sat = hsv[1]
                val v = hsv[2]
                if (v > 0.22f) {
                    val score = sat * 1.4f + v * 0.6f
                    picks.add(score to px)
                }
                x += stepX
            }
            y += stepY
        }
        picks.sortByDescending { it.first }
        fun boost(px: Int): Color {
            val arr = FloatArray(3)
            android.graphics.Color.colorToHSV(px, arr)
            arr[1] = arr[1].coerceAtLeast(0.65f)
            arr[2] = arr[2].coerceAtLeast(0.78f)
            return Color(android.graphics.Color.HSVToColor(arr))
        }
        if (picks.isEmpty()) {
            return ExtractedAuraColors(Color(0xFFFFD800), Color(0xFFFF3D00), Color(0xFFFF1C96))
        }
        val first = picks.first().second
        val h1 = FloatArray(3).also { android.graphics.Color.colorToHSV(first, it) }[0]
        val second = picks.firstOrNull {
            val h2 = FloatArray(3).also { a -> android.graphics.Color.colorToHSV(it.second, a) }[0]
            val d = kotlin.math.abs(h1 - h2)
            kotlin.math.min(d, 360f - d) > 38f
        }?.second ?: picks[picks.size / 3].second
        val h2 = FloatArray(3).also { android.graphics.Color.colorToHSV(second, it) }[0]
        val third = picks.firstOrNull {
            val h3 = FloatArray(3).also { a -> android.graphics.Color.colorToHSV(it.second, a) }[0]
            val d1 = kotlin.math.min(kotlin.math.abs(h1 - h3), 360f - kotlin.math.abs(h1 - h3))
            val d2 = kotlin.math.min(kotlin.math.abs(h2 - h3), 360f - kotlin.math.abs(h2 - h3))
            d1 > 32f && d2 > 32f
        }?.second ?: picks[(picks.size * 2) / 3].second
        return ExtractedAuraColors(boost(first), boost(second), boost(third))
    }

    suspend fun load(url: String): ImageBitmap? {
        val key = url.trim()
        if (key.isBlank()) return null
        cache.get(key)?.let { return it }

        val mutex = inFlight.computeIfAbsent(key) { Mutex() }
        return mutex.withLock {
            cache.get(key)?.let { return it }

            val loaded = withContext(Dispatchers.IO) {
                loadOnce(key) ?: run {
                    kotlinx.coroutines.delay(150L)
                    loadOnce(key)
                }
            } ?: return@withLock null

            val imageBitmap = loaded.asImageBitmap()
            runCatching { colorCache.put(key, extractColors(loaded)) }
            cache.put(key, imageBitmap)
            imageBitmap
        }
    }

    private val inFlight = ConcurrentHashMap<String, Mutex>()

    private fun loadOnce(url: String): Bitmap? {
        var conn: HttpURLConnection? = null
        return try {
            conn = (URL(url).openConnection() as HttpURLConnection).apply {
                connectTimeout = 2500
                readTimeout = 4000
                instanceFollowRedirects = true
                setRequestProperty("User-Agent", "AtriOS-Control/1.19")
                setRequestProperty("Accept", "image/*")
                setRequestProperty("Connection", "close")
            }
            if (conn.responseCode !in 200..299) return null
            val bytes = conn.inputStream.use { it.readBytes() }
            if (bytes.isEmpty()) return null

            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            val sampleSize = calculateInSampleSize(bounds, reqWidth = 512, reqHeight = 512)
            BitmapFactory.decodeByteArray(
                bytes,
                0,
                bytes.size,
                BitmapFactory.Options().apply {
                    inSampleSize = sampleSize
                    inPreferredConfig = Bitmap.Config.ARGB_8888
                }
            )
        } catch (_: Exception) {
            null
        } finally {
            conn?.disconnect()
        }
    }

    private fun calculateInSampleSize(options: BitmapFactory.Options, reqWidth: Int, reqHeight: Int): Int {
        val width = options.outWidth
        val height = options.outHeight
        if (width <= 0 || height <= 0 || reqWidth <= 0 || reqHeight <= 0) return 1
        if (width <= reqWidth && height <= reqHeight) return 1

        val halfWidth = width / 2
        val halfHeight = height / 2
        var inSampleSize = 1
        while (halfWidth / inSampleSize >= reqWidth && halfHeight / inSampleSize >= reqHeight) {
            inSampleSize *= 2
        }
        return inSampleSize.coerceAtLeast(1)
    }
}

@Composable
fun AsyncCoverArt(
    url: String,
    shape: Shape,
    modifier: Modifier = Modifier,
    fallbackIcon: ImageVector = Icons.Rounded.MusicNote,
    monochromeIcon: Boolean = false
) {
    var bitmap by remember(url) { mutableStateOf(CoverArtCache.get(url.trim())) }
    LaunchedEffect(url) {
        bitmap = if (url.isNotBlank()) CoverArtCache.load(url) else null
    }
    Box(
        modifier = modifier
            .clip(shape)
            .background(
                if (monochromeIcon) Brush.linearGradient(listOf(Color(0xFF22222A), Color(0xFF141418)))
                else Brush.linearGradient(listOf(Color(0xFF1D2D50), Color(0xFF2B1E4A)))
            ),
        contentAlignment = Alignment.Center
    ) {
        val img = bitmap
        val reducedMotion = rememberReducedMotion()
        Crossfade(
            targetState = img,
            animationSpec = if (reducedMotion) snap() else tween(240),
            label = "coverArt"
        ) { currentImage ->
            if (currentImage != null && !monochromeIcon) {
                Image(
                    bitmap = currentImage,
                    contentDescription = null,
                    contentScale = ContentScale.Crop,
                    modifier = Modifier.fillMaxSize()
                )
            } else {
                Icon(
                    fallbackIcon,
                    contentDescription = null,
                    tint = if (monochromeIcon) Color.White else MaterialTheme.colorScheme.primary.copy(alpha = 0.85f),
                    modifier = Modifier.size(if (monochromeIcon) 28.dp else 22.dp)
                )
            }
        }
    }
}
