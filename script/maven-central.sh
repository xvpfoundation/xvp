#!/usr/bin/env bash
# Give the signed artifacts in XVP-Android.zip to Maven Central.
#   script/maven-central.sh check XVP-Android.zip    lets it check them, and takes them back
#   script/maven-central.sh publish XVP-Android.zip  publishes them, which nobody can undo
# CENTRAL_USERNAME and CENTRAL_PASSWORD are the two halves of a user token of central.sonatype.com.
set -euo pipefail

mode=$1
archive=$(realpath "$2")
case $mode in
  check) type=USER_MANAGED wanted=VALIDATED ;;
  publish) type=AUTOMATIC wanted='PUBLISHING|PUBLISHED' ;;
  *) echo "Unknown mode $mode. Choose check or publish." >&2 && exit 1 ;;
esac

api=https://central.sonatype.com/api/v1/publisher
work=$(mktemp -d)
id=
finish() {
  # What was only checked must not wait there for somebody to publish it.
  if [ "$mode" = check ] && [ -n "$id" ]; then
    call --request DELETE "$api/deployment/$id" || echo "Drop the deployment $id by hand." >&2
  fi
  rm -rf "$work"
}
trap finish EXIT

# In a file, because other processes can read the arguments of a command.
(umask 077 && printf 'Authorization: Bearer %s' \
  "$(printf %s "$CENTRAL_USERNAME:$CENTRAL_PASSWORD" | base64 | tr -d '\n')" > "$work/token")
call() { curl --silent --show-error --fail-with-body --header "@$work/token" "$@"; }

# Maven Central makes the lists of versions itself, and needs no more than MD5 and SHA-1.
unzip -q "$archive" 'XVP-Android/repo/*' -d "$work"
(cd "$work/XVP-Android/repo" \
  && zip -qrX "$work/bundle.zip" . -x '*/maven-metadata*' '*.sha256' '*.sha512')

answer=$(call --form "bundle=@$work/bundle.zip" "$api/upload?name=XVP-Android&publishingType=$type") \
  || { echo "$answer" >&2 && exit 1; }
id=$answer
echo "Deployment $id"
for _ in $(seq 90); do
  # One failed question is no reason to give up on the upload.
  status=$(call --request POST "$api/status?id=$id") || status='{}'
  state=$(jq -r '.deploymentState // "no answer"' <<< "$status")
  echo "$state"
  if [[ $state =~ ^($wanted)$ ]]; then exit 0; fi
  if [ "$state" = FAILED ]; then
    jq .errors <<< "$status" >&2
    exit 1
  fi
  sleep 10
done
echo "Maven Central has not finished after 15 minutes. See https://central.sonatype.com/publishing/deployments" >&2
exit 1
