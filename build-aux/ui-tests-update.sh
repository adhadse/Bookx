# Scenarios of the update notice: the daily check, the banner, the download as a Background Job, the
# questions before anything is closed or installed, and the ways it must NOT act. They run against a
# fake release server (build-aux/fake-update-server.py, started by the `update_*)` arm of ui-tests.sh).
# The app is a debug build told to skip the signature check (BOOKX_UPDATE_NO_SIGNATURE=1): the signature
# itself is tested against a real release in crates/bookx-update. Every other scenario runs with
# BOOKX_UPDATE_AUTO=off, so none asks GitHub by itself.
#
# Lines the app prints for these tests:
#   update: state=<idle|available|downloading|ready|closing|installing|installed|failed> version=… action=<swap|packagekit|bundle|manual|->
#   update_ui: banner=<shown|hidden> title="…" button="…" close=<true|false> overlap=<true|false> dialog=<None|Some("heading")>
#   update_prefs: switch=<on|off|missing> status="…"

scenario update_banner_flow 'wait:1500,update:state,update:check,wait:2000,update:state,update:ui,update:start,wait:3500,update:state,update:ui,jobs:dump,update:answer=later,wait:400,update:ui,quit' '
    S=$(grep "^update: " <<<"$OUT")
    U=$(grep "^update_ui: " <<<"$OUT")
    sed -n 1p <<<"$S" | grep -q "state=idle version=- action=-"; check "nothing is offered before a check" $?
    sed -n 2p <<<"$S" | grep -q "state=available version=99.0.0 action=swap"; check "a newer release is offered, and a folder install is swapped (not handed to a package service)" $?
    sed -n 1p <<<"$U" | grep -q "banner=shown title=\"Bookx 99.0.0 is available\" button=\"Update\" close=true overlap=false dialog=None"; check "the banner above the library names the version and offers Update and a way to dismiss it" $?
    sed -n 3p <<<"$S" | grep -q "state=ready version=99.0.0 action=swap file=.*bookx-99.0.0-linux-x86_64.tar.gz"; check "Update downloads in the background and ends ready, with the verified file kept" $?
    sed -n 2p <<<"$U" | grep -q "banner=shown title=\"Bookx 99.0.0 is ready\" button=\"Restart and Update\" close=false overlap=false dialog=Some(\"Update Bookx to 99.0.0?\")"; check "then it asks: the question names the version, and the banner now offers Restart and Update" $?
    grep "^jobs: " <<<"$OUT" | grep -q "|Update|Done|1.00|Update to Bookx 99.0.0|cancellable=true"; check "the download is a job in the Jobs panel (cancellable, done when the file is ready)" $?
    sed -n 3p <<<"$U" | grep -q "banner=shown title=\"Bookx 99.0.0 is ready\" button=\"Restart and Update\" close=false overlap=false dialog=None"; check "Not Now closes the question and changes nothing: Bookx stays open, the update stays ready" $?
    [ -f "$d/cache/bookx/updates/99.0.0/stage/bookx-99.0.0-linux-x86_64/usr/bin/bookx" ]; check "the new version was unpacked next to the download, not over the running one" $?
    grep -q "old" "$d/install/usr/bin/bookx"; check "the installed program is untouched until the user agrees" $?
    [ "$(grep -c "tar.gz" "$d/updmock/requests.log")" = 1 ]; check "the big file was downloaded once" $?
    grep -q "SHA256SUMS.sigstore.json" "$d/updmock/requests.log"; check "the signature file is fetched before the big file" $?
    ! grep -q "panicked" <<<"$OUT"; check "no crash" $?'

scenario update_apply_starts_the_helper 'wait:1500,update:check,wait:2000,update:start,wait:3500,update:answer=go,wait:5000,quit' '
    R=$d/cache/bookx/updates/99.0.0/stage/bookx-99.0.0-linux-x86_64/ran.log
    [ -f "$R" ]; check "agreeing closes Bookx and starts the new program as the helper" $?
    grep -q -- "--apply-update --pid [0-9]* --root $d/install --staged .*/stage/bookx-99.0.0-linux-x86_64 --exe usr/bin/bookx --log .*/updates/apply.log" "$R"; check "the helper is told which process to wait for, what to replace, what to put in and what to start" $?
    ! grep -q "panicked" <<<"$OUT"; check "no crash" $?'

scenario update_tampered 'wait:1500,update:check,wait:2000,update:start,wait:3500,update:state,update:ui,jobs:dump,quit' '
    grep "^update: " <<<"$OUT" | tail -1 | grep -q "state=failed .*does not match the signed checksum"; check "a download that does not match the signed checksum is refused" $?
    grep "^update_ui: " <<<"$OUT" | grep -q "banner=shown title=\"The update failed: the downloaded file does not match the signed checksum\" button=\"Download Page\""; check "the banner says so and offers the release page instead" $?
    ! ls "$d"/cache/bookx/updates/99.0.0/*.tar.gz >/dev/null 2>&1; check "the bad file is deleted, not kept" $?
    [ ! -d "$d/cache/bookx/updates/99.0.0/stage" ]; check "and nothing was unpacked" $?
    grep "^jobs: " <<<"$OUT" | grep -q "|Update|Failed: the downloaded file does not match.*|Update to Bookx 99.0.0|"; check "the job shows as failed, with the reason" $?'

scenario update_slow_cancel 'wait:1500,update:check,wait:2000,update:start,wait:900,jobs:dump,jobs:cancel=2,wait:1500,update:state,update:ui,jobs:dump,quit' '
    grep "^jobs: " <<<"$OUT" | head -1 | grep -q "|Update|Running|0\.[0-9]*|Update to Bookx 99.0.0|"; check "while it downloads the job shows its progress" $?
    grep "^update: " <<<"$OUT" | tail -1 | grep -q "state=available version=99.0.0"; check "Cancel in the Jobs panel stops it and the offer is back" $?
    ! ls "$d"/cache/bookx/updates/99.0.0/ 2>/dev/null | grep -q "part\|tar.gz"; check "no partial or finished file is left" $?'

scenario update_none 'wait:1500,update:check,wait:2000,update:state,update:ui,quit' '
    grep "^update: " <<<"$OUT" | grep -q "state=idle"; check "no newer release: nothing is offered" $?
    grep "^update_ui: " <<<"$OUT" | grep -q "banner=hidden"; check "and no banner" $?
    [ "$(wc -l <"$d/updmock/requests.log")" = 1 ]; check "one request was enough" $?'

scenario update_skip 'wait:1500,update:check,wait:2000,update:skip,wait:300,update:ui,update:check-auto,wait:2000,update:state,quit' '
    grep "^update_ui: " <<<"$OUT" | grep -q "banner=hidden"; check "the close button hides the notice" $?
    grep -q "\"skipped\": *\"v99.0.0\"" "$d/cfg/bookx/config.json"; check "and the skipped version is remembered" $?
    grep "^update: " <<<"$OUT" | tail -1 | grep -q "state=idle"; check "the next automatic check does not bring it back" $?'

scenario update_source 'wait:1500,update:check,wait:2000,update:state,update:ui,quit' '
    grep "^update: " <<<"$OUT" | grep -q "state=available version=99.0.0 action=manual"; check "a copy that was not installed from a release is shown the page, not updated" $?
    grep "^update_ui: " <<<"$OUT" | grep -q "title=\"Bookx 99.0.0 is available\" button=\"Download Page\""; check "with a Download Page button" $?'

scenario update_flatpak 'wait:1500,update:check,wait:2000,update:state,update:start,wait:3500,update:ui,update:answer=later,quit' '
    grep "^update: " <<<"$OUT" | head -1 | grep -q "state=available version=99.0.0 action=bundle"; check "a Flatpak bundle is opened in the system installer, not replaced by Bookx itself" $?
    grep "^update_ui: " <<<"$OUT" | head -1 | grep -q "button=\"Open Installer\" close=false overlap=false dialog=Some(\"Open the Bookx 99.0.0 installer?\")"; check "it asks before opening it" $?
    [ -f "$d/cache/bookx/updates/99.0.0/bookx-99.0.0-x86_64.flatpak" ]; check "the bundle was downloaded" $?
    [ ! -d "$d/cache/bookx/updates/99.0.0/stage" ]; check "and not unpacked" $?'

scenario update_deb 'wait:1500,update:check,wait:2000,update:state,update:start,wait:3500,update:ui,update:answer=later,quit' '
    grep "^update: " <<<"$OUT" | head -1 | grep -q "state=available version=99.0.0 action=packagekit"; check "a .deb is handed to the package service" $?
    grep "^update_ui: " <<<"$OUT" | head -1 | grep -q "button=\"Install\" close=false overlap=false dialog=Some(\"Install Bookx 99.0.0?\")"; check "it asks before installing, and says the system will ask for the password" $?
    [ -f "$d/cache/bookx/updates/99.0.0/bookx_99.0.0_amd64.deb" ]; check "the package was downloaded" $?'

scenario update_auto_default_on 'wait:4000,update:state,update:ui,quit' '
    grep "^update: " <<<"$OUT" | grep -q "state=available version=99.0.0"; check "with no setting at all the start-up check runs by itself" $?
    grep -q "\"last_check\": *[1-9]" "$d/cfg/bookx/config.json"; check "and remembers when it asked" $?'

scenario update_auto_off_setting 'wait:4000,update:state,update:check,wait:2000,update:state,quit' '
    [ "$(grep -c . "$d/updmock/requests.log")" -le 1 ]; check "with the switch off the start-up check sends nothing" $?
    grep "^update: " <<<"$OUT" | head -1 | grep -q "state=idle"; check "and shows nothing" $?
    grep "^update: " <<<"$OUT" | tail -1 | grep -q "state=available"; check "Check for Updates still works when the user asks" $?'

scenario update_offline 'wait:4000,update:check,wait:1500,update:state,update:ui,quit' '
    [ ! -s "$d/updmock/requests.log" ]; check "offline mode: no request leaves, not even a manual check" $?
    grep "^update: " <<<"$OUT" | tail -1 | grep -q "state=idle"; check "and nothing is offered" $?'

scenario update_prefs 'prefs:,wait:1200,update:prefs,update:prefs-switch=off,wait:300,update:prefs,quit' '
    P=$(grep "^update_prefs: " <<<"$OUT")
    sed -n 1p <<<"$P" | grep -q "switch=on status=\"You have Bookx 0.1.0\""; check "Preferences → General → Updates: the switch is on by default and the row says which version you have" $?
    sed -n 2p <<<"$P" | grep -q "switch=off"; check "the switch turns off" $?
    grep -q "\"update_check\": *false" "$d/cfg/bookx/config.json"; check "and the choice is saved" $?'

# the close button sat over the Update button in a narrow window (a screenshot of the owner): the two are side by side
scenario update_banner_narrow "app:win-size=640x640,wait:1200,update:check,wait:2000,update:ui,shot:${BOOKX_SHOT:-/dev/null},quit" '
    grep "^update_ui: " <<<"$OUT" | grep -q "banner=shown title=\"Bookx 99.0.0 is available\" button=\"Update\" close=true overlap=false"; check "in a narrow window the close button and the Update button do not cover each other" $?'
