#!/bin/sh
# The job `addon-publish` of a tag addon/<id>/vX.Y.Z: signs what ci/addon-build.sh left in
# dist-addon/ and publishes it in the project's package registry (docs/release.md, An add-on alone).
# The package goes out first and then the list that names it, so no list names a file that is not
# there. Both signatures are checked by the public keys in the tagged source before anything goes
# out, and each file is fetched again after its upload: a registry that still hands out the one of
# before fails the job. Run again, it publishes the same version again only while no list names it.
# CI variables: ADDON_KEY, the daily private key as one line of base64 over its DER (hidden,
# protected, for the environment `addons` alone; scripts/addon-keys.sh makes it); ADDONS_FIRST, set
# once by hand for the first list there ever is: later a missing list is a fault, and a new one would
# forget every other add-on.
# Usage: addon-publish.sh
set -eu
tag="${CI_COMMIT_TAG:?Runs for the tag of an add-on.}"
# The add-on was not packed: another pipeline does it all (ci/release-proof.sh).
[ -d dist-addon ] || exit 76
: "${ADDON_KEY:?Set the masked, protected CI variable ADDON_KEY for the environment addons.}"
id="${tag#addon/}"
id="${id%/v*}"
out=dist-addon
tool="$out/addon-release"
registry="${CI_API_V4_URL:?}/projects/${CI_PROJECT_ID:?}/packages/generic/addons/1"

umask 077
key="$(mktemp)"
trap 'rm -f "$key"' EXIT
printf '%s' "$ADDON_KEY" | base64 -d > "$key"
unset ADDON_KEY
sign() {
    openssl pkeyutl -sign -rawin -keyform DER -inkey "$key" -in "$1" -out "$2"
}

# The job's token goes to GitLab alone: curl keeps a user from the storage GitLab sends it on to.
ask() {
    printf 'user = "gitlab-ci-token:%s"\n' "${CI_JOB_TOKEN:?}" |
        curl --config - --silent --show-error --location --max-time 120 "$@"
}

publish() {
    ask --fail --output /dev/null --upload-file "$1" "$registry/$(basename "$1")"
    ask --fail --output "$out/fetched" "$registry/$(basename "$1")"
    cmp "$1" "$out/fetched" || {
        echo "addon-publish: the registry hands out another $(basename "$1") than the one just sent." >&2
        exit 1
    }
}

code="$(ask --output "$out/before.list" --write-out '%{http_code}' "$registry/addons.list")"
case "$code" in
    200) list="$out/before.list" ;;
    404)
        [ -n "${ADDONS_FIRST:-}" ] || {
            echo "addon-publish: there is no list. Set ADDONS_FIRST when this is the first one ever." >&2
            exit 1
        }
        list=first
        ;;
    *)
        echo "addon-publish: GitLab answered $code for the list that is out." >&2
        exit 1
        ;;
esac

mkdir -p "$out/public"
sign "$out/$id/proof.json" "$out/$id/proof.sig"
"$tool" seal "$out/$id" "$out/release.json" "$list" "$out/public"
sign "$out/public/addons.json" "$out/addons.sig"
"$tool" list "$out/public/addons.json" "$out/addons.sig" "$out/public"
publish "$out/public/$id-${tag##*/v}.bspaddon"
publish "$out/public/addons.list"
echo "addon-publish: $tag is out"
