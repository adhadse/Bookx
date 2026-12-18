#!/usr/bin/env bash
# Updates a Bookx build to the REAL latest release inside a systemd container, the way a user's machine does it
# (docs/update-notes.md, "Real systems"). Needs podman. Network: yes (GitHub). Not part of CI; run by hand or from
# the release checklist.
#
#   build-aux/update-tests/linux-container.sh IMAGE FORMAT BOOKX_BINARY [PRETEND_VERSION]
#
#   IMAGE    fedora:45, fedora:43, debian:testing, ubuntu:26.04 ...
#   FORMAT   rpm | deb | tarball | swap-local   (swap-local: BOOKX_BINARY must be a DEBUG build; it serves itself, from a
#            fake release server inside the container, as version 99.0.0 and checks the real helper swapped the folder)
#   BOOKX_BINARY  the build under test (it must run on IMAGE: same or older glibc than the build machine)
#   PRETEND_VERSION  the version the build claims to be, default 0.0.1 (anything older than the latest release)
#
# For rpm and deb the build is placed at /usr/bin/bookx (so Bookx sees a package install), a real system bus with
# systemd, polkit and PackageKit runs in the container, the app finds the newest release on GitHub, downloads and
# verifies it (Sigstore), asks (the script answers through the dev hooks), hands the file to PackageKit and the
# script then checks that the package manager has the new version and that /usr/bin/bookx changed.
# For tarball the build is unpacked next to a LICENSE file and swapped by the helper.
set -euo pipefail
IMAGE=${1:?image}
FORMAT=${2:?rpm|deb|tarball}
BIN=$(readlink -f "${3:?bookx binary}")
PRETEND=${4:-0.0.1}
NAME=bookx-upd-$(echo "$IMAGE-$FORMAT" | tr -c 'a-zA-Z0-9\n' '-')
TAG=localhost/$NAME-image
OUT=${OUT:-$HOME/.cache/bookx-update-tests/$NAME}
mkdir -p "$OUT"
case "$IMAGE" in fedora:*) REF=registry.fedoraproject.org/$IMAGE ;; */*) REF=docker.io/$IMAGE ;; *) REF=docker.io/library/$IMAGE ;; esac

case "$IMAGE" in
fedora:*)
    INSTALL='dnf install -y --setopt=install_weak_deps=False systemd dbus-daemon polkit PackageKit python3 gtk4 libadwaita gtksourceview5 gtk4-devel-tools which procps-ng util-linux curl rpm'
    BROADWAY=gtk4-broadwayd ;;
*)
    INSTALL='export DEBIAN_FRONTEND=noninteractive; apt-get update -qq && apt-get install -y -qq --no-install-recommends systemd systemd-sysv dbus polkitd packagekit python3 libgtk-4-1 libadwaita-1-0 libgtksourceview-5-0 libgtk-4-bin ca-certificates curl procps libpam-systemd >/dev/null'
    BROADWAY=gtk4-broadwayd ;;
esac

podman rm -f "$NAME" >/dev/null 2>&1 || true
if ! podman image exists "$TAG"; then
    cat >"$OUT/Containerfile" <<EOF
FROM $REF
RUN $INSTALL
EOF
    podman build -q -t "$TAG" -f "$OUT/Containerfile" "$OUT" >/dev/null
fi
podman run -d --name "$NAME" --systemd=always "$TAG" /sbin/init >/dev/null
trap 'podman rm -f "$NAME" >/dev/null 2>&1 || true' EXIT
for _ in $(seq 1 60); do
    s=$(podman exec "$NAME" systemctl is-system-running 2>/dev/null || true)
    [ "$s" = running ] || [ "$s" = degraded ] && break
    sleep 1
done
echo "container: systemd $s"
# a rootless container cannot do the sandboxing the stock polkit unit asks for (it fails at "step USER"); the same
# daemon as a plain D-Bus service works, and root (what the app is here) is authorized without a password prompt
podman exec "$NAME" sh -c '
P=$(ls /usr/lib/polkit-1/polkitd /usr/libexec/polkitd 2>/dev/null | head -1)
printf "[Unit]\nDescription=Authorization Manager (test container)\n[Service]\nType=dbus\nBusName=org.freedesktop.PolicyKit1\nExecStart=$P --no-debug\n" >/etc/systemd/system/polkit.service
systemctl daemon-reload; systemctl start polkit.service; systemctl is-active polkit.service' | sed 's/^/polkit: /'

BIN_SHA_BEFORE=$(sha256sum "$BIN" | cut -d' ' -f1)
case "$FORMAT" in
rpm | deb)
    podman cp "$BIN" "$NAME:/usr/bin/bookx"
    podman exec "$NAME" chmod 755 /usr/bin/bookx
    EXE=/usr/bin/bookx
    ;;
tarball | swap-local)
    podman exec "$NAME" mkdir -p /opt/Bookx/usr/bin
    podman cp "$BIN" "$NAME:/opt/Bookx/usr/bin/bookx"
    podman exec "$NAME" sh -c 'chmod 755 /opt/Bookx/usr/bin/bookx; echo GPL >/opt/Bookx/LICENSE'
    EXE=/opt/Bookx/usr/bin/bookx
    ;;
esac

# the app under a Broadway display and a session bus, as root (what a container has); dev script: check, start (the
# download), answer the question, wait for the install, then the restart where there is one
SCRIPT='wait:2000,update:check,wait:5000,update:state,update:start,wait:100000,update:state,update:answer=go,wait:200000,update:state,update:ui,update:act,wait:15000,quit'
EXTRA_ENV=
if [ "$FORMAT" = swap-local ]; then
    podman cp "$(dirname "$0")/fake-update-server.py" "$NAME:/tmp/fake-update-server.py" 2>/dev/null || podman cp "$(dirname "$0")/../fake-update-server.py" "$NAME:/tmp/fake-update-server.py"
    podman cp "$BIN" "$NAME:/tmp/fakebin"
    podman exec -d "$NAME" env FAKE_BIN=/tmp/fakebin python3 /tmp/fake-update-server.py /tmp/port /tmp/updmock ok 99.0.0
    for _ in $(seq 1 60); do podman exec "$NAME" test -s /tmp/port && break; sleep 1; done
    PORT=$(podman exec "$NAME" cat /tmp/port)
    EXTRA_ENV="BOOKX_UPDATE_FEED=http://127.0.0.1:$PORT/latest BOOKX_UPDATE_NO_SIGNATURE=1 BOOKX_UPDATE_KIND=tarball BOOKX_UPDATE_ROOT=/opt/Bookx"
    SCRIPT='wait:2000,update:check,wait:5000,update:state,update:start,wait:40000,update:state,update:answer=go,wait:30000,quit'
fi
[ "$FORMAT" = tarball ] && SCRIPT='wait:2000,update:check,wait:5000,update:state,update:start,wait:100000,update:state,update:answer=go,wait:30000,quit'
podman exec "$NAME" sh -c "
export XDG_RUNTIME_DIR=/tmp/xdg HOME=/tmp/home GDK_BACKEND=broadway BROADWAY_DISPLAY=:5 BOOKX_UPDATE_AUTO=off BOOKX_UPDATE_CURRENT=$PRETEND BOOKX_SECRETS=memory BOOKX_NO_MPRIS=1 $EXTRA_ENV BOOKX_DEV_SCRIPT='$SCRIPT'
mkdir -p \$XDG_RUNTIME_DIR \$HOME && chmod 700 \$XDG_RUNTIME_DIR
($BROADWAY :5 >/dev/null 2>&1 &)
sleep 2
timeout 500 dbus-run-session -- $EXE 2>&1 | grep -E 'update|panicked|Update|installed|CRITICAL' | sed 's/^/app| /'
" | tee "$OUT/app.log" || true

if [ "$FORMAT" = swap-local ]; then
    # the new program was started by the helper with the same environment and runs the same dev script: give the
    # swap time, then look
    for _ in $(seq 1 90); do podman exec "$NAME" test -f /opt/Bookx/usr/share/MARKER-NEW && break; sleep 2; done
    podman exec "$NAME" sh -c 'echo "marker of the new version: $(cat /opt/Bookx/usr/share/MARKER-NEW 2>&1)"; echo "old folder left behind: $(ls -d /opt/Bookx.bookx-old 2>&1 | head -1)"; echo "apply.log: $(cat /tmp/home/.cache/bookx/updates/apply.log 2>&1 | tr "\n" " ")"; echo "staging left: $(ls /tmp/home/.cache/bookx/updates 2>&1 | tr "\n" " ")"'
fi
echo "--- after the update"
case "$FORMAT" in
rpm) podman exec "$NAME" rpm -q bookx || echo "bookx is NOT installed as a package" ;;
deb) podman exec "$NAME" dpkg-query -W -f='${Package} ${Version}\n' bookx || echo "bookx is NOT installed as a package" ;;
esac
AFTER=$(podman exec "$NAME" sha256sum "$EXE" | cut -d' ' -f1)
if [ "$AFTER" != "$BIN_SHA_BEFORE" ]; then echo "RESULT: the program at $EXE was replaced"; else echo "RESULT: the program at $EXE is UNCHANGED"; fi
podman exec "$NAME" sh -c "ls /opt/Bookx* 2>/dev/null | head; cat /root/.cache/bookx/updates/apply.log 2>/dev/null; /usr/bin/bookx-cli --version 2>/dev/null" || true
podman exec "$NAME" sh -c "ps aux | grep -c '[b]ookx'" | sed 's/^/bookx processes still running: /' || true
