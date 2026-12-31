package com.rc.android.video

import android.content.Context
import android.graphics.SurfaceTexture
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.PerformanceHintManager
import android.os.Process
import android.os.SystemClock.uptimeMillis
import android.util.Log
import android.view.Surface
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

internal class DecoderRenderSurface(texture: SurfaceTexture, val renderer: GlVideoRenderer) : Surface(texture)

// Whichever side finishes second releases the TextureView's SurfaceTexture.
internal class TextureWindowSurface(private val texture: SurfaceTexture) : Surface(texture) {
    private val done = AtomicBoolean()
    fun viewDestroyed() = done.getAndSet(true)
    fun glDetached() { release(); if (done.getAndSet(true)) texture.release() }
}

/** MediaCodec -> SurfaceTexture (OES) -> native window. All GL work stays on one looper. */
internal class GlVideoRenderer(
    private val context: Context, private val hub: Boolean,
    private val ready: (Surface) -> Unit, private val destroyed: (Surface) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())
    @Volatile private var current: Window? = null
    @Volatile private var params = VideoParams()
    @Volatile private var color: ((Float, Float, Float) -> Unit)? = null
    var firstFrame: (() -> Unit)? = null // main thread
    @Volatile var displayHz = 60f
        private set
    @Volatile var videoFocused = true
        private set
    @Volatile var videoOccluded = false
        private set

    fun configure(p: VideoParams, onColor: ((Float, Float, Float) -> Unit)? = null) {
        color = onColor
        if (params != p) { params = p; current?.redraw() }
    }

    fun visibility(focused: Boolean, occluded: Boolean) {
        if (focused == videoFocused && occluded == videoOccluded) return
        videoFocused = focused; videoOccluded = occluded
        current?.redraw()
    }

    fun start(surface: Surface, w: Int, h: Int, hz: Float) {
        stop()
        displayHz = hz.coerceAtLeast(30f)
        Window(surface, w, h).also { current = it; it.begin() }
    }

    fun updateDisplayHz(hz: Float) {
        val clamped = hz.coerceAtLeast(30f)
        if (clamped == displayHz) return
        displayHz = clamped
        current?.refreshHint()
    }

    fun resize(w: Int, h: Int) { current?.resize(w, h) }

    fun stop() {
        val window = synchronized(this) { current.also { current = null } }
        window?.retire()
    }

    private inner class Window(val output: Surface, w: Int, h: Int) : HandlerThread("rc-gl-video") {
        private val gl = VideoGl(hub)
        private val stage = if (hub) HubVideoStage(gl, params.token) else null
        private val sampler = if (hub) HubColorSampler(gl) else null
        private val detached = CountDownLatch(1)
        private lateinit var queue: Handler
        private var texture: SurfaceTexture? = null
        private var input: Surface? = null
        private var published = false
        private var vw = w.coerceAtLeast(1)
        private var vh = h.coerceAtLeast(1)
        private var sw = 0
        private var sh = 0
        private var gen = 0
        private var latched = false
        private var fitted: VideoRect? = null
        private var firstSwap = true
        private var active: Boolean? = null
        private var hint: PerformanceHintManager.Session? = null
        private var lastUnfocused = 0L
        private var lastParams = params
        private var pendingFrame = false
        private var explicit = true
        private var queued = false
        private var lastSwapNs = 0L
        private val render = Runnable { queued = false; draw() }
        private val armTimer = Runnable { explicit = true; schedule() }
        private val colorTimer = Runnable { sample() }

        fun begin() {
            start()
            queue = Handler(looper)
            queue.post {
                if (current !== this) return@post
                val source = if (gl.open(output)) {
                    val st = SurfaceTexture(gl.oes)
                    texture = st
                    st.setOnFrameAvailableListener({ pendingFrame = true; schedule() }, queue)
                    DecoderRenderSurface(st, this@GlVideoRenderer).also { input = it }
                } else {
                    gl.close()
                    Log.e("GlVideoRenderer", "EGL initialization failed; using the native window")
                    output
                }
                synchronized(this@GlVideoRenderer) {
                    if (current === this) { ready(source); published = true }
                }
                if (texture != null) schedule()
            }
        }

        fun resize(w: Int, h: Int) { queue.post { vw = w.coerceAtLeast(1); vh = h.coerceAtLeast(1); explicit = true; schedule() } }
        fun redraw() { queue.post { explicit = true; schedule() } }
        fun refreshHint() { queue.post { active = null; updatePriority() } }
        // Draw immediately when the display queue is clear, but coalesce bursts arriving
        // faster than one display VSync so SurfaceFlinger's FIFO BLAST queue never piles up.
        private fun schedule() {
            if (queued) return
            queued = true
            val minPeriodNs = (1_000_000_000.0 / displayHz.coerceAtLeast(30f)).toLong() - 2_000_000L
            val elapsedNs = System.nanoTime() - lastSwapNs
            if (lastSwapNs == 0L || elapsedNs >= minPeriodNs) {
                queue.post(render)
            } else {
                val delayMs = ((minPeriodNs - elapsedNs) / 1_000_000L).coerceAtLeast(1L)
                queue.postDelayed(render, delayMs)
            }
        }

        fun retire() {
            quit()
            if (output is TextureWindowSurface) return
            try {
                if (!detached.await(1500, TimeUnit.MILLISECONDS)) Log.w("GlVideoRenderer", "Window detach timed out")
            } catch (_: InterruptedException) { Thread.currentThread().interrupt() }
        }

        override fun run() {
            try { super.run() } finally {
                try {
                    if (published && input == null) destroyed(output)
                    gl.detach()
                } finally {
                    (output as? TextureWindowSurface)?.glDetached()
                    detached.countDown()
                }
                try { if (published) input?.let(destroyed) } finally {
                    if (Build.VERSION.SDK_INT >= 31) hint?.close()
                    input?.release(); texture?.release(); gl.close()
                }
            }
        }

        private fun updatePriority() {
            val focused = videoFocused && !videoOccluded
            if (active == focused) return
            active = focused
            try { Process.setThreadPriority(if (focused) Process.THREAD_PRIORITY_DISPLAY else Process.THREAD_PRIORITY_DEFAULT) }
            catch (e: SecurityException) { Log.w("GlVideoRenderer", "Display thread priority denied", e) }
            if (Build.VERSION.SDK_INT >= 31) {
                hint?.close()
                hint = if (focused) context.getSystemService(PerformanceHintManager::class.java)
                    ?.createHintSession(intArrayOf(Process.myTid()), (1_000_000_000.0 / displayHz).toLong()) else null
            }
        }

        private fun draw() {
            val st = texture ?: return
            if (current !== this) return
            updatePriority()
            val p = params
            val now = uptimeMillis()
            val force = explicit
            explicit = false
            val initialW = if (sw > 0) sw else p.w
            val initialH = if (sh > 0) sh else p.h
            stage?.beforeLatch(p, vw, vh, initialW, initialH, gen, now)
            var resized = false
            if (pendingFrame) {
                pendingFrame = false
                try { st.updateTexImage() } catch (e: IllegalStateException) {
                    Log.w("GlVideoRenderer", "Cannot latch the decoder buffer", e); return
                } // latches the newest available buffer, not one per notification
                st.getTransformMatrix(gl.matrix)
                val timestamp = st.timestamp
                val packed = DecodedFrameSizeLedger.lookupPacked(timestamp)
                if (packed != 0L) {
                    val w = (packed ushr 32).toInt()
                    val h = packed.toInt()
                    resized = latched && sw > 0 && (w != sw || h != sh)
                    if (w != sw || h != sh) fitted = null
                    sw = w; sh = h
                }
                DecodedFrameSizeLedger.lookupGen(timestamp).takeIf { it > 0 }?.let { gen = it }
                if (!latched || resized) sampler?.invalidate(now)
                latched = true
            }
            if (p.token != lastParams.token || p.w != lastParams.w || p.h != lastParams.h ||
                (p.sample && !lastParams.sample)) sampler?.invalidate(now)
            lastParams = p
            if (videoOccluded) return // still drain decoder output above
            val width = if (sw > 0) sw else p.w
            val height = if (sh > 0) sh else p.h
            val work = System.nanoTime()
            if (latched) {
                val target = if (!force) fitted else null
                val fit = target ?: p.fit(hub, vw, vh, width, height).also { fitted = it }
                val rect = stage?.rect(fit, width, height, gen, resized, now) ?: fit
                if (stage?.armed == true) {
                    queue.removeCallbacks(armTimer)
                    queue.postAtTime(armTimer, stage.armDeadline())
                    if (!force) return
                }
                if (!videoFocused && !force && stage?.animating != true) {
                    if (now - lastUnfocused < 50L) return
                    lastUnfocused = now
                }
                gl.draw(vw, vh, width, height, p, rect, videoFocused, stage)
            } else gl.clear(vw, vh)
            if (Build.VERSION.SDK_INT >= 31) hint?.reportActualWorkDuration((System.nanoTime() - work).coerceAtLeast(1))
            if (!gl.swap()) return
            lastSwapNs = System.nanoTime()
            if (latched && firstSwap) {
                firstSwap = false
                main.post { if (current === this) firstFrame?.invoke() }
            }
            if (stage?.animating == true) schedule() else sample()
        }

        private fun sample() {
            val s = sampler ?: return
            val p = params
            if (current !== this || !latched || !p.sample || !videoFocused || videoOccluded ||
                stage?.armed == true || stage?.animating == true) return
            val next = s.step(uptimeMillis(), p.token) { token, r, g, b ->
                main.post { if (current === this && params.token == token && params.sample &&
                    videoFocused && !videoOccluded) color?.invoke(r, g, b) }
            }
            queue.removeCallbacks(colorTimer)
            if (next != 0L) queue.postAtTime(colorTimer, next)
        }
    }
}
