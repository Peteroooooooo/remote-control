package com.rc.android.update

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.Callable
import java.util.concurrent.CountDownLatch

class AppUpdaterTest {
    private val old = UpdateManifest("1.0.0", 1_000_000_99L, "aaa", 0, "", emptyList())
    private val new = old.copy(version = "2.0.0", code = 2_000_000_99L, sha256 = "bbb")
    private val pre = old.copy(version = "2.1.0-rc.1", code = 2_001_000_01L, sha256 = "ccc")

    @Test(timeout = 4_000)
    fun aNewReleaseDoesNotWaitForAnUnresponsiveMirror() {
        val entered = CountDownLatch(1)
        val stalled = CountDownLatch(1)
        try {
            val release = queryUpdateMirrors(old.code, listOf(
                Callable { entered.countDown(); stalled.await(); old },
                Callable { entered.await(); new },
            ))
            assertEquals(MirrorQueryResult.Found(new), release)
        } finally {
            stalled.countDown()
        }
    }

    @Test
    fun newestReleaseWinsButAConflictingHashIsRejected() {
        assertEquals(MirrorQueryResult.Found(new), queryUpdateMirrors(old.code, listOf(Callable { old }, Callable { new })))
        assertThrows(IllegalStateException::class.java) {
            queryUpdateMirrors(old.code, listOf(Callable { new }, Callable { new.copy(sha256 = "ddd") }))
        }
    }

    @Test
    fun isPrereleaseVersionDetectsPreReleaseTagBeforeBuildMetadata() {
        assertFalse(isPrereleaseVersion("1.2.3"))
        assertFalse(isPrereleaseVersion("v1.2.3"))
        assertFalse(isPrereleaseVersion("1.2.3+build.4"))
        assertFalse(isPrereleaseVersion("v1.2.3+build-4"))
        assertTrue(isPrereleaseVersion("1.2.3-rc.1"))
        assertTrue(isPrereleaseVersion("v1.2.3-beta.2+meta"))
        assertTrue(pre.isPrerelease)
        assertFalse(new.isPrerelease)
    }

    @Test
    fun stableChannelIgnoresPrereleaseManifests() {
        assertEquals(
            MirrorQueryResult.Found(new),
            queryUpdateMirrors(old.code, listOf(Callable { new }, Callable { pre }), UpdateChannel.STABLE),
        )
        assertEquals(
            MirrorQueryResult.NoEligible,
            queryUpdateMirrors(old.code, listOf(Callable { pre }), UpdateChannel.STABLE),
        )
        assertEquals(
            MirrorQueryResult.NoResponse,
            queryUpdateMirrors(old.code, listOf(Callable { null }), UpdateChannel.STABLE),
        )
    }

    @Test
    fun prereleaseChannelPicksNewerAcrossStableAndPrerelease() {
        assertEquals(
            MirrorQueryResult.Found(pre),
            queryUpdateMirrors(old.code, listOf(Callable { new }, Callable { pre }), UpdateChannel.PRERELEASE),
        )
        val newerStable = old.copy(version = "2.1.0", code = 2_001_000_99L, sha256 = "eee")
        assertEquals(
            MirrorQueryResult.Found(newerStable),
            queryUpdateMirrors(old.code, listOf(Callable { pre }, Callable { newerStable }), UpdateChannel.PRERELEASE),
        )
    }
}
