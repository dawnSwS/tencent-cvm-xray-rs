#!/bin/sh
set -eu
umask 022
export DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a TERM=xterm LC_ALL=C
q() { o=$("$@" 2>&1) || { printf '%s\n' "$o" | tail -n 40 >&2; exit 1; }; }
q apt-get update
q apt-get install -y --no-install-recommends curl ca-certificates unzip openssl
cat <<'EOF' >/etc/sysctl.d/99-xray-tune.conf
net.core.default_qdisc=fq
net.ipv4.tcp_congestion_control=bbr
net.core.rmem_max=16777216
net.core.wmem_max=16777216
net.ipv4.tcp_rmem=4096 87380 16777216
net.ipv4.tcp_wmem=4096 65536 16777216
net.ipv4.tcp_mtu_probing=1
net.ipv4.tcp_slow_start_after_idle=0
net.ipv4.tcp_fastopen=3
net.core.somaxconn=4096
EOF
sysctl --system >/dev/null 2>&1 || sysctl -p /etc/sysctl.d/99-xray-tune.conf >/dev/null 2>&1 || true
sni="" best=999
for d in www.microsoft.com www.apple.com dl.google.com aws.amazon.com addons.mozilla.org www.nvidia.com www.amd.com www.samsung.com www.cisco.com www.sony.com; do
o=$(timeout 3 openssl s_client -connect "$d:443" -servername "$d" -tls1_3 -alpn h2 </dev/null 2>&1 || true)
case "$o" in *TLSv1.3*) ;; *) continue ;; esac
case "$o" in *"ALPN protocol: h2"*) ;; *) continue ;; esac
case "$o" in *X25519*|*x25519*) ;; *) continue ;; esac
case "$o" in *"Verify return code: 0 (ok)"*) ;; *) continue ;; esac
p=$(curl -so /dev/null --max-time 3 --tlsv1.3 --http2 -w '%{http_code} %{time_appconnect}' "https://$d/" 2>/dev/null) || continue
rc=${p%% *}; tm=${p#* }
[ "$rc" != "000" ] || continue
if awk -v t="$tm" -v b="$best" 'BEGIN{exit!((t+0)>0&&(t+0)<(b+0))}'; then best=$tm; sni=$d; fi
done
[ -n "$sni" ] && best="${best}s" || { sni=www.microsoft.com; best=fallback; }
t=$(mktemp)
trap 'rm -f "$t"' EXIT
q curl -fsSL https://raw.githubusercontent.com/XTLS/Xray-install/main/install-release.sh -o "$t"
q bash "$t" install --without-geodata --without-logfiles
x=/usr/local/bin/xray
c=/usr/local/etc/xray/config.json
ip=$(curl -4fsS --max-time 5 https://api.ipify.org 2>/dev/null || curl -4fsS --max-time 5 https://icanhazip.com 2>/dev/null || curl -6fsS --max-time 5 https://api6.ipify.org 2>/dev/null || curl -6fsS --max-time 5 https://icanhazip.com)
ip=$(printf '%s' "$ip" | tr -d '[:space:]')
[ -n "$ip" ] || { echo "ERR: get IP failed" >&2; exit 1; }
case "$ip" in *:*) lip="[$ip]"; pv6=true ;; *) lip=$ip; pv6=false ;; esac
uuid=$($x uuid)
keys=$($x x25519)
pk=$(printf '%s\n' "$keys" | awk '/PrivateKey|Private key/{print $NF}')
pbk=$(printf '%s\n' "$keys" | awk '/Password|Public key/{print $NF}')
[ -n "$pk" ] && [ -n "$pbk" ] || { echo "ERR: key parse failed" >&2; exit 1; }
sid=$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')
u=$(systemctl show -p User --value xray 2>/dev/null || true)
[ -n "$u" ] || u=root
install -m 600 -o "$u" /dev/stdin "$c" <<EOF
{"log":{"loglevel":"none"},"inbounds":[{"listen":"::","port":443,"protocol":"vless","settings":{"clients":[{"id":"$uuid","flow":"xtls-rprx-vision"}],"decryption":"none"},"sniffing":{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true},"streamSettings":{"network":"tcp","security":"reality","realitySettings":{"target":"$sni:443","serverNames":["$sni"],"privateKey":"$pk","shortIds":["$sid"]},"sockopt":{"tcpFastOpen":true,"tcpKeepAliveIdle":120,"tcpKeepAliveInterval":30,"tcpUserTimeout":20000}}}],"outbounds":[{"tag":"direct","protocol":"freedom","streamSettings":{"sockopt":{"domainStrategy":"UseIP","happyEyeballs":{"tryDelayMs":250,"prioritizeIPv6":$pv6,"interleave":1,"maxConcurrentTry":4},"tcpFastOpen":true,"tcpKeepAliveIdle":120,"tcpKeepAliveInterval":30,"tcpUserTimeout":20000}}}]}
EOF
q "$x" run -test -c "$c"
q systemctl enable xray
q systemctl restart xray
umask 077
link="vless://$uuid@$lip:443?encryption=none&security=reality&type=tcp&flow=xtls-rprx-vision&sni=$sni&fp=chrome&pbk=$pbk&sid=$sid&spx=%2F"
printf '%s\n' "$link" >/root/vless.txt
printf 'SNI=%s(%s) CC=%s/%s ST=%s\n%s\n' "$sni" "$best" "$(sysctl -n net.ipv4.tcp_congestion_control 2>/dev/null || echo -)" "$(sysctl -n net.core.default_qdisc 2>/dev/null || echo -)" "$(systemctl is-active xray)" "$link"