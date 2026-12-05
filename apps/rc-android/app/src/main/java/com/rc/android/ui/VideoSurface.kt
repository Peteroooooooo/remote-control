package com.rc.android.ui

import android.view.Surface
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.rc.android.video.GlVideoSurfaceView
import com.rc.android.video.GlVideoTextureView

/**
 * Tear-free GPU video canvas powered by MediaCodec -> SurfaceTexture -> GLES 2.0 -> SurfaceView.
 * Preserves strict 1:1 aspect ratio, supports smooth matrix zoom/pan, GPU rounded corners,
 * and adaptive zoom sharpening without SurfaceView/Compose punch-through artifacts.
 */
@Composable
fun VideoSurface(
    streamWidth: Int,
    streamHeight: Int,
    onSurfaceReady: (Surface) -> Unit,
    onSurfaceDestroyed: (Surface) -> Unit,
    modifier: Modifier = Modifier,
    zoomScale: Float = 1f,
    panX: Float = 0f,
    panY: Float = 0f,
    cornerRadius: Dp = 0.dp,
    outsideColor: Color = Color.Black,
    sampleColor: Boolean = false,
    onDominantColor: ((Float, Float, Float) -> Unit)? = null,
    hideSystemPointer: Boolean = false,
) {
    val density = LocalDensity.current
    val cornerRadiusPx = with(density) { cornerRadius.toPx() }
    var glViewRef by remember { mutableStateOf<GlVideoSurfaceView?>(null) }

    DisposableEffect(Unit) {
        onDispose {
            glViewRef?.release()
            glViewRef = null
        }
    }

    Box(modifier = modifier.background(outsideColor)) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                GlVideoSurfaceView(
                    context = ctx,
                    onDecoderSurfaceReady = onSurfaceReady,
                    onDecoderSurfaceDestroyed = onSurfaceDestroyed,
                ).also { view ->
                    glViewRef = view
                    if (hideSystemPointer) {
                        view.pointerIcon = runCatching {
                            android.view.PointerIcon.create(
                                android.graphics.Bitmap.createBitmap(1, 1, android.graphics.Bitmap.Config.ARGB_8888),
                                0f,
                                0f,
                            )
                        }.getOrElse {
                            android.view.PointerIcon.getSystemIcon(ctx, android.view.PointerIcon.TYPE_NULL)
                        }
                    }
                    view.updateRenderParams(
                        streamW = streamWidth,
                        streamH = streamHeight,
                        zoom = zoomScale,
                        px = panX,
                        py = panY,
                        cornerRadius = cornerRadiusPx,
                        outsideR = outsideColor.red,
                        outsideG = outsideColor.green,
                        outsideB = outsideColor.blue,
                        sampleColor = sampleColor,
                        dominantColorCallback = onDominantColor,
                    )
                }
            },
            update = { view ->
                view.updateRenderParams(
                    streamW = streamWidth,
                    streamH = streamHeight,
                    zoom = zoomScale,
                    px = panX,
                    py = panY,
                    cornerRadius = cornerRadiusPx,
                    outsideR = outsideColor.red,
                    outsideG = outsideColor.green,
                    outsideB = outsideColor.blue,
                    sampleColor = sampleColor,
                    dominantColorCallback = onDominantColor,
                )
            },
        )
    }
}

/**
 * Transparent RGBA [TextureView] video stage for the Hub preview card.
 * Stays fixed at `fillMaxSize()` of the outer TV box while the GPU shader smoothly morphs
 * the floating rounded video card, drop shadow, glass rim, and cross-dissolves across monitor
 * switches without SurfaceFlinger layer wobble or hiding the Liquid Glass backdrop behind it.
 */
@Composable
fun HubStageVideoSurface(
    streamWidth: Int,
    streamHeight: Int,
    outerCornerRadius: Dp,
    darkTheme: Boolean,
    switchToken: Int,
    onSurfaceReady: (Surface) -> Unit,
    onSurfaceDestroyed: (Surface) -> Unit,
    modifier: Modifier = Modifier,
    sampleColor: Boolean = false,
    onDominantColor: ((Float, Float, Float) -> Unit)? = null,
) {
    val density = LocalDensity.current.density
    var glViewRef by remember { mutableStateOf<GlVideoTextureView?>(null) }

    DisposableEffect(Unit) {
        onDispose {
            glViewRef?.release()
            glViewRef = null
        }
    }

    AndroidView(
        modifier = modifier,
        factory = { ctx ->
            GlVideoTextureView(
                context = ctx,
                onDecoderSurfaceReady = onSurfaceReady,
                onDecoderSurfaceDestroyed = onSurfaceDestroyed,
            ).also { view ->
                glViewRef = view
                view.updateRenderParams(
                    streamW = streamWidth,
                    streamH = streamHeight,
                    outerRadiusDp = outerCornerRadius.value,
                    screenDensity = density,
                    isDarkTheme = darkTheme,
                    switchToken = switchToken,
                    sampleColor = sampleColor,
                    dominantColorCallback = onDominantColor,
                )
            }
        },
        update = { view ->
            view.updateRenderParams(
                streamW = streamWidth,
                streamH = streamHeight,
                outerRadiusDp = outerCornerRadius.value,
                screenDensity = density,
                isDarkTheme = darkTheme,
                switchToken = switchToken,
                sampleColor = sampleColor,
                dominantColorCallback = onDominantColor,
            )
        },
    )
}
