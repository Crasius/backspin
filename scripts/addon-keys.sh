#!/bin/sh
# Makes the two key pairs our add-ons are signed with (docs/release.md, The keys). Only the
# maintainer runs it, once, in a terminal of their own: nobody else ever holds a private half.
#
# - The daily one goes into the CI variable ADDON_KEY, where GitLab shows it to nobody any more.
# - The reserve one goes over the clipboard into the maintainer's key vault and comes back from there
#   once, so it is known to lie there whole. Windows is told to keep it out of the clipboard's history
#   and off other devices.
# - No private half is shown, stands in a command line or lies in a file: both are in this shell's
#   memory and in pipes, and are gone with it.
# - The public halves go into crates/bsp-signed/keys, as the last step. While these files are empty no
#   signature counts, so whatever goes wrong before that is mended by running it again.
#
# Usage: sh scripts/addon-keys.sh
set -eu
set +x
cd "$(dirname "$0")/.."
keys=crates/bsp-signed/keys

stop() {
    printf '\nSTOPPED: %s\n' "$1" >&2
    exit 1
}

# Asks for $1 and waits for Enter.
next() {
    printf '%s, then press Enter. ' "$1"
    read -r _ || stop "nobody answered. Run it again."
}

[ -t 0 ] || stop "it needs a terminal with somebody at it."
for tool in openssl glab powershell.exe; do
    command -v "$tool" > /dev/null || stop "$tool is missing."
done
for name in daily reserve; do
    length="$(git cat-file -s "HEAD:$keys/$name.der")" || stop "this checkout has no $keys/$name.der."
    [ "$length" = 0 ] || stop "$keys/$name.der holds a key already (docs/release.md, The keys)."
done
origin="$(git remote get-url origin)"
address="${origin#*://}"
host="${address%%/*}"
project="projects/$(printf %s "${address#*/}" | sed 's/\.git$//; s|/|%2F|g')"
glab api --hostname "$host" --silent "$project" ||
    stop "GitLab does not answer you. Sign in with: glab auth login --hostname $host"

# A new private key as one line: base64 over its DER, as ADDON_KEY holds it.
private() {
    openssl genpkey -algorithm ed25519 -outform DER | openssl base64 -A
}

# The public half of the private key $1, as one line of the same kind.
public() {
    half="$(printf %s "$1" | openssl base64 -d -A |
        openssl pkey -inform DER -pubout -outform DER | openssl base64 -A)"
    # What stands before every Ed25519 key in this format, and 44 bytes in all.
    case "$half" in
        MCowBQYDK2VwAyEA*) [ "${#half}" = 60 ] && printf %s "$half" ;;
        *) return 1 ;;
    esac
}

# The last three formats are Windows' own way to say that nothing of it is kept or sent on.
copies="$(
    cat << 'EOF'
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
$data = New-Object System.Windows.Forms.DataObject
$data.SetText([Console]::In.ReadToEnd())
foreach ($name in 'ExcludeClipboardContentFromMonitorProcessing', 'CanIncludeInClipboardHistory', 'CanUploadToCloudClipboard') {
    $data.SetData($name, (New-Object System.IO.MemoryStream (, [byte[]](0, 0, 0, 0))))
}
[System.Windows.Forms.Clipboard]::SetDataObject($data, $true)
EOF
)"
to_clipboard() {
    powershell.exe -NoProfile -Sta -Command "$copies"
}
clear_clipboard() {
    powershell.exe -NoProfile -Sta -Command \
        'Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.Clipboard]::Clear()'
}
from_clipboard() {
    powershell.exe -NoProfile -Sta -Command 'Get-Clipboard -Raw' | tr -d '\r\n\t '
}

daily="$(private)"
reserve="$(private)"
daily_public="$(public "$daily")" || stop "openssl made no Ed25519 key. Nothing was changed."
reserve_public="$(public "$reserve")" || stop "openssl made no Ed25519 key. Nothing was changed."

echo "Two key pairs are made. First the reserve key, for your key vault."
echo
trap clear_clipboard EXIT
next "1 of 3: make a new entry in your vault, named Backspin add-ons reserve key"
while :; do
    printf %s "$reserve" | to_clipboard || stop "the clipboard did not take it. Nothing was changed."
    next "2 of 3: it is in the clipboard. Paste it into the entry as the password and save"
    clear_clipboard
    next "3 of 3: copy it from the saved entry"
    [ "$(from_clipboard)" != "$reserve" ] || break
    echo
    echo "That was not the key. It goes into the clipboard once more: replace it in the entry."
done
clear_clipboard
echo "It lies in your vault whole."
echo

# A hidden variable cannot be changed into another one, only made: one of an earlier run goes first.
glab variable delete ADDON_KEY --scope addons -R "$origin" > /dev/null 2>&1 || :
printf %s "$daily" | glab variable set ADDON_KEY --hidden --masked --protected --raw \
    --scope addons --description "Signs our add-ons (docs/release.md, The keys)" -R "$origin" ||
    stop "GitLab did not take the daily key. Run it again; the vault's entry is replaced then."
kept="$(glab api --hostname "$host" \
    "$project/variables/ADDON_KEY?filter%5Benvironment_scope%5D=addons" | tr -d ' ')"
for sign in '"hidden":true' '"masked":true' '"protected":true' '"environment_scope":"addons"'; do
    case "$kept" in
        *"$sign"*) ;;
        *) stop "GitLab keeps ADDON_KEY without $sign. Delete it there and run this again." ;;
    esac
done
unset daily reserve kept
echo "The daily key lies in GitLab, protected and hidden."

printf %s "$daily_public" | openssl base64 -d -A > "$keys/daily.der"
printf %s "$reserve_public" | openssl base64 -d -A > "$keys/reserve.der"
echo "The public halves lie in $(pwd -W 2> /dev/null || pwd)/$keys."
echo
echo "DONE. Tell the agent: the add-on keys are made."
