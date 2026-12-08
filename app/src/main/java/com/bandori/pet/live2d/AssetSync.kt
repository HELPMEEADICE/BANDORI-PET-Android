package com.bandori.pet.live2d

import android.content.Context
import com.bandori.pet.data.ARCHIVE_CHUNK_SIZE
import com.bandori.pet.data.ZstModelArchive
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

internal object AssetSync {
    suspend fun withPreparedModel(
        context: Context,
        modelAssetPath: String,
        onPrepared: (PreparedModel) -> Unit,
    ) {
        withContext(Dispatchers.IO) {
            val checkActive = { ensureActive() }
            NativeLive2D.ModelResources().use { resources ->
                val archived = ZstModelArchive.visitModelEntries(context, modelAssetPath, checkActive) { path, input, size, scratch ->
                    resources.read(path, input, size, scratch, checkActive)
                }
                val modelPath = archived ?: run {
                    val root = File(context.filesDir, "live2d_assets")
                    val modelDir = modelAssetPath.substringBeforeLast('/')
                    collectAssetFiles(context, modelDir, File(root, modelDir), resources, ByteArray(ARCHIVE_CHUNK_SIZE), checkActive)
                    File(root, modelAssetPath).absolutePath
                }
                // Keep the native owner in this scope until the main-thread handoff,
                // so cancellation at either dispatcher releases unsubmitted data.
                withContext(Dispatchers.Main.immediate) { onPrepared(PreparedModel(modelPath, resources)) }
            }
        }
    }

    private fun collectAssetFiles(
        context: Context,
        assetPath: String,
        targetFile: File,
        resources: NativeLive2D.ModelResources,
        scratch: ByteArray,
        checkActive: () -> Unit,
    ) {
        checkActive()
        val entries = context.assets.list(assetPath)
        if (entries.isNullOrEmpty()) {
            val asset = try {
                context.assets.open(assetPath)
            } catch (_: IOException) {
                return
            }
            // AssetInputStream.available() reports the number of bytes remaining in the APK asset.
            asset.use { resources.read(targetFile.absolutePath, it, it.available().toLong(), scratch, checkActive) }
            return
        }
        for (entry in entries) {
            collectAssetFiles(context, "$assetPath/$entry", File(targetFile, entry), resources, scratch, checkActive)
        }
    }
}

internal class PreparedModel(
    private val modelPath: String,
    private val resources: NativeLive2D.ModelResources,
) {
    fun loadInto(handle: Long): Boolean = resources.submit(handle, modelPath)
}
