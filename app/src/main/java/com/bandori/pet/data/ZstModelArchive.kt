package com.bandori.pet.data

import android.content.Context
import com.bandori.pet.I18n
import com.github.luben.zstd.ZstdInputStream
import java.io.EOFException
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

object ZstModelArchive {
    private const val INDEX_MEMBER = ".bandori_zst_index.json"
    private const val LOGICAL_MODELS_ROOT = "models/"
    private const val VIRTUAL_ROOT = "archive://"
    private const val INDEX_CACHE_MAX_ENTRIES = 8
    private val indexCache = object : LinkedHashMap<String, Set<String>>(INDEX_CACHE_MAX_ENTRIES, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Set<String>>?): Boolean = size > INDEX_CACHE_MAX_ENTRIES
    }

    fun assetExists(context: Context, logicalPath: String): Boolean = resolve(context, logicalPath) != null

    fun readLogicalPath(context: Context, logicalPath: String, checkActive: () -> Unit = {}): ByteArray? {
        val resolved = resolve(context, logicalPath, checkActive) ?: return null
        return readEntries(context, resolved.archiveAssetPath, mutableSetOf(resolved.innerPath), checkActive)[resolved.virtualPath]
    }

    fun listCharacters(context: Context): List<String> = runCatching {
        val bundledCharacters = context.assets.list(LOGICAL_MODELS_ROOT.trimEnd('/')).orEmpty()
            .mapNotNull { entry -> entry.takeIf { it.endsWith(".zst") }?.removeSuffix(".zst") }
        val downloadedCharacters = downloadedModelsDir(context).listFiles { file ->
            file.isFile && file.name.endsWith(".zst")
        }.orEmpty().map { file -> file.name.removeSuffix(".zst") }
        (bundledCharacters + downloadedCharacters).filter { it.isNotBlank() }.distinct().sorted()
    }.getOrDefault(emptyList())

    fun downloadCharacter(
        context: Context,
        characterId: String,
        onProgress: ((DownloadProgress) -> Unit)? = null,
    ): File {
        val target = downloadedArchiveFile(context, characterId)
        val parent = target.parentFile ?: throw IOException(I18n.t("error_create_download_dir"))
        if (!parent.exists() && !parent.mkdirs()) throw IOException(I18n.t("error_create_download_dir"))
        val temp = File(parent, "${target.name}.download")
        if (temp.exists()) temp.delete()

        val connection = URL(downloadUrl(characterId)).openConnection() as HttpURLConnection
        connection.connectTimeout = 15_000
        connection.readTimeout = 60_000
        connection.instanceFollowRedirects = true
        try {
            val code = connection.responseCode
            if (code !in 200..299) throw IOException(I18n.t("error_download_http", code))
            val totalBytes = connection.contentLengthLong.takeIf { it > 0 } ?: -1L
            connection.inputStream.use { input ->
                temp.outputStream().use { output ->
                    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                    val startedAt = System.nanoTime()
                    var lastReportAt = 0L
                    var downloadedBytes = 0L

                    fun reportProgress(force: Boolean = false) {
                        val now = System.nanoTime()
                        if (!force && now - lastReportAt < 250_000_000L) return
                        val elapsedSeconds = ((now - startedAt).coerceAtLeast(1L)) / 1_000_000_000.0
                        onProgress?.invoke(
                            DownloadProgress(
                                downloadedBytes = downloadedBytes,
                                totalBytes = totalBytes,
                                bytesPerSecond = downloadedBytes / elapsedSeconds,
                            ),
                        )
                        lastReportAt = now
                    }

                    reportProgress(force = true)
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        output.write(buffer, 0, read)
                        downloadedBytes += read.toLong()
                        reportProgress()
                    }
                    reportProgress(force = true)
                }
            }
        } finally {
            connection.disconnect()
        }

        if (temp.length() == 0L) {
            temp.delete()
            throw IOException(I18n.t("error_download_empty"))
        }
        if (target.exists() && !target.delete()) throw IOException(I18n.t("error_replace_model_file"))
        if (!temp.renameTo(target)) {
            temp.copyTo(target, overwrite = true)
            if (!temp.delete()) temp.deleteOnExit()
        }
        synchronized(indexCache) { indexCache.remove(archiveAssetPath(characterId)) }
        return target
    }

    fun hasDownloadedCharacter(context: Context, characterId: String): Boolean = downloadedArchiveFile(context, characterId).isFile

    fun deleteDownloadedCharacter(context: Context, characterId: String): Boolean {
        val deleted = downloadedArchiveFile(context, characterId).delete()
        if (deleted) synchronized(indexCache) { indexCache.remove(archiveAssetPath(characterId)) }
        return deleted
    }

    fun modelManifests(context: Context, characterId: String): Map<String, List<String>> = runCatching {
        index(context, archiveAssetPath(characterId)).asSequence()
            .filter { it.endsWith("/model.json") || it.endsWith(".model.json") || it.endsWith(".model3.json") }
            .filter { '/' in it }
            .sorted()
            .groupBy({ it.substringBeforeLast('/') }, { it.substringAfterLast('/') })
    }.getOrDefault(emptyMap())

    private fun resolve(context: Context, logicalPath: String, checkActive: () -> Unit = {}): ResolvedEntry? {
        val location = logicalLocation(logicalPath) ?: return null
        val files = readAvailableIndex(context, location.archiveAssetPath, checkActive) ?: return null
        if (location.innerPath !in files) return null
        return ResolvedEntry(location.archiveAssetPath, location.innerPath, virtualPath(location.characterId, location.innerPath))
    }

    internal fun visitModelEntries(
        context: Context,
        modelAssetPath: String,
        checkActive: () -> Unit,
        visit: (String, InputStream, Long, ByteArray) -> Unit,
    ): String? {
        val location = logicalLocation(modelAssetPath) ?: return null
        val files = readAvailableIndex(context, location.archiveAssetPath, checkActive) ?: return null
        if (location.innerPath !in files) return null
        val modelDir = location.innerPath.substringBeforeLast('/', missingDelimiterValue = "")
        val prefix = if (modelDir.isEmpty()) "" else "$modelDir/"
        val wanted = files.filterTo(mutableSetOf()) { it.startsWith(prefix) }
        openArchive(context, location.archiveAssetPath).use {
            visitTarEntries(it, location.archiveAssetPath, wanted, checkActive, visit)
        }
        return virtualPath(location.characterId, location.innerPath)
    }

    private fun logicalLocation(logicalPath: String): LogicalLocation? {
        val normalized = normalize(logicalPath).removePrefix(VIRTUAL_ROOT)
        if (!normalized.startsWith(LOGICAL_MODELS_ROOT)) return null
        val rest = normalized.removePrefix(LOGICAL_MODELS_ROOT)
        val slash = rest.indexOf('/')
        if (slash <= 0) return null
        val characterId = rest.substring(0, slash)
        val innerPath = rest.substring(slash + 1)
        if (innerPath.isBlank()) return null
        return LogicalLocation(characterId, archiveAssetPath(characterId), innerPath)
    }

    private fun archiveAssetPath(characterId: String): String = "models/$characterId.zst"

    private fun virtualPath(characterId: String, innerPath: String): String = "$VIRTUAL_ROOT${archiveAssetPath(characterId).removeSuffix(".zst")}/$innerPath"

    private fun index(context: Context, archiveAssetPath: String, checkActive: () -> Unit = {}): Set<String> = synchronized(indexCache) {
        checkActive()
        indexCache.getOrPut(archiveAssetPath) { readIndex(context, archiveAssetPath, checkActive) }
    }

    private fun readAvailableIndex(context: Context, archiveAssetPath: String, checkActive: () -> Unit): Set<String>? = try {
        index(context, archiveAssetPath, checkActive)
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        null
    }

    private fun readIndex(context: Context, archiveAssetPath: String, checkActive: () -> Unit): Set<String> {
        val scannedFiles = linkedSetOf<String>()
        openArchive(context, archiveAssetPath).use { input ->
            val header = ByteArray(512)
            val discard = ByteArray(ARCHIVE_CHUNK_SIZE)
            while (true) {
                checkActive()
                val entry = nextTarEntry(input, header) ?: break
                if (entry.name == INDEX_MEMBER) {
                    val data = input.readAssetBytes(entry.size, checkActive)
                    skipBytes(input, padding(entry.size), discard, checkActive)
                    val indexedFiles = runCatching {
                        val files = JSONObject(data.toString(Charsets.UTF_8)).getJSONArray("files")
                        buildSet {
                            for (i in 0 until files.length()) add(normalize(files.getString(i)))
                        }
                    }.getOrNull()
                    if (indexedFiles != null) {
                        return indexedFiles
                    }
                } else {
                    if (entry.isFile) scannedFiles.add(entry.name)
                    skipBytes(input, entry.size + padding(entry.size), discard, checkActive)
                }
            }
        }
        return scannedFiles
    }

    private fun readEntries(
        context: Context,
        archiveAssetPath: String,
        wanted: MutableSet<String>,
        checkActive: () -> Unit,
    ): Map<String, ByteArray> = openArchive(context, archiveAssetPath).use {
        readTarEntries(it, archiveAssetPath, wanted, checkActive)
    }

    internal fun readTarEntries(
        input: InputStream,
        archiveAssetPath: String,
        wanted: MutableSet<String>,
        checkActive: () -> Unit,
    ): Map<String, ByteArray> = buildMap {
        visitTarEntries(input, archiveAssetPath, wanted, checkActive) { path, source, size, _ ->
            put(path, source.readAssetBytes(size, checkActive))
        }
    }

    // The visitor consumes the entry before the scanner skips its tar padding.
    private fun visitTarEntries(
        input: InputStream,
        archiveAssetPath: String,
        wanted: MutableSet<String>,
        checkActive: () -> Unit,
        visit: (String, InputStream, Long, ByteArray) -> Unit,
    ) {
        val root = VIRTUAL_ROOT + archiveAssetPath.removeSuffix(".zst") + "/"
        val header = ByteArray(512)
        val scratch = ByteArray(ARCHIVE_CHUNK_SIZE)
        while (wanted.isNotEmpty()) {
            checkActive()
            val entry = nextTarEntry(input, header) ?: break
            val bytesToSkip = if (entry.isFile && wanted.remove(entry.name)) {
                visit(root + entry.name, input, entry.size, scratch)
                padding(entry.size)
            } else {
                entry.size + padding(entry.size)
            }
            skipBytes(input, bytesToSkip, scratch, checkActive)
        }
    }

    private fun openArchive(context: Context, archiveAssetPath: String): InputStream {
        val characterId = archiveAssetPath.removePrefix(LOGICAL_MODELS_ROOT).removeSuffix(".zst")
        val downloaded = downloadedArchiveFile(context, characterId)
        val input = if (downloaded.isFile) downloaded.inputStream() else context.assets.open(archiveAssetPath)
        return ZstdInputStream(input)
    }

    private fun downloadedModelsDir(context: Context): File = File(context.filesDir, "models")

    private fun downloadedArchiveFile(context: Context, characterId: String): File = File(downloadedModelsDir(context), "${normalize(characterId).substringAfterLast('/')}.zst")

    private fun downloadUrl(characterId: String): String {
        val encodedName = URLEncoder.encode(characterId, Charsets.UTF_8.name()).replace("+", "%20")
        return "https://modelscope.cn/datasets/HELPMEEADICE/BanG-Dream-Live2D/resolve/master/models/$encodedName.zst"
    }

    private fun nextTarEntry(input: InputStream, header: ByteArray): TarEntry? {
        val read = input.readFully(header, allowEof = true)
        if (read == 0 || header.all { it == 0.toByte() }) return null
        if (read != header.size) throw EOFException("Truncated tar header")

        val name = parseString(header, 0, 100)
        val prefix = parseString(header, 345, 155)
        val fullName = if (prefix.isBlank()) name else "$prefix/$name"
        val size = parseOctal(header, 124, 12)
        val type = header[156].toInt().toChar()
        return TarEntry(normalize(fullName), size, type == '0' || type == '\u0000')
    }

    private fun InputStream.readFully(buffer: ByteArray, allowEof: Boolean = false): Int {
        var offset = 0
        while (offset < buffer.size) {
            val read = read(buffer, offset, buffer.size - offset)
            if (read < 0) {
                if (allowEof && offset == 0) return 0
                throw EOFException("Unexpected end of stream")
            }
            offset += read
        }
        return offset
    }

    private fun padding(size: Long): Long = (512 - (size % 512)) % 512

    private fun skipBytes(input: InputStream, byteCount: Long, buffer: ByteArray, checkActive: () -> Unit) {
        var remaining = byteCount
        while (remaining > 0) {
            checkActive()
            val read = input.read(buffer, 0, minOf(buffer.size.toLong(), remaining).toInt())
            if (read < 0) throw EOFException("Unexpected end of stream")
            remaining -= read.toLong()
        }
    }

    private fun parseString(bytes: ByteArray, offset: Int, length: Int): String {
        val end = (offset until offset + length).firstOrNull { bytes[it] == 0.toByte() } ?: (offset + length)
        return String(bytes, offset, end - offset, Charsets.UTF_8).trim()
    }

    private fun parseOctal(bytes: ByteArray, offset: Int, length: Int): Long {
        var value = 0L
        for (i in offset until offset + length) {
            val c = bytes[i].toInt().toChar()
            if (c == '\u0000' || c == ' ') continue
            if (c !in '0'..'7') break
            value = value * 8 + (c - '0')
        }
        return value
    }

    private fun normalize(path: String): String = path.replace('\\', '/').removePrefix("./")

    private data class ResolvedEntry(
        val archiveAssetPath: String,
        val innerPath: String,
        val virtualPath: String,
    )

    data class DownloadProgress(
        val downloadedBytes: Long,
        val totalBytes: Long,
        val bytesPerSecond: Double,
    )

    private data class LogicalLocation(
        val characterId: String,
        val archiveAssetPath: String,
        val innerPath: String,
    )

    private data class TarEntry(
        val name: String,
        val size: Long,
        val isFile: Boolean,
    )
}

internal const val ARCHIVE_CHUNK_SIZE = 128 * 1024

internal fun InputStream.readAssetBytes(size: Long, checkActive: () -> Unit): ByteArray {
    require(size in 0..Int.MAX_VALUE.toLong()) { "Invalid asset size: $size" }
    checkActive()
    val bytes = ByteArray(size.toInt())
    var offset = 0
    while (offset < bytes.size) {
        checkActive()
        val read = read(bytes, offset, minOf(ARCHIVE_CHUNK_SIZE, bytes.size - offset))
        if (read < 0) throw EOFException("Truncated asset")
        offset += read
    }
    return bytes
}
