package com.bandori.pet.live2d

import android.content.Context
import com.bandori.pet.data.ZstModelArchive
import com.bandori.pet.data.readAssetBytes
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

object AssetSync {
    suspend fun prepareModel(context: Context, modelAssetPath: String): PreparedModel = withContext(Dispatchers.IO) {
        val root = File(context.filesDir, "live2d_assets")

        val checkActive = { ensureActive() }
        val archive = ZstModelArchive.readModelPrefix(context, modelAssetPath, checkActive)
        if (archive != null) {
            PreparedModel(
                modelPath = archive.modelPath,
                resourcePaths = archive.resources.keys.toTypedArray(),
                resourceBytes = archive.resources.values.toTypedArray(),
            )
        } else {
            val modelDir = modelAssetPath.substringBeforeLast('/')
            val resourceMap = mutableMapOf<String, ByteArray>()
            collectAssetFiles(context, modelDir, File(root, modelDir), resourceMap, checkActive)
            PreparedModel(
                modelPath = File(root, modelAssetPath).absolutePath,
                resourcePaths = resourceMap.keys.toTypedArray(),
                resourceBytes = resourceMap.values.toTypedArray(),
            )
        }
    }

    private fun collectAssetFiles(
        context: Context,
        assetPath: String,
        targetFile: File,
        result: MutableMap<String, ByteArray>,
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
            result[targetFile.absolutePath] = asset.use { it.readAssetBytes(it.available().toLong(), checkActive) }
            return
        }
        for (entry in entries) {
            collectAssetFiles(context, "$assetPath/$entry", File(targetFile, entry), result, checkActive)
        }
    }
}

class PreparedModel(
    val modelPath: String,
    val resourcePaths: Array<String>,
    val resourceBytes: Array<ByteArray>,
)
