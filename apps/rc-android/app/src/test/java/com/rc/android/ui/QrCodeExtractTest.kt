package com.rc.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class QrCodeExtractTest {
    @Test fun acceptsValidConnectionAndRelayCodes() {
        val conn = "rc1q8zk3vd6n2w4h7p9xj5c9t4m8r6a2L"
        val relay = "rcr1Hk9mQ2vX7nP4zB8cL3dW5sA9pR2k"
        assertEquals(conn, extractValidRcCode(conn))
        assertEquals(conn, extractValidRcCode("  $conn\n"))
        assertEquals(relay, extractValidRcCode(relay))
        assertEquals(conn, extractValidRcCode("code: $conn"))
    }

    @Test fun rejectsNonRemoteControlQrPayloads() {
        assertNull(extractValidRcCode(null))
        assertNull(extractValidRcCode(""))
        assertNull(extractValidRcCode("https://example.com/menu/42"))
        assertNull(extractValidRcCode("rc1short"))
        assertNull(extractValidRcCode("rc1Invalid0OIlCharactersHere12345"))
    }
}
