package com.rc.android.video

import android.content.Context
import android.graphics.PixelFormat
import android.graphics.SurfaceTexture
import android.os.Build
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.TextureView

/** Low-latency fullscreen output. The holder owns the native window. */
class GlVideoSurfaceView(
    context: Context, onDecoderSurfaceReady: (Surface) -> Unit, onDecoderSurfaceDestroyed: (Surface) -> Unit,
) : SurfaceView(context), SurfaceHolder.Callback {
    internal val renderer = GlVideoRenderer(context.applicationContext, false, onDecoderSurfaceReady, onDecoderSurfaceDestroyed)
    private var focused = true
    private var visible = true
    private var requestedHighRate: Boolean? = null

    init { holder.setFormat(PixelFormat.OPAQUE); holder.addCallback(this) }

    internal fun focus(allowed: Boolean) { focused = allowed; updateVisibility() }

    private fun updateVisibility() {
        renderer.visibility(focused && hasWindowFocus(), !visible)
        if (Build.VERSION.SDK_INT < 30 || !holder.surface.isValid) return
        val high = renderer.videoFocused && !renderer.videoOccluded
        if (requestedHighRate == high) return
        val rate = if (high) {
            val d = display ?: return
            val mode = d.mode
            d.supportedModes.filter { it.physicalWidth == mode.physicalWidth && it.physicalHeight == mode.physicalHeight }
                .maxOfOrNull { it.refreshRate } ?: d.refreshRate
        } else 0f
        if (Build.VERSION.SDK_INT >= 31) holder.surface.setFrameRate(rate,
            Surface.FRAME_RATE_COMPATIBILITY_DEFAULT, Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS)
        else holder.surface.setFrameRate(rate, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT)
        renderer.updateDisplayHz(if (rate > 0f) rate else (display?.refreshRate ?: 60f))
        requestedHighRate = high
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus); updateVisibility()
    }
    override fun onVisibilityAggregated(isVisible: Boolean) {
        super.onVisibilityAggregated(isVisible); visible = isVisible; updateVisibility()
    }
    override fun surfaceCreated(holder: SurfaceHolder) {
        requestedHighRate = null
        val d = display
        val maxRate = d?.let {
            val mode = it.mode
            it.supportedModes.filter { m -> m.physicalWidth == mode.physicalWidth && m.physicalHeight == mode.physicalHeight }
                .maxOfOrNull { m -> m.refreshRate } ?: it.refreshRate
        } ?: 60f
        renderer.start(holder.surface, width, height, maxRate)
        updateVisibility()
    }
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = renderer.resize(width, height)
    override fun surfaceDestroyed(holder: SurfaceHolder) = renderer.stop()
}

/** Transparent, fixed-size Hub output. Never block Compose disposal on GL detaching. */
class GlVideoTextureView(
    context: Context, onDecoderSurfaceReady: (Surface) -> Unit, onDecoderSurfaceDestroyed: (Surface) -> Unit,
) : TextureView(context), TextureView.SurfaceTextureListener {
    internal val renderer = GlVideoRenderer(context.applicationContext, true, onDecoderSurfaceReady, onDecoderSurfaceDestroyed)
    private var window: TextureWindowSurface? = null
    private var focused = true
    private var visible = true

    init { isOpaque = false; surfaceTextureListener = this }

    internal fun focus(allowed: Boolean) {
        focused = allowed
        renderer.visibility(focused && hasWindowFocus(), !visible)
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus); focus(focused)
    }
    override fun onVisibilityAggregated(isVisible: Boolean) {
        super.onVisibilityAggregated(isVisible); visible = isVisible; focus(focused)
    }
    override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) {
        focus(focused)
        val output = TextureWindowSurface(surface)
        window = output
        renderer.start(output, width, height, display?.refreshRate ?: 60f)
    }
    override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) = renderer.resize(width, height)
    override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean {
        renderer.stop()
        val release = window?.viewDestroyed() ?: true
        window = null
        return release
    }
    override fun onSurfaceTextureUpdated(surface: SurfaceTexture) = Unit
}
