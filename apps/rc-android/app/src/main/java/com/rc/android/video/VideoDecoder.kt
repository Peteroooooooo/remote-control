package com.rc.android.video

import android.graphics.SurfaceTexture
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Process
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

/**
 * Lock-light ring buffer mapping decoded frame timestamps (nanoseconds = MediaCodec ptsUs * 1000)
 * to exact (width, height) pixel dimensions. Allows GlVideoSurfaceView.RenderThread to read
 * `SurfaceTexture.timestamp` right after `updateTexImage()` and draw every GPU frame with its
 * exact aspect ratio atomically — zero Compose recomposition race on monitor switches.
 */
object DecodedFrameSizeLedger {
    private const val CAPACITY = 64
    private val lock = Any()
    private val timestamps = LongArray(CAPACITY)
    private val widths = IntArray(CAPACITY)
    private val heights = IntArray(CAPACITY)
    private val streamGens = IntArray(CAPACITY)
    private var cursor = 0

    fun record(ptsNs: Long, width: Int, height: Int, streamGen: Int = 0) {
        if (ptsNs <= 0L || width <= 0 || height <= 0) return
        synchronized(lock) {
            for (i in 0 until CAPACITY) {
                if (timestamps[i] == ptsNs) {
                    widths[i] = width
                    heights[i] = height
                    streamGens[i] = streamGen
                    return
                }
            }
            timestamps[cursor] = ptsNs
            widths[cursor] = width
            heights[cursor] = height
            streamGens[cursor] = streamGen
            cursor = (cursor + 1) % CAPACITY
        }
    }

    /** Returns packed `(width.toLong() shl 32) or (height.toLong() and 0xffffffffL)`, or 0L if absent. */
    fun lookupPacked(ptsNs: Long): Long {
        if (ptsNs <= 0L) return 0L
        synchronized(lock) {
            var idx = (cursor - 1 + CAPACITY) % CAPACITY
            repeat(CAPACITY) {
                if (timestamps[idx] == ptsNs) {
                    return (widths[idx].toLong() shl 32) or (heights[idx].toLong() and 0xffffffffL)
                }
                idx = if (idx == 0) CAPACITY - 1 else idx - 1
            }
        }
        return 0L
    }

    /** Returns the stream generation stamped on the frame, or 0 if absent. */
    fun lookupGen(ptsNs: Long): Int {
        if (ptsNs <= 0L) return 0
        synchronized(lock) {
            var idx = (cursor - 1 + CAPACITY) % CAPACITY
            repeat(CAPACITY) {
                if (timestamps[idx] == ptsNs) {
                    return streamGens[idx]
                }
                idx = if (idx == 0) CAPACITY - 1 else idx - 1
            }
        }
        return 0
    }

    fun clear() {
        synchronized(lock) {
            timestamps.fill(0L)
            widths.fill(0)
            heights.fill(0)
            streamGens.fill(0)
            cursor = 0
        }
    }
}

/**
 * Low-latency asynchronous hardware MediaCodec decoder supporting H.264 and HEVC Annex B frames.
 * Uses [MediaCodec.Callback] on a dedicated [HandlerThread] so decoded frames render the instant
 * the hardware finishes (zero polling delay), with seamless Surface switching via `setOutputSurface`
 * and adaptive playback across resolution changes.
 */
class VideoDecoder(
    private val sessionGen: AtomicLong,
    private val onRequestKeyframe: (Long) -> Unit,
    private val onOutputSizeChanged: (Long, Int, Int) -> Unit,
    private val onDecodeError: (Long, String) -> Unit,
    private val onHevcInitFailed: (Long) -> Unit = {},
) {
    private val codecThread = HandlerThread("rc-video-codec").apply { start() }
    private val codecHandler = Handler(codecThread.looper)

    private val inputQueueLock = Any()
    private val freeFrames = ArrayDeque<ByteArray>(4)
    private val pendingInputs = ArrayDeque<InputFrame>(MAX_QUEUED_FRAMES + 1)
    private var drainScheduled = false
    private var recoverAfterDrop = Long.MIN_VALUE
    private var destroyed = false
    private var droppedInputs = 0L

    private val availableInputs = ArrayDeque<Int>(8)
    private var codec: MediaCodec? = null
    private var activeSurface: Surface? = null
    private var parked = false
    private var placeholderTexture: SurfaceTexture? = null
    private var placeholder: Surface? = null
    private var videoPriority = false
    private var activeLayer: Int = -1
    private val layerSurfaces = HashMap<Int, Surface>(2)
    private var configuredCodec: Int = -1 // 0 = H.264, 1 = HEVC
    private var configuredWidth: Int = 0
    private var configuredHeight: Int = 0
    private var adaptiveEnabled: Boolean = false
    private var maxConfiguredWidth: Int = 0
    private var maxConfiguredHeight: Int = 0
    private var waitingForKeyframe: Boolean = true
    private var decoderToken = 0L
    private var hevcFallbackRequested = false
    private var awaitingH264 = false
    private var outputFormatWidth: Int = 0
    private var outputFormatHeight: Int = 0
    private var lastReportedWidth: Int = 0
    private var lastReportedHeight: Int = 0
    private var ptsUs: Long = 0L
    private var previousHostUs = 0L
    private var previousArrivalUs = 0L
    private var minInputSizeBytes: Int = 1_572_864
    private var lastErrorReportedMs: Long = 0L
    private var minDecoderTier: Int = 0 // 0=full HW, 1=bare HW, 2=fallback/SW
    private var activeDecoderTier: Int = 0
    private var inputStartedMs: Long = 0L
    private var inputsWithoutOutput: Int = 0
    private var inFlightFrames: Int = 0

    // Recovery timer lives strictly on `codecHandler`.
    private var recoveryActive = false
    private var recoveryPtsUs = Long.MAX_VALUE
    private var activeStreamGen: Int = 1
    private var pendingStreamSwitch: Boolean = false
    private var lastKeySubmittedMs: Long = 0L
    private var lastKeyCodec: Int = -1
    private var lastKeyW: Int = 0
    private var lastKeyH: Int = 0
    private var lastKeyData: ByteArray? = null
    private var lastKeyframeRequestMs: Long = 0L

    // Compact decode-latency telemetry (codecHandler only).
    private val inputPtsRing = LongArray(64)
    private val inputNsRing = LongArray(64)
    private var inputRingCursor = 0
    private var perfFrames = 0
    private var perfTotalUs = 0L
    private var perfMaxUs = 0L
    private var perfLastLogMs = 0L

    private val drainRunnable = Runnable {
        synchronized(inputQueueLock) { drainScheduled = false }
        drainInputsLocked()
    }

    private val warmExpiryRunnable = Runnable {
        if (parked) releaseCodecLocked()
    }

    private val recoveryRetryRunnable = object : Runnable {
        override fun run() {
            if (!recoveryActive || activeSurface?.isValid != true) {
                stopRecovery()
                return
            }
            requestKeyframe()
            codecHandler.postDelayed(this, RECOVERY_RETRY_MS)
        }
    }

    private val codecCallback = object : MediaCodec.Callback() {
        override fun onInputBufferAvailable(mc: MediaCodec, index: Int) {
            if (mc !== codec) return
            availableInputs.addLast(index)
            drainInputsLocked()
        }

        override fun onOutputBufferAvailable(mc: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
            if (mc !== codec) return
            if (inFlightFrames > 0) inFlightFrames -= 1
            val token = decoderToken
            if (parked || token != sessionGen.get()) {
                runCatching { mc.releaseOutputBuffer(index, false) }
                return
            }
            val ptsUsOut = info.presentationTimeUs
            recordPerfSample(mc.name, ptsUsOut)

            val ptsNs = ptsUsOut * 1000L
            val packed = DecodedFrameSizeLedger.lookupPacked(ptsNs)
            val fallbackW = if (outputFormatWidth > 0) outputFormatWidth else configuredWidth
            val fallbackH = if (outputFormatHeight > 0) outputFormatHeight else configuredHeight
            val frameW = if (packed != 0L) (packed ushr 32).toInt() else fallbackW
            val frameH = if (packed != 0L) packed.toInt() else fallbackH
            if (packed == 0L) DecodedFrameSizeLedger.record(ptsNs, frameW, frameH)

            try {
                mc.releaseOutputBuffer(index, true)
            } catch (e: Throwable) {
                Log.w(TAG, "Output release error, resetting codec: ${e.message}")
                releaseCodecLocked()
                waitForKeyframe()
                return
            }
            inputsWithoutOutput = 0
            if (recoveryActive && recoveryPtsUs != Long.MAX_VALUE && ptsUsOut >= recoveryPtsUs) {
                stopRecovery()
            }
            if (frameW > 0 && frameH > 0 &&
                (frameW != lastReportedWidth || frameH != lastReportedHeight)
            ) {
                lastReportedWidth = frameW
                lastReportedHeight = frameH
                onOutputSizeChanged(token, frameW, frameH)
            }
        }

        override fun onError(mc: MediaCodec, e: MediaCodec.CodecException) {
            if (mc !== codec) return
            Log.w(TAG, "Async codec error (${mc.name}): ${e.diagnosticInfo}")
            releaseCodecLocked()
            waitForKeyframe()
        }

        override fun onOutputFormatChanged(mc: MediaCodec, fmt: MediaFormat) {
            if (mc !== codec) return
            Log.d(TAG, "Output format changed: $fmt")
            val cropLeft = if (fmt.containsKey("crop-left")) fmt.getInteger("crop-left") else 0
            val cropRight = if (fmt.containsKey("crop-right")) fmt.getInteger("crop-right") else -1
            val cropTop = if (fmt.containsKey("crop-top")) fmt.getInteger("crop-top") else 0
            val cropBottom = if (fmt.containsKey("crop-bottom")) fmt.getInteger("crop-bottom") else -1
            val outW = if (cropRight >= cropLeft) {
                cropRight - cropLeft + 1
            } else if (fmt.containsKey(MediaFormat.KEY_WIDTH)) {
                fmt.getInteger(MediaFormat.KEY_WIDTH)
            } else {
                0
            }
            val outH = if (cropBottom >= cropTop) {
                cropBottom - cropTop + 1
            } else if (fmt.containsKey(MediaFormat.KEY_HEIGHT)) {
                fmt.getInteger(MediaFormat.KEY_HEIGHT)
            } else {
                0
            }
            if (outW > 0 && outH > 0) {
                outputFormatWidth = outW
                outputFormatHeight = outH
            }
        }
    }

    private fun takeFrameLocked(size: Int): ByteArray {
        if (size > MAX_POOLED_BYTES) return ByteArray(size)
        val slot = freeFrames.removeFirstOrNull()
        return if (slot != null && slot.size >= size) slot else ByteArray(size)
    }

    private fun recycleFrameLocked(frame: ByteArray) {
        if (frame.size <= MAX_POOLED_BYTES && freeFrames.size < 4) freeFrames.addLast(frame)
    }

    private fun recordInputTime(framePtsUs: Long, nowNs: Long) {
        inputPtsRing[inputRingCursor] = framePtsUs
        inputNsRing[inputRingCursor] = nowNs
        inputRingCursor = (inputRingCursor + 1) and 63
    }

    private fun recordPerfSample(codecName: String, framePtsUs: Long) {
        val nowNs = System.nanoTime()
        var idx = (inputRingCursor - 1) and 63
        var decUs = -1L
        repeat(64) {
            if (inputPtsRing[idx] == framePtsUs) {
                decUs = ((nowNs - inputNsRing[idx]) / 1000L).coerceAtLeast(0L)
                return@repeat
            }
            idx = (idx - 1) and 63
        }
        if (decUs >= 0L) {
            perfFrames += 1
            perfTotalUs += decUs
            if (decUs > perfMaxUs) perfMaxUs = decUs
        }
        val nowMs = SystemClock.uptimeMillis()
        if (perfLastLogMs == 0L) {
            perfLastLogMs = nowMs
        } else if (nowMs - perfLastLogMs >= 3_000L && perfFrames > 0) {
            val avgMs = perfTotalUs / perfFrames / 1000.0
            val maxMs = perfMaxUs / 1000.0
            val drops = synchronized(inputQueueLock) { droppedInputs.also { droppedInputs = 0L } }
            Log.d(
                TAG,
                "VideoPerf: codec=$codecName frames=$perfFrames avgDec=${"%.1f".format(avgMs)}ms " +
                    "maxDec=${"%.1f".format(maxMs)}ms inFlight=$inFlightFrames drops=$drops"
            )
            perfFrames = 0
            perfTotalUs = 0L
            perfMaxUs = 0L
            perfLastLogMs = nowMs
        }
    }

    private fun requestKeyframe() {
        if (decoderToken == sessionGen.get()) {
            lastKeyframeRequestMs = SystemClock.uptimeMillis()
            onRequestKeyframe(decoderToken)
        }
    }

    private fun waitForKeyframe() {
        if (awaitingH264) return
        if (recoveryPtsUs != Long.MAX_VALUE) {
            stopRecovery()
        }
        waitingForKeyframe = true
        if (recoveryActive || activeSurface?.isValid != true || !codecThread.isAlive) return
        val remainingMs = if (lastKeyframeRequestMs == 0L) 0L
        else (MIN_KEYFRAME_REQUEST_INTERVAL_MS - (SystemClock.uptimeMillis() - lastKeyframeRequestMs)).coerceAtLeast(0L)
        if (remainingMs == 0L) {
            requestKeyframe()
        }
        recoveryActive = true
        val initialDelayMs = if (remainingMs == 0L) RECOVERY_RETRY_MS else remainingMs
        codecHandler.removeCallbacks(recoveryRetryRunnable)
        codecHandler.postDelayed(recoveryRetryRunnable, initialDelayMs)
    }

    private fun stopRecovery() {
        recoveryActive = false
        recoveryPtsUs = Long.MAX_VALUE
        codecHandler.removeCallbacks(recoveryRetryRunnable)
    }

    /** Marks that a monitor switch was requested so the next keyframe gets a new stream generation. */
    fun markStreamSwitch(token: Long) {
        codecHandler.post {
            if (token != sessionGen.get()) return@post
            pendingStreamSwitch = true
            lastKeyData = null
            lastKeyframeRequestMs = 0L
        }
    }

    fun onStreamInfo(token: Long) {
        codecHandler.post {
            if (token != sessionGen.get()) return@post
            val now = SystemClock.uptimeMillis()
            if (!pendingStreamSwitch && lastKeySubmittedMs > 0L && now - lastKeySubmittedMs <= 120L) {
                activeStreamGen += 1
                lastKeySubmittedMs = 0L
            } else {
                pendingStreamSwitch = true
            }
            if (waitingForKeyframe) waitForKeyframe()
        }
    }

    private fun prepareFrameQueuedLocked(key: Boolean, framePtsUs: Long) {
        if (key && waitingForKeyframe && recoveryActive) {
            recoveryPtsUs = framePtsUs
        }
        waitingForKeyframe = false
    }

    private fun finishFrameQueuedLocked() {
        if (inputsWithoutOutput == 0) {
            inputStartedMs = SystemClock.uptimeMillis()
        }
        inputsWithoutOutput += 1
        inFlightFrames += 1
    }

    private fun advancePts(hostUs: Long) {
        val arrivalUs = SystemClock.elapsedRealtimeNanos() / 1000L
        val delta = when {
            hostUs > 0L && previousHostUs > 0L && hostUs > previousHostUs -> hostUs - previousHostUs
            previousArrivalUs > 0L -> arrivalUs - previousArrivalUs
            else -> 16_666L
        }
        previousHostUs = hostUs
        previousArrivalUs = arrivalUs
        ptsUs += delta.coerceIn(1L, 250_000L)
    }

    private fun applyVideoPriority(surface: Surface?) {
        val renderer = (surface as? DecoderRenderSurface)?.renderer
        val focused = surface != null && (renderer == null || renderer.videoFocused && !renderer.videoOccluded)
        if (focused != videoPriority) {
            videoPriority = focused
            try {
                Process.setThreadPriority(if (focused) Process.THREAD_PRIORITY_VIDEO else Process.THREAD_PRIORITY_DEFAULT)
            } catch (denied: SecurityException) {
                Log.w(TAG, "Decoder thread priority was denied", denied)
            }
        }
    }

    private fun bindSurfaceLocked(surface: Surface) {
        if (!surface.isValid) return
        if (activeSurface === surface && !parked) return
        val wasParked = parked
        codecHandler.removeCallbacks(warmExpiryRunnable)
        parked = false
        activeSurface = surface
        val c = codec
        if (c != null) {
            try {
                c.setOutputSurface(surface)
                if (wasParked) {
                    val cachedKey = lastKeyData
                    if (cachedKey != null && lastKeyCodec >= 0 && lastKeyW > 0 && lastKeyH > 0) {
                        enqueueCachedKeyLocked(lastKeyCodec, lastKeyW, lastKeyH, cachedKey)
                        waitForKeyframe()
                        return
                    }
                }
                if (waitingForKeyframe) {
                    waitForKeyframe()
                } else {
                    requestKeyframe()
                }
                drainInputsLocked()
                return
            } catch (e: Throwable) {
                Log.w(TAG, "setOutputSurface failed, will recreate decoder: ${e.message}")
                releaseCodecLocked()
            }
        }
        val cachedKey = lastKeyData
        if (cachedKey != null && lastKeyCodec >= 0 && lastKeyW > 0 && lastKeyH > 0) {
            enqueueCachedKeyLocked(lastKeyCodec, lastKeyW, lastKeyH, cachedKey)
        }
        waitForKeyframe()
    }

    private fun enqueueCachedKeyLocked(codecType: Int, width: Int, height: Int, data: ByteArray) {
        val token = decoderToken
        synchronized(inputQueueLock) {
            pendingInputs.addFirst(
                InputFrame(token, codecType, true, width, height, data.copyOf(), data.size, 0L)
            )
        }
        drainInputsLocked()
    }

    fun setActiveLayer(layerId: Int) {
        codecHandler.post {
            activeLayer = layerId
            val target = layerSurfaces[layerId]
            if (target != null && target.isValid) {
                bindSurfaceLocked(target)
            }
        }
    }

    fun attachSurface(layerId: Int, surface: Surface) {
        codecHandler.post {
            if (!surface.isValid) return@post
            layerSurfaces[layerId] = surface
            if (activeLayer == -1 || activeLayer == layerId) {
                bindSurfaceLocked(surface)
            }
        }
    }

    fun detachSurface(layerId: Int, surface: Surface) {
        val latch = CountDownLatch(1)
        val posted = codecHandler.post {
            try {
                if (layerSurfaces[layerId] === surface) {
                    layerSurfaces.remove(layerId)
                }
                if (activeSurface === surface) {
                    val fallback = layerSurfaces[activeLayer]?.takeIf { it !== surface && it.isValid }
                    if (fallback != null) {
                        bindSurfaceLocked(fallback)
                    } else {
                        activeSurface = null
                        stopRecovery()
                        parkCodecLocked()
                    }
                }
            } finally {
                latch.countDown()
            }
        }
        if (posted) {
            runCatching { latch.await(150L, TimeUnit.MILLISECONDS) }
        }
    }

    private fun parkCodecLocked() {
        val c = codec ?: return
        var freshTexture: SurfaceTexture? = null
        try {
            val target = placeholder ?: SurfaceTexture(false).let { texture ->
                freshTexture = texture
                texture.setDefaultBufferSize(1, 1)
                val surface = Surface(texture)
                placeholderTexture = texture
                freshTexture = null
                placeholder = surface
                surface
            }
            parked = true
            c.setOutputSurface(target)
            codecHandler.removeCallbacks(warmExpiryRunnable)
            codecHandler.postDelayed(warmExpiryRunnable, 500L)
        } catch (error: RuntimeException) {
            freshTexture?.release()
            Log.w(TAG, "Cannot park decoder; releasing it", error)
            releaseCodecLocked()
        }
    }

    fun resetSession(token: Long) {
        codecHandler.post {
            stopRecovery()
            releaseCodecLocked()
            synchronized(inputQueueLock) {
                while (pendingInputs.isNotEmpty()) {
                    recycleFrameLocked(pendingInputs.removeFirst().data)
                }
                recoverAfterDrop = Long.MIN_VALUE
            }
            DecodedFrameSizeLedger.clear()
            decoderToken = token
            hevcFallbackRequested = false
            awaitingH264 = false
            outputFormatWidth = 0
            outputFormatHeight = 0
            lastReportedWidth = 0
            lastReportedHeight = 0
            waitingForKeyframe = true
            ptsUs = 0L
            previousHostUs = 0L
            previousArrivalUs = 0L
            minInputSizeBytes = 1_572_864
            minDecoderTier = 0
            activeDecoderTier = 0
            inputStartedMs = 0L
            inputsWithoutOutput = 0
            inFlightFrames = 0
            activeStreamGen = 1
            pendingStreamSwitch = false
            lastKeySubmittedMs = 0L
            lastKeyframeRequestMs = 0L
            lastKeyCodec = -1
            lastKeyW = 0
            lastKeyH = 0
            lastKeyData = null
        }
    }

    fun submitFrame(
        token: Long,
        codecType: Int,
        key: Boolean,
        width: Int,
        height: Int,
        data: ByteBuffer,
        hostUs: Long,
    ) {
        val size = data.remaining()
        val shouldPost: Boolean
        synchronized(inputQueueLock) {
            if (destroyed || token != sessionGen.get()) return
            if (key) {
                // Drop stale queued frames so a fresh IDR decodes immediately with zero backlog.
                while (pendingInputs.isNotEmpty()) {
                    recycleFrameLocked(pendingInputs.removeFirst().data)
                }
                recoverAfterDrop = Long.MIN_VALUE
            } else if (pendingInputs.size >= MAX_QUEUED_FRAMES) {
                recoverAfterDrop = token
                droppedInputs += 1
                return
            }
            val bytes = takeFrameLocked(size).also { data.get(it, 0, size) }
            pendingInputs.addLast(InputFrame(token, codecType, key, width, height, bytes, size, hostUs))
            shouldPost = !drainScheduled
            if (shouldPost) drainScheduled = true
        }
        if (shouldPost) {
            codecHandler.post(drainRunnable)
        }
    }

    private fun drainInputsLocked() {
        while (true) {
            val frame = synchronized(inputQueueLock) { pendingInputs.firstOrNull() }
            if (frame == null) {
                val needRecover = synchronized(inputQueueLock) {
                    val r = recoverAfterDrop
                    recoverAfterDrop = Long.MIN_VALUE
                    r
                }
                if (needRecover == sessionGen.get()) waitForKeyframe()
                return
            }
            if (frame.token != sessionGen.get() || (frame.codecType == 1 && hevcFallbackRequested)) {
                popAndRecycleHead()
                continue
            }
            if (frame.codecType == 0) awaitingH264 = false
            if (frame.key && frame.size > 0) {
                lastKeyCodec = frame.codecType
                lastKeyW = frame.width
                lastKeyH = frame.height
                lastKeyData = frame.data.copyOf(frame.size)
            }
            val surface = activeSurface
            if (surface == null || !surface.isValid || parked) {
                popAndRecycleHead()
                if (codec != null) waitingForKeyframe = true
                continue
            }
            applyVideoPriority(surface)

            val sizeChanged = configuredWidth != frame.width || configuredHeight != frame.height
            val canAdaptInPlace = codec != null &&
                configuredCodec == frame.codecType &&
                adaptiveEnabled &&
                frame.width <= maxConfiguredWidth &&
                frame.height <= maxConfiguredHeight
            val needReconfig = codec == null ||
                configuredCodec != frame.codecType ||
                (sizeChanged && !canAdaptInPlace)

            if (needReconfig) {
                if (!frame.key) {
                    popAndRecycleHead()
                    waitForKeyframe()
                    continue
                }
                if (!createCodecLocked(frame.codecType, frame.width, frame.height, surface)) {
                    popAndRecycleHead()
                    waitForKeyframe()
                    continue
                }
                // Codec is now starting asynchronously; keep this keyframe at head for onInputBufferAvailable.
                return
            }
            if (sizeChanged && !frame.key) {
                popAndRecycleHead()
                waitForKeyframe()
                continue
            }
            if (waitingForKeyframe && !frame.key) {
                popAndRecycleHead()
                waitForKeyframe()
                continue
            }

            val c = codec ?: return
            val inIdx = availableInputs.removeFirstOrNull() ?: return
            val dequeued = synchronized(inputQueueLock) { pendingInputs.removeFirst() }
            if (sizeChanged && dequeued.key) {
                configuredWidth = dequeued.width
                configuredHeight = dequeued.height
            }

            try {
                val inBuf = checkNotNull(c.getInputBuffer(inIdx))
                inBuf.clear()
                if (inBuf.capacity() < dequeued.size) {
                    Log.w(TAG, "Input buffer (${inBuf.capacity()}) smaller than frame (${dequeued.size}); recreating decoder")
                    c.queueInputBuffer(inIdx, 0, 0, 0L, 0)
                    minInputSizeBytes = maxOf(minInputSizeBytes, dequeued.size * 2)
                    if (dequeued.key && createCodecLocked(dequeued.codecType, dequeued.width, dequeued.height, surface, minInputSizeBytes)) {
                        synchronized(inputQueueLock) { pendingInputs.addFirst(dequeued) }
                        return
                    }
                    synchronized(inputQueueLock) { recycleFrameLocked(dequeued.data) }
                    waitForKeyframe()
                    continue
                }
                inBuf.put(dequeued.data, 0, dequeued.size)
                synchronized(inputQueueLock) { recycleFrameLocked(dequeued.data) }
                advancePts(dequeued.hostUs)
                if (dequeued.key) {
                    if (pendingStreamSwitch) {
                        activeStreamGen += 1
                        pendingStreamSwitch = false
                    }
                    lastKeySubmittedMs = SystemClock.uptimeMillis()
                }
                DecodedFrameSizeLedger.record(ptsUs * 1000L, dequeued.width, dequeued.height, activeStreamGen)
                recordInputTime(ptsUs, System.nanoTime())
                val flags = if (dequeued.key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                prepareFrameQueuedLocked(dequeued.key, ptsUs)
                c.queueInputBuffer(inIdx, 0, dequeued.size, ptsUs, flags)
                finishFrameQueuedLocked()

                if (activeDecoderTier < 2 &&
                    inputsWithoutOutput >= 15 &&
                    SystemClock.uptimeMillis() - inputStartedMs >= 1_500L
                ) {
                    minDecoderTier = activeDecoderTier + 1
                    Log.w(TAG, "No output after $inputsWithoutOutput frames on tier $activeDecoderTier; escalating to tier $minDecoderTier")
                    releaseCodecLocked()
                    waitForKeyframe()
                    return
                }
            } catch (e: Throwable) {
                Log.w(TAG, "Decode error, resetting codec: ${e.message}")
                releaseCodecLocked()
                waitForKeyframe()
                return
            }
        }
    }

    private fun popAndRecycleHead() {
        synchronized(inputQueueLock) {
            pendingInputs.removeFirstOrNull()?.let { recycleFrameLocked(it.data) }
        }
    }

    private fun createCodecLocked(
        codecType: Int,
        width: Int,
        height: Int,
        surface: Surface,
        requiredInputBytes: Int = minInputSizeBytes,
    ): Boolean {
        releaseCodecLocked()
        val mime = if (codecType == 1) MediaFormat.MIMETYPE_VIDEO_HEVC else MediaFormat.MIMETYPE_VIDEO_AVC
        val w = width.coerceAtLeast(64)
        val h = height.coerceAtLeast(64)
        val targetInputBytes = maxOf(requiredInputBytes, (w * h) / 2, 1_572_864)
        var lastError: String? = null

        // Tier 1: Prefer a hardware decoder advertising FEATURE_LowLatency (e.g. c2.qti.*.decoder.low_latency).
        if (minDecoderTier <= 0) {
            try {
                val mc = createPreferredDecoder(mime)
                val caps = runCatching { mc.codecInfo.getCapabilitiesForType(mime) }.getOrNull()
                val lowLatency = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
                    caps?.isFeatureSupported(MediaCodecInfo.CodecCapabilities.FEATURE_LowLatency) == true
                val format = MediaFormat.createVideoFormat(mime, w, h).apply {
                    if (lowLatency) {
                        setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                    }
                    if (mc.name.startsWith("c2.qti.", ignoreCase = true)) {
                        setInteger("vendor.qti-ext-dec-low-latency.enable", 1)
                    }
                    val displayHz = (surface as? DecoderRenderSurface)?.renderer?.displayHz ?: 60f
                    setFloat(MediaFormat.KEY_OPERATING_RATE, maxOf(displayHz, 120f))
                    setInteger(MediaFormat.KEY_PRIORITY, 0)
                    setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, targetInputBytes)
                    setInteger(MediaFormat.KEY_COLOR_STANDARD, MediaFormat.COLOR_STANDARD_BT709)
                    setInteger(MediaFormat.KEY_COLOR_RANGE, MediaFormat.COLOR_RANGE_LIMITED)
                    setInteger(MediaFormat.KEY_COLOR_TRANSFER, MediaFormat.COLOR_TRANSFER_SDR_VIDEO)
                }
                val adaptive = caps?.isFeatureSupported(MediaCodecInfo.CodecCapabilities.FEATURE_AdaptivePlayback) == true
                var maxW = w
                var maxH = h
                var usedAdaptive = false
                if (adaptive) {
                    val vc = caps?.videoCapabilities
                    val candSquareW = maxOf(w, 2560)
                    val candSquareH = maxOf(h, 2560)
                    when {
                        vc?.isSizeSupported(candSquareW, candSquareH) == true -> {
                            maxW = candSquareW
                            maxH = candSquareH
                            usedAdaptive = true
                        }
                        vc?.isSizeSupported(w, h) == true -> usedAdaptive = true
                    }
                    if (usedAdaptive) {
                        format.setInteger(MediaFormat.KEY_MAX_WIDTH, maxW)
                        format.setInteger(MediaFormat.KEY_MAX_HEIGHT, maxH)
                    }
                }
                if (tryConfigureAndStart(mc, format, surface, codecType, w, h, usedAdaptive, maxW, maxH, tier = 0)) {
                    Log.i(TAG, "Configured $mime (${mc.name}) ${w}x${h} (async lowLatency=$lowLatency adaptive=$usedAdaptive max=${maxW}x${maxH})")
                    return true
                }
            } catch (e: Throwable) {
                lastError = e.message ?: e.javaClass.simpleName
                Log.w(TAG, "Tier-1 configure failed for $mime ${w}x${h}: $lastError")
            }
        }

        // Tier 2: Minimal bare MediaFormat on default decoder (maximum Huawei Kirin / OEM compatibility)
        if (minDecoderTier <= 1) {
            try {
                val mc = MediaCodec.createDecoderByType(mime)
                val bare = MediaFormat.createVideoFormat(mime, w, h)
                if (tryConfigureAndStart(mc, bare, surface, codecType, w, h, false, w, h, tier = 1)) {
                    Log.i(TAG, "Configured $mime (${mc.name}) ${w}x${h} in async bare compatibility mode")
                    return true
                }
            } catch (e: Throwable) {
                lastError = e.message ?: e.javaClass.simpleName
                Log.w(TAG, "Tier-2 bare configure failed for $mime ${w}x${h}: $lastError")
            }
        }

        // Tier 3: Try any other available decoder for this MIME (prefer software if escalating from HW stall)
        val defaultName = runCatching {
            val tmp = MediaCodec.createDecoderByType(mime)
            val n = tmp.name
            tmp.release()
            n
        }.getOrNull()
        val candidates = runCatching {
            MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
                .filter { !it.isEncoder && it.supportedTypes.any { t -> t.equals(mime, ignoreCase = true) } }
                .sortedBy { info ->
                    val isSw = info.name.startsWith("c2.android.", true) || info.name.startsWith("OMX.google.", true)
                    when {
                        minDecoderTier >= 2 && isSw -> 0
                        info.name == defaultName -> 2
                        else -> 1
                    }
                }
        }.getOrDefault(emptyList())
        for (info in candidates) {
            try {
                val mc = MediaCodec.createByCodecName(info.name)
                val bare = MediaFormat.createVideoFormat(mime, w, h)
                if (tryConfigureAndStart(mc, bare, surface, codecType, w, h, false, w, h, tier = 2)) {
                    Log.i(TAG, "Configured fallback decoder ${info.name} for $mime ${w}x${h}")
                    return true
                }
            } catch (e: Throwable) {
                lastError = "${info.name}: ${e.message ?: e.javaClass.simpleName}"
                Log.w(TAG, "Fallback decoder ${info.name} failed for $mime ${w}x${h}: ${e.message}")
            }
        }

        Log.e(TAG, "All decoders failed for $mime ${w}x${h}: $lastError")
        if (codecType == 1) {
            if (!hevcFallbackRequested) {
                hevcFallbackRequested = true
                awaitingH264 = true
                lastKeyData = null
                minDecoderTier = 0
                stopRecovery()
                releaseCodecLocked()
                onHevcInitFailed(decoderToken)
            }
            return false
        }
        val now = SystemClock.uptimeMillis()
        if (now - lastErrorReportedMs > 4_000L) {
            lastErrorReportedMs = now
            onDecodeError(decoderToken, "视频解码器初始化失败（H.264 ${w}x${h}）：${lastError ?: "不支持"}")
        }
        releaseCodecLocked()
        return false
    }

    private fun tryConfigureAndStart(
        mc: MediaCodec,
        format: MediaFormat,
        surface: Surface,
        codecType: Int,
        w: Int,
        h: Int,
        adaptive: Boolean,
        maxW: Int,
        maxH: Int,
        tier: Int,
    ): Boolean {
        return try {
            mc.setCallback(codecCallback, codecHandler)
            mc.configure(format, surface, null, 0)
            runCatching { mc.setVideoScalingMode(MediaCodec.VIDEO_SCALING_MODE_SCALE_TO_FIT) }
            mc.start()
            codec = mc
            availableInputs.clear()
            configuredCodec = codecType
            configuredWidth = w
            configuredHeight = h
            adaptiveEnabled = adaptive
            maxConfiguredWidth = maxW
            maxConfiguredHeight = maxH
            activeDecoderTier = tier
            inputStartedMs = SystemClock.uptimeMillis()
            inputsWithoutOutput = 0
            inFlightFrames = 0
            waitingForKeyframe = true
            true
        } catch (e: Throwable) {
            runCatching { mc.release() }
            throw e
        }
    }

    private fun releaseCodecLocked() {
        codecHandler.removeCallbacks(warmExpiryRunnable)
        parked = false
        val c = codec
        codec = null
        availableInputs.clear()
        configuredCodec = -1
        configuredWidth = 0
        configuredHeight = 0
        adaptiveEnabled = false
        maxConfiguredWidth = 0
        maxConfiguredHeight = 0
        outputFormatWidth = 0
        outputFormatHeight = 0
        inFlightFrames = 0
        if (c != null) {
            try {
                c.stop()
            } catch (_: Throwable) {
            }
            try {
                c.release()
            } catch (_: Throwable) {
            }
        }
    }

    fun destroy() {
        synchronized(inputQueueLock) {
            destroyed = true
            while (pendingInputs.isNotEmpty()) {
                recycleFrameLocked(pendingInputs.removeFirst().data)
            }
        }
        codecHandler.post {
            activeSurface = null
            stopRecovery()
            releaseCodecLocked()
            placeholder?.release()
            placeholderTexture?.release()
        }
        codecThread.quitSafely()
    }

    private class InputFrame(
        val token: Long,
        val codecType: Int,
        val key: Boolean,
        val width: Int,
        val height: Int,
        val data: ByteArray,
        val size: Int,
        val hostUs: Long,
    )

    companion object {
        private val hevcSupported by lazy {
            runCatching {
                MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.any {
                    isHevcDecoder(it.name, it.isEncoder, it.isHardwareAccelerated, it.supportedTypes)
                }
            }.getOrDefault(false)
        }

        fun supportsHevcDecoding(): Boolean = hevcSupported

        private fun createPreferredDecoder(mime: String): MediaCodec {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val lowLatencyName = runCatching {
                    MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.firstOrNull { info ->
                        !info.isEncoder &&
                            info.isHardwareAccelerated &&
                            !info.name.endsWith(".secure", ignoreCase = true) &&
                            info.supportedTypes.any { it.equals(mime, ignoreCase = true) } &&
                            runCatching {
                                info.getCapabilitiesForType(mime)
                                    .isFeatureSupported(MediaCodecInfo.CodecCapabilities.FEATURE_LowLatency)
                            }.getOrDefault(false)
                    }?.name
                }.getOrNull()
                if (lowLatencyName != null) {
                    runCatching { return MediaCodec.createByCodecName(lowLatencyName) }
                }
            }
            return MediaCodec.createDecoderByType(mime)
        }

        internal fun isHevcDecoder(
            name: String, isEncoder: Boolean, isHardwareAccelerated: Boolean, supportedTypes: Array<String>,
        ): Boolean =
            !isEncoder && isHardwareAccelerated && !name.endsWith(".secure", ignoreCase = true) &&
                supportedTypes.any { it.equals(MediaFormat.MIMETYPE_VIDEO_HEVC, ignoreCase = true) }

        private const val TAG = "RcVideoDecoder"
        private const val MAX_POOLED_BYTES = 2 * 1024 * 1024
        private const val MAX_QUEUED_FRAMES = 4
        private const val MIN_KEYFRAME_REQUEST_INTERVAL_MS = 500L
        private const val RECOVERY_RETRY_MS = 500L
    }
}
