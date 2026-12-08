package com.bandori.pet.live2d

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.view.Surface
import androidx.annotation.Keep
import com.bandori.pet.I18n
import java.io.Closeable
import java.io.IOException
import java.io.InputStream
import kotlin.math.max
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

object NativeLive2D {
    private const val MAX_BACKGROUND_EDGE = 2048

    init {
        System.loadLibrary("bandoripet")
    }

    external fun create(
        surface: Surface,
        width: Int,
        height: Int,
        fpsLimit: Int,
        vsyncEnabled: Boolean,
        renderScale: Float,
    ): Long
    external fun resize(handle: Long, width: Int, height: Int)
    private external fun createModelResources(): Long
    private external fun readModelResource(
        resources: Long,
        path: String,
        size: Int,
        scratch: ByteArray,
        input: ModelResourceInput,
    ): Boolean
    private external fun loadModel(handle: Long, modelPath: String, resources: Long): Boolean
    private external fun releaseModelResources(resources: Long)
    external fun setRenderOptions(handle: Long, fpsLimit: Int, vsyncEnabled: Boolean)
    external fun setPaused(handle: Long, paused: Boolean)
    external fun setRenderScale(handle: Long, scale: Float)
    external fun setFpsDisplayEnabled(handle: Long, enabled: Boolean)
    external fun setTransform(handle: Long, offsetX: Float, offsetY: Float, scale: Float)
    external fun setBackgroundPixels(handle: Long, pixels: IntArray?, width: Int, height: Int)
    external fun touch(handle: Long, x: Float, y: Float)
    external fun lookAt(handle: Long, x: Float, y: Float)
    external fun setCameraFacePose(
        handle: Long,
        hasHead: Boolean,
        yaw: Float,
        pitch: Float,
        roll: Float,
        hasEyes: Boolean,
        eyeX: Float,
        eyeY: Float,
    )
    external fun playAction(handle: Long, tag: String)
    external fun setLipSync(handle: Long, open: Float, form: Float)
    external fun lastError(handle: Long): String
    external fun destroy(handle: Long)

    internal class ModelResources : Closeable {
        private val handle = createModelResources().also { check(it != 0L) }

        fun read(path: String, input: InputStream, size: Long, scratch: ByteArray, checkActive: () -> Unit) {
            require(size in 0..Int.MAX_VALUE.toLong()) { "Invalid asset size: $size" }
            checkActive()
            if (!readModelResource(handle, path, size.toInt(), scratch, ModelResourceInput(input, scratch, checkActive))) {
                throw IOException("Could not read model resource: $path")
            }
        }

        fun submit(renderer: Long, modelPath: String): Boolean = loadModel(renderer, modelPath, handle)

        override fun close() = releaseModelResources(handle)
    }

    private class ModelResourceInput(
        private val input: InputStream,
        private val scratch: ByteArray,
        private val checkActive: () -> Unit,
    ) {
        @Keep
        fun readChunk(count: Int): Int {
            checkActive()
            return input.read(scratch, 0, count)
        }
    }

    suspend fun loadBackground(context: Context, uri: String?): BackgroundPixels? {
        if (uri.isNullOrBlank()) return null
        return withContext(Dispatchers.IO) {
            runCatching {
                val bitmap = decodeBackground(context, Uri.parse(uri))
                try {
                    val pixels = IntArray(bitmap.width * bitmap.height)
                    bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
                    BackgroundPixels(pixels, bitmap.width, bitmap.height)
                } finally {
                    bitmap.recycle()
                }
            }.getOrNull()
        }
    }

    fun setBackground(handle: Long, background: BackgroundPixels?) {
        if (handle == 0L) return
        if (background != null) {
            setBackgroundPixels(handle, background.pixels, background.width, background.height)
        } else {
            setBackgroundPixels(handle, null, 0, 0)
        }
    }

    data class BackgroundPixels(
        val pixels: IntArray,
        val width: Int,
        val height: Int,
    )

    private fun decodeBackground(context: Context, uri: Uri): Bitmap {
        val resolver = context.contentResolver
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
        val sampleSize = computeSampleSize(bounds.outWidth, bounds.outHeight)
        val decodeOptions = BitmapFactory.Options().apply {
            inSampleSize = sampleSize
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }
        val decoded = resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, decodeOptions) }
            ?: error(I18n.t("error_read_background"))
        return scaleToMaxEdge(decoded)
    }

    private fun computeSampleSize(width: Int, height: Int): Int {
        var sampleSize = 1
        var edge = max(width, height)
        while (edge / sampleSize > MAX_BACKGROUND_EDGE) sampleSize *= 2
        return sampleSize
    }

    private fun scaleToMaxEdge(bitmap: Bitmap): Bitmap {
        val edge = max(bitmap.width, bitmap.height)
        if (edge <= MAX_BACKGROUND_EDGE) return bitmap
        val scale = MAX_BACKGROUND_EDGE.toFloat() / edge.toFloat()
        val scaled = Bitmap.createScaledBitmap(
            bitmap,
            (bitmap.width * scale).toInt().coerceAtLeast(1),
            (bitmap.height * scale).toInt().coerceAtLeast(1),
            true,
        )
        bitmap.recycle()
        return scaled
    }
}
