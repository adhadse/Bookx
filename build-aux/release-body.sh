#!/usr/bin/env bash
# The start of the release page: what the Windows and macOS downloads are and what an unsigned one asks of the user.
# GitHub's generated notes are appended after it by the release job, and the owner replaces the generated part with the plain-words
# notes (docs/releasing.md, procedure step 10) but keeps this section.
#
#   WINDOWS_SIGNED=false MACOS_NOTARIZED=false LINUX_ONLY=false build-aux/release-body.sh
#
# The text depends on what really happened in the build (the outputs of package-desktop.yml), so it never claims a signature that
# is not there. Tested in build-aux/tests/test_release_body.py.
set -euo pipefail

win="${WINDOWS_SIGNED:-false}"
mac="${MACOS_NOTARIZED:-false}"
linux_only="${LINUX_ONLY:-false}"

echo "## Downloads"
echo
echo "Every file has a checksum in \`SHA256SUMS\`, a Sigstore signature (\`.sigstore.json\`) and a build attestation; \"Verify your download\" in the install guide shows how to check them."
echo

if [ "$linux_only" = true ]; then
    echo "**This release has no Windows and no macOS download.** Their builds were left out on purpose; the next release brings them back."
    exit 0
fi

echo "### Windows (\`bookx-<version>-windows-x64.zip\`)"
echo
echo "Unzip it anywhere you can write (your Documents or a folder on another drive) and run \`bin\\bookx.exe\`. Nothing is installed and nothing needs administrator rights."
if [ "$win" = true ]; then
    echo "The program files are signed, so Windows shows the publisher's name."
else
    echo
    echo "**This build is not signed with a Windows code-signing certificate.** The first time you start it, Windows SmartScreen may say \"Windows protected your PC\". Choose **More info**, then **Run anyway**. If you downloaded the zip in a browser, you can also right-click the zip, open Properties and tick **Unblock** before you unzip it."
fi
echo
echo "### macOS, Apple silicon (\`bookx-<version>-macos-arm64.dmg\` and \`.zip\`)"
echo
echo "Open the disk image and drag Bookx to Applications (or unzip the zip and move Bookx.app yourself). Needs an Apple silicon Mac with macOS 14 or newer (tested on macOS 26). There is no Intel Mac build yet."
if [ "$mac" = true ]; then
    echo "The app is signed by the developer and checked by Apple, so it opens like any other app."
else
    echo
    echo "**This build is not notarized by Apple.** macOS will say that Bookx \"Not Opened\" because Apple could not check it. To open it anyway: open **System Settings, Privacy & Security**, scroll down to **Security**, choose **Open Anyway** next to Bookx, and confirm with your password. Or run \`xattr -dr com.apple.quarantine /Applications/Bookx.app\` in Terminal once. You only have to do this the first time."
fi
echo
echo "The Windows and macOS versions are newer than the Linux one and have had less testing on real computers. Please report what does not work with Report a Problem or on GitHub."
