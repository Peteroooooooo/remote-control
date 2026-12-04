#!/usr/bin/env python3
"""
Real Linux kernel network topology lab (ip netns + iptables + tc netem)
for testing Remote Control / doctor network scenarios end-to-end.

Run inside WSL2 Ubuntu as root:
    wsl -d Ubuntu -u root -- python3 tools/netlab/run_netlab.py
"""

import os
import socket
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

NS_PREFIX = "rclab_"


def sh(cmd, check=True, capture=False):
    res = subprocess.run(
        cmd,
        shell=True,
        check=check,
        stdout=subprocess.PIPE if capture else subprocess.DEVNULL,
        stderr=subprocess.PIPE if capture else subprocess.DEVNULL,
        text=True,
    )
    return res.stdout.strip() if capture else ""


def ns_exec(ns, cmd, check=True, capture=False):
    return sh(f"ip netns exec {ns} {cmd}", check=check, capture=capture)


def cleanup():
    out = sh("ip netns list", check=False, capture=True)
    for line in out.splitlines():
        name = line.split()[0]
        if name.startswith(NS_PREFIX):
            sh(f"ip netns del {name}", check=False)
    for link in ("rclab_br0", "rclab_v0", "rclab_v1", "rclab_v2", "rclab_v3", "rclab_v4"):
        sh(f"ip link del {link}", check=False)


def setup_base_topology():
    """
    Topology:
      rclab_cli (10.10.1.2/24) <--veth--> rclab_rtr (10.10.1.1/24 | 198.51.100.10/24)
                                                    |
                                            rclab_wan (bridge)
                                             /             \
                         rclab_s1 (198.51.100.101)     rclab_s2 (198.51.100.102)
    """
    cleanup()
    for ns in ("rclab_cli", "rclab_rtr", "rclab_wan", "rclab_s1", "rclab_s2"):
        sh(f"ip netns add {ns}")
        ns_exec(ns, "ip link set lo up")

    # Bridge in rclab_wan
    ns_exec("rclab_wan", "ip link add br0 type bridge")
    ns_exec("rclab_wan", "ip link set br0 up")

    def link(ns_a, if_a, ns_b, if_b, tmp_a, tmp_b):
        sh(f"ip link add {tmp_a} type veth peer name {tmp_b}")
        sh(f"ip link set {tmp_a} netns {ns_a}")
        sh(f"ip link set {tmp_b} netns {ns_b}")
        ns_exec(ns_a, f"ip link set {tmp_a} name {if_a}")
        ns_exec(ns_b, f"ip link set {tmp_b} name {if_b}")
        ns_exec(ns_a, f"ip link set {if_a} up")
        ns_exec(ns_b, f"ip link set {if_b} up")

    link("rclab_cli", "eth0", "rclab_rtr", "lan0", "rclab_v0a", "rclab_v0b")
    link("rclab_rtr", "wan0", "rclab_wan", "p_rtr", "rclab_v1a", "rclab_v1b")
    link("rclab_s1", "eth0", "rclab_wan", "p_s1", "rclab_v2a", "rclab_v2b")
    link("rclab_s2", "eth0", "rclab_wan", "p_s2", "rclab_v3a", "rclab_v3b")

    for p in ("p_rtr", "p_s1", "p_s2"):
        ns_exec("rclab_wan", f"ip link set {p} master br0")

    ns_exec("rclab_cli", "ip addr add 10.10.1.2/24 dev eth0")
    ns_exec("rclab_cli", "ip route add default via 10.10.1.1")

    ns_exec("rclab_rtr", "ip addr add 10.10.1.1/24 dev lan0")
    ns_exec("rclab_rtr", "ip addr add 198.51.100.10/24 dev wan0")
    ns_exec("rclab_rtr", "sysctl -q -w net.ipv4.ip_forward=1")

    ns_exec("rclab_s1", "ip addr add 198.51.100.101/24 dev eth0")
    ns_exec("rclab_s2", "ip addr add 198.51.100.102/24 dev eth0")


def run_in_ns_py(ns, code):
    res = subprocess.run(
        ["ip", "netns", "exec", ns, "python3", "-c", code],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    return res.returncode, res.stdout.strip(), res.stderr.strip()


def spawn_udp_echo_server(ns, ip, port):
    code = f"""
import socket
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(('{ip}', {port}))
while True:
    data, addr = s.recvfrom(4096)
    s.sendto(f'{{addr[0]}}:{{addr[1]}}:{{len(data)}}'.encode(), addr)
"""
    return subprocess.Popen(
        ["ip", "netns", "exec", ns, "python3", "-c", code],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def spawn_relay_http_server(ns, ip, port, allow_ws_upgrade):
    code = f"""
import socket
s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(('{ip}', {port}))
s.listen(16)
while True:
    c, _ = s.accept()
    req = c.recv(4096).decode(errors='ignore')
    first = req.splitlines()[0] if req else ''
    if 'GET /ping' in first:
        c.sendall(b'HTTP/1.1 200 OK\\r\\nContent-Length: 2\\r\\nConnection: close\\r\\n\\r\\nOK')
    elif 'GET /relay' in first:
        if {allow_ws_upgrade!r}:
            c.sendall(b'HTTP/1.1 101 Switching Protocols\\r\\nUpgrade: websocket\\r\\nConnection: Upgrade\\r\\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\\r\\n\\r\\n')
        else:
            c.sendall(b'HTTP/1.1 400 Bad Request\\r\\nContent-Length: 0\\r\\nConnection: close\\r\\n\\r\\n')
    else:
        c.sendall(b'HTTP/1.1 404 Not Found\\r\\nContent-Length: 0\\r\\nConnection: close\\r\\n\\r\\n')
    c.close()
"""
    return subprocess.Popen(
        ["ip", "netns", "exec", ns, "python3", "-c", code],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def probe_nat_mapping():
    code = """
import socket
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.settimeout(1.5)
s.bind(('0.0.0.0', 0))
res = []
for dst in ('198.51.100.101', '198.51.100.102'):
    s.sendto(b'qad', (dst, 7842))
    try:
        data, _ = s.recvfrom(256)
        res.append(data.decode())
    except socket.timeout:
        res.append('TIMEOUT')
print('|'.join(res))
"""
    _, out, _ = run_in_ns_py("rclab_cli", code)
    return out.split("|")


def main():
    results = []
    procs = []
    try:
        setup_base_topology()
        procs.append(spawn_udp_echo_server("rclab_s1", "198.51.100.101", 7842))
        procs.append(spawn_udp_echo_server("rclab_s2", "198.51.100.102", 7842))
        procs.append(spawn_relay_http_server("rclab_s1", "198.51.100.101", 7843, allow_ws_upgrade=False))
        procs.append(spawn_relay_http_server("rclab_s2", "198.51.100.102", 7843, allow_ws_upgrade=True))
        time.sleep(0.4)

        # 1. Cone NAT (preserve source port)
        ns_exec("rclab_rtr", "iptables -t nat -F")
        ns_exec("rclab_rtr", "iptables -F")
        ns_exec("rclab_rtr", "iptables -t nat -A POSTROUTING -o wan0 -j MASQUERADE")
        r1, r2 = probe_nat_mapping()
        p1, p2 = r1.split(":")[1], r2.split(":")[1]
        ok1 = (p1 == p2)
        results.append(("1. Cone NAT (NAT1-3)", ok1, f"s1={r1}, s2={r2} (same port={ok1})"))

        # 2. Symmetric NAT4 (--random-fully)
        ns_exec("rclab_rtr", "iptables -t nat -F")
        ns_exec("rclab_rtr", "iptables -t nat -A POSTROUTING -o wan0 -j MASQUERADE --random-fully")
        # Try up to 3 sockets in case random collides
        sym_detected = False
        sample = ""
        for _ in range(3):
            r1, r2 = probe_nat_mapping()
            sample = f"s1={r1}, s2={r2}"
            if r1 != "TIMEOUT" and r2 != "TIMEOUT" and r1.split(":")[1] != r2.split(":")[1]:
                sym_detected = True
                break
        results.append(("2. Symmetric NAT4 (--random-fully)", sym_detected, f"{sample} (port varies={sym_detected})"))

        # 3. Enterprise Firewall: UDP blocked, TCP 7843 allowed
        ns_exec("rclab_rtr", "iptables -t nat -F")
        ns_exec("rclab_rtr", "iptables -t nat -A POSTROUTING -o wan0 -j MASQUERADE")
        ns_exec("rclab_rtr", "iptables -A FORWARD -p udp -j DROP")
        r1, r2 = probe_nat_mapping()
        _, tcp_out, _ = run_in_ns_py("rclab_cli", """
import socket
s = socket.create_connection(('198.51.100.102', 7843), timeout=1.5)
s.sendall(b'GET /ping HTTP/1.1\\r\\nHost: s2\\r\\n\\r\\n')
print(s.recv(64).decode().splitlines()[0])
""")
        ok3 = (r1 == "TIMEOUT" and r2 == "TIMEOUT" and "200 OK" in tcp_out)
        results.append(("3. Enterprise Firewall (UDP Drop, TCP OK)", ok3, f"UDP={r1}/{r2}, TCP={tcp_out}"))
        ns_exec("rclab_rtr", "iptables -F")

        # 4. Broken Reverse Proxy (/ping 200 OK, /relay 400) vs Healthy Relay (/relay 101)
        _, ws_out, _ = run_in_ns_py("rclab_cli", """
import socket
def check(ip):
    s = socket.create_connection((ip, 7843), timeout=1.5)
    s.sendall(b'GET /ping HTTP/1.1\\r\\nHost: r\\r\\n\\r\\n')
    ping_line = s.recv(128).decode().splitlines()[0]
    s.close()
    s2 = socket.create_connection((ip, 7843), timeout=1.5)
    s2.sendall(b'GET /relay HTTP/1.1\\r\\nHost: r\\r\\nConnection: Upgrade\\r\\nUpgrade: websocket\\r\\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\\r\\nSec-WebSocket-Version: 13\\r\\nSec-WebSocket-Protocol: iroh-relay-v2\\r\\n\\r\\n')
    ws_line = s2.recv(256).decode().splitlines()[0]
    s2.close()
    return f'{ping_line} / {ws_line}'
print(check('198.51.100.101') + ' || ' + check('198.51.100.102'))
""")
        ok4 = ("200 OK" in ws_out and "400 Bad Request" in ws_out and "101 Switching Protocols" in ws_out)
        results.append(("4. Reverse Proxy WS Upgrade Trap", ok4, ws_out))

        # 5. UDP QoS: 80ms +/- 40ms jitter + 30% packet loss via tc netem
        ns_exec("rclab_rtr", "tc qdisc add dev wan0 root netem delay 80ms 40ms loss 30%")
        _, qos_out, _ = run_in_ns_py("rclab_cli", """
import socket, time
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.settimeout(0.4)
sent, recv, rtts = 25, 0, []
for i in range(sent):
    t0 = time.monotonic()
    s.sendto(f'p{i}'.encode(), ('198.51.100.101', 7842))
    try:
        s.recvfrom(256)
        recv += 1
        rtts.append((time.monotonic() - t0) * 1000)
    except socket.timeout:
        pass
loss = round((sent - recv) * 100.0 / sent, 1)
avg = round(sum(rtts) / len(rtts), 1) if rtts else 0.0
print(f'recv={recv}/{sent} loss={loss}% avg_rtt={avg}ms')
""")
        ns_exec("rclab_rtr", "tc qdisc del dev wan0 root")
        ok5 = ("avg_rtt=" in qos_out and "loss=" in qos_out)
        results.append(("5. UDP QoS (80ms jitter + 30% loss)", ok5, qos_out))

        # 6. MTU Blackhole (1280 MTU + ICMP Frag-Needed dropped)
        ns_exec("rclab_rtr", "ip link set wan0 mtu 1280")
        ns_exec("rclab_rtr", "iptables -A OUTPUT -p icmp --icmp-type fragmentation-needed -j DROP")
        _, mtu_out, _ = run_in_ns_py("rclab_cli", """
import socket
IP_MTU_DISCOVER = 10
IP_PMTUDISC_DO = 2
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.IPPROTO_IP, IP_MTU_DISCOVER, IP_PMTUDISC_DO)
s.settimeout(0.6)
def try_sz(sz):
    try:
        s.sendto(b'x' * sz, ('198.51.100.101', 7842))
        data, _ = s.recvfrom(256)
        return 'OK:' + data.decode()
    except Exception as e:
        return 'DROP:' + type(e).__name__
print('small64=' + try_sz(64) + ' | quic1380=' + try_sz(1380))
""")
        ok6 = ("small64=OK:" in mtu_out and "quic1380=DROP:" in mtu_out)
        results.append(("6. MTU 1280 Blackhole (64B OK, 1380B Drop)", ok6, mtu_out))
        ns_exec("rclab_rtr", "ip link set wan0 mtu 1500")
        ns_exec("rclab_rtr", "iptables -F")

        # 7. Double NAT / CGNAT (192.168.31.2 -> home_rtr -> 100.64.0.2 -> isp_cgnat -> 198.51.100.20)
        for ns in ("rclab_cgnat_cli", "rclab_cgnat_home", "rclab_cgnat_isp"):
            sh(f"ip netns add {ns}")
            ns_exec(ns, "ip link set lo up")
        def add_link(ns_a, if_a, ns_b, if_b, tmp_a, tmp_b):
            sh(f"ip link add {tmp_a} type veth peer name {tmp_b}")
            sh(f"ip link set {tmp_a} netns {ns_a}")
            sh(f"ip link set {tmp_b} netns {ns_b}")
            ns_exec(ns_a, f"ip link set {tmp_a} name {if_a}")
            ns_exec(ns_b, f"ip link set {tmp_b} name {if_b}")
            ns_exec(ns_a, f"ip link set {if_a} up")
            ns_exec(ns_b, f"ip link set {if_b} up")
        add_link("rclab_cgnat_cli", "eth0", "rclab_cgnat_home", "lan0", "rclab_v5a", "rclab_v5b")
        add_link("rclab_cgnat_home", "wan0", "rclab_cgnat_isp", "lan0", "rclab_v6a", "rclab_v6b")
        add_link("rclab_cgnat_isp", "wan0", "rclab_wan", "p_cgnat", "rclab_v7a", "rclab_v7b")
        ns_exec("rclab_wan", "ip link set p_cgnat master br0")

        ns_exec("rclab_cgnat_cli", "ip addr add 192.168.31.2/24 dev eth0")
        ns_exec("rclab_cgnat_cli", "ip route add default via 192.168.31.1")
        ns_exec("rclab_cgnat_home", "ip addr add 192.168.31.1/24 dev lan0")
        ns_exec("rclab_cgnat_home", "ip addr add 100.64.0.2/24 dev wan0")
        ns_exec("rclab_cgnat_home", "ip route add default via 100.64.0.1")
        ns_exec("rclab_cgnat_home", "sysctl -q -w net.ipv4.ip_forward=1")
        ns_exec("rclab_cgnat_home", "iptables -t nat -A POSTROUTING -o wan0 -j MASQUERADE")

        ns_exec("rclab_cgnat_isp", "ip addr add 100.64.0.1/24 dev lan0")
        ns_exec("rclab_cgnat_isp", "ip addr add 198.51.100.20/24 dev wan0")
        ns_exec("rclab_cgnat_isp", "sysctl -q -w net.ipv4.ip_forward=1")
        ns_exec("rclab_cgnat_isp", "iptables -t nat -A POSTROUTING -o wan0 -j MASQUERADE --random-fully")

        _, cgnat_out, _ = run_in_ns_py("rclab_cgnat_cli", """
import socket, subprocess
# Hop-2 ping reveals 100.64.0.1 CGNAT gateway; UDP QAD hits outer symmetric NAT
p = subprocess.run(["ping", "-c", "1", "-t", "2", "-W", "1", "198.51.100.101"], capture_output=True, text=True)
hop2 = "100.64.0.1" in (p.stdout + p.stderr)
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.settimeout(1.5)
s.bind(('0.0.0.0', 0))
r = []
for dst in ('198.51.100.101', '198.51.100.102'):
    s.sendto(b'qad', (dst, 7842))
    data, _ = s.recvfrom(256)
    r.append(data.decode())
print(f"hop2_cgnat={hop2} s1={r[0]} s2={r[1]}")
""")
        ok7 = ("hop2_cgnat=True" in cgnat_out and "198.51.100.20:" in cgnat_out)
        results.append(("7. Double NAT + ISP CGNAT (100.64.0.1 + Symmetric)", ok7, cgnat_out))

        # 8. Side-Router IPv4 Split-Exit Transparent Proxy (no TUN, no Fake-IP)
        ns_exec("rclab_rtr", "ip addr add 198.51.100.99/24 dev wan0")
        ns_exec("rclab_rtr", "iptables -t nat -F")
        ns_exec("rclab_rtr", "iptables -t nat -A POSTROUTING -o wan0 -d 198.51.100.101 -j SNAT --to-source 198.51.100.10")
        ns_exec("rclab_rtr", "iptables -t nat -A POSTROUTING -o wan0 -d 198.51.100.102 -j SNAT --to-source 198.51.100.99")
        r1, r2 = probe_nat_mapping()
        ip1, ip2 = r1.split(":")[0], r2.split(":")[0]
        ok8 = (ip1 == "198.51.100.10" and ip2 == "198.51.100.99")
        results.append(("8. Side-Router Split-Exit Proxy (2 Public IPs)", ok8, f"s1={r1}, s2={r2} (split_ip={ip1 != ip2})"))
        ns_exec("rclab_rtr", "iptables -t nat -F")
        ns_exec("rclab_rtr", "ip addr del 198.51.100.99/24 dev wan0")

        # 9. IPv6 Symmetric NAT66 (ip6tables MASQUERADE --random-fully)
        ns_exec("rclab_cli", "ip -6 addr add fd00:10::2/64 dev eth0 nodad")
        ns_exec("rclab_cli", "ip -6 route add default via fd00:10::1")
        ns_exec("rclab_rtr", "ip -6 addr add fd00:10::1/64 dev lan0 nodad")
        ns_exec("rclab_rtr", "ip -6 addr add 2001:db8:100::10/64 dev wan0 nodad")
        ns_exec("rclab_rtr", "sysctl -q -w net.ipv6.conf.all.forwarding=1")
        ns_exec("rclab_s1", "ip -6 addr add 2001:db8:100::101/64 dev eth0 nodad")
        ns_exec("rclab_s2", "ip -6 addr add 2001:db8:100::102/64 dev eth0 nodad")
        ns_exec("rclab_rtr", "ip6tables -t nat -F")
        ns_exec("rclab_rtr", "ip6tables -t nat -A POSTROUTING -o wan0 -j MASQUERADE --random-fully")

        def spawn_udp6_echo(ns, ip, port):
            code = f"""
import socket
s = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(('{ip}', {port}))
while True:
    data, addr = s.recvfrom(4096)
    s.sendto(f'[{{addr[0]}}]:{{addr[1]}}'.encode(), addr)
"""
            return subprocess.Popen(
                ["ip", "netns", "exec", ns, "python3", "-c", code],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
        procs.append(spawn_udp6_echo("rclab_s1", "2001:db8:100::101", 7842))
        procs.append(spawn_udp6_echo("rclab_s2", "2001:db8:100::102", 7842))
        time.sleep(0.3)

        nat66_sym = False
        nat66_sample = ""
        for _ in range(3):
            _, v6_out, _ = run_in_ns_py("rclab_cli", """
import socket
s = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM)
s.settimeout(1.5)
s.bind(('::', 0))
out = []
for dst in ('2001:db8:100::101', '2001:db8:100::102'):
    s.sendto(b'qad6', (dst, 7842))
    data, _ = s.recvfrom(256)
    out.append(data.decode())
print('|'.join(out))
""")
            if "|" in v6_out:
                a6, b6 = v6_out.split("|")
                nat66_sample = f"s1={a6}, s2={b6}"
                if a6.rsplit(":", 1)[1] != b6.rsplit(":", 1)[1]:
                    nat66_sym = True
                    break
        results.append(("9. IPv6 Symmetric NAT66 (--random-fully)", nat66_sym, f"{nat66_sample} (port varies={nat66_sym})"))

        print("\n=== WSL2 REAL KERNEL NETWORK TOPOLOGY LAB RESULTS ===")
        all_ok = True
        for name, passed, detail in results:
            tag = "PASS" if passed else "FAIL"
            if not passed:
                all_ok = False
            print(f"[{tag}] {name}\n       {detail}")
        sys.exit(0 if all_ok else 1)
    finally:
        for p in procs:
            p.terminate()
        cleanup()


if __name__ == "__main__":
    main()
