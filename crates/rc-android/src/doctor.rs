//! Lightweight read-only network diagnostics for the Android controller.
//!
//! Combines Android's `ConnectivityManager` snapshot (passed as JSON from Kotlin)
//! with iroh's `net_report` (UDP / IPv6 / NAT / captive-portal / relay QAD probes)
//! and per-relay HTTPS `/ping` fallback probes.

use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    time::{Duration, Instant},
};

use iroh::{
    Endpoint, RelayConfig, RelayMap, RelayMode, RelayUrl, Watcher,
    endpoint::presets,
    unstable_net_report::{NetReport as IrohNetReport, Probe},
};
use serde::{Deserialize, Serialize};

use crate::net_util;

/// Local network snapshot collected by Android's `ConnectivityManager` in Kotlin.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AndroidNetInfo {
    /// `"wifi"`, `"cellular"`, `"ethernet"`, `"other"`, or `"none"`.
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub has_vpn: bool,
    /// True when the active VPN claims the default route (`0.0.0.0/0`, typical proxy VPN),
    /// false when it only installs subnet routes (typical virtual LAN like EasyTier/Tailscale).
    #[serde(default)]
    pub vpn_default_route: Option<bool>,
    #[serde(default)]
    pub has_internet: bool,
    #[serde(default)]
    pub local_v4: Vec<String>,
    #[serde(default)]
    pub local_v6: Vec<String>,
    #[serde(default)]
    pub device_model: String,
    #[serde(default)]
    pub android_version: String,
    #[serde(default)]
    pub app_version: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Info,
    Warn,
    Error,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Ok => "正常",
            Level::Info => "信息",
            Level::Warn => "注意",
            Level::Error => "异常",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CheckItem {
    pub id: String,
    pub level: Level,
    pub title: String,
    pub value: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub level: Level,
    pub summary: String,
    pub elapsed_ms: u64,
    pub checks: Vec<CheckItem>,
    pub plain_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DnsAnomaly {
    FakeIp { host: String, ip: Ipv4Addr },
    Sinkhole { host: String, ip: IpAddr },
}

#[derive(Clone, Debug)]
struct OwnRelayProbe {
    label: String,
    https_ms: Option<u64>,
    qad_v4_ms: Option<u64>,
    qad_v6_ms: Option<u64>,
    https_err: Option<String>,
    ws_upgrade_err: Option<String>,
    is_lan_relay: bool,
}

#[derive(Clone, Debug, Default)]
struct PublicRelaySummary {
    best_https: Option<(String, u64)>,
    best_qad: Option<(String, u64)>,
    max_qad_ms: Option<u64>,
}

/// Runs network diagnostics for the Android controller.
pub async fn diagnose(env: AndroidNetInfo, own_relays: Vec<Vec<RelayUrl>>) -> DoctorReport {
    let started = Instant::now();

    // Fast path when Android reports no active internet-capable default network
    // (either offline or mid-switch while Wi-Fi/cellular is still CONNECTING).
    if !env.has_internet || env.transport == "none" {
        let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
        return build_report(
            &env,
            None,
            None,
            &[],
            &PublicRelaySummary::default(),
            elapsed_ms,
        );
    }

    let mut own_flat: Vec<RelayUrl> = Vec::new();
    for group in &own_relays {
        rc_relay::tls::learn_all(group);
        for u in group {
            if !own_flat.contains(u) {
                own_flat.push(u.clone());
            }
        }
    }
    let pub_urls = net_util::public_relays();
    let mut all_probe_urls = own_flat.clone();
    for u in &pub_urls {
        if !all_probe_urls.contains(u) {
            all_probe_urls.push(u.clone());
        }
    }

    let (dns_anomaly, net_report) = tokio::join!(
        check_dns_anomaly(&all_probe_urls),
        run_iroh_net_report(&all_probe_urls),
    );

    // Per-own-relay concurrent follow-up: HTTPS `/ping` if missed, plus dedicated QAD
    // re-check when shared multi-relay probing skipped an own relay's QAD probe.
    let all_probe_urls_len = all_probe_urls.len();
    let local_has_v6 = !env.local_v6.is_empty();
    let mut own_handles = Vec::new();
    for group in &own_relays {
        if group.is_empty() {
            continue;
        }
        let label = group.first().map(clean_relay_label).unwrap_or_default();
        let (mut https_ms, mut qad_v4_ms, mut qad_v6_ms) = (None, None, None);
        if let Some(rep) = &net_report {
            for (probe, url, dur) in rep.relay_latency.iter() {
                if group.contains(url) {
                    let ms = dur.as_millis().max(1) as u64;
                    match probe {
                        Probe::Https => https_ms = Some(https_ms.map_or(ms, |old: u64| old.min(ms))),
                        Probe::QadIpv4 => qad_v4_ms = Some(qad_v4_ms.map_or(ms, |old: u64| old.min(ms))),
                        Probe::QadIpv6 => qad_v6_ms = Some(qad_v6_ms.map_or(ms, |old: u64| old.min(ms))),
                        _ => {}
                    }
                }
            }
        }
        let group_owned = group.clone();
        own_handles.push(tokio::spawn(async move {
            let need_inspect = https_ms.is_none() || (qad_v4_ms.is_none() && qad_v6_ms.is_none());
            let (is_lan_relay, has_ipv4, has_ipv6) = if need_inspect {
                inspect_relay_group_addrs(&group_owned).await
            } else {
                (false, true, false)
            };

            let mut https_err = None;
            if https_ms.is_none() {
                match probe_own_relay_https(&group_owned).await {
                    Ok(ms) => https_ms = Some(ms),
                    Err(e) => {
                        if !has_ipv4 && has_ipv6 && !local_has_v6 {
                            https_err = Some(
                                "该中转域名仅解析到 IPv6，但手机当前网络无公网 IPv6".into(),
                            );
                        } else {
                            https_err = Some(e);
                        }
                    }
                }
            }

            if https_ms.is_some()
                && qad_v4_ms.is_none()
                && qad_v6_ms.is_none()
                && !is_lan_relay
                && all_probe_urls_len > group_owned.len()
                && let Some(sub_rep) = run_iroh_net_report(&group_owned).await
            {
                for (probe, url, dur) in sub_rep.relay_latency.iter() {
                    if group_owned.contains(url) {
                        let ms = dur.as_millis().max(1) as u64;
                        match probe {
                            Probe::QadIpv4 => {
                                qad_v4_ms = Some(qad_v4_ms.map_or(ms, |old: u64| old.min(ms)));
                            }
                            Probe::QadIpv6 => {
                                qad_v6_ms = Some(qad_v6_ms.map_or(ms, |old: u64| old.min(ms)));
                            }
                            _ => {}
                        }
                    }
                }
            }

            let ws_upgrade_err = if https_ms.is_some() {
                probe_own_relay_ws_upgrade(&group_owned).await.err()
            } else {
                None
            };

            OwnRelayProbe {
                label,
                https_ms,
                qad_v4_ms,
                qad_v6_ms,
                https_err,
                ws_upgrade_err,
                is_lan_relay,
            }
        }));
    }

    let mut own_probes = Vec::with_capacity(own_handles.len());
    for h in own_handles {
        if let Ok(p) = h.await {
            own_probes.push(p);
        }
    }

    let mut pub_summary = PublicRelaySummary::default();
    if let Some(rep) = &net_report {
        for (probe, url, dur) in rep.relay_latency.iter() {
            if !pub_urls.contains(url) {
                continue;
            }
            let ms = dur.as_millis().max(1) as u64;
            let short = short_public_relay_name(url);
            match probe {
                Probe::Https => {
                    if pub_summary.best_https.as_ref().is_none_or(|(_, old)| ms < *old) {
                        pub_summary.best_https = Some((short, ms));
                    }
                }
                Probe::QadIpv4 | Probe::QadIpv6 => {
                    if pub_summary.best_qad.as_ref().is_none_or(|(_, old)| ms < *old) {
                        pub_summary.best_qad = Some((short, ms));
                    }
                    pub_summary.max_qad_ms = Some(pub_summary.max_qad_ms.map_or(ms, |old| old.max(ms)));
                }
                _ => {}
            }
        }
    }

    let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
    build_report(
        &env,
        dns_anomaly.as_ref(),
        net_report.as_ref(),
        &own_probes,
        &pub_summary,
        elapsed_ms,
    )
}

fn build_report(
    env: &AndroidNetInfo,
    dns_anomaly: Option<&DnsAnomaly>,
    net_report: Option<&IrohNetReport>,
    own_probes: &[OwnRelayProbe],
    pub_summary: &PublicRelaySummary,
    elapsed_ms: u64,
) -> DoctorReport {
    let fake_ip = match dns_anomaly {
        Some(DnsAnomaly::FakeIp { host, ip }) => Some((host.clone(), *ip)),
        _ => None,
    };
    let dns_sinkhole = match dns_anomaly {
        Some(DnsAnomaly::Sinkhole { host, ip }) => Some((host.clone(), *ip)),
        _ => None,
    };
    let mut checks = Vec::new();
    let transport_label = match env.transport.as_str() {
        "wifi" => "Wi-Fi",
        "cellular" => "蜂窝数据",
        "ethernet" => "有线网络",
        "none" => "未联网",
        _ => "当前网络",
    };

    // 1. Network transport & VPN / Fake-IP
    if !env.has_internet || env.transport == "none" {
        let (value, detail) = if env.transport != "none" && !env.has_internet {
            (
                format!("{transport_label} · 正在连接"),
                format!("{transport_label}正在建立连接或尚未连通，请等待几秒网络稳定后重测"),
            )
        } else {
            (
                "未联网".into(),
                "未检测到可用网络连接，请检查 Wi-Fi 或移动数据开关（刚切换网络时请稍等几秒重测）".into(),
            )
        };
        checks.push(CheckItem {
            id: "network".into(),
            level: Level::Error,
            title: "当前网络".into(),
            value,
            detail,
        });
    } else if let Some((host, ip)) = &fake_ip {
        checks.push(CheckItem {
            id: "network".into(),
            level: Level::Warn,
            title: "当前网络".into(),
            value: format!("{transport_label} · 代理/VPN"),
            detail: format!(
                "检测到代理 Fake-IP（{host} → {ip}），VPN 可能接管 UDP 导致打洞失败；最简单零规则解法：在 Clash / v2rayNG / NekoBox 的「分应用代理」里把本应用设为绕过代理"
            ),
        });
    } else if env.has_vpn && env.vpn_default_route == Some(false) {
        checks.push(CheckItem {
            id: "network".into(),
            level: Level::Ok,
            title: "当前网络".into(),
            value: format!("{transport_label} · 虚拟局域网"),
            detail: "检测到分网段 VPN（如 EasyTier / Tailscale 虚拟局域网），未接管默认外网路由，同组设备可直接直连".into(),
        });
    } else if env.has_vpn {
        checks.push(CheckItem {
            id: "network".into(),
            level: Level::Warn,
            title: "当前网络".into(),
            value: format!("{transport_label} · VPN 已开启"),
            detail: "检测到系统 VPN 正在运行，可能接管 UDP 流量或增加延迟；最简单零规则解法：在代理 App 的「分应用代理」里把本应用加入绕过列表".into(),
        });
    } else {
        let ip_hint = match (env.local_v4.first(), !env.local_v6.is_empty()) {
            (Some(v4), true) => format!("本地 IPv4 {v4} · 已获取公网 IPv6"),
            (Some(v4), false) => format!("本地 IPv4 {v4} · 无公网 IPv6"),
            (None, true) => "纯 IPv6 网络环境".into(),
            (None, false) => "网络已连接".into(),
        };
        checks.push(CheckItem {
            id: "network".into(),
            level: Level::Ok,
            title: "当前网络".into(),
            value: transport_label.into(),
            detail: ip_hint,
        });
    }

    // Short-circuit remaining checks when offline or mid-switch.
    if !env.has_internet || env.transport == "none" {
        return finalize_report(env, dns_anomaly, net_report, own_probes, pub_summary, checks, elapsed_ms);
    }

    let any_https_ok = pub_summary.best_https.is_some()
        || own_probes.iter().any(|p| p.https_ms.is_some());

    if let Some((host, ip)) = &dns_sinkhole
        && (!ip.is_loopback() || !any_https_ok)
    {
        checks.push(CheckItem {
            id: "dns-sinkhole".into(),
            level: Level::Error,
            title: "DNS 解析".into(),
            value: "疑似被拦截".into(),
            detail: format!(
                "中转域名 {host} 被解析到无效地址 {ip}，常见于 AdGuard / 路由器去广告插件拦截；请放行该域名或关闭私人 DNS 拦截"
            ),
        });
    }

    let has_local_v6 = !env.local_v6.is_empty();
    let is_virtual_lan_vpn = env.has_vpn && env.vpn_default_route == Some(false) && fake_ip.is_none();
    let vpn_active = (env.has_vpn && !is_virtual_lan_vpn) || fake_ip.is_some();
    let udp_v4 = net_report.is_some_and(|r| r.udp_v4);
    let udp_v6 = net_report.is_some_and(|r| r.udp_v6);

    // 2. IPv6
    if udp_v6 {
        let nat66 = net_report.and_then(|r| r.mapping_varies_by_dest_ipv6) == Some(true);
        if nat66 {
            checks.push(CheckItem {
                id: "ipv6".into(),
                level: Level::Warn,
                title: "IPv6".into(),
                value: "受限 (NAT66)".into(),
                detail: "公网 IPv6 经过了路由器地址转换（NAT66），跨网直连打洞可能受限".into(),
            });
        } else {
            let detail = if env.has_vpn && !has_local_v6 {
                "当前经由 VPN 出口提供 IPv6，跨网可尝试 IPv6 直连".into()
            } else {
                "公网 IPv6 畅通，对方也有 IPv6 时可直接走 IPv6 直连".into()
            };
            checks.push(CheckItem {
                id: "ipv6".into(),
                level: Level::Ok,
                title: "IPv6".into(),
                value: "可用".into(),
                detail,
            });
        }
    } else if has_local_v6 {
        let detail = if vpn_active {
            "手机拿到了公网 IPv6 地址，但发出去的直连包没收到回音（可能是当前 VPN 拦截或路由器挡了 IPv6），会自动回退到 IPv4".into()
        } else {
            "手机拿到了公网 IPv6 地址，但发出去的直连包没收到回音（旁路由接管或路由器防火墙拦截时常见），会自动回退到 IPv4".into()
        };
        checks.push(CheckItem {
            id: "ipv6".into(),
            level: Level::Warn,
            title: "IPv6".into(),
            value: "不通".into(),
            detail,
        });
    } else {
        checks.push(CheckItem {
            id: "ipv6".into(),
            level: Level::Info,
            title: "IPv6".into(),
            value: "未分配".into(),
            detail: "当前网络未分配公网 IPv6，将使用 IPv4 打洞或中转".into(),
        });
    }

    // 3. Direct UDP hole-punching & NAT
    let captive = net_report.and_then(|r| r.captive_portal) == Some(true);
    if !udp_v4 && !udp_v6 {
        if captive {
            checks.push(CheckItem {
                id: "nat".into(),
                level: Level::Error,
                title: "直连打洞".into(),
                value: "需网页认证".into(),
                detail: "当前 Wi-Fi 疑似处于网页认证状态（如校园网/酒店 Wi-Fi），请先打开浏览器完成登录".into(),
            });
        } else if any_https_ok {
            let detail = if vpn_active {
                "HTTPS 可通但 UDP 全部无响应，大概率是当前 VPN/代理未开启或拦截了 UDP 转发；建议将本应用加入代理分应用白名单".into()
            } else {
                "HTTPS 可通但 UDP 全部被拦截，无法 P2P 直连，只能走中转".into()
            };
            checks.push(CheckItem {
                id: "nat".into(),
                level: Level::Error,
                title: "直连打洞".into(),
                value: "UDP 受阻".into(),
                detail,
            });
        } else {
            let detail = if vpn_active {
                "未能连上任何探测节点，请检查当前 VPN 节点是否正常，或将本应用加入分应用白名单后重试".into()
            } else {
                "UDP 与 HTTPS 探测均未收到响应，请检查网络连接".into()
            };
            checks.push(CheckItem {
                id: "nat".into(),
                level: Level::Error,
                title: "直连打洞".into(),
                value: "探测失败".into(),
                detail,
            });
        }
    } else if !udp_v4 && udp_v6 {
        let detail = if vpn_active {
            "大概率是当前 VPN 拦截了 IPv4 UDP（仅放行了 IPv6）；将本应用加入代理分应用白名单后通常可恢复 IPv4 直连".into()
        } else {
            "IPv4 直连包未收到回音；电脑端也有 IPv6 时可走 IPv6 直连，否则走中转".into()
        };
        checks.push(CheckItem {
            id: "nat".into(),
            level: Level::Warn,
            title: "直连打洞".into(),
            value: "IPv4 受阻".into(),
            detail,
        });
    } else {
        match net_report.and_then(|r| r.mapping_varies_by_dest_ipv4) {
            Some(false) => checks.push(CheckItem {
                id: "nat".into(),
                level: Level::Ok,
                title: "直连打洞".into(),
                value: "锥形 NAT".into(),
                detail: "IPv4 UDP 畅通，P2P 直连打洞成功率高".into(),
            }),
            Some(true) => {
                let cgnat = !is_virtual_lan_vpn
                    && (env
                        .local_v4
                        .iter()
                        .filter_map(|s| s.parse::<Ipv4Addr>().ok())
                        .any(is_cgnat_v4)
                        || net_report
                            .and_then(|r| r.global_v4)
                            .is_some_and(|g| is_cgnat_v4(*g.ip())));
                let detail = if cgnat {
                    "检测到运营商 CGNAT（100.64.0.0/10）叠加对称 NAT；若电脑端也是严格 NAT 将走中转，建议优先走 IPv6 或自建中转"
                } else {
                    "蜂窝网络或部分路由器常见；若电脑端也是对称型 NAT 将走中转，建议开启 IPv6 或使用自建中转"
                };
                checks.push(CheckItem {
                    id: "nat".into(),
                    level: Level::Warn,
                    title: "直连打洞".into(),
                    value: if cgnat { "对称 NAT · CGNAT" } else { "对称型 NAT" }.into(),
                    detail: detail.into(),
                });
            }
            None => {
                let high_latency = pub_summary.max_qad_ms.is_some_and(|ms| ms >= 400);
                let detail = if high_latency {
                    "IPv4 UDP 可通，但探测节点延迟较高（≥400 ms），未能判定 NAT 类型".into()
                } else {
                    "IPv4 UDP 可通，但响应节点数不足，未能判定 NAT 类型".into()
                };
                checks.push(CheckItem {
                    id: "nat".into(),
                    level: Level::Info,
                    title: "直连打洞".into(),
                    value: "UDP 可用".into(),
                    detail,
                });
            }
        }
    }

    // 4a. Self-hosted relays (one row per configured relay group)
    for (idx, p) in own_probes.iter().enumerate() {
        let title = if p.label.is_empty() {
            format!("自建中转 #{}", idx + 1)
        } else {
            format!("自建中转 · {}", p.label)
        };
        let best_udp = match (p.qad_v4_ms, p.qad_v6_ms) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        if let Some(ws_err) = &p.ws_upgrade_err
            && p.https_ms.is_some()
        {
            checks.push(CheckItem {
                id: format!("relay-own-{idx}"),
                level: Level::Error,
                title,
                value: "反代异常".into(),
                detail: format!(
                    "HTTPS /ping 正常（{}），但 {ws_err}；请检查反代（Nginx/Caddy/宝塔）是否放行 /relay 的 WebSocket Upgrade 头",
                    format_rtt(p.https_ms.unwrap_or(0))
                ),
            });
            continue;
        }
        match (p.https_ms, best_udp) {
            (Some(h), Some(u)) if !p.is_lan_relay && u >= 200 && u >= h.saturating_mul(3) => {
                checks.push(CheckItem {
                    id: format!("relay-own-{idx}"),
                    level: Level::Warn,
                    title,
                    value: format!("UDP 偏慢 {}", format_rtt(u)),
                    detail: format!(
                        "HTTPS {} · UDP {}，UDP 显著慢于 TCP（疑似运营商 UDP QoS 限速或 VPN/旁路由绕路）",
                        format_rtt(h),
                        format_rtt(u)
                    ),
                });
            }
            (Some(h), Some(u)) => {
                let lan_note = if p.is_lan_relay { "（局域网）" } else { "" };
                checks.push(CheckItem {
                    id: format!("relay-own-{idx}"),
                    level: Level::Ok,
                    title,
                    value: format_rtt(h),
                    detail: format!("HTTPS {} · UDP {}{lan_note}，中转与打洞均正常", format_rtt(h), format_rtt(u)),
                });
            }
            (Some(h), None) if p.is_lan_relay => {
                checks.push(CheckItem {
                    id: format!("relay-own-{idx}"),
                    level: Level::Ok,
                    title,
                    value: format_rtt(h),
                    detail: format!("局域网地址可达（HTTPS {}）", format_rtt(h)),
                });
            }
            (Some(h), None) => {
                let detail = if vpn_active {
                    "HTTPS 可通，但 UDP 探测（7842/UDP）未响应，可能是当前 VPN 拦截了 UDP；建议将本应用加入分应用白名单".into()
                } else {
                    "HTTPS 可通，但 UDP 探测（7842/UDP）未响应，可能影响经此中转打洞".into()
                };
                checks.push(CheckItem {
                    id: format!("relay-own-{idx}"),
                    level: Level::Warn,
                    title,
                    value: format!("仅 TCP {}", format_rtt(h)),
                    detail,
                });
            }
            (None, _) => {
                let reason = p.https_err.as_deref().unwrap_or("连接超时或无法访问");
                checks.push(CheckItem {
                    id: format!("relay-own-{idx}"),
                    level: Level::Error,
                    title,
                    value: "不可达".into(),
                    detail: reason.into(),
                });
            }
        }
    }

    // 4b. Public assist relays
    let any_own_ok = own_probes.iter().any(|p| p.https_ms.is_some());
    match (&pub_summary.best_https, &pub_summary.best_qad) {
        (Some((node, h)), qad) => {
            let udp_part = qad
                .as_ref()
                .map(|(_, u)| format!(" · UDP {}", format_rtt(*u)))
                .unwrap_or_default();
            if *h >= 500 {
                let detail = if vpn_active {
                    format!("最近节点 {node}{udp_part}；当前开启了 VPN，延迟偏高大概率是代理绕路导致，建议将本应用加入分应用白名单")
                } else {
                    format!("最近节点 {node}{udp_part}，仅用于跨网寻址；延迟较高时建议部署自建中转")
                };
                checks.push(CheckItem {
                    id: "relay-pub".into(),
                    level: Level::Warn,
                    title: "公共寻址节点".into(),
                    value: format!("{}（偏慢）", format_rtt(*h)),
                    detail,
                });
            } else {
                checks.push(CheckItem {
                    id: "relay-pub".into(),
                    level: Level::Ok,
                    title: "公共寻址节点".into(),
                    value: format_rtt(*h),
                    detail: format!("最近节点 {node}{udp_part}"),
                });
            }
        }
        (None, Some((node, u))) => {
            checks.push(CheckItem {
                id: "relay-pub".into(),
                level: Level::Warn,
                title: "公共寻址节点".into(),
                value: format!("UDP {}", format_rtt(*u)),
                detail: format!("节点 {node} UDP 可通但 HTTPS 未响应，可能受代理或网络波动影响"),
            });
        }
        (None, None) => {
            let (level, detail) = if any_own_ok {
                (
                    Level::Warn,
                    "无法访问公共寻址节点，但自建中转正常，已保存的电脑仍可连接",
                )
            } else {
                (
                    Level::Error,
                    "无法访问公共寻址节点，跨网连接可能不可用，请检查网络或代理设置",
                )
            };
            checks.push(CheckItem {
                id: "relay-pub".into(),
                level,
                title: "公共寻址节点".into(),
                value: "不可达".into(),
                detail: detail.into(),
            });
        }
    }

    finalize_report(env, dns_anomaly, net_report, own_probes, pub_summary, checks, elapsed_ms)
}

fn finalize_report(
    env: &AndroidNetInfo,
    dns_anomaly: Option<&DnsAnomaly>,
    net_report: Option<&IrohNetReport>,
    own_probes: &[OwnRelayProbe],
    pub_summary: &PublicRelaySummary,
    checks: Vec<CheckItem>,
    elapsed_ms: u64,
) -> DoctorReport {
    let errors = checks.iter().filter(|c| c.level == Level::Error).count();
    let warns = checks.iter().filter(|c| c.level == Level::Warn).count();

    let (level, summary) = if errors > 0 {
        let text = if warns > 0 {
            format!("发现 {errors} 项异常，{warns} 项提示")
        } else {
            format!("发现 {errors} 项网络异常")
        };
        (Level::Error, text)
    } else if warns > 0 {
        (Level::Warn, format!("网络可用，有 {warns} 项提示"))
    } else {
        (Level::Ok, "网络状态良好，适合直连".into())
    };

    let plain_text = format_plain_text(
        env,
        dns_anomaly,
        net_report,
        own_probes,
        pub_summary,
        &summary,
        elapsed_ms,
        &checks,
    );

    DoctorReport {
        ok: errors == 0,
        level,
        summary,
        elapsed_ms,
        checks,
        plain_text,
    }
}

#[allow(clippy::too_many_arguments)]
fn format_plain_text(
    env: &AndroidNetInfo,
    dns_anomaly: Option<&DnsAnomaly>,
    net_report: Option<&IrohNetReport>,
    own_probes: &[OwnRelayProbe],
    pub_summary: &PublicRelaySummary,
    summary: &str,
    elapsed_ms: u64,
    checks: &[CheckItem],
) -> String {
    let mut out = String::new();
    let ver = if env.app_version.is_empty() {
        env!("CARGO_PKG_VERSION")
    } else {
        env.app_version.as_str()
    };
    out.push_str(&format!("Remote Control Android 网络检测报告 (v{ver})\n"));
    if !env.device_model.is_empty() || !env.android_version.is_empty() {
        out.push_str(&format!(
            "设备: {} · Android {}\n",
            env.device_model.trim(),
            env.android_version.trim()
        ));
    }
    out.push_str(&format!("结论: {summary}（耗时 {elapsed_ms} ms）\n"));
    out.push_str("---\n");
    for c in checks {
        out.push_str(&format!(
            "[{}] {}: {}\n    {}\n",
            c.level.tag(),
            c.title,
            c.value,
            c.detail
        ));
    }
    out.push_str("\n--- AI 诊断上下文（直接复制发给 AI 即可精准定位） ---\n");
    out.push_str(&format!(
        "app=Remote Control Android v{ver} (controller; iroh QUIC P2P + optional rc-relay TCP/7843 WebSocket & UDP/7842 QAD)\n"
    ));
    out.push_str(&format!(
        "network=transport:{} has_internet:{} vpn:{} vpn_default_route:{:?} local_v4:[{}] local_v6:[{}]\n",
        if env.transport.is_empty() { "unknown" } else { &env.transport },
        env.has_internet,
        env.has_vpn,
        env.vpn_default_route,
        env.local_v4.join(", "),
        env.local_v6.join(", "),
    ));
    match dns_anomaly {
        Some(DnsAnomaly::FakeIp { host, ip }) => {
            out.push_str(&format!("dns=fake_ip:{host}->{ip}\n"));
        }
        Some(DnsAnomaly::Sinkhole { host, ip }) => {
            out.push_str(&format!("dns=sinkhole:{host}->{ip}\n"));
        }
        None => {
            out.push_str("dns=ok\n");
        }
    }
    if let Some(rep) = net_report {
        out.push_str(&format!(
            "nat_and_udp=udp_v4:{} udp_v6:{} sym_v4:{:?} sym_v6:{:?} global_v4:{:?} global_v6:{:?} captive:{:?}\n",
            rep.udp_v4,
            rep.udp_v6,
            rep.mapping_varies_by_dest_ipv4,
            rep.mapping_varies_by_dest_ipv6,
            rep.global_v4,
            rep.global_v6,
            rep.captive_portal,
        ));
    }
    for (i, p) in own_probes.iter().enumerate() {
        let ws = match &p.ws_upgrade_err {
            None if p.https_ms.is_some() => "ok".to_string(),
            None => "skipped".to_string(),
            Some(e) => format!("err({e})"),
        };
        out.push_str(&format!(
            "relay[{i}]={} https_ms={:?} qad_v4_ms={:?} qad_v6_ms={:?} ws_upgrade={} lan={}\n",
            p.label, p.https_ms, p.qad_v4_ms, p.qad_v6_ms, ws, p.is_lan_relay
        ));
    }
    out.push_str(&format!(
        "public_relay=best_https:{:?} best_qad:{:?}\n",
        pub_summary.best_https, pub_summary.best_qad
    ));
    out.push_str("\n提示：如看不懂以上结果，直接把整段报告复制发给任意 AI，即可获得针对你当前网络的一步步修复方法。\n");
    out
}

async fn run_iroh_net_report(urls: &[RelayUrl]) -> Option<IrohNetReport> {
    if urls.is_empty() {
        return None;
    }
    let map = RelayMap::from_iter(urls.iter().cloned().map(RelayConfig::from));
    let builder = Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Custom(map))
        .ca_tls_config(rc_relay::tls::ca());
    let ep = tokio::time::timeout(Duration::from_secs(3), builder.bind())
        .await
        .ok()?
        .ok()?;
    let report = tokio::time::timeout(Duration::from_secs(7), ep.net_report().initialized())
        .await
        .ok();
    let _ = tokio::time::timeout(Duration::from_secs(1), ep.close()).await;
    report
}

fn build_https_probe_client(
    pinned: Option<(&str, std::net::SocketAddr)>,
) -> Result<reqwest::Client, String> {
    let tls = rc_relay::tls::ca()
        .client_config(iroh_relay::tls::default_provider())
        .map_err(|e| format!("{e}"))?;
    let mut builder = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .no_proxy()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(4));
    if let Some((host, addr)) = pinned {
        builder = builder.resolve(host, addr);
    }
    builder.build().map_err(|e| format!("{e:#}"))
}

async fn probe_one_https_target(
    client: reqwest::Client,
    target: String,
) -> Result<u64, (String, bool)> {
    let t0 = Instant::now();
    match client.get(&target).send().await {
        Ok(resp) if resp.status().is_success() => Ok(t0.elapsed().as_millis().max(1) as u64),
        Ok(resp) => Err((format!("HTTP {}", resp.status().as_u16()), false)),
        Err(e) => {
            let chain = error_chain_lower(&e);
            let is_unreach = is_net_unreachable(&chain);
            Err((classify_reqwest_error(&e), is_unreach))
        }
    }
}

fn build_ws_upgrade_client(
    pinned: Option<(&str, std::net::SocketAddr)>,
) -> Result<reqwest::Client, String> {
    let tls = rc_relay::tls::ca()
        .client_config(iroh_relay::tls::default_provider())
        .map_err(|e| format!("{e}"))?;
    let mut builder = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .http1_only()
        .no_proxy()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(4));
    if let Some((host, addr)) = pinned {
        builder = builder.resolve(host, addr);
    }
    builder.build().map_err(|e| format!("{e:#}"))
}

async fn probe_one_ws_upgrade(client: reqwest::Client, target: String) -> Result<(), String> {
    let resp = client
        .get(&target)
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Protocol", "iroh-relay-v2, iroh-relay-v1")
        .send()
        .await
        .map_err(|e| classify_reqwest_error(&e))?;
    let status = resp.status().as_u16();
    if status == 101 {
        Ok(())
    } else {
        Err(format!("/relay 返回 HTTP {status}（期望 101 WebSocket 升级）"))
    }
}

async fn probe_own_relay_ws_upgrade(urls: &[RelayUrl]) -> Result<(), String> {
    let default_client = build_ws_upgrade_client(None)?;
    let mut last_err = String::new();
    for u in urls {
        let base = u.to_string();
        let base = base.split_once('?').map_or(base.as_str(), |(b, _)| b);
        let target = format!("{}/relay", base.trim_end_matches('/'));

        if let Some(host) = u.host_str().map(|h| h.trim_end_matches('.'))
            && host.parse::<Ipv4Addr>().is_err()
            && host.trim_matches(['[', ']']).parse::<Ipv6Addr>().is_err()
        {
            let port = u.port().unwrap_or(443);
            if let Ok(Ok(addrs)) =
                tokio::time::timeout(Duration::from_secs(2), tokio::net::lookup_host((host, port)))
                    .await
            {
                let mut v4 = None;
                let mut v6 = None;
                for a in addrs {
                    if a.is_ipv4() && v4.is_none() {
                        v4 = Some(a);
                    } else if a.is_ipv6() && v6.is_none() {
                        v6 = Some(a);
                    }
                }
                if let (Some(a4), Some(a6)) = (v4, v6) {
                    let mut set = tokio::task::JoinSet::new();
                    for addr in [a6, a4] {
                        if let Ok(c) = build_ws_upgrade_client(Some((host, addr))) {
                            let t = target.clone();
                            set.spawn(async move { probe_one_ws_upgrade(c, t).await });
                        }
                    }
                    let mut best_err: Option<String> = None;
                    while let Some(res) = set.join_next().await {
                        match res {
                            Ok(Ok(())) => {
                                set.abort_all();
                                return Ok(());
                            }
                            Ok(Err(e)) => {
                                if best_err.is_none() || e.contains("HTTP ") {
                                    best_err = Some(e);
                                }
                            }
                            Err(_) => {}
                        }
                    }
                    if let Some(e) = best_err {
                        last_err = e;
                        continue;
                    }
                }
            }
        }

        match probe_one_ws_upgrade(default_client.clone(), target).await {
            Ok(()) => return Ok(()),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

async fn probe_own_relay_https(urls: &[RelayUrl]) -> Result<u64, String> {
    let default_client = build_https_probe_client(None)?;
    let mut last_err = String::new();
    for u in urls {
        let mut target = u.to_string();
        if let Some((base, q)) = target.split_once('?') {
            target = format!("{}/ping?{q}", base.trim_end_matches('/'));
        } else {
            target = format!("{}/ping", target.trim_end_matches('/'));
        }

        // For dual-stack domains, race IPv6 and IPv4 concurrently so a broken or
        // blackholed address family cannot consume the whole connect timeout.
        if let Some(host) = u.host_str().map(|h| h.trim_end_matches('.'))
            && host.parse::<Ipv4Addr>().is_err()
            && host.trim_matches(['[', ']']).parse::<Ipv6Addr>().is_err()
        {
            let port = u.port().unwrap_or(443);
            if let Ok(Ok(addrs)) =
                tokio::time::timeout(Duration::from_secs(2), tokio::net::lookup_host((host, port)))
                    .await
            {
                let mut v4 = None;
                let mut v6 = None;
                for a in addrs {
                    if a.is_ipv4() && v4.is_none() {
                        v4 = Some(a);
                    } else if a.is_ipv6() && v6.is_none() {
                        v6 = Some(a);
                    }
                }
                if let (Some(a4), Some(a6)) = (v4, v6) {
                    let mut set = tokio::task::JoinSet::new();
                    for addr in [a6, a4] {
                        if let Ok(c) = build_https_probe_client(Some((host, addr))) {
                            let t = target.clone();
                            set.spawn(async move { probe_one_https_target(c, t).await });
                        }
                    }
                    let mut best_err: Option<(String, bool)> = None;
                    while let Some(res) = set.join_next().await {
                        match res {
                            Ok(Ok(ms)) => {
                                set.abort_all();
                                return Ok(ms);
                            }
                            Ok(Err((msg, is_unreach))) => {
                                if best_err
                                    .as_ref()
                                    .is_none_or(|(_, prev_unreach)| *prev_unreach && !is_unreach)
                                {
                                    best_err = Some((msg, is_unreach));
                                }
                            }
                            Err(_) => {}
                        }
                    }
                    if let Some((msg, _)) = best_err {
                        last_err = msg;
                        continue;
                    }
                }
            }
        }

        match probe_one_https_target(default_client.clone(), target).await {
            Ok(ms) => return Ok(ms),
            Err((msg, _)) => last_err = msg,
        }
    }
    Err(last_err)
}

fn error_chain_parts(e: &dyn std::error::Error) -> Vec<String> {
    let mut parts = vec![e.to_string()];
    let mut cur = e.source();
    while let Some(src) = cur {
        parts.push(src.to_string());
        cur = src.source();
    }
    parts
}

fn error_chain_lower(e: &dyn std::error::Error) -> String {
    error_chain_parts(e).join(": ").to_ascii_lowercase()
}

fn is_net_unreachable(s: &str) -> bool {
    s.contains("network is unreachable")
        || s.contains("no route to host")
        || s.contains("10051")
        || s.contains("10065")
        || s.contains("enetunreach")
        || s.contains("ehostunreach")
}

fn classify_reqwest_error(e: &reqwest::Error) -> String {
    let parts = error_chain_parts(e);
    let s = parts.join(": ").to_ascii_lowercase();
    if e.is_timeout() || s.contains("timed out") {
        "连接超时（检查服务器 7843/TCP 防火墙或网络）".into()
    } else if s.contains("dns")
        || s.contains("failed to lookup")
        || s.contains("no such host")
        || s.contains("no address associated")
        || s.contains("name or service not known")
        || s.contains("nodename nor servname")
        || s.contains("temporary failure in name resolution")
        || s.contains("11001")
    {
        "域名无法解析（检查 DNS 或域名记录）".into()
    } else if s.contains("certificate")
        || s.contains("tls")
        || s.contains("handshake")
        || s.contains("unknownissuer")
        || s.contains("badcert")
        || s.contains("invalidpeer")
    {
        "TLS 证书校验失败（中转码可能已过期，建议重新粘贴）".into()
    } else if s.contains("refused") || s.contains("10061") || s.contains("econnrefused") {
        "端口拒绝连接（检查 rc-relay 服务与 7843/TCP 端口）".into()
    } else if is_net_unreachable(&s) {
        "网络不可达（检查网络连接或路由）".into()
    } else {
        parts.last().cloned().unwrap_or_else(|| format!("{e:#}"))
    }
}

/// Inspects resolved addresses of a relay group: returns `(is_lan_relay, has_ipv4, has_ipv6)`.
async fn inspect_relay_group_addrs(urls: &[RelayUrl]) -> (bool, bool, bool) {
    let mut saw_any = false;
    let mut all_lan = true;
    let mut has_v4 = false;
    let mut has_v6 = false;
    let mut check_ip = |ip: IpAddr| {
        saw_any = true;
        match ip {
            IpAddr::V4(v4) => {
                has_v4 = true;
                if !(v4.is_private() || v4.is_loopback() || v4.is_link_local()) {
                    all_lan = false;
                }
            }
            IpAddr::V6(v6) => {
                has_v6 = true;
                let is_ula = (v6.segments()[0] & 0xfe00) == 0xfc00;
                let is_ll = (v6.segments()[0] & 0xffc0) == 0xfe80;
                if !(is_ula || is_ll || v6.is_loopback()) {
                    all_lan = false;
                }
            }
        }
    };
    for u in urls {
        let Some(host) = u.host_str() else { continue };
        let host = host.trim_end_matches('.');
        if let Ok(v4) = host.parse::<Ipv4Addr>() {
            check_ip(IpAddr::V4(v4));
            continue;
        }
        if let Ok(v6) = host.trim_matches(['[', ']']).parse::<Ipv6Addr>() {
            check_ip(IpAddr::V6(v6));
            continue;
        }
        let port = u.port().unwrap_or(443);
        if let Ok(Ok(addrs)) =
            tokio::time::timeout(Duration::from_secs(2), tokio::net::lookup_host((host, port))).await
        {
            for a in addrs {
                check_ip(a.ip());
            }
        }
    }
    (saw_any && all_lan, has_v4, has_v6)
}

async fn check_dns_anomaly(urls: &[RelayUrl]) -> Option<DnsAnomaly> {
    let mut seen = HashSet::new();
    let mut first_sinkhole: Option<DnsAnomaly> = None;
    for u in urls {
        let Some(host) = u.host_str() else { continue };
        let host = host.trim_end_matches('.');
        if host.eq_ignore_ascii_case("localhost")
            || host.parse::<IpAddr>().is_ok()
            || !seen.insert(host.to_ascii_lowercase())
        {
            continue;
        }
        let port = u.port().unwrap_or(443);
        if let Ok(Ok(addrs)) =
            tokio::time::timeout(Duration::from_secs(2), tokio::net::lookup_host((host, port))).await
        {
            for addr in addrs {
                if let IpAddr::V4(ip) = addr.ip()
                    && is_fake_ip(ip)
                {
                    return Some(DnsAnomaly::FakeIp {
                        host: host.to_string(),
                        ip,
                    });
                }
                if first_sinkhole.is_none() && is_sinkhole_ip(addr.ip()) {
                    first_sinkhole = Some(DnsAnomaly::Sinkhole {
                        host: host.to_string(),
                        ip: addr.ip(),
                    });
                }
            }
        }
        if seen.len() >= 6 {
            break;
        }
    }
    first_sinkhole
}

fn is_fake_ip(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 198 && (o[1] == 18 || o[1] == 19)
}

fn is_cgnat_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (o[1] & 0xc0) == 64
}

fn is_sinkhole_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_unspecified() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_unspecified() || v6.is_loopback(),
    }
}

fn clean_relay_label(u: &RelayUrl) -> String {
    u.host_str()
        .map(|h| h.trim_end_matches('.').to_string())
        .unwrap_or_else(|| u.to_string())
}

fn short_public_relay_name(u: &RelayUrl) -> String {
    let host = clean_relay_label(u);
    host.strip_suffix(".relay.n0.iroh.link")
        .unwrap_or(&host)
        .to_string()
}

fn format_rtt(ms: u64) -> String {
    if ms >= 1000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else {
        format!("{ms} ms")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_env(transport: &str) -> AndroidNetInfo {
        AndroidNetInfo {
            transport: transport.into(),
            has_vpn: false,
            vpn_default_route: None,
            has_internet: transport != "none",
            local_v4: vec!["192.168.1.74".into()],
            local_v6: vec!["240e:3b0:1234::5".into()],
            device_model: "OPPO Find X5".into(),
            android_version: "14".into(),
            app_version: "0.9.5".into(),
        }
    }

    #[test]
    fn wifi_dual_stack_cone_nat_all_ok() {
        let env = sample_env("wifi");
        let mut nr = IrohNetReport::default();
        nr.udp_v4 = true;
        nr.udp_v6 = true;
        nr.mapping_varies_by_dest_ipv4 = Some(false);
        nr.mapping_varies_by_dest_ipv6 = Some(false);
        let own = vec![OwnRelayProbe {
            label: "sg.example.com".into(),
            https_ms: Some(68),
            qad_v4_ms: Some(62),
            qad_v6_ms: None,
            https_err: None,
            ws_upgrade_err: None,
            is_lan_relay: false,
        }];
        let pub_sum = PublicRelaySummary {
            best_https: Some(("aps1-1".into(), 190)),
            best_qad: Some(("aps1-1".into(), 175)),
            max_qad_ms: Some(175),
        };
        let rep = build_report(&env, None, Some(&nr), &own, &pub_sum, 1420);
        assert!(rep.ok);
        assert_eq!(rep.level, Level::Ok);
        assert_eq!(rep.checks.len(), 5);
        assert!(rep.plain_text.contains("OPPO Find X5"));
        assert!(rep.plain_text.contains("sg.example.com"));
        assert!(rep.plain_text.contains("aps1-1"));
    }

    #[test]
    fn cellular_symmetric_nat_warns_nat_only() {
        let env = sample_env("cellular");
        let mut nr = IrohNetReport::default();
        nr.udp_v4 = true;
        nr.udp_v6 = true;
        nr.mapping_varies_by_dest_ipv4 = Some(true);
        let pub_sum = PublicRelaySummary {
            best_https: Some(("aps1-1".into(), 210)),
            best_qad: Some(("aps1-1".into(), 200)),
            max_qad_ms: Some(200),
        };
        let rep = build_report(&env, None, Some(&nr), &[], &pub_sum, 1600);
        assert!(rep.ok);
        assert_eq!(rep.level, Level::Warn);
        let nat = rep.checks.iter().find(|c| c.id == "nat").unwrap();
        assert_eq!(nat.level, Level::Warn);
        assert!(nat.value.contains("对称"));
    }

    #[test]
    fn vpn_and_fake_ip_warn_on_network() {
        let mut env = sample_env("wifi");
        env.has_vpn = true;
        let fake = DnsAnomaly::FakeIp {
            host: "aps1-1.relay.n0.iroh.link".to_string(),
            ip: Ipv4Addr::new(198, 18, 0, 12),
        };
        let mut nr = IrohNetReport::default();
        nr.udp_v4 = true;
        nr.mapping_varies_by_dest_ipv4 = Some(false);
        let pub_sum = PublicRelaySummary {
            best_https: Some(("aps1-1".into(), 150)),
            best_qad: Some(("aps1-1".into(), 145)),
            max_qad_ms: Some(145),
        };
        let rep = build_report(&env, Some(&fake), Some(&nr), &[], &pub_sum, 1500);
        let net = rep.checks.iter().find(|c| c.id == "network").unwrap();
        assert_eq!(net.level, Level::Warn);
        assert!(net.detail.contains("198.18.0.12"));
    }

    #[test]
    fn captive_portal_reports_error() {
        let env = sample_env("wifi");
        let mut nr = IrohNetReport::default();
        nr.captive_portal = Some(true);
        let rep = build_report(&env, None, Some(&nr), &[], &PublicRelaySummary::default(), 2000);
        assert!(!rep.ok);
        assert_eq!(rep.level, Level::Error);
        let nat = rep.checks.iter().find(|c| c.id == "nat").unwrap();
        assert_eq!(nat.level, Level::Error);
        assert!(nat.value.contains("认证"));
    }

    #[test]
    fn ipv4_udp_blocked_with_ipv6_ok_warns_not_errors() {
        let mut env = sample_env("cellular");
        env.has_vpn = true;
        let mut nr = IrohNetReport::default();
        nr.udp_v4 = false;
        nr.udp_v6 = true;
        let pub_sum = PublicRelaySummary {
            best_https: Some(("aps1-1".into(), 1200)),
            best_qad: Some(("aps1-1".into(), 210)),
            max_qad_ms: Some(210),
        };
        let rep = build_report(&env, None, Some(&nr), &[], &pub_sum, 1800);
        assert!(rep.ok);
        assert_eq!(rep.level, Level::Warn);
        let nat = rep.checks.iter().find(|c| c.id == "nat").unwrap();
        assert_eq!(nat.level, Level::Warn);
        assert_eq!(nat.value, "IPv4 受阻");
        assert!(nat.detail.contains("VPN"));
        let pub_item = rep.checks.iter().find(|c| c.id == "relay-pub").unwrap();
        assert!(pub_item.value.contains("1.2 s"));
        assert!(pub_item.detail.contains("VPN"));
    }

    #[test]
    fn offline_fast_path_reports_error() {
        let env = sample_env("none");
        let rep = build_report(&env, None, None, &[], &PublicRelaySummary::default(), 5);
        assert!(!rep.ok);
        assert_eq!(rep.level, Level::Error);
        assert_eq!(rep.checks.len(), 1);
        assert_eq!(rep.checks[0].value, "未联网");
    }

    #[test]
    fn switching_network_without_internet_short_circuits() {
        let mut env = sample_env("cellular");
        env.has_internet = false;
        env.local_v4.clear();
        env.local_v6.clear();
        let rep = build_report(&env, None, None, &[], &PublicRelaySummary::default(), 5);
        assert!(!rep.ok);
        assert_eq!(rep.level, Level::Error);
        assert_eq!(rep.checks.len(), 1);
        assert!(rep.checks[0].value.contains("正在连接"), "got: {}", rep.checks[0].value);
        assert!(rep.checks.iter().all(|c| c.id != "ipv6"));
    }

    #[test]
    fn probe_own_relay_https_classifies_refused_port_via_source_chain() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url: RelayUrl =
            format!("https://127.0.0.1:{port}/?rc-cert=11111111111111111111111111111111")
                .parse()
                .unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = rt
            .block_on(probe_own_relay_https(&[url]))
            .expect_err("closed port must fail");
        assert!(
            err.contains("端口拒绝连接"),
            "closed port should classify via source chain, got: {err}"
        );
    }

    #[test]
    fn virtual_lan_vpn_does_not_false_alarm_and_broken_ws_upgrade_errors() {
        let mut env = sample_env("wifi");
        env.has_vpn = true;
        env.vpn_default_route = Some(false);
        let mut nr = IrohNetReport::default();
        nr.udp_v4 = true;
        nr.mapping_varies_by_dest_ipv4 = Some(false);
        let own = vec![OwnRelayProbe {
            label: "relay.example.com:7843".into(),
            https_ms: Some(22),
            qad_v4_ms: Some(25),
            qad_v6_ms: None,
            https_err: None,
            ws_upgrade_err: Some("/relay 返回 HTTP 502（期望 101 WebSocket 升级）".into()),
            is_lan_relay: false,
        }];
        let rep = build_report(&env, None, Some(&nr), &own, &PublicRelaySummary::default(), 300);
        let net = rep.checks.iter().find(|c| c.id == "network").unwrap();
        assert_eq!(net.level, Level::Ok);
        assert!(net.value.contains("虚拟局域网"));
        let relay = rep.checks.iter().find(|c| c.id == "relay-own-0").unwrap();
        assert_eq!(relay.level, Level::Error);
        assert!(relay.detail.contains("502"));
    }

    #[test]
    fn dns_sinkhole_cgnat_and_udp_qos_asymmetry_detected_on_android() {
        let mut env = sample_env("cellular");
        env.local_v4 = vec!["100.64.55.12".into()];
        let mut nr = IrohNetReport::default();
        nr.udp_v4 = true;
        nr.mapping_varies_by_dest_ipv4 = Some(true);
        let own = vec![OwnRelayProbe {
            label: "sg.example.com".into(),
            https_ms: Some(30),
            qad_v4_ms: Some(260),
            qad_v6_ms: None,
            https_err: None,
            ws_upgrade_err: None,
            is_lan_relay: false,
        }];
        let sink = DnsAnomaly::Sinkhole {
            host: "sg.example.com".into(),
            ip: IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)),
        };
        let rep = build_report(&env, Some(&sink), Some(&nr), &own, &PublicRelaySummary::default(), 400);
        let dns = rep.checks.iter().find(|c| c.id == "dns-sinkhole").expect("sinkhole check");
        assert_eq!(dns.level, Level::Error);
        assert!(dns.detail.contains("0.0.0.0"));

        let nat = rep.checks.iter().find(|c| c.id == "nat").unwrap();
        assert!(nat.value.contains("CGNAT"));

        let relay = rep.checks.iter().find(|c| c.id == "relay-own-0").unwrap();
        assert_eq!(relay.level, Level::Warn);
        assert!(relay.detail.contains("QoS"));
    }
}
