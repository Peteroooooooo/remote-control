package com.rc.android.video

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HevcProbeTest {
    @Test fun hardwareDecoderWithHevcAmongItsTypes() {
        assertTrue(VideoDecoder.isHevcDecoder("arc.decoder", false, true, arrayOf("video/avc", "VIDEO/HEVC")))
    }

    @Test fun softwareHevcDecoderIsNotAdvertised() {
        for (name in listOf("c2.android.hevc.decoder", "OMX.google.hevc.decoder", "arc.decoder")) {
            assertFalse(VideoDecoder.isHevcDecoder(name, false, false, arrayOf("video/hevc")))
        }
    }

    @Test fun h264OnlyIsNotHevc() {
        assertFalse(VideoDecoder.isHevcDecoder("arc.hevc", false, true, arrayOf("video/avc")))
    }

    @Test fun noSupportedTypesIsNotHevc() {
        assertFalse(VideoDecoder.isHevcDecoder("arc.decoder", false, true, emptyArray()))
    }

    @Test fun hevcEncoderCannotDecode() {
        assertFalse(VideoDecoder.isHevcDecoder("arc.encoder", true, true, arrayOf("video/hevc")))
    }

    @Test fun secureOnlyHevcCannotDecodeClearVideo() {
        assertFalse(VideoDecoder.isHevcDecoder("vendor.hevc.SECURE", false, true, arrayOf("video/hevc")))
    }
}
