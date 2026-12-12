#!/usr/bin/env bash
# Tests the macOS bundle in a macOS virtual machine (Tart, Apple's Virtualization.framework) that lives inside one folder
# on a Mac, driven from another computer: keyboard and mouse go in through VNC (docs/port-macos-real.md, "macOS VM (Tart)").
#
#   MAC_SSH_TARGET=user@mac-host MAC_SSH_KEY=~/.ssh/key build-aux/mac-vm-test.sh COMMAND
#
# Environment
#   MAC_SSH_TARGET   user@host of the Mac that runs the VM (required)       MAC_SSH_KEY   private key file for it (optional)
#   MAC_DIR          the one folder everything lives in on the Mac (default: bookx-port-test)
#   VM_IMAGE         OCI image to pull (default ghcr.io/cirruslabs/macos-tahoe-base:latest; login admin/admin, SSH on)
#   VM_CPU, VM_MEM   CPUs and MB of RAM for the guest (default 4 and 8192)    VM_DISPLAY   guest display (default 1728x1080)
#   MIN_FREE_GB      a pull is stopped when the Mac's free space drops below this (default 25 + the safety margin below)
#   WORK             where screenshots and logs go on this computer (default ~/.cache/mac-vm-test)
#   VENV             python venv with vncdotool (created by `tools`)
#
# Commands
#   tools            install the driver venv here and Tart on the Mac (downloads the release into $MAC_DIR/tools, no sudo)
#   pull             pull the image into $MAC_DIR/tart (TART_HOME), refusing when the free space would drop below the limit
#   up BUNDLE.zip    clone a VM, set CPU/RAM/display, start it with VNC, wait for SSH, copy the bundle in, open the SSH tunnel
#   vnc ARGS...      run a driver command (see build-aux/mac_vm/vnc.py): shot FILE, click X Y, key super-q, type TEXT ...
#   guest 'CMD'      run a shell command in the guest (admin)
#   down             stop the VM, close the tunnel
#   clean            down, then delete the VM and the pulled image and the tools ($MAC_DIR is removed by hand)
# Nothing here writes outside $MAC_DIR on the Mac: ssh uses its own known_hosts file there, Tart's home is $MAC_DIR/tart.
set -euo pipefail

: "${MAC_SSH_TARGET:?set MAC_SSH_TARGET=user@host}"
MAC_DIR=${MAC_DIR:-bookx-port-test}
VM_IMAGE=${VM_IMAGE:-ghcr.io/cirruslabs/macos-tahoe-base:latest}
VM_NAME=${VM_NAME:-bookx-vm}
VM_CPU=${VM_CPU:-4}
VM_MEM=${VM_MEM:-8192}
VM_DISPLAY=${VM_DISPLAY:-1728x1080}
MIN_FREE_GB=${MIN_FREE_GB:-30}
WORK=${WORK:-$HOME/.cache/mac-vm-test}
VENV=${VENV:-$WORK/venv}
HERE=$(cd "$(dirname "$0")" && pwd)
TUNNEL_PORT=${TUNNEL_PORT:-5911}
mkdir -p "$WORK"

SSH_OPTS=(-o BatchMode=yes -o IdentitiesOnly=yes -o ConnectTimeout=10)
[ -n "${MAC_SSH_KEY:-}" ] && SSH_OPTS+=(-i "$MAC_SSH_KEY")
mac() { ssh "${SSH_OPTS[@]}" "$MAC_SSH_TARGET" "$@"; }
# environment of every command on the Mac
MAC_ENV='D=$HOME/'"$MAC_DIR"'; export TART_HOME=$D/tart; TART=$D/tools/tart.app/Contents/MacOS/tart'
GUEST_SSH='ssh -i $D/vmkey -o UserKnownHostsFile=$D/known_hosts -o StrictHostKeyChecking=no -o LogLevel=ERROR -o ConnectTimeout=10 -o BatchMode=yes admin@$(cat $D/vm.ip)'

cmd=${1:-}
shift || true
case $cmd in
tools)
    python3 -m venv "$VENV"
    "$VENV/bin/pip" install -q vncdotool
    mac "mkdir -p \$HOME/$MAC_DIR/tools \$HOME/$MAC_DIR/tart && cd \$HOME/$MAC_DIR/tools && [ -x tart.app/Contents/MacOS/tart ] || { curl -sL -o tart.tar.gz https://github.com/cirruslabs/tart/releases/latest/download/tart.tar.gz && tar xzf tart.tar.gz; }; $MAC_ENV; \$TART --version; cat \$D/tools/LICENSE | head -3"
    ;;
pull)
    mac "$MAC_ENV
free() { df -g \$HOME | awk 'NR==2{print \$4}'; }
echo \"free before: \$(free) GB (limit $MIN_FREE_GB)\"
[ \"\$(free)\" -gt $((MIN_FREE_GB + 30)) ] || { echo 'not enough free space for a 30 GB image plus the limit'; exit 1; }
\$TART pull $VM_IMAGE >\$D/pull.log 2>&1 &
P=\$!
while kill -0 \$P 2>/dev/null; do
    [ \"\$(free)\" -lt $MIN_FREE_GB ] && { echo 'free space below the limit: stopping the pull'; kill \$P; sleep 2; kill -9 \$P 2>/dev/null; exit 1; }
    sleep 10
done
wait \$P && echo \"pulled, free after: \$(free) GB\""
    ;;
up)
    BUNDLE=${1:?usage: up BUNDLE.zip}
    scp "${SSH_OPTS[@]}" "$BUNDLE" "$MAC_SSH_TARGET:$MAC_DIR/bundle.zip"
    mac "$MAC_ENV
\$TART delete $VM_NAME 2>/dev/null; \$TART clone $VM_IMAGE $VM_NAME && \$TART set $VM_NAME --cpu $VM_CPU --memory $VM_MEM --display $VM_DISPLAY
[ -f \$D/vmkey ] || ssh-keygen -q -t ed25519 -N '' -f \$D/vmkey
nohup \$TART run $VM_NAME --vnc-experimental --no-clipboard >\$D/vm.log 2>&1 &
echo \$! >\$D/vm.pid
for i in \$(seq 1 90); do grep -q 'vnc://' \$D/vm.log && break; sleep 2; done
grep -o 'vnc://[^ ]*' \$D/vm.log | head -1 >\$D/vnc.url
for i in \$(seq 1 90); do \$TART ip $VM_NAME >\$D/vm.ip 2>/dev/null && [ -s \$D/vm.ip ] && break; sleep 3; done
cat \$D/vnc.url \$D/vm.ip"
    # the guest has no key yet: use the image's login through SSH_ASKPASS, once
    mac "$MAC_ENV
printf '#!/bin/sh\necho admin\n' >\$D/askpass; chmod +x \$D/askpass
for i in \$(seq 1 40); do
  SSH_ASKPASS=\$D/askpass SSH_ASKPASS_REQUIRE=force ssh -o UserKnownHostsFile=\$D/known_hosts -o StrictHostKeyChecking=no -o LogLevel=ERROR -o ConnectTimeout=5 -o PubkeyAuthentication=no admin@\$(cat \$D/vm.ip) \"mkdir -p ~/.ssh && echo \$(cat \$D/vmkey.pub) >>~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys\" && break
  sleep 3
done
$GUEST_SSH 'sw_vers; uname -m; mkdir -p ~/bookx-test'
scp -i \$D/vmkey -o UserKnownHostsFile=\$D/known_hosts -o StrictHostKeyChecking=no -o LogLevel=ERROR \$D/bundle.zip admin@\$(cat \$D/vm.ip):bookx-test/
$GUEST_SSH 'cd ~/bookx-test && ditto -x -k bundle.zip . && ls'"
    URL=$(mac "cat \$HOME/$MAC_DIR/vnc.url" | sed 's/\.*$//')
    PORT=$(sed -E 's#.*:([0-9]+)$#\1#' <<<"$URL")
    PASS=$(sed -E 's#vnc://:([^@]*)@.*#\1#' <<<"$URL")
    echo "$PASS" >"$WORK/vnc.pass"
    chmod 600 "$WORK/vnc.pass"
    ssh "${SSH_OPTS[@]}" -N -L "$TUNNEL_PORT:127.0.0.1:$PORT" "$MAC_SSH_TARGET" &
    echo $! >"$WORK/tunnel.pid"
    sleep 2
    echo "VNC endpoint tunnelled to 127.0.0.1:$TUNNEL_PORT"
    ;;
vnc)
    "$VENV/bin/python" "$HERE/mac_vm/vnc.py" --port "$TUNNEL_PORT" --password "$(cat "$WORK/vnc.pass")" "$@"
    ;;
guest)
    mac "$MAC_ENV; $GUEST_SSH $(printf '%q' "$1")"
    ;;
down)
    mac "$MAC_ENV; \$TART stop $VM_NAME 2>&1 | tail -1; sleep 2; kill \$(cat \$D/vm.pid) 2>/dev/null; true"
    [ -f "$WORK/tunnel.pid" ] && kill "$(cat "$WORK/tunnel.pid")" 2>/dev/null || true
    rm -f "$WORK/tunnel.pid"
    ;;
clean)
    "$0" down || true
    mac "$MAC_ENV; \$TART delete $VM_NAME 2>/dev/null; \$TART prune --older-than 0 2>/dev/null; \$TART delete $VM_IMAGE 2>/dev/null; rm -rf \$D/tart \$D/tools \$D/vmkey \$D/vmkey.pub \$D/known_hosts \$D/askpass \$D/vm.* \$D/vnc.url \$D/bundle.zip; df -g \$HOME | awk 'NR==2{print \"free after: \"\$4\" GB\"}'"
    ;;
*)
    sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'
    exit 2
    ;;
esac
