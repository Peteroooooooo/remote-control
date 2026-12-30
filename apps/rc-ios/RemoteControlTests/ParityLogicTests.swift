import CoreGraphics
import Foundation
import XCTest

/// Cross-platform device, update, session geometry, and input behavior.
final class ParityLogicTests: XCTestCase {
    // MARK: Device status and path

    func testDevicePathLabels() throws {
        let cases: [(path: String, lan: Bool, expected: String)] = [
            ("public", false, "正在尝试直连"),
            ("direct", true, "局域网直连"),
            ("direct", false, "直连"),
            ("relay", true, "自建中转"),
            ("relay", false, "自建中转"),
            ("none", true, "局域网"),
            ("none", false, ""),
        ]
        for entry in cases {
            let data = try JSONSerialization.data(withJSONObject: [
                "id": "host", "path": entry.path, "on_lan": entry.lan,
            ])
            let device = try JSONDecoder().decode(DeviceItem.self, from: data)
            XCTAssertEqual(device.pathLabel, entry.expected, "\(entry.path), LAN=\(entry.lan)")
        }
    }

    func testDecodesUnreachableDeviceWithoutTreatingItAsOnline() throws {
        let json = #"{"id":"host","status":"unreachable"}"#
        let device = try JSONDecoder().decode(DeviceItem.self, from: Data(json.utf8))
        XCTAssertEqual(device.status, "unreachable")
        XCTAssertFalse(device.isOnline)
        XCTAssertEqual(device.path, "none")
        XCTAssertEqual(device.pathLabel, "")
    }

    // MARK: Release updates

    func testVersionComparisonUsesNumericComponentsAndZeroPadding() {
        XCTAssertEqual(AppUpdateParser.compareVersions("0.4", "0.4.0"), 0)
        XCTAssertEqual(AppUpdateParser.compareVersions("0.4.0", "0.4.1"), -1)
        XCTAssertEqual(AppUpdateParser.compareVersions("0.4.1", "0.4"), 1)
        XCTAssertEqual(AppUpdateParser.compareVersions("ios-v0.10-beta.2", "v0.10.0"), -1)
        XCTAssertEqual(AppUpdateParser.compareVersions("1.3.7-rc.1", "1.3.7-rc.2"), -1)
        XCTAssertEqual(AppUpdateParser.compareVersions("1.3.7-rc.10", "1.3.7-rc.2"), 1)
        XCTAssertEqual(AppUpdateParser.compareVersions("v0.4.1+build-7", "ios-v0.4.0"), 1)
        XCTAssertEqual(AppUpdateParser.compareVersions("0.10", "0.9.99"), 1)
        XCTAssertEqual(AppUpdateParser.compareVersions("000.004.000", "0.4"), 0)
        XCTAssertEqual(AppUpdateParser.compareVersions("0.999999999999999999999", "0.10"), 1)
    }

    func testReleasePaginationStopsAtTenPagesAndRequiresGitHubAPI() {
        let next = #"<HTTPS://API.GitHub.com/releases?page=10>; rel="next""#
        XCTAssertNotNil(AppUpdateParser.nextPage(in: next, pagesRead: 9))
        XCTAssertNil(AppUpdateParser.nextPage(in: next, pagesRead: 10))
        for url in ["http://api.github.com", "https://api.github.com.example.org"] {
            XCTAssertNil(AppUpdateParser.nextPage(in: "<\(url)>; rel=\"next\"", pagesRead: 1))
        }
    }

    func testSelectsHighestPublishedIOSVersionFromUnsortedReleases() throws {
        let data = try JSONSerialization.data(withJSONObject: [
            release("ios-v2.0", draft: true), release("v3"), release("ios-v0.9"),
            release("ios-v0.10"), release("ios-v0.8"), release("ios-v99..1"),
            release("ios-v4.0", url: "/releases/relative"),
            release("ios-v5.0", url: "https://evil.example/releases/tag/ios-v5.0"),
            release("ios-v5.1", url: "https://evilgithub.com/releases/tag/ios-v5.1"),
            release("ios-v5.2", url: "https://github.com.evil.example/releases/tag/ios-v5.2"),
        ])
        let selected = try XCTUnwrap(AppUpdateParser.latestIOSRelease(from: data, currentVersion: "0.8").get())
        XCTAssertEqual(selected.tag, "ios-v0.10")
        XCTAssertEqual(selected.version, "0.10")
        XCTAssertEqual(selected.notes, "Notes")
        XCTAssertEqual(selected.htmlURL.absoluteString, "https://github.com/example/releases/tag/ios-v0.10")
        let mixedCase = try JSONSerialization.data(withJSONObject: [
            release("ios-v0.11", url: "HTTPS://GitHub.com/example/releases/tag/ios-v0.11"),
        ])
        XCTAssertEqual(try AppUpdateParser.latestIOSRelease(from: mixedCase, currentVersion: "0.10").get()?.tag, "ios-v0.11")
        XCTAssertNil(try AppUpdateParser.latestIOSRelease(from: data, currentVersion: "v0.10.0").get())
        XCTAssertNil(try AppUpdateParser.latestIOSRelease(from: data, currentVersion: "ios-v0.10.0").get())
        XCTAssertNil(try AppUpdateParser.latestIOSRelease(from: data, currentVersion: "0.11").get())
    }

    func testPrefersFinalReleaseOverPrereleaseWithSameNumericBase() throws {
        let prerelease = release("ios-v0.4.1-beta.2")
        let final = release("ios-v0.4.1+build")
        let previewOnly = try JSONSerialization.data(withJSONObject: [prerelease])
        let preview = try AppUpdateParser.latestIOSRelease(from: previewOnly, currentVersion: "0.4").get()
        XCTAssertEqual(preview?.tag, "ios-v0.4.1-beta.2")
        XCTAssertNil(try AppUpdateParser.latestIOSRelease(from: previewOnly, currentVersion: "0.4.1").get())
        for releases in [[prerelease, final], [final, prerelease]] {
            let data = try JSONSerialization.data(withJSONObject: releases)
            let latest = try AppUpdateParser.latestIOSRelease(from: data, currentVersion: "0.4").get()
            XCTAssertEqual(latest?.tag, "ios-v0.4.1+build")
            let fromPreview = try AppUpdateParser.latestIOSRelease(from: data, currentVersion: "0.4.1-beta.2").get()
            XCTAssertEqual(fromPreview?.tag, "ios-v0.4.1+build")
        }
    }

    func testSelectsUnifiedReleaseWithIPAAssetAndIgnoresUnifiedWithoutIPA() throws {
        let data = try JSONSerialization.data(withJSONObject: [
            release("ios-v1.3.4"),
            release("v1.5.5", assets: ["remote-control.exe", "remote-control-ios-unsigned.ipa"]),
            release("v2.0.0", assets: ["remote-control.exe"]),
            release("pc-v3.0.0", assets: ["remote-control-ios-unsigned.ipa"]),
        ])
        let selected = try XCTUnwrap(AppUpdateParser.latestIOSRelease(from: data, currentVersion: "1.5.0").get())
        XCTAssertEqual(selected.tag, "v1.5.5")
        XCTAssertEqual(selected.version, "1.5.5")
        XCTAssertNil(try AppUpdateParser.latestIOSRelease(from: data, currentVersion: "1.5.5").get())
    }

    func testEmptyAndInvalidReleaseResponses() throws {
        XCTAssertNil(try AppUpdateParser.latestIOSRelease(from: Data("[]".utf8), currentVersion: "0.4").get())
        for data in [Data(), Data("{}".utf8), Data("[".utf8)] {
            XCTAssertEqual(AppUpdateParser.latestIOSRelease(from: data, currentVersion: "0.4"), .failure(.invalidJSON))
        }
        XCTAssertEqual(AppUpdateParser.latestIOSRelease(from: Data("[]".utf8), currentVersion: "?"),
                       .failure(.invalidCurrentVersion))
    }

    func testIsPrereleaseVersionDetectsHyphenBeforeBuildMetadata() {
        XCTAssertFalse(AppUpdateParser.isPrereleaseVersion("1.5.0"))
        XCTAssertFalse(AppUpdateParser.isPrereleaseVersion("v1.5.0"))
        XCTAssertFalse(AppUpdateParser.isPrereleaseVersion("ios-v1.5.0"))
        XCTAssertFalse(AppUpdateParser.isPrereleaseVersion("v1.5.0+build-1"))
        XCTAssertTrue(AppUpdateParser.isPrereleaseVersion("1.5.0-rc.1"))
        XCTAssertTrue(AppUpdateParser.isPrereleaseVersion("v1.5.0-beta.2+build"))
        XCTAssertTrue(AppUpdateParser.isPrereleaseVersion("ios-v1.5.0-alpha.1"))
    }

    func testStableChannelFiltersPrereleasesByFlagAndSemver() throws {
        let data = try JSONSerialization.data(withJSONObject: [
            release("v1.6.0-rc.1", prerelease: false, assets: ["remote-control-ios-unsigned.ipa"]),
            release("v1.6.0", prerelease: true, assets: ["remote-control-ios-unsigned.ipa"]),
            release("v1.5.5", prerelease: false, assets: ["remote-control-ios-unsigned.ipa"]),
        ])
        let stable = try XCTUnwrap(
            AppUpdateParser.latestIOSRelease(from: data, currentVersion: "1.5.0", channel: .stable).get()
        )
        XCTAssertEqual(stable.tag, "v1.5.5")
        XCTAssertFalse(stable.isPrerelease)
        XCTAssertNil(try AppUpdateParser.latestIOSRelease(from: data, currentVersion: "1.5.5", channel: .stable).get())
        XCTAssertNil(try AppUpdateParser.latestIOSRelease(from: data, currentVersion: "1.6.0-rc.1", channel: .stable).get())

        let prerelease = try XCTUnwrap(
            AppUpdateParser.latestIOSRelease(from: data, currentVersion: "1.5.0", channel: .prerelease).get()
        )
        XCTAssertEqual(prerelease.tag, "v1.6.0")
        XCTAssertTrue(prerelease.isPrerelease)
    }

    func testPrereleaseChannelAcceptsPrereleaseAndPrefersFinalOverPrerelease() throws {
        let rc = release("v1.6.0-rc.1", prerelease: true, assets: ["remote-control-ios-unsigned.ipa"])
        let prev = release("v1.5.5", prerelease: false, assets: ["remote-control-ios-unsigned.ipa"])
        let final = release("v1.6.0", prerelease: false, assets: ["remote-control-ios-unsigned.ipa"])

        let rcOnly = try JSONSerialization.data(withJSONObject: [prev, rc])
        let selectedRc = try XCTUnwrap(
            AppUpdateParser.latestIOSRelease(from: rcOnly, currentVersion: "1.5.0", channel: .prerelease).get()
        )
        XCTAssertEqual(selectedRc.tag, "v1.6.0-rc.1")
        XCTAssertTrue(selectedRc.isPrerelease)

        let withFinal = try JSONSerialization.data(withJSONObject: [rc, final, prev])
        let selectedFinal = try XCTUnwrap(
            AppUpdateParser.latestIOSRelease(from: withFinal, currentVersion: "1.5.0", channel: .prerelease).get()
        )
        XCTAssertEqual(selectedFinal.tag, "v1.6.0")
        XCTAssertFalse(selectedFinal.isPrerelease)

        let upgradeFromRc = try XCTUnwrap(
            AppUpdateParser.latestIOSRelease(from: withFinal, currentVersion: "1.6.0-rc.1", channel: .prerelease).get()
        )
        XCTAssertEqual(upgradeFromRc.tag, "v1.6.0")
        XCTAssertFalse(upgradeFromRc.isPrerelease)
    }

    private func release(_ tag: String, draft: Bool = false, prerelease: Bool? = nil, url: String? = nil, assets: [String]? = nil) -> [String: Any] {
        var obj: [String: Any] = ["tag_name": tag, "draft": draft, "body": "Notes",
                                  "html_url": url ?? "https://github.com/example/releases/tag/\(tag)"]
        if let prerelease { obj["prerelease"] = prerelease }
        if let assets { obj["assets"] = assets.map { ["name": $0] } }
        return obj
    }

    // MARK: Pencil tilt

    func testPencilTiltInViewCoordinates() {
        assertTilt(.pi / 2, dx: 1, dy: 1, x: 0, y: 0)
        assertTilt(.pi / 3, dx: 2, dy: 0, x: 30, y: 0)
        assertTilt(.pi / 4, dx: 0, dy: -1, x: 0, y: -45)
        assertTilt(.pi / 4, dx: 1, dy: -1, x: 35, y: -35)
        assertTilt(0, dx: -1, dy: 1, x: -90, y: 90)
        assertTilt(.pi / 4, dx: 0, dy: 0, x: 0, y: 0)
    }

    func testPencilTiltClampsAltitudeAndRejectsNonFiniteInput() {
        assertTilt(-0.1, dx: 1, dy: -1, x: 90, y: -90)
        assertTilt(.pi / 2 + 0.1, dx: 1, dy: 1, x: 0, y: 0)
        assertTilt(.nan, dx: 1, dy: 0, x: 0, y: 0)
        assertTilt(.infinity, dx: 1, dy: 0, x: 0, y: 0)
        assertTilt(.pi / 4, dx: .nan, dy: 1, x: 0, y: 0)
    }

    private func assertTilt(_ altitude: CGFloat, dx: CGFloat, dy: CGFloat, x: Int, y: Int,
                            file: StaticString = #filePath, line: UInt = #line) {
        let tilt = PencilTilt.tiltDegrees(altitudeAngle: altitude, azimuthUnitVector: CGVector(dx: dx, dy: dy))
        XCTAssertEqual(tilt.x, x, file: file, line: line)
        XCTAssertEqual(tilt.y, y, file: file, line: line)
    }

    // MARK: HubLayout

    func testHubLayoutPicksSideBySideOnWideTablet() {
        // Wide tablet landscape content area (matches Android/HarmonyOS HubLayoutTest), 16:9 desktop.
        let r = HubLayout.compute(w: 1252, h: 690, pcRatio: 16.0 / 9.0)
        XCTAssertTrue(r.sideBySide)
        XCTAssertEqual(r.tv.minX, 0)
        XCTAssertLessThanOrEqual(r.tv.maxX + HubLayout.gap, r.list.minX + 0.001)
        XCTAssertGreaterThanOrEqual(r.list.width, HubLayout.cardMinW)
        XCTAssertGreaterThanOrEqual(r.columns, 1)
    }

    func testHubLayoutStacksOnPortraitPhone() {
        let r = HubLayout.compute(w: 362, h: 700, pcRatio: 16.0 / 9.0)
        XCTAssertFalse(r.sideBySide)
        XCTAssertEqual(r.tv.width, 362)
        XCTAssertEqual(r.list.minY, r.tv.height + HubLayout.gap, accuracy: 0.001)
        XCTAssertGreaterThanOrEqual(r.columns, 2)
    }

    func testHubLayoutDuringResizeHasNonnegativeFrames() {
        for side in [false, true] {
            let layout = HubLayout.compute(w: 0, h: 0, pcRatio: 1.6, forceSide: side)
            for frame in [layout.tv, layout.list] {
                XCTAssertGreaterThanOrEqual(frame.size.width, 0)
                XCTAssertGreaterThanOrEqual(frame.size.height, 0)
            }
        }
    }

    func testHubLayoutForceSideKeepsDecision() {
        let r = HubLayout.compute(w: 362, h: 700, pcRatio: 16.0 / 9.0, forceSide: true)
        XCTAssertTrue(r.sideBySide)
    }

    func testHubColumnsStayWithinCardWidths() {
        XCTAssertEqual(HubLayout.columns(for: 150), 1)
        XCTAssertEqual(HubLayout.columns(for: 314), 2)
        XCTAssertLessThanOrEqual(HubLayout.columns(for: 5000), 5)
    }

    func testHubLayoutSurvivesBadRatio() {
        let r = HubLayout.compute(w: 800, h: 600, pcRatio: .nan)
        XCTAssertTrue(r.tv.width.isFinite)
        XCTAssertTrue(r.tv.height.isFinite)
    }

    // MARK: QualityPrefs

    func testQualityAutoAsksNativeUpTo4K() {
        let r = QualityPrefs().hostRequest
        XCTAssertEqual(r, QualityPrefs.HostRequest(fitW: 3840, fitH: 2160, shortSide: 0, fps: 60, kbps: 0, autoFps: true))
    }

    func testQualityPresetsMapLikeAndroid() {
        var q = QualityPrefs()
        q.resPreset = 1080
        q.fpsPreset = 120
        q.mbpsPreset = 20
        XCTAssertEqual(q.hostRequest, QualityPrefs.HostRequest(fitW: 0, fitH: 0, shortSide: 1080, fps: 120, kbps: 20000, autoFps: false))
        q.resPreset = 1
        XCTAssertEqual(q.hostRequest.fitW, 0)
        XCTAssertEqual(q.hostRequest.shortSide, 0)
    }

    func testFpsPresetsAndLowRate() {
        XCTAssertEqual(QualityPrefs.fpsOptions.map(\.value), [0, 15, 30, 60, 90, 120, 144])
        let q = QualityPrefs(fpsPreset: 15).sanitized()
        XCTAssertEqual(q.fpsPreset, 15)
        XCTAssertEqual(q.hostRequest.fps, 15)
        XCTAssertFalse(q.hostRequest.autoFps)
    }

    func testBitratePresetsAndLowCaps() {
        XCTAssertEqual(QualityPrefs.mbpsOptions.map(\.value), [0, 2, 5, 10, 20, 40, 80])
        for mbps in [2, 5] {
            let q = QualityPrefs(mbpsPreset: mbps).sanitized()
            XCTAssertEqual(q.mbpsPreset, mbps)
            XCTAssertEqual(q.hostRequest.kbps, mbps * 1000)
        }
    }

    func testQualitySanitizeDropsUnknownValues() {
        let q = QualityPrefs(resPreset: 999, fpsPreset: 75, mbpsPreset: 15).sanitized()
        XCTAssertEqual(q, QualityPrefs())
    }

    func testHubPreviewPreset() {
        XCTAssertEqual(QualityPrefs.hubPreview.shortSide, 720)
        XCTAssertEqual(QualityPrefs.hubPreview.fps, 15)
        XCTAssertEqual(QualityPrefs.hubPreview.kbps, 1500)
    }

    // MARK: JSON

    func testDecodesWindowsAndClampsBounds() throws {
        let json = #"[{"hwnd":131234,"app_key":"code","app_name":"Code","title":"main.rs - Visual Studio Code","monitor":1,"minimized":true,"rx":-0.2,"ry":0.1,"rw":1.5,"rh":0.5}]"#
        let list = try JSONDecoder().decode([RunningWindowItem].self, from: Data(json.utf8))
        XCTAssertEqual(list.count, 1)
        let w = list[0]
        XCTAssertEqual(w.hwnd, 131234)
        XCTAssertEqual(w.monitor, 1)
        XCTAssertTrue(w.minimized)
        XCTAssertEqual(w.rx, 0)
        XCTAssertEqual(w.rw, 1)
        XCTAssertTrue(w.hasBounds)
    }

    func testCleanSubtitleDropsAppSuffix() {
        XCTAssertEqual(RunningWindowItem.cleanSubtitle(title: "main.rs - Visual Studio Code", appName: "Code"), "main.rs")
        XCTAssertEqual(RunningWindowItem.cleanSubtitle(title: "Report.docx - Word", appName: "Word"), "Report.docx")
        XCTAssertEqual(RunningWindowItem.cleanSubtitle(title: "Word", appName: "word"), "")
        XCTAssertEqual(RunningWindowItem.cleanSubtitle(title: "", appName: "Word"), "")
    }

    func testDevicesPayloadReadsOwnRelays() throws {
        let json = """
        {"device_id":"ab","public_relays":false,"relay_probe_running":true,"own_relay_count":2,"own_relays":[
          {"url":"https://a.example:7843","host":"a.example","enabled":true,"primary":true,"state":"pdown","rtt_ms":null,"via":"b.example","pending_remove":false},
          {"url":"https://b.example:7843","host":"b.example","enabled":true,"primary":false,"state":"on","rtt_ms":12,"via":null,"pending_remove":false},
          {"url":"https://c.example:7843","host":"c.example","enabled":false,"primary":false,"state":"off","rtt_ms":null,"via":null,"pending_remove":true}
        ],"devices":[]}
        """
        let p = try JSONDecoder().decode(DevicesPayload.self, from: Data(json.utf8))
        XCTAssertFalse(p.publicRelays)
        XCTAssertTrue(p.relayProbeRunning)
        XCTAssertEqual(p.ownRelayCount, 2)
        XCTAssertEqual(p.ownRelays.count, 3)
        XCTAssertTrue(p.ownRelays[0].primary)
        XCTAssertEqual(p.ownRelays[0].statusText(isChinese: false), "Primary unavailable · fallback b · Timed out")
        XCTAssertEqual(p.ownRelays[1].host, "b.example")
        XCTAssertEqual(p.ownRelays[1].shortHost, "b")
        XCTAssertEqual(OwnRelay.shortHost("203.0.113.7"), "203.0.113.7")
        XCTAssertEqual(OwnRelay.shortHost("[2001:db8::7]"), "2001:db8::7")
        XCTAssertEqual(p.ownRelays[1].statusText(isChinese: true), "已连接 · 12 ms")
        XCTAssertFalse(p.ownRelays[2].enabled)
        XCTAssertTrue(p.ownRelays[2].pendingRemove)
        XCTAssertEqual(p.ownRelays[2].id, "https://c.example:7843")
        XCTAssertEqual(p.ownRelays[2].statusText(isChinese: true), "已停用")
    }

    func testDevicesPayloadWithoutOwnRelays() throws {
        let json = #"{"device_id":"ab","public_relays":true,"relay_probe_running":false,"own_relay_count":0,"own_relays":[],"devices":[]}"#
        let p = try JSONDecoder().decode(DevicesPayload.self, from: Data(json.utf8))
        XCTAssertTrue(p.ownRelays.isEmpty)
        XCTAssertEqual(p.ownRelayCount, 0)
        XCTAssertTrue(p.publicRelays)
        XCTAssertFalse(p.relayProbeRunning)
    }

    func testNetEnvUsesEngineFieldNames() throws {
        let env = NetEnvInfo(
            transport: "wifi",
            hasVpn: false,
            hasInternet: true,
            localV4: ["192.168.1.5"],
            localV6: [],
            deviceModel: "iPad13,4",
            osVersion: "26.1",
            appVersion: "0.3.0"
        )
        let data = try JSONEncoder().encode(env)
        let obj = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(obj["transport"] as? String, "wifi")
        XCTAssertEqual(obj["has_internet"] as? Bool, true)
        XCTAssertEqual(obj["local_v4"] as? [String], ["192.168.1.5"])
        XCTAssertEqual(obj["android_version"] as? String, "26.1")
        XCTAssertEqual(obj["device_model"] as? String, "iPad13,4")
    }

    func testDecodesNetworkReport() throws {
        let json = #"{"ok":true,"level":"warn","summary":"可用，但有注意项","elapsed_ms":3120,"checks":[{"id":"ipv6","level":"warn","title":"IPv6","value":"无","detail":""}],"plain_text":"report"}"#
        let r = try JSONDecoder().decode(NetworkCheckReport.self, from: Data(json.utf8))
        XCTAssertEqual(r.level, .warn)
        XCTAssertEqual(r.elapsedMs, 3120)
        XCTAssertEqual(r.checks.first?.id, "ipv6")
        XCTAssertEqual(r.plainText, "report")
    }

    // MARK: PC keyboard

    func testPcKeyboardRowsMatchAndroid() {
        let rows = PcKeyboardLayout.rows
        XCTAssertEqual(rows.count, 6)
        XCTAssertEqual(rows[0].count, 14) // Esc, F1…F12, Del
        XCTAssertEqual(rows[1].first?.label(shifted: true), "~")
        XCTAssertEqual(rows[1][1].label(shifted: true), "!")
        XCTAssertEqual(rows[1][10].label(shifted: true), ")")
        XCTAssertEqual(rows[1][10].scan, 0x0B) // "0"
        let modifiers = rows.joined().filter(\.modifier).map(\.scan)
        XCTAssertEqual(Set(modifiers), Set([Scan.shift, Scan.ctrl, Scan.win, Scan.alt]))
        XCTAssertTrue(rows[5].contains { $0.scan == Scan.space })
    }

    func testAllOrdinaryKeysRepeatAndTimingMatchesCrossPlatform() {
        for layout in [PcKeyboardLayout.rows, MacKeyboardLayout.rows] {
            for key in layout.joined() {
                if key.modifier || key.scan == 0x3A {
                    XCTAssertFalse(key.repeats, "\(key.label) must not repeat")
                } else {
                    XCTAssertTrue(key.repeats, "\(key.label) must repeat by default")
                }
            }
        }
        XCTAssertEqual(PcKeyboardLayout.repeatDelay, 0.32, accuracy: 1e-9)
        XCTAssertEqual(PcKeyboardLayout.repeatInterval(step: 0), 0.110, accuracy: 1e-9)
        XCTAssertEqual(PcKeyboardLayout.repeatInterval(step: 1), 0.099, accuracy: 1e-9)
        XCTAssertEqual(PcKeyboardLayout.repeatInterval(step: 5), 0.055, accuracy: 1e-9)
        XCTAssertEqual(PcKeyboardLayout.repeatInterval(step: 20), 0.055, accuracy: 1e-9)
    }

    func testPcKeyboardHitTestMapsBoundsToKeys() {
        let rows = PcKeyboardLayout.rows
        let size = CGSize(width: 700, height: 6 * 38 + 5 * 5)
        XCTAssertEqual(PcKeyboardLayout.hitTest(point: CGPoint(x: 10, y: 10), in: size, rows: rows, rowHeight: 38, gap: 5)?.scan, Scan.esc)
        XCTAssertEqual(PcKeyboardLayout.hitTest(point: CGPoint(x: 690, y: 10), in: size, rows: rows, rowHeight: 38, gap: 5)?.scan, Scan.delete)
        XCTAssertEqual(PcKeyboardLayout.hitTest(point: CGPoint(x: 690, y: size.height - 10), in: size, rows: rows, rowHeight: 38, gap: 5)?.scan, Scan.end)
        XCTAssertNil(PcKeyboardLayout.hitTest(point: CGPoint(x: -1, y: 10), in: size, rows: rows, rowHeight: 38, gap: 5))
        XCTAssertNil(PcKeyboardLayout.hitTest(point: CGPoint(x: 10, y: size.height + 1), in: size, rows: rows, rowHeight: 38, gap: 5))
    }
}
