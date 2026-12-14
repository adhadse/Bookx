#!/usr/bin/env bash
# The Bookx Windows test VM: a Microsoft evaluation Windows 11 in dockur/windows under rootless podman
# (docs/port-windows-vm.md). Everything lives under $WINVM (default ~/.cache/winvm), nothing needs root.
#
#   build-aux/winvm/vm.sh up        create (first run installs Windows, about 25 minutes) or start the VM
#   build-aux/winvm/vm.sh wait      block until the job watcher in the VM answers
#   build-aux/winvm/vm.sh run F.ps1 [TIMEOUT]   run a PowerShell file inside the VM, print its output, exit with its code
#   build-aux/winvm/vm.sh put SRC DST_REL       copy a file or folder into the shared folder (C:/ is not touched: Z:\DST_REL)
#   build-aux/winvm/vm.sh get SRC_REL DST       copy from the shared folder out
#   build-aux/winvm/vm.sh shot FILE.png         screenshot of the VM screen through the QEMU monitor
#   build-aux/winvm/vm.sh scenarios [runner args]   run the scenarios in the VM (results in $OUT, default $WINVM/out)
#   build-aux/winvm/vm.sh watch [--pause S] [--slow F] [runner args]   a visible run: open http://localhost:8006 and watch
#   build-aux/winvm/vm.sh screens [TAG]         the curated wiki screenshots into ~/.cache/port-screens/windows (TAG 1x, 200 ...)
#   build-aux/winvm/vm.sh dpi 100|125|150|175|200   the display scale of the logged-on user (reboots)
#   build-aux/winvm/vm.sh stop | down | wipe    shut down gracefully | stop the container | delete the VM disk
#   build-aux/winvm/vm.sh status | log
set -euo pipefail
WINVM=${WINVM:-$HOME/.cache/winvm}
NAME=${WINVM_NAME:-bookx-win}
HERE=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$WINVM"/{storage,shared/jobs,shared/results}
export TMPDIR=${TMPDIR:-$WINVM/tmp}
mkdir -p "$TMPDIR"

cmd=${1:-status}
shift || true
case "$cmd" in
up)
    if podman container exists "$NAME"; then
        podman start "$NAME" >/dev/null
    else
        # the OEM folder is copied to C:\OEM and install.bat runs once after the first logon
        podman run -d --name "$NAME" \
            --device /dev/kvm --device /dev/net/tun --cap-add NET_ADMIN \
            -e VERSION="${WINVM_VERSION:-11e}" -e RAM_SIZE=12G -e CPU_CORES=8 -e DISK_SIZE=64G \
            -e LANGUAGE="${WINVM_LANGUAGE:-English}" -e REGION=en-US -e KEYBOARD=en-US \
            -e AUDIO=Y -e USER_PORTS="${WINVM_USER_PORTS:-8080,8081,8082,8083,8084,8085}" \
            -e USERNAME=bookx -e PASSWORD=bookx \
            -p 127.0.0.1:8006:8006 -p 127.0.0.1:18080:8080 -p 127.0.0.1:18081:8081 -p 127.0.0.1:18082:8082 \
            -p 127.0.0.1:18083:8083 -p 127.0.0.1:18084:8084 -p 127.0.0.1:18085:8085 \
            -v "$WINVM/storage:/storage" -v "$WINVM/shared:/shared" -v "$HERE/oem:/oem:ro" \
            --stop-timeout 120 docker.io/dockurr/windows:latest >/dev/null
    fi
    # the job server the Windows watcher polls (jobd.py); needs the container to be up
    sleep 3
    podman cp "$HERE/jobd.py" "$NAME:/tmp/jobd.py" >/dev/null
    podman exec -d "$NAME" python3 /tmp/jobd.py 8099
    rm -f "$WINVM"/shared/jobs/*
    if ! curl -fsS -o /dev/null --max-time 5 http://localhost:8006/ 2>/dev/null; then
        echo "warning: the web viewer does not answer on http://localhost:8006 yet (it starts with the container)" >&2
    fi
    echo "VM started. Watch it in your browser: http://localhost:8006   ('vm.sh wait' blocks until Windows is ready)"
    ;;
wait)
    t=${1:-3600}
    n=0
    until [ -f "$WINVM/shared/results/ping.done" ]; do
        if [ $((n % 10)) -eq 0 ]; then echo 'echo pong' >"$WINVM/shared/jobs/ping.ps1"; fi
        sleep 5
        n=$((n + 1))
        [ $((n * 5)) -gt "$t" ] && {
            echo "timeout waiting for the VM" >&2
            exit 1
        }
    done
    rm -f "$WINVM/shared/results/ping."*
    ;;
run)
    f=$1
    t=${2:-600}
    id=$(basename "$f" .ps1)-$$-$RANDOM
    rm -f "$WINVM/shared/results/$id."*
    # Windows PowerShell 5 reads a script without a byte order mark as ANSI: add one so Unicode in it survives
    { head -c3 "$f" | grep -q $'\xef\xbb\xbf' || printf '\xef\xbb\xbf'; cat "$f"; } >"$WINVM/shared/jobs/$id.ps1.tmp"
    mv "$WINVM/shared/jobs/$id.ps1.tmp" "$WINVM/shared/jobs/$id.ps1"
    n=0
    until [ -f "$WINVM/shared/results/$id.done" ]; do
        sleep 1
        n=$((n + 1))
        [ "$n" -gt "$t" ] && {
            echo "timeout after ${t}s: $f" >&2
            cat "$WINVM/shared/results/$id.out" 2>/dev/null || true
            exit 124
        }
    done
    sleep 0.3
    tr -d '\r' <"$WINVM/shared/results/$id.out" | sed 's/^\xef\xbb\xbf//'
    rc=$(tr -d '\r\n ' <"$WINVM/shared/results/$id.done")
    rm -f "$WINVM/shared/results/$id."*
    exit "${rc:-1}"
    ;;
setup)
    # bundle (BUNDLE_ZIP=path of Bookx-*-windows-x64.zip) and Python into the VM
    mkdir -p "$WINVM/shared/dl"
    [ -z "${BUNDLE_ZIP:-}" ] || cp "$BUNDLE_ZIP" "$WINVM/shared/dl/bookx.zip"
    "$0" run "$HERE/setup.ps1" 900
    ;;
scenarios)
    # vm.sh scenarios [runner args, e.g. --only a,b --no-net --audio]: sends the repo's runner in, runs it, brings results to OUT
    ROOT=$(cd "$HERE/../.." && pwd)
    rm -rf "$WINVM/tmp/repo" "$WINVM/shared/repo.zip" "$WINVM/shared/uploads/out.zip"
    mkdir -p "$WINVM/tmp/repo/build-aux"
    cp -r "$ROOT/build-aux/ports-scenarios" "$ROOT/build-aux/make-pagemarks-epub.py" "$ROOT/build-aux/make-vertical-epubs.py" "$ROOT"/build-aux/fake-webdav.py "$WINVM/tmp/repo/build-aux/"
    mkdir -p "$WINVM/tmp/repo/build-aux/winvm" "$WINVM/tmp/repo/examples/plugins/trim-whitespace"
    cp "$ROOT"/examples/plugins/trim-whitespace/plugin.toml "$ROOT"/examples/plugins/trim-whitespace/plugin.wasm "$WINVM/tmp/repo/examples/plugins/trim-whitespace/"
    cp "$ROOT"/build-aux/winvm/watch.ps1 "$ROOT"/build-aux/winvm/screenshot.ps1 "$WINVM/tmp/repo/build-aux/winvm/"
    (cd "$WINVM/tmp/repo" && python3 -c "import shutil; shutil.make_archive('$WINVM/shared/repo','zip','.')")
    q=""
    for a in "$@"; do q+="'$a',"; done
    # SCEN_ENV='NAME=VALUE NAME2=VALUE2': variables the scenarios run with (e.g. BOOKX_WIN_A11Y=1)
    { echo "\$env:PORTS_TAG = '${PORTS_TAG:-1x}'"; for kv in ${SCEN_ENV:-}; do echo "\$env:${kv%%=*} = '${kv#*=}'"; done; echo "\$RUNNER_ARGS = @(${q%,})"; cat "$HERE/scenarios.ps1"; } >"$WINVM/tmp/scen-job.ps1"
    rc=0
    "$0" run "$WINVM/tmp/scen-job.ps1" "${SCEN_TIMEOUT:-3600}" || rc=$?
    OUT=${OUT:-$WINVM/out}
    rm -rf "$OUT"
    mkdir -p "$OUT"
    [ -f "$WINVM/shared/uploads/out.zip" ] && python3 -c "
import zipfile, pathlib
z = zipfile.ZipFile('$WINVM/shared/uploads/out.zip')
for i in z.infolist():  # Windows PowerShell 5 writes backslashes into the entry names
    p = pathlib.Path('$OUT') / i.filename.replace('\\\\', '/')
    if i.is_dir() or i.filename.endswith(('/', '\\\\')):
        p.mkdir(parents=True, exist_ok=True)
    else:
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(z.read(i))"
    # every screenshot of the run (the app's own and the full-screen ones) for a person to look at
    mkdir -p "$WINVM/shots"
    for f in "$OUT"/shots/*.png "$OUT"/watch/*.png; do [ -f "$f" ] && cp "$f" "$WINVM/shots/"; done
    exit $rc
    ;;
watch)
    # a visible run through every scenario in the priority order: the pause after each GUI step is --pause (default 1.5 s),
    # --slow stretches every wait of a dev script. Open http://localhost:8006 first.
    echo "Open http://localhost:8006 in your browser now: the Bookx windows appear on the Windows desktop there."
    OUT=${OUT:-$WINVM/out-watch} SCEN_TIMEOUT=${SCEN_TIMEOUT:-14400} "$0" scenarios --watch --audio --user "$@"
    ;;
screens)
    # the curated screenshots (library, reader light/dark/sepia, the book's own style, editor, preferences, About, dialogs)
    # of the current display scale, copied under descriptive names to ~/.cache/port-screens/windows/
    tag=${1:-1x}
    dest=${PORT_SCREENS:-$HOME/.cache/port-screens/windows}
    mkdir -p "$dest"
    PORTS_TAG=$tag OUT=$WINVM/out-screens-$tag "$0" scenarios --only screens --audio --user || true
    cp "$WINVM/out-screens-$tag"/shots/*-"$tag".png "$dest"/ 2>/dev/null || true
    ls "$dest"
    ;;
dpi)
    # vm.sh dpi 150: change the display scale of the user and reboot (the scale is read at logon)
    sed "s/__PCT__/$1/" "$HERE/dpi.ps1.in" >"$WINVM/tmp/dpi.ps1"
    "$0" run "$WINVM/tmp/dpi.ps1" 60
    echo 'shutdown /r /t 2 /f' >"$WINVM/tmp/reboot.ps1"
    "$0" run "$WINVM/tmp/reboot.ps1" 5 || true
    sleep 20
    rm -f "$WINVM"/shared/results/ping.* "$WINVM"/shared/jobs/*
    "$0" wait 300
    ;;
user)
    # vm.sh user "Jürgen Ünal": a local administrator with that name (non-ASCII, with a space), logged on automatically
    # from the next reboot, with its own job watcher. `vm.sh user bookx` goes back to the default account.
    cat >"$WINVM/tmp/user.ps1" <<EOS
\$u = '$1'
if (-not (Get-LocalUser -Name \$u -ErrorAction SilentlyContinue)) {
    New-LocalUser -Name \$u -Password (ConvertTo-SecureString 'bookx' -AsPlainText -Force) -PasswordNeverExpires | Out-Null
    Add-LocalGroupMember -Group Administrators -Member \$u
}
\$k = 'HKLM:\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon'
Set-ItemProperty \$k AutoAdminLogon 1
Set-ItemProperty \$k DefaultUserName \$u
Set-ItemProperty \$k DefaultPassword 'bookx'
Remove-ItemProperty \$k AutoLogonCount -ErrorAction SilentlyContinue
schtasks /create /f /tn BookxWatcherUser /sc onlogon /ru \$u /rp bookx /it /rl highest /tr 'powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\\bookx-vm\\watcher.ps1' | Out-String
'account is now ' + \$u
EOS
    "$0" run "$WINVM/tmp/user.ps1" 60
    echo 'shutdown /r /t 2 /f' >"$WINVM/tmp/reboot.ps1"
    "$0" run "$WINVM/tmp/reboot.ps1" 5 || true
    sleep 30
    rm -f "$WINVM"/shared/results/ping.* "$WINVM"/shared/jobs/*
    "$0" wait 600
    ;;
prep)
    # quiet the desktop (OneDrive and notification pop-ups, sleep) before a visible run or screenshots
    "$0" run "$HERE/prep.ps1" 60
    ;;
put)
    mkdir -p "$(dirname "$WINVM/shared/$2")"
    cp -r "$1" "$WINVM/shared/$2"
    ;;
get)
    mkdir -p "$(dirname "$2")"
    cp -r "$WINVM/shared/$1" "$2"
    ;;
shot)
    # the QEMU monitor of dockur listens on a telnet port inside the container
    # the QEMU monitor of dockur is a unix socket inside the container
    podman exec "$NAME" bash -c 'rm -f /tmp/s.ppm; echo "screendump /tmp/s.ppm" | nc -U -q2 /run/shm/monitor.sock >/dev/null; sleep 1; cat /tmp/s.ppm' >"${1%.png}.ppm"
    python3 -c "
import sys
try:
    from PIL import Image
    Image.open(sys.argv[1]).save(sys.argv[2])
except ImportError:
    sys.exit(1)" "${1%.png}.ppm" "$1" && rm "${1%.png}.ppm" || echo "kept ${1%.png}.ppm (no Pillow to convert it)"
    ;;
stop)
    podman stop "$NAME" >/dev/null
    ;;
down)
    podman rm -f "$NAME" >/dev/null
    ;;
wipe)
    podman rm -f "$NAME" >/dev/null 2>&1 || true
    rm -rf "$WINVM/storage" "$WINVM/shared"
    ;;
log)
    podman logs --tail 40 "$NAME"
    ;;
status)
    podman ps -a --filter "name=$NAME" --format '{{.Names}} {{.Status}}'
    du -sh "$WINVM/storage" 2>/dev/null || true
    ;;
*)
    sed -n '2,16p' "$0"
    exit 2
    ;;
esac
