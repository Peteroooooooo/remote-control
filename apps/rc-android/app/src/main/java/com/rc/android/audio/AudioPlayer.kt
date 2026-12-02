package com.rc.android.audio

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.Build
import android.util.Log

/**
 * Low-latency streaming PCM16 audio playback backed by Android [AudioTrack].
 *
 * Thread-safe: [writePcm] may be called from native worker threads while
 * [stopAndRelease] is invoked from UI/lifecycle threads.
 */
class AudioPlayer {
    private val lock = Any()
    private var track: AudioTrack? = null
    private var currentSampleRate: Int = 0
    private var currentChannels: Int = 0
    /** Frames written into [track]; wraps like its playback head. */
    private var framesWritten: Int = 0
    /** Dropping packets until the queue is down to [LOW_QUEUED_MS]; how many so far. */
    private var draining = false
    private var dropped = 0

    fun writePcm(sampleRate: Int, channels: Int, pcm16: ByteArray) {
        if (sampleRate <= 0 || channels !in 1..2 || pcm16.isEmpty()) return
        val frameBytes = channels * 2
        val validBytes = pcm16.size - (pcm16.size % frameBytes)
        if (validBytes <= 0) return

        synchronized(lock) {
            val activeTrack = ensureTrackLocked(sampleRate, channels, validBytes) ?: return
            try {
                if (activeTrack.playState != AudioTrack.PLAYSTATE_PLAYING) {
                    activeTrack.play()
                }
                // The native side keeps at most 80 ms queued, but it counts from the first write:
                // an output that starts late (a speaker wakes up in 70-160 ms) leaves what came
                // meanwhile in the track as lasting delay. Over MAX_QUEUED_MS, drop packets down to
                // LOW_QUEUED_MS: cut only to the limit, the queue stays on it and every burst drops again.
                val head = activeTrack.playbackHeadPosition
                if (head != 0) {
                    val queuedMs = (framesWritten - head) / (sampleRate / 1000)
                    if (queuedMs > MAX_QUEUED_MS) draining = true
                    if (draining) {
                        if (queuedMs > LOW_QUEUED_MS) {
                            dropped++
                            return
                        }
                        Log.i(TAG, "dropped $dropped packet(s) to bring the queue down to $queuedMs ms")
                        draining = false
                        dropped = 0
                    }
                }
                val written = activeTrack.write(
                    pcm16,
                    0,
                    validBytes,
                    AudioTrack.WRITE_NON_BLOCKING,
                )
                if (written > 0) framesWritten += written / frameBytes
                if (written < 0) {
                    Log.w(TAG, "AudioTrack.write failed with code $written; resetting track")
                    releaseLocked()
                } else if (written < validBytes) {
                    Log.w(TAG, "AudioTrack buffer full: wrote $written of $validBytes bytes")
                }
            } catch (e: IllegalStateException) {
                Log.w(TAG, "AudioTrack write illegal state: ${e.message}")
                releaseLocked()
            } catch (e: Throwable) {
                Log.w(TAG, "AudioTrack write error: ${e.message}")
                releaseLocked()
            }
        }
    }

    fun stopAndRelease() {
        synchronized(lock) {
            releaseLocked()
        }
    }

    private fun ensureTrackLocked(sampleRate: Int, channels: Int, packetBytes: Int): AudioTrack? {
        val existing = track
        if (existing != null &&
            existing.state == AudioTrack.STATE_INITIALIZED &&
            currentSampleRate == sampleRate &&
            currentChannels == channels
        ) {
            return existing
        }

        releaseLocked()

        val channelMask = if (channels == 1) {
            AudioFormat.CHANNEL_OUT_MONO
        } else {
            AudioFormat.CHANNEL_OUT_STEREO
        }
        val frameBytes = channels * 2
        val minBuf = AudioTrack.getMinBufferSize(
            sampleRate,
            channelMask,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        val fallbackBuf = (sampleRate / 10) * frameBytes
        val baseMin = if (minBuf > 0) minBuf else fallbackBuf
        val cappedPacket = packetBytes.coerceAtMost(fallbackBuf)
        // At least 100 ms: the native worker queues up to 80 ms plus one packet,
        // and a non-blocking write into a smaller buffer drops the tail (a click).
        val rawBuf = maxOf(baseMin * 2, fallbackBuf, cappedPacket * 4, frameBytes * 4)
        val bufferSize = ((rawBuf + frameBytes - 1) / frameBytes) * frameBytes

        val built = buildTrack(sampleRate, channelMask, bufferSize, lowLatency = true)
            ?: buildTrack(sampleRate, channelMask, bufferSize, lowLatency = false)
            ?: return null

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            // Outputs without a fast path (Bluetooth, many USB DACs) wait for a full buffer
            // by default (~100 ms) before they play: start after one packet instead.
            runCatching { built.setStartThresholdInFrames((cappedPacket / frameBytes).coerceAtLeast(1)) }
                .onFailure { Log.w(TAG, "setStartThresholdInFrames failed: ${it.message}") }
        }

        try {
            built.play()
        } catch (e: Throwable) {
            Log.w(TAG, "AudioTrack.play failed: ${e.message}")
            runCatching { built.release() }
            return null
        }

        track = built
        framesWritten = 0
        draining = false
        dropped = 0
        currentSampleRate = sampleRate
        currentChannels = channels
        return built
    }

    private fun buildTrack(
        sampleRate: Int,
        channelMask: Int,
        bufferSize: Int,
        lowLatency: Boolean,
    ): AudioTrack? {
        return try {
            val attrs = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                .build()
            val format = AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(sampleRate)
                .setChannelMask(channelMask)
                .build()
            val builder = AudioTrack.Builder()
                .setAudioAttributes(attrs)
                .setAudioFormat(format)
                .setBufferSizeInBytes(bufferSize)
                .setTransferMode(AudioTrack.MODE_STREAM)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                builder.setPerformanceMode(
                    if (lowLatency) {
                        AudioTrack.PERFORMANCE_MODE_LOW_LATENCY
                    } else {
                        AudioTrack.PERFORMANCE_MODE_NONE
                    },
                )
            }
            val candidate = builder.build()
            if (candidate.state == AudioTrack.STATE_INITIALIZED) {
                candidate
            } else {
                Log.w(TAG, "AudioTrack not initialized (rate=$sampleRate, lowLatency=$lowLatency)")
                runCatching { candidate.release() }
                null
            }
        } catch (e: Throwable) {
            Log.w(TAG, "AudioTrack build failed (rate=$sampleRate, lowLatency=$lowLatency): ${e.message}")
            null
        }
    }

    private fun releaseLocked() {
        val t = track
        track = null
        currentSampleRate = 0
        currentChannels = 0
        if (t != null) {
            runCatching {
                if (t.playState == AudioTrack.PLAYSTATE_PLAYING) {
                    t.pause()
                    t.flush()
                }
                t.stop()
            }
            runCatching { t.release() }
        }
    }

    companion object {
        private const val TAG = "AudioPlayer"
        private const val MAX_QUEUED_MS = 100
        private const val LOW_QUEUED_MS = 60
    }
}
