package com.bandori.pet.data

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.EOFException
import kotlinx.coroutines.CancellationException
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class ModelArchiveReadTest {
    @Test
    fun shortReadsPreserveEntireEntriesAndSkipUnselectedFilesAndPadding() {
        val texture = ByteArray(262_149) { it.toByte() }
        val tar = archive("ignored" to ByteArray(131_075), "./制服/face.png" to texture, "制服/empty" to byteArrayOf())
        val input = object : ByteArrayInputStream(tar) {
            override fun read(b: ByteArray, off: Int, len: Int): Int = super.read(b, off, minOf(47, len))
        }
        val resources = ZstModelArchive.readTarEntries(input, "models/pet.zst", mutableSetOf("制服/face.png", "制服/empty")) {}
        assertEquals(2, resources.size)
        assertArrayEquals(texture, resources["archive://models/pet/制服/face.png"])
        assertArrayEquals(byteArrayOf(), resources["archive://models/pet/制服/empty"])
    }

    @Test
    fun truncatedEntryFailsBeforeReturningPartialBytes() {
        val tar = archive("face.png" to byteArrayOf(1, 2, 3)).copyOf(514)
        assertThrows(EOFException::class.java) {
            ZstModelArchive.readTarEntries(tar.inputStream(), "models/pet.zst", mutableSetOf("face.png")) {}
        }
    }

    @Test
    fun cancellationStopsInsideLargeEntriesIncludingSkippedOnes() {
        val tar = archive("large" to ByteArray(1024 * 1024), "last" to byteArrayOf(1))
        for (wanted in listOf("large", "last")) {
            val input = tar.inputStream()
            assertThrows(CancellationException::class.java) {
                ZstModelArchive.readTarEntries(input, "models/pet.zst", mutableSetOf(wanted)) {
                    if (tar.size - input.available() > 512) throw CancellationException()
                }
            }
            assertTrue(input.available() > tar.size / 2)
        }
    }

    private fun archive(vararg files: Pair<String, ByteArray>): ByteArray {
        val tar = ByteArrayOutputStream()
        for ((name, bytes) in files) {
            val header = ByteArray(512)
            name.toByteArray().copyInto(header)
            bytes.size.toString(8).toByteArray().copyInto(header, 124)
            header[156] = '0'.code.toByte()
            tar.write(header)
            tar.write(bytes)
            tar.write(ByteArray((512 - bytes.size % 512) % 512))
        }
        return tar.toByteArray()
    }
}
