package com.bandori.pet.companion

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import okio.ByteString

class RemoteTtsPlayer(private val scope: CoroutineScope) {
    private data class AudioChunk(val generation: Long, val frame: ByteArray)

    private val chunks = Channel<AudioChunk>(Channel.BUFFERED)
    private val mutableMouth = MutableStateFlow(0f to 0f)
    private val generation = AtomicLong(0L)
    private var sampleRate = 24_000
    private var channels = 1
    private var track: AudioTrack? = null
    private var currentStreamId: ByteArray? = null
    private var lastFrameSequence = -1L

    val mouth: StateFlow<Pair<Float, Float>> = mutableMouth

    init {
        scope.launch(Dispatchers.IO) {
            for (chunk in chunks) play(chunk)
        }
    }

    @Synchronized
    fun configure(sampleRate: Int, channels: Int) {
        // A lifecycle start always identifies a new stream. Invalidate queued PCM
        // from the previous stream even when its audio format is unchanged.
        stop()
        this.sampleRate = sampleRate.coerceAtLeast(8_000)
        this.channels = channels.coerceIn(1, 2)
    }

    @Synchronized
    fun accept(frame: ByteString) {
        if (
            frame.size <= HEADER_BYTES ||
            !frame.rangeEquals(0, MAGIC, 0, MAGIC.size) ||
            frame[4].toInt() != 1 ||
            frame[5].toInt() != 1
        ) {
            return
        }
        val bytes = frame.toByteArray()
        val sequence = ByteBuffer.wrap(bytes, 22, 4).order(ByteOrder.BIG_ENDIAN).int.toLong() and 0xffffffffL
        val streamId = currentStreamId
        if (streamId == null || !frame.rangeEquals(6, streamId, 0, streamId.size)) {
            currentStreamId = bytes.copyOfRange(6, 22)
            lastFrameSequence = -1L
        }
        if (sequence <= lastFrameSequence) return
        lastFrameSequence = sequence
        chunks.trySend(AudioChunk(generation.get(), bytes))
    }

    @Synchronized
    fun stop() {
        generation.incrementAndGet()
        while (chunks.tryReceive().isSuccess) {
            // Drop queued audio from the stopped stream before accepting the next one.
        }
        runCatching { track?.pause() }
        runCatching { track?.flush() }
        runCatching { track?.release() }
        track = null
        currentStreamId = null
        lastFrameSequence = -1L
        mutableMouth.value = 0f to 0f
    }

    private fun play(chunk: AudioChunk) {
        val audioTrack: AudioTrack
        val frameBytes: Int
        synchronized(this) {
            if (chunk.generation != generation.get()) return
            audioTrack = track ?: createTrack().also {
                track = it
                it.play()
            }
            frameBytes = ((sampleRate * channels * 2) / 50).coerceAtLeast(channels * 2)
        }
        var offset = HEADER_BYTES
        while (offset < chunk.frame.size && chunk.generation == generation.get()) {
            val length = minOf(frameBytes, chunk.frame.size - offset)
            mutableMouth.value = pcmRms(chunk.frame, offset, length) to 0f
            val written = runCatching {
                audioTrack.write(chunk.frame, offset, length, AudioTrack.WRITE_BLOCKING)
            }.getOrDefault(-1)
            if (written <= 0) break
            offset += written
        }
        mutableMouth.value = 0f to 0f
    }

    private fun pcmRms(pcm: ByteArray, offset: Int, length: Int): Float {
        var sum = 0.0
        val count = length / 2
        var index = offset
        repeat(count) {
            val sample = (pcm[index].toInt() and 0xff) or (pcm[index + 1].toInt() shl 8)
            val value = sample.toDouble() / Short.MAX_VALUE
            sum += value * value
            index += 2
        }
        val rms = if (count > 0) kotlin.math.sqrt(sum / count).toFloat() else 0f
        return (rms * 4f).coerceIn(0f, 0.85f)
    }

    private fun createTrack(): AudioTrack {
        val channelMask = if (channels == 1) AudioFormat.CHANNEL_OUT_MONO else AudioFormat.CHANNEL_OUT_STEREO
        val minimum = AudioTrack.getMinBufferSize(sampleRate, channelMask, AudioFormat.ENCODING_PCM_16BIT)
        return AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANCE_ACCESSIBILITY).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(AudioFormat.Builder().setSampleRate(sampleRate).setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(channelMask).build())
            .setBufferSizeInBytes(maxOf(minimum, sampleRate * channels))
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
    }

    companion object {
        private val MAGIC = byteArrayOf('B'.code.toByte(), 'P'.code.toByte(), 'A'.code.toByte(), 'T'.code.toByte())
        private const val HEADER_BYTES = 26
    }
}
