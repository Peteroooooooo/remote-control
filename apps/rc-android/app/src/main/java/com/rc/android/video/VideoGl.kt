package com.rc.android.video

import android.opengl.EGL14.*
import android.opengl.EGLConfig
import android.opengl.GLES11Ext.GL_TEXTURE_EXTERNAL_OES
import android.opengl.GLES20.*
import android.util.Log
import android.view.Surface
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.ceil
import kotlin.math.floor

internal class VideoProgram(vertex: String, fragment: String) {
    val id = glCreateProgram()
    private val locations = HashMap<String, Int>()
    operator fun get(name: String): Int = locations.getOrPut(name) { glGetUniformLocation(id, name) }

    init {
        val status = IntArray(1)
        fun attach(type: Int, text: String) {
            val shader = glCreateShader(type)
            glShaderSource(shader, text.trimStart())
            glCompileShader(shader)
            glGetShaderiv(shader, GL_COMPILE_STATUS, status, 0)
            check(status[0] != 0) { glGetShaderInfoLog(shader) }
            glAttachShader(id, shader)
            glDeleteShader(shader)
        }
        attach(GL_VERTEX_SHADER, vertex)
        attach(GL_FRAGMENT_SHADER, fragment)
        glBindAttribLocation(id, 0, "aPos")
        glBindAttribLocation(id, 1, "aTex")
        glLinkProgram(id)
        glGetProgramiv(id, GL_LINK_STATUS, status, 0)
        check(status[0] != 0) { glGetProgramInfoLog(id) }
    }
}

internal fun newVideoTexture(target: Int): Int {
    val id = IntArray(1)
    glGenTextures(1, id, 0)
    glBindTexture(target, id[0])
    glTexParameteri(target, GL_TEXTURE_MIN_FILTER, GL_LINEAR)
    glTexParameteri(target, GL_TEXTURE_MAG_FILTER, GL_LINEAR)
    glTexParameteri(target, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE)
    glTexParameteri(target, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE)
    return id[0]
}

// One context, external texture and quad for the entire native window lifetime.
internal class VideoGl(private val hub: Boolean) {
    private var display = EGL_NO_DISPLAY
    private var context = EGL_NO_CONTEXT
    private var surface = EGL_NO_SURFACE
    private var initialized = false
    private lateinit var video: VideoProgram
    var oes = 0
        private set
    var es3 = false
        private set
    val matrix = FloatArray(16)

    fun open(window: Surface): Boolean {
        display = eglGetDisplay(EGL_DEFAULT_DISPLAY)
        val version = IntArray(2)
        initialized = eglInitialize(display, version, 0, version, 1)
        if (!initialized) return false
        // ES3 enables asynchronous Hub color readback; ES2 is the minimum renderer.
        for (major in (if (hub) 3 else 2) downTo 2) {
            val attrs = intArrayOf(EGL_SURFACE_TYPE, EGL_WINDOW_BIT, EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8,
                EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, if (hub) 8 else 0, EGL_RENDERABLE_TYPE,
                if (major == 3) 0x40 else EGL_OPENGL_ES2_BIT, EGL_NONE)
            if (!eglChooseConfig(display, attrs, 0, null, 0, 0, version, 0) || version[0] == 0) continue
            val configs = arrayOfNulls<EGLConfig>(version[0])
            if (!eglChooseConfig(display, attrs, 0, configs, 0, configs.size, version, 0)) continue
            val config = if (hub) configs[0] else configs.firstOrNull {
                eglGetConfigAttrib(display, it, EGL_ALPHA_SIZE, version, 0) && version[0] == 0
            } ?: configs[0]
            context = eglCreateContext(display, config, EGL_NO_CONTEXT,
                intArrayOf(EGL_CONTEXT_CLIENT_VERSION, major, EGL_NONE), 0)
            if (context == EGL_NO_CONTEXT) continue
            surface = eglCreateWindowSurface(display, config, window, intArrayOf(EGL_NONE), 0)
            if (surface != EGL_NO_SURFACE && eglMakeCurrent(display, surface, surface, context)) {
                es3 = major == 3
                break
            }
            detach()
            eglDestroyContext(display, context)
            context = EGL_NO_CONTEXT
        }
        if (context == EGL_NO_CONTEXT) return false
        // Swaps are coalesced per display period in GlVideoRenderer; interval 0 avoids blocking an extra VSync.
        eglSwapInterval(display, 0)
        video = try {
            VideoProgram(VIDEO_VERTEX, VIDEO_FRAGMENT + if (hub) HUB_FRAGMENT else FULL_FRAGMENT)
        } catch (e: IllegalStateException) {
            Log.e("GlVideoRenderer", "Video shader could not link", e)
            return false
        }
        glUseProgram(video.id)
        glUniform1i(video["uPrevTex"], 1)
        oes = newVideoTexture(GL_TEXTURE_EXTERNAL_OES)
        val quad = ByteBuffer.allocateDirect(64).order(ByteOrder.nativeOrder()).asFloatBuffer()
        quad.put(floatArrayOf(-1f,-1f,0f,0f, 1f,-1f,1f,0f, -1f,1f,0f,1f, 1f,1f,1f,1f)).position(0)
        val vbo = IntArray(1)
        glGenBuffers(1, vbo, 0)
        glBindBuffer(GL_ARRAY_BUFFER, vbo[0])
        glBufferData(GL_ARRAY_BUFFER, 64, quad, GL_STATIC_DRAW)
        for (i in 0..1) {
            glEnableVertexAttribArray(i)
            glVertexAttribPointer(i, 2, GL_FLOAT, false, 16, i * 8)
        }
        glClearColor(0f, 0f, 0f, if (hub) 0f else 1f)
        return true
    }

    fun clear(w: Int, h: Int) {
        glViewport(0, 0, w, h)
        glClear(GL_COLOR_BUFFER_BIT)
    }

    fun draw(w: Int, h: Int, frameW: Int, frameH: Int, p: VideoParams, r: VideoRect,
             focused: Boolean, stage: HubVideoStage?) {
        clear(w, h)
        glUseProgram(video.id)
        val simple = matrix[1] == 0f && matrix[4] == 0f
        glUniform1i(video["uSimpleSt"], if (simple) 1 else 0)
        if (simple) glUniform4f(video["uScaleOffset"], matrix[0], matrix[5], matrix[12], matrix[13])
        else glUniformMatrix4fv(video["uStMatrix"], 1, false, matrix, 0)
        glUniform1i(video["uSingleTap"], if (focused) 0 else 1)
        glUniform2f(video["uViewSize"], w.toFloat(), h.toFloat())
        glUniform4f(video["uVideoRect"], r.x, r.y, r.w, r.h)
        glUniform2f(video["uTexSize"], frameW.toFloat(), frameH.toFloat())
        glUniform1f(video["uTexelsPerPx"], (frameW / r.w).coerceIn(0.05f, 8f))
        if (stage != null) {
            glUniform1f(video["uCornerRadius"], r.radius)
            glUniform1f(video["uTrayAlpha"], r.tray)
            glUniform1f(video["uDarkTheme"], if (p.dark) 1f else 0f)
            glUniform1f(video["uDensity"], p.density)
            stage.bindPrevious(video)
        } else {
            val left = floor(r.x).toInt().coerceIn(0, w)
            val top = floor(r.y).toInt().coerceIn(0, h)
            val right = ceil(r.x + r.w).toInt().coerceIn(0, w)
            val bottom = ceil(r.y + r.h).toInt().coerceIn(0, h)
            glEnable(GL_SCISSOR_TEST)
            glScissor(left, h - bottom, right - left, bottom - top)
        }
        glDrawArrays(GL_TRIANGLE_STRIP, 0, 4)
        if (stage == null) glDisable(GL_SCISSOR_TEST)
    }

    fun swap(): Boolean = eglSwapBuffers(display, surface)

    fun detach() {
        if (surface == EGL_NO_SURFACE) return
        eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT)
        eglDestroySurface(display, surface)
        surface = EGL_NO_SURFACE
    }

    fun close() {
        detach()
        if (context != EGL_NO_CONTEXT) eglDestroyContext(display, context)
        if (initialized) eglTerminate(display)
        eglReleaseThread()
        context = EGL_NO_CONTEXT
        initialized = false
    }
}
