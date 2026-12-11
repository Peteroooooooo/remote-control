package com.rc.android.video

import android.content.Context
import android.graphics.SurfaceTexture
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLSurface
import android.opengl.GLES11Ext
import android.opengl.GLES20
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.TextureView
import com.rc.android.ui.HubStageFit
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * Shared MediaCodec -> SurfaceTexture (OES) -> EGL/GLES 2.0 video renderer used by both:
 * - [GlVideoSurfaceView] (`SurfaceView`, opaque, zero extra latency) for Fullscreen control.
 * - [GlVideoTextureView] (`TextureView`, transparent RGBA, synchronized with Compose) for the
 *   Hub live preview stage, where GPU-driven rounded-rect aspect morphing, soft drop shadow,
 *   and 1-FBO cross-dissolve eliminate SurfaceFlinger layer wobble and switch-veil flashes.
 */
internal class GlVideoRenderer(
    private val transparentMode: Boolean,
    private val onDecoderSurfaceReady: (Surface) -> Unit,
    private val onDecoderSurfaceDestroyed: (Surface) -> Unit,
) {
    @Volatile private var streamWidth: Int = 1920
    @Volatile private var streamHeight: Int = 1080
    @Volatile private var zoomScale: Float = 1f
    @Volatile private var panX: Float = 0f
    @Volatile private var panY: Float = 0f
    @Volatile private var cornerRadiusPx: Float = 0f
    @Volatile private var outerCornerRadiusDp: Float = 14f
    @Volatile private var density: Float = 1f
    @Volatile private var hubStageMode: Boolean = false
    @Volatile private var darkTheme: Boolean = true
    @Volatile private var requestedSwitchToken: Int = 0
    @Volatile private var bgR: Float = 0f
    @Volatile private var bgG: Float = 0f
    @Volatile private var bgB: Float = 0f
    @Volatile private var sampleColorEnabled: Boolean = false
    @Volatile private var colorSampleDirty: Boolean = true
    @Volatile private var colorSampleDirtyMs: Long = 0L
    @Volatile private var onDominantColor: ((Float, Float, Float) -> Unit)? = null

    private var renderThread: RenderThread? = null

    fun updateRenderParams(
        streamW: Int,
        streamH: Int,
        zoom: Float,
        px: Float,
        py: Float,
        cornerRadius: Float,
        outsideR: Float = 0f,
        outsideG: Float = 0f,
        outsideB: Float = 0f,
        sampleColor: Boolean = false,
        dominantColorCallback: ((Float, Float, Float) -> Unit)? = null,
        stageMode: Boolean = false,
        outerRadiusDp: Float = 14f,
        screenDensity: Float = 1f,
        isDarkTheme: Boolean = true,
        switchToken: Int = 0,
    ) {
        val newW = streamW.coerceAtLeast(1)
        val newH = streamH.coerceAtLeast(1)
        val newZoom = zoom.coerceIn(1f, 6f)
        val newCornerRadius = cornerRadius.coerceAtLeast(0f)
        val newBgR = outsideR.coerceIn(0f, 1f)
        val newBgG = outsideG.coerceIn(0f, 1f)
        val newBgB = outsideB.coerceIn(0f, 1f)
        val newDensity = screenDensity.coerceAtLeast(0.5f)
        val sizeChanged = streamWidth != newW || streamHeight != newH
        val switchChanged = requestedSwitchToken != switchToken
        val sampleActivated = !sampleColorEnabled && sampleColor
        val sampleChanged = sampleColorEnabled != sampleColor
        val visualChanged = sizeChanged ||
            switchChanged ||
            zoomScale != newZoom ||
            panX != px ||
            panY != py ||
            cornerRadiusPx != newCornerRadius ||
            outerCornerRadiusDp != outerRadiusDp ||
            density != newDensity ||
            hubStageMode != stageMode ||
            darkTheme != isDarkTheme ||
            bgR != newBgR ||
            bgG != newBgG ||
            bgB != newBgB
        streamWidth = newW
        streamHeight = newH
        zoomScale = newZoom
        panX = px
        panY = py
        cornerRadiusPx = newCornerRadius
        outerCornerRadiusDp = outerRadiusDp
        density = newDensity
        hubStageMode = stageMode
        darkTheme = isDarkTheme
        requestedSwitchToken = switchToken
        bgR = newBgR
        bgG = newBgG
        bgB = newBgB
        sampleColorEnabled = sampleColor
        onDominantColor = dominantColorCallback
        if (sampleActivated || sizeChanged || switchChanged) {
            colorSampleDirtyMs = SystemClock.uptimeMillis()
            colorSampleDirty = true
        }
        if (visualChanged) {
            renderThread?.requestRender()
        } else if (sampleChanged) {
            renderThread?.wakeForColorSample()
        }
    }

    fun start(surface: Surface, width: Int, height: Int) {
        stop()
        val rt = RenderThread(surface, width.coerceAtLeast(1), height.coerceAtLeast(1))
        renderThread = rt
        rt.start()
    }

    fun onViewportChanged(width: Int, height: Int) {
        renderThread?.onViewportChanged(width.coerceAtLeast(1), height.coerceAtLeast(1))
    }

    fun stop() {
        val rt = renderThread
        renderThread = null
        rt?.shutdownAndJoin()
    }

    private inner class RenderThread(
        private val windowSurface: Surface,
        initW: Int,
        initH: Int,
    ) : Thread("rc-gl-video") {

        private val lock = Object()
        private val running = AtomicBoolean(true)
        private var pendingFrames = 0
        private var renderRequested = true
        private var viewportW = initW
        private var viewportH = initH

        private var eglDisplay: EGLDisplay = EGL14.EGL_NO_DISPLAY
        private var eglContext: EGLContext = EGL14.EGL_NO_CONTEXT
        private var eglSurface: EGLSurface = EGL14.EGL_NO_SURFACE
        private var program = 0
        private var oesTexId = 0
        private var surfaceTexture: SurfaceTexture? = null
        private var decoderSurface: Surface? = null

        private val stMatrix = FloatArray(16)
        private var uStMatrixLoc = -1
        private var uViewSizeLoc = -1
        private var uVideoRectLoc = -1
        private var uCornerRadiusLoc = -1
        private var uTexSizeLoc = -1
        private var uTexelsPerPxLoc = -1
        private var uBgColorLoc = -1
        private var uPrevTexSizeLoc = -1
        private var uMixLoc = -1
        private var uTransparentBgLoc = -1
        private var uTrayAlphaLoc = -1
        private var uDarkThemeLoc = -1
        private var uDensityLoc = -1
        private var aPosLoc = -1
        private var aTexLoc = -1

        // Lazily initialized 4x4 offscreen FBO for Hub tray dominant-color sampling
        private var colorSampleProgram = 0
        private var csAPosLoc = -1
        private var csATexLoc = -1
        private var csUStMatrixLoc = -1
        private var csUTexelSizeLoc = -1
        private var colorSampleFboId = 0
        private var colorSampleTexId = 0
        private var colorSampleFboReady = false
        private var colorSampleInitFailed = false
        private var lastColorSampleMs = 0L
        private val colorSampleBuf: ByteBuffer = ByteBuffer.allocateDirect(COLOR_SAMPLE_SIZE * COLOR_SAMPLE_SIZE * 4).order(ByteOrder.nativeOrder())

        // Lazily initialized 1-frame snapshot FBO for silky Hub monitor cross-dissolve
        private var copyProgram = 0
        private var cpAPosLoc = -1
        private var cpATexLoc = -1
        private var cpUStMatrixLoc = -1
        private var prevFboId = 0
        private var prevTexId = 0
        private var prevFboW = 0
        private var prevFboH = 0
        private var prevCopyInitFailed = false

        // Monitor-switch crossfade & aspect-morph state (only active in Hub transparent stage mode)
        private var lastAppliedSwitchToken = requestedSwitchToken
        private var switchArmed = false
        private var armedAtGen = 0
        private var armedAtW = 0
        private var armedAtH = 0
        private var armedAtMs = 0L
        private var hasPrevTex = false
        private var animating = false
        private var animUseCrossfade = false
        private var animStartMs = 0L
        private val animFromRect = FloatArray(4)
        private var animFromRadius = 0f
        private var animFromTray = 0f
        private var animFromTexW = 1f
        private var animFromTexH = 1f
        private val curDrawnRect = FloatArray(4)
        private var curDrawnRadius = 0f
        private var curDrawnTray = 0f
        private var curDrawnValid = false
        private var lastDrawnVw = 0
        private var lastDrawnVh = 0

        private val quadBuffer: FloatBuffer = ByteBuffer
            .allocateDirect(4 * 4 * 4)
            .order(ByteOrder.nativeOrder())
            .asFloatBuffer()
            .apply {
                // Full-screen triangle strip: x, y, u, v
                put(
                    floatArrayOf(
                        -1f, -1f, 0f, 0f,
                        1f, -1f, 1f, 0f,
                        -1f, 1f, 0f, 1f,
                        1f, 1f, 1f, 1f,
                    ),
                )
                position(0)
            }

        fun requestRender() {
            synchronized(lock) {
                renderRequested = true
                lock.notifyAll()
            }
        }

        fun wakeForColorSample() {
            synchronized(lock) {
                lock.notifyAll()
            }
        }

        fun onViewportChanged(w: Int, h: Int) {
            synchronized(lock) {
                viewportW = w
                viewportH = h
                renderRequested = true
                lock.notifyAll()
            }
        }

        fun shutdownAndJoin() {
            running.set(false)
            synchronized(lock) {
                lock.notifyAll()
            }
            try {
                join(1500)
            } catch (_: InterruptedException) {
            }
        }

        override fun run() {
            runCatching {
                android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_URGENT_DISPLAY)
            }
            if (!initGl()) {
                releaseGl()
                Log.e(TAG, "GL init failed; falling back to direct window Surface")
                onDecoderSurfaceReady(windowSurface)
                while (running.get()) {
                    synchronized(lock) {
                        if (running.get()) {
                            try {
                                lock.wait(200)
                            } catch (_: InterruptedException) {
                            }
                        }
                    }
                }
                onDecoderSurfaceDestroyed(windowSurface)
                return
            }

            val frameCbThread = HandlerThread(
                "rc-gl-frame-cb",
                android.os.Process.THREAD_PRIORITY_DISPLAY,
            ).apply { start() }
            val frameCbHandler = Handler(frameCbThread.looper)
            val st = SurfaceTexture(oesTexId)
            st.setOnFrameAvailableListener({
                synchronized(lock) {
                    pendingFrames += 1
                    renderRequested = true
                    lock.notifyAll()
                }
            }, frameCbHandler)
            val decSurf = Surface(st)
            surfaceTexture = st
            decoderSurface = decSurf
            onDecoderSurfaceReady(decSurf)

            var hasReceivedFrame = false
            var latchedW = 0
            var latchedH = 0
            var latchedGen = 0

            while (running.get()) {
                var drainCount = 0
                var needDraw = false
                var sampleTimerReady = false
                var vw = 0
                var vh = 0
                var keepGoing = true
                synchronized(lock) {
                    while (running.get() && !renderRequested && pendingFrames == 0 && !animating) {
                        val colorWait = pendingColorSampleWaitMs(hasReceivedFrame && !switchArmed)
                        val armWait = pendingArmTimeoutWaitMs()
                        val waitMs = combineWaitMs(colorWait, armWait)
                        if (waitMs == 0L) {
                            if (armWait == 0L) {
                                needDraw = true
                            } else {
                                sampleTimerReady = true
                            }
                            break
                        }
                        try {
                            if (waitMs > 0L) {
                                lock.wait(waitMs)
                            } else {
                                lock.wait()
                            }
                        } catch (_: InterruptedException) {
                            keepGoing = false
                            break
                        }
                    }
                    if (!running.get() || !keepGoing) {
                        keepGoing = false
                    } else {
                        drainCount = pendingFrames
                        pendingFrames = 0
                        needDraw = needDraw || renderRequested || drainCount > 0 || animating
                        renderRequested = false
                        vw = viewportW
                        vh = viewportH
                    }
                }
                if (!keepGoing) break

                if (needDraw) {
                    val nowMs = SystemClock.uptimeMillis()
                    if (lastDrawnVw > 0 && lastDrawnVh > 0 &&
                        (abs(vw - lastDrawnVw) > 2 || abs(vh - lastDrawnVh) > 2)
                    ) {
                        // Phone rotation / Hub resize: snap cleanly without morphing across orientations.
                        animating = false
                        switchArmed = false
                        curDrawnValid = false
                    }

                    // Arm a crossfade + morph snapshot the instant the user switches monitors.
                    // Skip re-arming if a host-initiated frame already started morphing within 250ms.
                    val reqToken = requestedSwitchToken
                    if (reqToken != lastAppliedSwitchToken) {
                        lastAppliedSwitchToken = reqToken
                        val justStartedMorph = animating && nowMs - animStartMs < 250L
                        if (transparentMode && hubStageMode && hasReceivedFrame && curDrawnValid && !justStartedMorph) {
                            val snapW = (if (latchedW > 0) latchedW else streamWidth).coerceAtLeast(1)
                            val snapH = (if (latchedH > 0) latchedH else streamHeight).coerceAtLeast(1)
                            if (capturePrevFramePass(snapW, snapH)) {
                                hasPrevTex = true
                                animFromTexW = snapW.toFloat()
                                animFromTexH = snapH.toFloat()
                            }
                            System.arraycopy(curDrawnRect, 0, animFromRect, 0, 4)
                            animFromRadius = curDrawnRadius
                            animFromTray = curDrawnTray
                            switchArmed = true
                            armedAtGen = latchedGen
                            armedAtW = latchedW
                            armedAtH = latchedH
                            armedAtMs = nowMs
                            animating = false
                        }
                    }

                    if (switchArmed && nowMs - armedAtMs >= SWITCH_ARM_TIMEOUT_MS) {
                        switchArmed = false
                    }

                    if (drainCount > 0) {
                        try {
                            repeat(drainCount) {
                                st.updateTexImage()
                            }
                            st.getTransformMatrix(stMatrix)
                            val ts = st.timestamp
                            val packed = DecodedFrameSizeLedger.lookupPacked(ts)
                            val fg = DecodedFrameSizeLedger.lookupGen(ts)
                            var fw = latchedW
                            var fh = latchedH
                            if (packed != 0L) {
                                val pw = (packed ushr 32).toInt()
                                val ph = (packed and 0xffffffffL).toInt()
                                if (pw > 0 && ph > 0) {
                                    fw = pw
                                    fh = ph
                                }
                            }
                            val sizeChanged = hasReceivedFrame &&
                                fw > 0 && fh > 0 &&
                                latchedW > 0 && latchedH > 0 &&
                                (fw != latchedW || fh != latchedH)
                            val genChanged = hasReceivedFrame && fg > 0 && armedAtGen > 0 && fg != armedAtGen
                            val armedSizeChanged = fw > 0 && fh > 0 &&
                                armedAtW > 0 && armedAtH > 0 &&
                                (fw != armedAtW || fh != armedAtH)

                            if (switchArmed && (genChanged || armedSizeChanged)) {
                                switchArmed = false
                                animating = true
                                animUseCrossfade = hasPrevTex && prevTexId != 0
                                animStartMs = SystemClock.uptimeMillis()
                                colorSampleDirtyMs = animStartMs
                                colorSampleDirty = true
                            } else if (!switchArmed && transparentMode && hubStageMode && curDrawnValid && sizeChanged) {
                                // Spontaneous aspect change (e.g. host monitor rotation or virtual display closed)
                                System.arraycopy(curDrawnRect, 0, animFromRect, 0, 4)
                                animFromRadius = curDrawnRadius
                                animFromTray = curDrawnTray
                                animating = true
                                animUseCrossfade = false
                                animStartMs = SystemClock.uptimeMillis()
                                colorSampleDirtyMs = animStartMs
                                colorSampleDirty = true
                            }

                            if (fw > 0 && fh > 0) {
                                if (latchedW != fw || latchedH != fh) {
                                    latchedW = fw
                                    latchedH = fh
                                    colorSampleDirtyMs = SystemClock.uptimeMillis()
                                    colorSampleDirty = true
                                }
                            }
                            if (fg > 0) {
                                latchedGen = fg
                            }
                            if (!hasReceivedFrame) {
                                hasReceivedFrame = true
                                colorSampleDirtyMs = SystemClock.uptimeMillis()
                                colorSampleDirty = true
                            }
                        } catch (e: Throwable) {
                            Log.w(TAG, "updateTexImage failed: ${e.message}")
                        }
                    }

                    drawFrame(vw, vh, hasReceivedFrame, latchedW, latchedH)
                    if (hasReceivedFrame && !switchArmed) {
                        maybeSampleDominantColor()
                    }
                } else if (sampleTimerReady && hasReceivedFrame && !switchArmed) {
                    maybeSampleDominantColor()
                }
            }

            onDecoderSurfaceDestroyed(decSurf)
            releaseGl()
            frameCbThread.quitSafely()
        }

        private fun pendingArmTimeoutWaitMs(): Long {
            if (!switchArmed) return -1L
            val elapsed = SystemClock.uptimeMillis() - armedAtMs
            return if (elapsed >= SWITCH_ARM_TIMEOUT_MS) {
                0L
            } else {
                (SWITCH_ARM_TIMEOUT_MS - elapsed).coerceAtLeast(1L)
            }
        }

        private fun combineWaitMs(a: Long, b: Long): Long {
            if (a == 0L || b == 0L) return 0L
            if (a < 0L) return b
            if (b < 0L) return a
            return minOf(a, b)
        }

        private fun drawFrame(
            vw: Int,
            vh: Int,
            hasFrame: Boolean,
            latchedW: Int,
            latchedH: Int,
        ) {
            lastDrawnVw = vw
            lastDrawnVh = vh

            if (!hasFrame) {
                GLES20.glViewport(0, 0, vw, vh)
                if (transparentMode) {
                    GLES20.glClearColor(0f, 0f, 0f, 0f)
                } else {
                    GLES20.glClearColor(0f, 0f, 0f, 1f)
                }
                GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT)
                EGL14.eglSwapBuffers(eglDisplay, eglSurface)
                return
            }

            val cw = vw.toFloat().coerceAtLeast(1f)
            val ch = vh.toFloat().coerceAtLeast(1f)
            val sw = (if (latchedW > 0) latchedW else streamWidth).coerceAtLeast(1).toFloat()
            val sh = (if (latchedH > 0) latchedH else streamHeight).coerceAtLeast(1).toFloat()
            val dens = density.coerceAtLeast(0.5f)

            val left: Float
            val top: Float
            val scaledW: Float
            val scaledH: Float
            val activeRadius: Float
            val activeTray: Float
            val activeMix: Float

            if (transparentMode && hubStageMode) {
                val stage = HubStageFit.compute(
                    fw = cw / dens,
                    fh = ch / dens,
                    pw = sw,
                    ph = sh,
                    outerR = outerCornerRadiusDp,
                )
                val targetL = stage.x * dens
                val targetT = stage.y * dens
                val targetW = stage.w * dens
                val targetH = stage.h * dens
                val targetR = stage.radius * dens
                val targetTray = if (stage.tray) 1f else 0f

                if (switchArmed && hasPrevTex && prevTexId != 0) {
                    left = animFromRect[0]
                    top = animFromRect[1]
                    scaledW = animFromRect[2].coerceAtLeast(1f)
                    scaledH = animFromRect[3].coerceAtLeast(1f)
                    activeRadius = animFromRadius
                    activeTray = animFromTray
                    activeMix = 0f
                } else if (animating) {
                    val elapsed = (SystemClock.uptimeMillis() - animStartMs).coerceAtLeast(0L)
                    val rawT = (elapsed.toFloat() / SWITCH_ANIM_MS.toFloat()).coerceIn(0f, 1f)
                    val inv = 1f - rawT
                    val ease = 1f - inv * inv * inv
                    left = animFromRect[0] + (targetL - animFromRect[0]) * ease
                    top = animFromRect[1] + (targetT - animFromRect[1]) * ease
                    scaledW = (animFromRect[2] + (targetW - animFromRect[2]) * ease).coerceAtLeast(1f)
                    scaledH = (animFromRect[3] + (targetH - animFromRect[3]) * ease).coerceAtLeast(1f)
                    activeRadius = animFromRadius + (targetR - animFromRadius) * ease
                    activeTray = animFromTray + (targetTray - animFromTray) * ease
                    activeMix = if (animUseCrossfade && prevTexId != 0) ease else 1f
                    if (rawT >= 1f) {
                        animating = false
                    }
                } else {
                    left = targetL
                    top = targetT
                    scaledW = targetW.coerceAtLeast(1f)
                    scaledH = targetH.coerceAtLeast(1f)
                    activeRadius = targetR
                    activeTray = targetTray
                    activeMix = 1f
                }
                curDrawnRect[0] = left
                curDrawnRect[1] = top
                curDrawnRect[2] = scaledW
                curDrawnRect[3] = scaledH
                curDrawnRadius = activeRadius
                curDrawnTray = activeTray
                curDrawnValid = true
            } else {
                val streamAspect = (sw / sh).coerceIn(0.25f, 4.0f)
                val viewAspect = cw / ch
                val baseW: Float
                val baseH: Float
                if (viewAspect > streamAspect) {
                    baseH = ch
                    baseW = ch * streamAspect
                } else {
                    baseW = cw
                    baseH = cw / streamAspect
                }
                val z = zoomScale
                scaledW = baseW * z
                scaledH = baseH * z
                left = cw * 0.5f + panX - scaledW * 0.5f
                top = ch * 0.5f + panY - scaledH * 0.5f
                activeRadius = cornerRadiusPx
                activeTray = 0f
                activeMix = 1f
            }

            GLES20.glViewport(0, 0, vw, vh)
            if (transparentMode) {
                GLES20.glClearColor(0f, 0f, 0f, 0f)
            } else {
                GLES20.glClearColor(0f, 0f, 0f, 1f)
            }
            GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT)

            GLES20.glUseProgram(program)

            GLES20.glActiveTexture(GLES20.GL_TEXTURE0)
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, oesTexId)

            if (activeMix < 0.998f && prevTexId != 0) {
                GLES20.glActiveTexture(GLES20.GL_TEXTURE1)
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, prevTexId)
            }

            GLES20.glUniformMatrix4fv(uStMatrixLoc, 1, false, stMatrix, 0)
            GLES20.glUniform2f(uViewSizeLoc, cw, ch)
            GLES20.glUniform4f(uVideoRectLoc, left, top, scaledW, scaledH)
            GLES20.glUniform1f(uCornerRadiusLoc, activeRadius)
            val texelsPerPx = (sw / scaledW.coerceAtLeast(1f)).coerceIn(0.05f, 8f)
            GLES20.glUniform2f(uTexSizeLoc, sw, sh)
            GLES20.glUniform1f(uTexelsPerPxLoc, texelsPerPx)
            GLES20.glUniform3f(uBgColorLoc, bgR, bgG, bgB)
            if (transparentMode) {
                GLES20.glUniform2f(uPrevTexSizeLoc, animFromTexW.coerceAtLeast(1f), animFromTexH.coerceAtLeast(1f))
                GLES20.glUniform1f(uMixLoc, activeMix)
                GLES20.glUniform1f(uTrayAlphaLoc, activeTray)
                GLES20.glUniform1f(uDarkThemeLoc, if (darkTheme) 1f else 0f)
                GLES20.glUniform1f(uDensityLoc, dens)
            }

            quadBuffer.position(0)
            GLES20.glEnableVertexAttribArray(aPosLoc)
            GLES20.glVertexAttribPointer(aPosLoc, 2, GLES20.GL_FLOAT, false, 16, quadBuffer)

            quadBuffer.position(2)
            GLES20.glEnableVertexAttribArray(aTexLoc)
            GLES20.glVertexAttribPointer(aTexLoc, 2, GLES20.GL_FLOAT, false, 16, quadBuffer)

            GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)

            GLES20.glDisableVertexAttribArray(aPosLoc)
            GLES20.glDisableVertexAttribArray(aTexLoc)
            if (activeMix < 0.998f && prevTexId != 0) {
                GLES20.glActiveTexture(GLES20.GL_TEXTURE1)
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, 0)
            }
            GLES20.glActiveTexture(GLES20.GL_TEXTURE0)
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, 0)

            EGL14.eglSwapBuffers(eglDisplay, eglSurface)
        }

        private fun ensurePrevFrameGl(srcW: Int, srcH: Int): Boolean {
            if (prevCopyInitFailed) return false
            val maxSide = max(srcW, srcH).coerceAtLeast(1)
            val scale = if (maxSide > PREV_SNAPSHOT_MAX_SIDE) PREV_SNAPSHOT_MAX_SIDE.toFloat() / maxSide else 1f
            val tw = (srcW * scale).roundToInt().coerceAtLeast(16)
            val th = (srcH * scale).roundToInt().coerceAtLeast(16)

            if (copyProgram == 0) {
                val prog = buildProgram(COLOR_SAMPLE_VERTEX_SHADER, COPY_OES_FRAGMENT_SHADER)
                if (prog == 0) {
                    prevCopyInitFailed = true
                    return false
                }
                copyProgram = prog
                cpAPosLoc = GLES20.glGetAttribLocation(prog, "aPos")
                cpATexLoc = GLES20.glGetAttribLocation(prog, "aTex")
                cpUStMatrixLoc = GLES20.glGetUniformLocation(prog, "uStMatrix")
                val uTex = GLES20.glGetUniformLocation(prog, "uTex")
                if (uTex >= 0) {
                    GLES20.glUseProgram(prog)
                    GLES20.glUniform1i(uTex, 0)
                    GLES20.glUseProgram(0)
                }
            }
            if (prevTexId == 0) {
                val tex = IntArray(1)
                GLES20.glGenTextures(1, tex, 0)
                prevTexId = tex[0]
                if (prevTexId == 0) {
                    prevCopyInitFailed = true
                    return false
                }
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, prevTexId)
                GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR)
                GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MAG_FILTER, GLES20.GL_LINEAR)
                GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_S, GLES20.GL_CLAMP_TO_EDGE)
                GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_T, GLES20.GL_CLAMP_TO_EDGE)
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, 0)
            }
            if (prevFboId == 0) {
                val fbo = IntArray(1)
                GLES20.glGenFramebuffers(1, fbo, 0)
                prevFboId = fbo[0]
                if (prevFboId == 0) {
                    prevCopyInitFailed = true
                    return false
                }
            }
            if (prevFboW != tw || prevFboH != th) {
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, prevTexId)
                GLES20.glTexImage2D(
                    GLES20.GL_TEXTURE_2D,
                    0,
                    GLES20.GL_RGBA,
                    tw,
                    th,
                    0,
                    GLES20.GL_RGBA,
                    GLES20.GL_UNSIGNED_BYTE,
                    null,
                )
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, 0)

                GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, prevFboId)
                GLES20.glFramebufferTexture2D(
                    GLES20.GL_FRAMEBUFFER,
                    GLES20.GL_COLOR_ATTACHMENT0,
                    GLES20.GL_TEXTURE_2D,
                    prevTexId,
                    0,
                )
                val status = GLES20.glCheckFramebufferStatus(GLES20.GL_FRAMEBUFFER)
                GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, 0)
                if (status != GLES20.GL_FRAMEBUFFER_COMPLETE) {
                    Log.w(TAG, "Prev-frame FBO incomplete: 0x${status.toString(16)}")
                    prevCopyInitFailed = true
                    return false
                }
                prevFboW = tw
                prevFboH = th
            }
            return true
        }

        private fun capturePrevFramePass(srcW: Int, srcH: Int): Boolean {
            if (!ensurePrevFrameGl(srcW, srcH)) return false

            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, prevFboId)
            GLES20.glViewport(0, 0, prevFboW, prevFboH)

            GLES20.glUseProgram(copyProgram)
            GLES20.glActiveTexture(GLES20.GL_TEXTURE0)
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, oesTexId)
            GLES20.glUniformMatrix4fv(cpUStMatrixLoc, 1, false, stMatrix, 0)

            quadBuffer.position(0)
            GLES20.glEnableVertexAttribArray(cpAPosLoc)
            GLES20.glVertexAttribPointer(cpAPosLoc, 2, GLES20.GL_FLOAT, false, 16, quadBuffer)

            quadBuffer.position(2)
            GLES20.glEnableVertexAttribArray(cpATexLoc)
            GLES20.glVertexAttribPointer(cpATexLoc, 2, GLES20.GL_FLOAT, false, 16, quadBuffer)

            GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)

            GLES20.glDisableVertexAttribArray(cpAPosLoc)
            GLES20.glDisableVertexAttribArray(cpATexLoc)
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, 0)
            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, 0)
            return true
        }

        private fun releasePrevFrameGl() {
            if (prevFboId != 0) {
                GLES20.glDeleteFramebuffers(1, intArrayOf(prevFboId), 0)
                prevFboId = 0
            }
            if (prevTexId != 0) {
                GLES20.glDeleteTextures(1, intArrayOf(prevTexId), 0)
                prevTexId = 0
            }
            if (copyProgram != 0) {
                GLES20.glDeleteProgram(copyProgram)
                copyProgram = 0
            }
            prevFboW = 0
            prevFboH = 0
            hasPrevTex = false
            prevCopyInitFailed = false
        }

        private fun maybeSampleDominantColor() {
            val cb = onDominantColor
            if (sampleColorEnabled && cb != null) {
                val nowMs = SystemClock.uptimeMillis()
                val dirtyReady = colorSampleDirty && (nowMs - colorSampleDirtyMs >= COLOR_SAMPLE_SETTLE_MS)
                val periodicReady = !colorSampleDirty && (nowMs - lastColorSampleMs >= COLOR_SAMPLE_INTERVAL_MS)
                if (dirtyReady || periodicReady) {
                    colorSampleDirty = false
                    lastColorSampleMs = nowMs
                    sampleDominantRgb(cb)
                }
            }
        }

        private fun pendingColorSampleWaitMs(hasFrame: Boolean): Long {
            if (!hasFrame || !sampleColorEnabled || onDominantColor == null || !colorSampleDirty) return -1L
            val elapsed = SystemClock.uptimeMillis() - colorSampleDirtyMs
            return if (elapsed >= COLOR_SAMPLE_SETTLE_MS) {
                0L
            } else {
                (COLOR_SAMPLE_SETTLE_MS - elapsed).coerceAtLeast(1L)
            }
        }

        private fun sampleDominantRgb(cb: (Float, Float, Float) -> Unit) {
            if (!renderColorSamplePass()) return
            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, colorSampleFboId)
            colorSampleBuf.position(0)
            GLES20.glReadPixels(
                0,
                0,
                COLOR_SAMPLE_SIZE,
                COLOR_SAMPLE_SIZE,
                GLES20.GL_RGBA,
                GLES20.GL_UNSIGNED_BYTE,
                colorSampleBuf,
            )
            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, 0)
            val pixelCount = COLOR_SAMPLE_SIZE * COLOR_SAMPLE_SIZE
            var rSum = 0f
            var gSum = 0f
            var bSum = 0f
            for (i in 0 until pixelCount) {
                val base = i * 4
                rSum += (colorSampleBuf.get(base).toInt() and 0xFF) / 255f
                gSum += (colorSampleBuf.get(base + 1).toInt() and 0xFF) / 255f
                bSum += (colorSampleBuf.get(base + 2).toInt() and 0xFF) / 255f
            }
            val invCount = 1f / pixelCount.toFloat()
            cb(rSum * invCount, gSum * invCount, bSum * invCount)
        }

        private fun ensureColorSampleGl(): Boolean {
            if (colorSampleInitFailed) return false
            if (colorSampleProgram == 0) {
                val prog = buildProgram(COLOR_SAMPLE_VERTEX_SHADER, COLOR_SAMPLE_FRAGMENT_SHADER)
                if (prog == 0) {
                    colorSampleInitFailed = true
                    return false
                }
                colorSampleProgram = prog
                csAPosLoc = GLES20.glGetAttribLocation(prog, "aPos")
                csATexLoc = GLES20.glGetAttribLocation(prog, "aTex")
                csUStMatrixLoc = GLES20.glGetUniformLocation(prog, "uStMatrix")
                csUTexelSizeLoc = GLES20.glGetUniformLocation(prog, "uTexelSize")
                val csUTexLoc = GLES20.glGetUniformLocation(prog, "uTex")
                if (csUTexLoc >= 0) {
                    GLES20.glUseProgram(prog)
                    GLES20.glUniform1i(csUTexLoc, 0)
                    GLES20.glUseProgram(0)
                }
            }
            if (colorSampleTexId == 0) {
                val tex = IntArray(1)
                GLES20.glGenTextures(1, tex, 0)
                colorSampleTexId = tex[0]
                if (colorSampleTexId == 0) {
                    colorSampleInitFailed = true
                    return false
                }
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, colorSampleTexId)
                GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR)
                GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MAG_FILTER, GLES20.GL_LINEAR)
                GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_S, GLES20.GL_CLAMP_TO_EDGE)
                GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_T, GLES20.GL_CLAMP_TO_EDGE)
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, 0)
            }
            if (colorSampleFboId == 0) {
                val fbo = IntArray(1)
                GLES20.glGenFramebuffers(1, fbo, 0)
                colorSampleFboId = fbo[0]
                if (colorSampleFboId == 0) {
                    colorSampleInitFailed = true
                    return false
                }
            }
            if (!colorSampleFboReady) {
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, colorSampleTexId)
                GLES20.glTexImage2D(
                    GLES20.GL_TEXTURE_2D,
                    0,
                    GLES20.GL_RGBA,
                    COLOR_SAMPLE_SIZE,
                    COLOR_SAMPLE_SIZE,
                    0,
                    GLES20.GL_RGBA,
                    GLES20.GL_UNSIGNED_BYTE,
                    null,
                )
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, 0)

                GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, colorSampleFboId)
                GLES20.glFramebufferTexture2D(
                    GLES20.GL_FRAMEBUFFER,
                    GLES20.GL_COLOR_ATTACHMENT0,
                    GLES20.GL_TEXTURE_2D,
                    colorSampleTexId,
                    0,
                )
                val status = GLES20.glCheckFramebufferStatus(GLES20.GL_FRAMEBUFFER)
                GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, 0)
                if (status != GLES20.GL_FRAMEBUFFER_COMPLETE) {
                    Log.w(TAG, "Color-sample FBO incomplete: 0x${status.toString(16)}")
                    colorSampleInitFailed = true
                    return false
                }
                colorSampleFboReady = true
            }
            return true
        }

        private fun renderColorSamplePass(): Boolean {
            if (!ensureColorSampleGl()) return false

            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, colorSampleFboId)
            GLES20.glViewport(0, 0, COLOR_SAMPLE_SIZE, COLOR_SAMPLE_SIZE)

            GLES20.glUseProgram(colorSampleProgram)
            GLES20.glActiveTexture(GLES20.GL_TEXTURE0)
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, oesTexId)

            GLES20.glUniformMatrix4fv(csUStMatrixLoc, 1, false, stMatrix, 0)
            val invSize = 1f / COLOR_SAMPLE_SIZE.toFloat()
            GLES20.glUniform2f(csUTexelSizeLoc, invSize, invSize)

            quadBuffer.position(0)
            GLES20.glEnableVertexAttribArray(csAPosLoc)
            GLES20.glVertexAttribPointer(csAPosLoc, 2, GLES20.GL_FLOAT, false, 16, quadBuffer)

            quadBuffer.position(2)
            GLES20.glEnableVertexAttribArray(csATexLoc)
            GLES20.glVertexAttribPointer(csATexLoc, 2, GLES20.GL_FLOAT, false, 16, quadBuffer)

            GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)

            GLES20.glDisableVertexAttribArray(csAPosLoc)
            GLES20.glDisableVertexAttribArray(csATexLoc)
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, 0)

            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, 0)
            return true
        }

        private fun releaseColorSampleGl() {
            if (colorSampleFboId != 0) {
                GLES20.glDeleteFramebuffers(1, intArrayOf(colorSampleFboId), 0)
                colorSampleFboId = 0
            }
            if (colorSampleTexId != 0) {
                GLES20.glDeleteTextures(1, intArrayOf(colorSampleTexId), 0)
                colorSampleTexId = 0
            }
            if (colorSampleProgram != 0) {
                GLES20.glDeleteProgram(colorSampleProgram)
                colorSampleProgram = 0
            }
            colorSampleFboReady = false
            colorSampleInitFailed = false
        }

        private fun initGl(): Boolean {
            eglDisplay = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
            if (eglDisplay == EGL14.EGL_NO_DISPLAY) return false
            val ver = IntArray(2)
            if (!EGL14.eglInitialize(eglDisplay, ver, 0, ver, 1)) return false

            val cfgAttrs = intArrayOf(
                EGL14.EGL_RED_SIZE, 8,
                EGL14.EGL_GREEN_SIZE, 8,
                EGL14.EGL_BLUE_SIZE, 8,
                EGL14.EGL_ALPHA_SIZE, 8,
                EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
                EGL14.EGL_SURFACE_TYPE, EGL14.EGL_WINDOW_BIT,
                EGL14.EGL_NONE,
            )
            val configs = arrayOfNulls<EGLConfig>(1)
            val num = IntArray(1)
            if (!EGL14.eglChooseConfig(eglDisplay, cfgAttrs, 0, configs, 0, 1, num, 0) || num[0] == 0) {
                return false
            }
            val cfg = configs[0] ?: return false

            val ctxAttrs = intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE)
            eglContext = EGL14.eglCreateContext(eglDisplay, cfg, EGL14.EGL_NO_CONTEXT, ctxAttrs, 0)
            if (eglContext == EGL14.EGL_NO_CONTEXT) return false

            val surfAttrs = intArrayOf(EGL14.EGL_NONE)
            eglSurface = EGL14.eglCreateWindowSurface(eglDisplay, cfg, windowSurface, surfAttrs, 0)
            if (eglSurface == EGL14.EGL_NO_SURFACE) return false

            if (!EGL14.eglMakeCurrent(eglDisplay, eglSurface, eglSurface, eglContext)) return false
            EGL14.eglSwapInterval(eglDisplay, 1)

            program = buildProgram(VERTEX_SHADER, FRAGMENT_SHADER)
            if (program == 0) return false

            aPosLoc = GLES20.glGetAttribLocation(program, "aPos")
            aTexLoc = GLES20.glGetAttribLocation(program, "aTex")
            uStMatrixLoc = GLES20.glGetUniformLocation(program, "uStMatrix")
            uViewSizeLoc = GLES20.glGetUniformLocation(program, "uViewSize")
            uVideoRectLoc = GLES20.glGetUniformLocation(program, "uVideoRect")
            uCornerRadiusLoc = GLES20.glGetUniformLocation(program, "uCornerRadius")
            uTexSizeLoc = GLES20.glGetUniformLocation(program, "uTexSize")
            uTexelsPerPxLoc = GLES20.glGetUniformLocation(program, "uTexelsPerPx")
            uBgColorLoc = GLES20.glGetUniformLocation(program, "uBgColor")
            uPrevTexSizeLoc = GLES20.glGetUniformLocation(program, "uPrevTexSize")
            uMixLoc = GLES20.glGetUniformLocation(program, "uMix")
            uTransparentBgLoc = GLES20.glGetUniformLocation(program, "uTransparentBg")
            uTrayAlphaLoc = GLES20.glGetUniformLocation(program, "uTrayAlpha")
            uDarkThemeLoc = GLES20.glGetUniformLocation(program, "uDarkTheme")
            uDensityLoc = GLES20.glGetUniformLocation(program, "uDensity")

            GLES20.glUseProgram(program)
            GLES20.glUniform1f(uTransparentBgLoc, if (transparentMode) 1f else 0f)
            val uTexLoc = GLES20.glGetUniformLocation(program, "uTex")
            if (uTexLoc >= 0) GLES20.glUniform1i(uTexLoc, 0)
            val uPrevTexLoc = GLES20.glGetUniformLocation(program, "uPrevTex")
            if (uPrevTexLoc >= 0) GLES20.glUniform1i(uPrevTexLoc, 1)
            GLES20.glUseProgram(0)

            val tex = IntArray(1)
            GLES20.glGenTextures(1, tex, 0)
            oesTexId = tex[0]
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, oesTexId)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_MAG_FILTER, GLES20.GL_LINEAR)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_WRAP_S, GLES20.GL_CLAMP_TO_EDGE)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_WRAP_T, GLES20.GL_CLAMP_TO_EDGE)
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, 0)

            android.opengl.Matrix.setIdentityM(stMatrix, 0)
            return true
        }

        private fun releaseGl() {
            try {
                decoderSurface?.release()
            } catch (_: Throwable) {
            }
            decoderSurface = null
            try {
                surfaceTexture?.release()
            } catch (_: Throwable) {
            }
            surfaceTexture = null

            releaseColorSampleGl()
            releasePrevFrameGl()

            if (oesTexId != 0) {
                GLES20.glDeleteTextures(1, intArrayOf(oesTexId), 0)
                oesTexId = 0
            }
            if (program != 0) {
                GLES20.glDeleteProgram(program)
                program = 0
            }
            if (eglDisplay != EGL14.EGL_NO_DISPLAY) {
                EGL14.eglMakeCurrent(eglDisplay, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
                if (eglSurface != EGL14.EGL_NO_SURFACE) {
                    EGL14.eglDestroySurface(eglDisplay, eglSurface)
                }
                if (eglContext != EGL14.EGL_NO_CONTEXT) {
                    EGL14.eglDestroyContext(eglDisplay, eglContext)
                }
                EGL14.eglTerminate(eglDisplay)
            }
            eglSurface = EGL14.EGL_NO_SURFACE
            eglContext = EGL14.EGL_NO_CONTEXT
            eglDisplay = EGL14.EGL_NO_DISPLAY
        }
    }

    companion object {
        private const val TAG = "GlVideoRenderer"
        private const val COLOR_SAMPLE_SIZE = 4
        private const val COLOR_SAMPLE_SETTLE_MS = 120L
        private const val COLOR_SAMPLE_INTERVAL_MS = 3500L
        private const val PREV_SNAPSHOT_MAX_SIDE = 960
        private const val SWITCH_ANIM_MS = 190L
        private const val SWITCH_ARM_TIMEOUT_MS = 900L

        private const val COLOR_SAMPLE_VERTEX_SHADER = """
            precision mediump float;
            attribute vec2 aPos;
            attribute vec2 aTex;
            varying vec2 vUv;
            void main() {
                gl_Position = vec4(aPos, 0.0, 1.0);
                vUv = aTex;
            }
        """

        private const val COPY_OES_FRAGMENT_SHADER = """
            #extension GL_OES_EGL_image_external : require
            precision mediump float;

            uniform samplerExternalOES uTex;
            uniform mat4 uStMatrix;

            varying vec2 vUv;

            void main() {
                vec2 uv = (uStMatrix * vec4(clamp(vUv, vec2(0.001), vec2(0.999)), 0.0, 1.0)).xy;
                gl_FragColor = vec4(texture2D(uTex, uv).rgb, 1.0);
            }
        """

        private const val COLOR_SAMPLE_FRAGMENT_SHADER = """
            #extension GL_OES_EGL_image_external : require
            precision mediump float;

            uniform samplerExternalOES uTex;
            uniform mat4 uStMatrix;
            uniform vec2 uTexelSize;

            varying vec2 vUv;

            vec3 sampleOes(vec2 p) {
                vec2 c = clamp(p, vec2(0.001), vec2(0.999));
                vec2 uv = (uStMatrix * vec4(c, 0.0, 1.0)).xy;
                return texture2D(uTex, uv).rgb;
            }

            void main() {
                vec2 q = uTexelSize * 0.25;
                vec3 col = 0.25 * (
                    sampleOes(vUv + vec2(-q.x, -q.y)) +
                    sampleOes(vUv + vec2( q.x, -q.y)) +
                    sampleOes(vUv + vec2(-q.x,  q.y)) +
                    sampleOes(vUv + vec2( q.x,  q.y))
                );
                gl_FragColor = vec4(col, 1.0);
            }
        """

        private const val VERTEX_SHADER = """
            precision highp float;
            attribute vec2 aPos;
            attribute vec2 aTex;
            varying vec2 vScreenUv;
            void main() {
                gl_Position = vec4(aPos, 0.0, 1.0);
                // Top-left origin UV matching Android/Compose coordinates
                vScreenUv = vec2(aTex.x, 1.0 - aTex.y);
            }
        """

        private const val FRAGMENT_SHADER = """
            #extension GL_OES_EGL_image_external : require
            precision highp float;

            const vec3 LUMA_W = vec3(0.2126, 0.7152, 0.0722);

            uniform samplerExternalOES uTex;
            uniform sampler2D uPrevTex;
            uniform mat4 uStMatrix;
            uniform vec2 uViewSize;
            uniform vec4 uVideoRect; // left, top, width, height in top-left px
            uniform float uCornerRadius;
            uniform vec2 uTexSize;
            uniform vec2 uPrevTexSize;
            uniform float uTexelsPerPx;
            uniform vec3 uBgColor;
            uniform float uMix;
            uniform float uTransparentBg;
            uniform float uTrayAlpha;
            uniform float uDarkTheme;
            uniform float uDensity;

            varying vec2 vScreenUv;

            float sdRoundedBox(vec2 p, vec2 halfSize, float r) {
                vec2 q = abs(p) - halfSize + vec2(r);
                return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
            }

            // Center-cover UV mapping so aspect-ratio morphing never stretches either frame.
            vec2 coverUv(vec2 uv, vec2 boxSize, vec2 texSize) {
                float boxR = boxSize.x / max(boxSize.y, 1.0);
                float texR = texSize.x / max(texSize.y, 1.0);
                vec2 scale = (boxR > texR) ? vec2(1.0, texR / boxR) : vec2(boxR / texR, 1.0);
                return (uv - vec2(0.5)) * scale + vec2(0.5);
            }

            vec3 sampleVideo(vec2 stNorm) {
                vec2 halfTexel = 0.5 / uTexSize;
                vec2 clamped = clamp(stNorm, halfTexel, vec2(1.0) - halfTexel);
                vec2 uv = (uStMatrix * vec4(clamped, 0.0, 1.0)).xy;
                return texture2D(uTex, uv).rgb;
            }

            vec3 sampleCatmullRomLuma(vec2 stNorm) {
                vec3 base = sampleVideo(stNorm);
                float yBase = dot(base, LUMA_W);

                vec2 p = stNorm * uTexSize;
                vec2 t1 = floor(p - 0.5) + 0.5;
                vec2 f = p - t1;
                vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
                vec2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
                vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
                vec2 w3 = f * f * (-0.5 + 0.5 * f);
                vec2 w12 = w1 + w2;
                vec2 t0 = t1 - 1.0;
                vec2 t12 = t1 + w2 / w12;
                vec2 t3 = t1 + 2.0;

                vec2 invSize = 1.0 / uTexSize;
                float yTop = dot(sampleVideo(vec2(t12.x, t0.y) * invSize), LUMA_W);
                float yLeft = dot(sampleVideo(vec2(t0.x, t12.y) * invSize), LUMA_W);
                float yMid = dot(sampleVideo(t12 * invSize), LUMA_W);
                float yRight = dot(sampleVideo(vec2(t3.x, t12.y) * invSize), LUMA_W);
                float yBot = dot(sampleVideo(vec2(t12.x, t3.y) * invSize), LUMA_W);

                float wt = w12.x * w0.y;
                float wl = w0.x * w12.y;
                float wm = w12.x * w12.y;
                float wr = w3.x * w12.y;
                float wb = w12.x * w3.y;
                float yCr = (yTop * wt + yLeft * wl + yMid * wm + yRight * wr + yBot * wb)
                    / (wt + wl + wm + wr + wb);

                float minY = min(yMid, min(min(yTop, yBot), min(yLeft, yRight)));
                float maxY = max(yMid, max(max(yTop, yBot), max(yLeft, yRight)));
                float dY = clamp(yCr, minY, maxY) - yBase;
                float minC = min(base.r, min(base.g, base.b));
                float maxC = max(base.r, max(base.g, base.b));
                dY = clamp(dY, -minC, 1.0 - maxC);
                return base + vec3(dY);
            }

            float catmullRom(float x) {
                x = abs(x);
                if (x < 1.0) return (1.5 * x - 2.5) * x * x + 1.0;
                if (x < 2.0) return ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0;
                return 0.0;
            }

            void mergePair(float wa, float sa, float wb, float sb, out float w, out float s) {
                w = wa + wb;
                s = (abs(w) > 1e-6) ? (wa * sa + wb * sb) / w : sa;
            }

            void compactAxis6(
                float p,
                float c0,
                float k,
                float invSize,
                float texSize,
                float lo,
                float hi,
                out float ow0, out float os0,
                out float ow1, out float os1,
                out float ow2, out float os2,
                out float ow3, out float os3
            ) {
                float w0 = catmullRom((c0 + 0.5 - p) / k);
                float w1 = catmullRom((c0 + 1.5 - p) / k);
                float w2 = catmullRom((c0 + 2.5 - p) / k);
                float w3 = catmullRom((c0 + 3.5 - p) / k);
                float w4 = catmullRom((c0 + 4.5 - p) / k);
                float w5 = catmullRom((c0 + 5.5 - p) / k);
                float s0 = clamp((c0 + 0.5) * invSize, lo, hi) * texSize - c0;
                float s1 = clamp((c0 + 1.5) * invSize, lo, hi) * texSize - c0;
                float s2 = clamp((c0 + 2.5) * invSize, lo, hi) * texSize - c0;
                float s3 = clamp((c0 + 3.5) * invSize, lo, hi) * texSize - c0;
                float s4 = clamp((c0 + 4.5) * invSize, lo, hi) * texSize - c0;
                float s5 = clamp((c0 + 5.5) * invSize, lo, hi) * texSize - c0;
                if (w1 > 0.0) {
                    ow0 = w0; os0 = s0;
                    mergePair(w1, s1, w2, s2, ow1, os1);
                    ow2 = w3; os2 = s3;
                    mergePair(w4, s4, w5, s5, ow3, os3);
                } else if (w4 > 0.0) {
                    mergePair(w0, s0, w1, s1, ow0, os0);
                    ow1 = w2; os1 = s2;
                    mergePair(w3, s3, w4, s4, ow2, os2);
                    ow3 = w5; os3 = s5;
                } else {
                    mergePair(w0, s0, w1, s1, ow0, os0);
                    mergePair(w2, s2, w3, s3, ow1, os1);
                    mergePair(w4, s4, w5, s5, ow2, os2);
                    ow3 = 0.0; os3 = 0.0;
                }
            }

            vec3 sampleScaledCatmullRom(vec2 stNorm) {
                float k = uTexelsPerPx;
                vec2 p = stNorm * uTexSize;
                vec2 c0 = floor(p - 0.5) - 2.0;
                vec2 invSize = 1.0 / uTexSize;
                vec2 halfTexel = 0.5 * invSize;
                vec2 uv0 = (uStMatrix * vec4(c0 * invSize, 0.0, 1.0)).xy;
                vec2 du = (uStMatrix * vec4(invSize.x, 0.0, 0.0, 0.0)).xy;
                vec2 dv = (uStMatrix * vec4(0.0, invSize.y, 0.0, 0.0)).xy;
                vec2 lo = halfTexel;
                vec2 hi = vec2(1.0) - halfTexel;
                float wx[4];
                float sx[4];
                float wy[4];
                float sy[4];
                compactAxis6(
                    p.x, c0.x, k, invSize.x, uTexSize.x, lo.x, hi.x,
                    wx[0], sx[0], wx[1], sx[1], wx[2], sx[2], wx[3], sx[3]
                );
                compactAxis6(
                    p.y, c0.y, k, invSize.y, uTexSize.y, lo.y, hi.y,
                    wy[0], sy[0], wy[1], sy[1], wy[2], sy[2], wy[3], sy[3]
                );
                vec3 acc = vec3(0.0);
                float ws = 0.0;
                for (int j = 0; j < 4; j++) {
                    float wj = wy[j];
                    if (abs(wj) < 1e-5) continue;
                    vec2 rowUv = uv0 + dv * sy[j];
                    for (int i = 0; i < 4; i++) {
                        float wi = wx[i];
                        if (abs(wi) < 1e-5) continue;
                        float w = wi * wj;
                        acc += w * texture2D(uTex, rowUv + du * sx[i]).rgb;
                        ws += w;
                    }
                }
                return clamp(acc / ws, 0.0, 1.0);
            }

            vec3 resampleLive(vec2 stIn) {
                if (abs(uTexelsPerPx - 1.0) < 0.03) {
                    return sampleVideo(stIn);
                } else if (uTexelsPerPx < 0.97) {
                    return sampleCatmullRomLuma(stIn);
                } else if (uTexelsPerPx < 1.5) {
                    return sampleScaledCatmullRom(stIn);
                } else if (uTexelsPerPx < 2.75) {
                    vec2 stepSt = (uTexelsPerPx * 0.25) / uTexSize;
                    return 0.25 * (
                        sampleVideo(stIn + vec2(-stepSt.x, -stepSt.y)) +
                        sampleVideo(stIn + vec2( stepSt.x, -stepSt.y)) +
                        sampleVideo(stIn + vec2(-stepSt.x,  stepSt.y)) +
                        sampleVideo(stIn + vec2( stepSt.x,  stepSt.y))
                    );
                } else {
                    vec2 pixelSpan = uTexelsPerPx / uTexSize;
                    vec3 acc = vec3(0.0);
                    for (int j = 0; j < 4; j++) {
                        float fy = (float(j) + 0.5) * 0.25 - 0.5;
                        for (int i = 0; i < 4; i++) {
                            float fx = (float(i) + 0.5) * 0.25 - 0.5;
                            acc += sampleVideo(stIn + vec2(fx, fy) * pixelSpan);
                        }
                    }
                    return acc * 0.0625;
                }
            }

            void main() {
                vec2 px = vScreenUv * uViewSize;

                if (uTransparentBg > 0.5) {
                    vec2 rectHalf = uVideoRect.zw * 0.5;
                    vec2 rectCenter = uVideoRect.xy + rectHalf;
                    float rad = min(uCornerRadius, min(rectHalf.x, rectHalf.y));
                    float d = sdRoundedBox(px - rectCenter, rectHalf, rad);

                    vec3 shCol = (uDarkTheme > 0.5) ? vec3(0.0) : vec3(0.07, 0.12, 0.24);
                    if (d > 0.75) {
                        if (uTrayAlpha <= 0.005) {
                            gl_FragColor = vec4(0.0);
                            return;
                        }
                        float sd = sdRoundedBox(px - (rectCenter + vec2(0.0, 3.0 * uDensity)), rectHalf, rad);
                        float shStrength = (uDarkTheme > 0.5 ? 0.52 : 0.22) * uTrayAlpha;
                        float shA = clamp(exp(-max(sd, 0.0) / (10.0 * uDensity)) * shStrength, 0.0, 1.0);
                        gl_FragColor = vec4(shCol * shA, shA);
                        return;
                    }

                    vec2 boxUv = (px - uVideoRect.xy) / max(uVideoRect.zw, vec2(1.0));
                    vec3 col;
                    if (uMix >= 0.998) {
                        vec2 liveUv = coverUv(boxUv, uVideoRect.zw, uTexSize);
                        col = resampleLive(vec2(liveUv.x, 1.0 - liveUv.y));
                    } else if (uMix <= 0.002) {
                        vec2 prevUv = coverUv(boxUv, uVideoRect.zw, uPrevTexSize);
                        col = texture2D(uPrevTex, vec2(prevUv.x, 1.0 - prevUv.y)).rgb;
                    } else {
                        vec2 liveUv = coverUv(boxUv, uVideoRect.zw, uTexSize);
                        vec2 prevUv = coverUv(boxUv, uVideoRect.zw, uPrevTexSize);
                        vec3 colNew = resampleLive(vec2(liveUv.x, 1.0 - liveUv.y));
                        vec3 colOld = texture2D(uPrevTex, vec2(prevUv.x, 1.0 - prevUv.y)).rgb;
                        col = mix(colOld, colNew, uMix);
                    }

                    // Crisp 0.75dp inner glass rim while floating inside Liquid Glass tray
                    if (uTrayAlpha > 0.005) {
                        float rimPx = max(0.75 * uDensity, 1.0);
                        float rimMask = smoothstep(-rimPx - 0.5, -rimPx + 0.5, d) * (1.0 - smoothstep(-0.5, 0.5, d));
                        vec3 rimCol = (uDarkTheme > 0.5) ? vec3(1.0) : vec3(0.06, 0.09, 0.16);
                        float rimA = (uDarkTheme > 0.5 ? 0.18 : 0.13) * uTrayAlpha * rimMask;
                        col = mix(col, rimCol, rimA);
                    }

                    float mask = 1.0 - smoothstep(-0.75, 0.75, d);
                    float shA = 0.0;
                    if (uTrayAlpha > 0.005 && mask < 0.999) {
                        float sd = sdRoundedBox(px - (rectCenter + vec2(0.0, 3.0 * uDensity)), rectHalf, rad);
                        float shStrength = (uDarkTheme > 0.5 ? 0.52 : 0.22) * uTrayAlpha;
                        shA = clamp(exp(-max(sd, 0.0) / (10.0 * uDensity)) * shStrength, 0.0, 1.0);
                    }
                    float outA = mask + shA * (1.0 - mask);
                    vec3 outPremul = col * mask + shCol * shA * (1.0 - mask);
                    gl_FragColor = vec4(outPremul, outA);
                    return;
                }

                // Opaque Fullscreen / SurfaceView path (unchanged zero-overhead rendering)
                if (uCornerRadius > 0.5) {
                    vec2 halfView = uViewSize * 0.5;
                    float d = sdRoundedBox(px - halfView, halfView, uCornerRadius);
                    if (d > 0.75) {
                        gl_FragColor = vec4(uBgColor, 1.0);
                        return;
                    }
                }

                vec2 vidUv = (px - uVideoRect.xy) / uVideoRect.zw;
                if (vidUv.x < 0.0 || vidUv.x > 1.0 || vidUv.y < 0.0 || vidUv.y > 1.0) {
                    vec3 barCol = (uCornerRadius > 0.5) ? uBgColor : vec3(0.0);
                    gl_FragColor = vec4(barCol, 1.0);
                    return;
                }

                vec3 col = resampleLive(vec2(vidUv.x, 1.0 - vidUv.y));

                if (uCornerRadius > 0.5) {
                    vec2 halfView = uViewSize * 0.5;
                    float d = sdRoundedBox(px - halfView, halfView, uCornerRadius);
                    float mask = 1.0 - smoothstep(-0.75, 0.75, d);
                    col = mix(uBgColor, col, mask);
                }

                gl_FragColor = vec4(col, 1.0);
            }
        """

        private fun buildProgram(vsSrc: String, fsSrc: String): Int {
            val vs = compileShader(GLES20.GL_VERTEX_SHADER, vsSrc)
            if (vs == 0) return 0
            val fs = compileShader(GLES20.GL_FRAGMENT_SHADER, fsSrc)
            if (fs == 0) {
                GLES20.glDeleteShader(vs)
                return 0
            }
            val prog = GLES20.glCreateProgram()
            GLES20.glAttachShader(prog, vs)
            GLES20.glAttachShader(prog, fs)
            GLES20.glLinkProgram(prog)
            val status = IntArray(1)
            GLES20.glGetProgramiv(prog, GLES20.GL_LINK_STATUS, status, 0)
            GLES20.glDeleteShader(vs)
            GLES20.glDeleteShader(fs)
            if (status[0] == 0) {
                Log.e(TAG, "Shader link failed: ${GLES20.glGetProgramInfoLog(prog)}")
                GLES20.glDeleteProgram(prog)
                return 0
            }
            return prog
        }

        private fun compileShader(type: Int, src: String): Int {
            val shader = GLES20.glCreateShader(type)
            // Trim leading newline/indent so #extension sits strictly at line 1 col 0 on strict
            // mobile GLSL ES 1.00 compilers (e.g. Huawei Maleoon / Mali).
            GLES20.glShaderSource(shader, src.trimIndent().trimStart())
            GLES20.glCompileShader(shader)
            val status = IntArray(1)
            GLES20.glGetShaderiv(shader, GLES20.GL_COMPILE_STATUS, status, 0)
            if (status[0] == 0) {
                Log.e(TAG, "Shader compile failed: ${GLES20.glGetShaderInfoLog(shader)}")
                GLES20.glDeleteShader(shader)
                return 0
            }
            return shader
        }
    }
}

/**
 * Hardware zero-copy MediaCodec -> SurfaceTexture (OES) -> EGL/GLES 2.0 -> SurfaceView renderer
 * for low-latency Fullscreen streaming.
 */
class GlVideoSurfaceView(
    context: Context,
    onDecoderSurfaceReady: (Surface) -> Unit,
    onDecoderSurfaceDestroyed: (Surface) -> Unit,
) : SurfaceView(context), SurfaceHolder.Callback {

    private val renderer = GlVideoRenderer(
        transparentMode = false,
        onDecoderSurfaceReady = onDecoderSurfaceReady,
        onDecoderSurfaceDestroyed = onDecoderSurfaceDestroyed,
    )

    init {
        holder.addCallback(this)
    }

    fun updateRenderParams(
        streamW: Int,
        streamH: Int,
        zoom: Float,
        px: Float,
        py: Float,
        cornerRadius: Float,
        outsideR: Float = 0f,
        outsideG: Float = 0f,
        outsideB: Float = 0f,
        sampleColor: Boolean = false,
        dominantColorCallback: ((Float, Float, Float) -> Unit)? = null,
    ) {
        renderer.updateRenderParams(
            streamW = streamW,
            streamH = streamH,
            zoom = zoom,
            px = px,
            py = py,
            cornerRadius = cornerRadius,
            outsideR = outsideR,
            outsideG = outsideG,
            outsideB = outsideB,
            sampleColor = sampleColor,
            dominantColorCallback = dominantColorCallback,
        )
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        renderer.start(holder.surface, width, height)
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        renderer.onViewportChanged(width, height)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        renderer.stop()
    }

    fun release() {
        renderer.stop()
    }
}

/**
 * Compose-synchronized transparent RGBA [TextureView] renderer for the Hub live preview stage.
 * Keeps its buffer fixed to the outer TV frame so monitor switches never trigger SurfaceFlinger
 * resize wobble or EGL buffer reallocations, while letting Compose's Liquid Glass backdrop blur,
 * prism refraction, and ambient glow shine cleanly around the smoothly morphing video card.
 */
class GlVideoTextureView(
    context: Context,
    onDecoderSurfaceReady: (Surface) -> Unit,
    onDecoderSurfaceDestroyed: (Surface) -> Unit,
) : TextureView(context), TextureView.SurfaceTextureListener {

    private val renderer = GlVideoRenderer(
        transparentMode = true,
        onDecoderSurfaceReady = onDecoderSurfaceReady,
        onDecoderSurfaceDestroyed = onDecoderSurfaceDestroyed,
    )
    private var windowSurface: Surface? = null

    init {
        isOpaque = false
        surfaceTextureListener = this
    }

    fun updateRenderParams(
        streamW: Int,
        streamH: Int,
        outerRadiusDp: Float,
        screenDensity: Float,
        isDarkTheme: Boolean,
        switchToken: Int,
        sampleColor: Boolean,
        dominantColorCallback: ((Float, Float, Float) -> Unit)?,
    ) {
        renderer.updateRenderParams(
            streamW = streamW,
            streamH = streamH,
            zoom = 1f,
            px = 0f,
            py = 0f,
            cornerRadius = outerRadiusDp * screenDensity,
            sampleColor = sampleColor,
            dominantColorCallback = dominantColorCallback,
            stageMode = true,
            outerRadiusDp = outerRadiusDp,
            screenDensity = screenDensity,
            isDarkTheme = isDarkTheme,
            switchToken = switchToken,
        )
    }

    override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) {
        stopAndReleaseSurface()
        val s = Surface(surface)
        windowSurface = s
        renderer.start(s, width, height)
    }

    override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) {
        renderer.onViewportChanged(width, height)
    }

    override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean {
        stopAndReleaseSurface()
        return true
    }

    override fun onSurfaceTextureUpdated(surface: SurfaceTexture) = Unit

    fun release() {
        stopAndReleaseSurface()
    }

    private fun stopAndReleaseSurface() {
        renderer.stop()
        windowSurface?.release()
        windowSurface = null
    }
}
