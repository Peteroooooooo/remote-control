package com.rc.android.state

import com.rc.android.ui.RustInputHost
import com.rc.android.ui.easyTierPeerTokens
import java.io.ByteArrayOutputStream
import java.nio.file.Files
import java.util.zip.GZIPOutputStream
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class EasyTierPluginInstallerTest {
    @get:Rule val tmp = TemporaryFolder()
    private val digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"

    private fun gzip(text: String): ByteArray {
        val bytes = ByteArrayOutputStream()
        GZIPOutputStream(bytes).use { it.write(text.toByteArray()) }
        return bytes.toByteArray()
    }

    @Test fun compressedMirrorsAreTriedBeforeRawAndLegacyDownloadsStillWork() {
        val mirror = "https://cnb.cool/plugin.so.gz"
        val github = "https://github.com/plugin.so.gz"
        val raw = "https://github.com/plugin.so"
        val compressed = listOf(mirror, github)
        for (expected in listOf(listOf(mirror, github), listOf(mirror, github, raw), listOf(raw))) {
            val files = tmp.newFolder()
            val requests = mutableListOf<String>()
            val gzipUrls = if (expected.first() == raw) emptyList() else compressed
            EasyTierPluginInstaller.installFromUrls(files, 3, digest, gzipUrls, listOf(raw)) { url, read ->
                requests.add(url.toString())
                val bytes = when (url.toString()) {
                    raw -> "abc".toByteArray()
                    expected.last() -> gzip("abc")
                    else -> gzip("bad")
                }
                bytes.inputStream().use(read)
            }
            val lib = EasyTierPluginInstaller.library(files)
            try {
                assertEquals(expected, requests)
                assertArrayEquals("abc".toByteArray(), lib.readBytes())
            } finally {
                assertTrue(lib.setWritable(true))
            }
        }
    }

    @Test fun invalidGzipCannotPublishPartialOversizedOrUnverifiedBytes() {
        val files = tmp.root
        val compressed = gzip("abc")
        val truncated = compressed.copyOf(compressed.size - 1)
        for (bytes in listOf(truncated, gzip("bad"), gzip("abc".repeat(50000)), "abc".toByteArray())) {
            assertThrows(Exception::class.java) {
                EasyTierPluginInstaller.installFromUrls(
                    files, 3, digest, listOf("https://cnb.cool/plugin.so.gz"), emptyList(),
                ) { _, read -> bytes.inputStream().use(read) }
            }
            assertFalse(EasyTierPluginInstaller.installed(files))
            assertTrue(EasyTierPluginInstaller.library(files).parentFile!!.list().isNullOrEmpty())
        }
    }

    @Test fun missingPluginAndUntrustedBytesAreNeverPublished() {
        val files = tmp.root
        assertFalse(EasyTierPluginInstaller.installed(files))
        for ((bytes, size) in listOf("bad" to 3L, "abcd" to 3L, "ab" to 3L)) {
            assertThrows(IllegalArgumentException::class.java) {
                EasyTierPluginInstaller.publish(files, bytes.byteInputStream(), digest, size)
            }
            assertFalse(EasyTierPluginInstaller.installed(files))
            assertTrue(EasyTierPluginInstaller.library(files).parentFile!!.list()!!.isEmpty())
        }
    }

    @Test fun verifiedBytesArePublishedAndBadReplacementPreservesThem() {
        val files = tmp.root
        EasyTierPluginInstaller.publish(files, "abc".byteInputStream(), digest, 3)
        val lib = EasyTierPluginInstaller.library(files)
        try {
            assertThrows(IllegalArgumentException::class.java) {
                EasyTierPluginInstaller.publish(files, "bad".byteInputStream(), digest, 3)
            }
            assertArrayEquals("abc".toByteArray(), Files.readAllBytes(lib.toPath()))
        } finally {
            // Windows test host denies unlink of readonly files; Android uses directory permissions.
            assertTrue(lib.setWritable(true))
        }
        EasyTierPluginInstaller.uninstall(files)
        assertFalse(EasyTierPluginInstaller.installed(files))
    }

    @Test fun versionGateRejectsMissingOrOutdatedPluginAndAcceptsCurrent() {
        assertFalse(EasyTierPluginInstaller.meetsMinVersion(null))
        assertFalse(EasyTierPluginInstaller.meetsMinVersion(""))
        assertFalse(EasyTierPluginInstaller.meetsMinVersion("0.1.5"))
        assertFalse(EasyTierPluginInstaller.meetsMinVersion("rc-plugin-v0.1.5"))
        assertTrue(EasyTierPluginInstaller.meetsMinVersion("0.1.6"))
        assertTrue(EasyTierPluginInstaller.meetsMinVersion("0.1.7"))
        assertTrue(EasyTierPluginInstaller.meetsMinVersion("0.1.10"))
        assertTrue(EasyTierPluginInstaller.meetsMinVersion("1.0.0"))

        val files = tmp.newFolder()
        val lib = EasyTierPluginInstaller.library(files)
        lib.parentFile!!.mkdirs()
        lib.writeBytes("old".toByteArray())
        // Legacy install without version file is treated as not installed.
        assertFalse(EasyTierPluginInstaller.installed(files))

        EasyTierPluginInstaller.publish(files, "abc".byteInputStream(), digest, 3, "0.1.7")
        try {
            assertTrue(EasyTierPluginInstaller.installed(files))
            assertArrayEquals("abc".toByteArray(), lib.readBytes())
        } finally {
            assertTrue(lib.setWritable(true))
        }
        EasyTierPluginInstaller.uninstall(files)
        assertFalse(EasyTierPluginInstaller.installed(files))
    }

    @Test fun candidateUrlsPreferMirrorListAndDeduplicateFallback() {
        assertEquals(
            listOf("https://cnb.cool/a/b", "https://github.com/a/b"),
            EasyTierPluginInstaller.candidateUrls(
                listOf("https://cnb.cool/a/b", "https://github.com/a/b"),
                "https://github.com/a/b",
            ),
        )
    }

    @Test fun peerValidationSupportsSixSchemesAndRejectsMalformed() = RustInputHost().use { rust ->
        fun valid(uri: String) = rust.request("test_valid_room_uri", "uri" to uri) == true
        for (ok in listOf(
            "tcp://node.example:11010",
            "udp://node.example:11010",
            "ws://node.example:11011",
            "ws://node.example:80/ws",
            "wss://node.example:443/easytier/ws",
            "wg://node.example:11011",
            "quic://node.example:11012",
            "tcp://[::1]:11010",
            "wss://[2001:db8::1]:443/ws",
        )) {
            assertTrue("expected valid: $ok", valid(ok))
        }
        for (bad in listOf(
            "",
            "node.example:11010",
            "http://node.example:80",
            "TCP://node.example:11010",
            "tcp://node.example:0",
            "tcp://node.example:65536",
            "tcp://node.example:+11010",
            "tcp://node.example",
            "tcp://:11010",
            "tcp://node.example:11010/path",
            "udp://node.example:11010/path",
            "wg://node.example:11011/path",
            "quic://node.example:11012/path",
            "ws://node.example:11011/ws?token=1",
            "wss://node.example:11012/ws#frag",
            "ws://user@node.example:11011/ws",
            "tcp://node.example:11010 extra",
            "tcp://[::1]",
            "tcp://[]:11010",
        )) {
            assertFalse("expected invalid: $bad", valid(bad))
        }
    }

    @Test fun parseCustomPeersSplitsNormalizesDeduplicatesAndRejectsInvalid() = RustInputHost().use { rust ->
        fun parse(text: String) = rust.request("test_room_peer_lines", "peers" to easyTierPeerTokens(text))
        val parsed = parse(
            "  TCP://a.example:11010, udp://b.example:11010，ws://c.example:11011/ws;wss://d.example:443/et；wg://e.example:11011\nquic://f.example:11012\ttcp://a.example:11010  ",
        )
        assertEquals(
            listOf(
                "tcp://a.example:11010",
                "udp://b.example:11010",
                "ws://c.example:11011/ws",
                "wss://d.example:443/et",
                "wg://e.example:11011",
                "quic://f.example:11012",
            ),
            parsed,
        )
        assertNull(parse("tcp://ok:11010, bad://nope:11010, quic://ok2:11012"))
        val pinned = "tcp://ok:11010#pubkey=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
        assertEquals(listOf(pinned), parse(pinned))
        assertNull(parse("$pinned tcp://ok:11010"))
    }
}
