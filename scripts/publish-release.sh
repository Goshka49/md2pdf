#!/usr/bin/env bash
# Creates the release of a tag, if needed, and uploads files to it.
#
#   scripts/publish-release.sh <tag> <file> [...]
#
# Environment: GITHUB_SERVER_URL (https://git.example.com), GITHUB_REPOSITORY
# (owner/name) and GITHUB_TOKEN. Can be run again: an existing release is kept,
# and an asset with the same name is replaced. Needs curl and jq.
set -euo pipefail

: "${GITHUB_SERVER_URL:?}" "${GITHUB_REPOSITORY:?}" "${GITHUB_TOKEN:?}"
[ $# -ge 2 ] || { echo "usage: $0 <tag> <file> [...]" >&2; exit 2; }
tag=$1
shift
for file in "$@"; do
  [ -f "$file" ] || { echo "error: no file '$file'" >&2; exit 1; }
done

api=${GITHUB_SERVER_URL%/}/api/v1/repos/$GITHUB_REPOSITORY/releases
body=$(mktemp)
trap 'rm -f "$body"' EXIT

# request <accepted status codes> <curl arguments...>: the answer goes to $body
# and its code to $status. The token stays out of the process list.
request() {
  local accepted=" $1 "
  shift
  status=$(curl -sS --connect-timeout 30 -o "$body" -w '%{http_code}' \
    -K <(printf 'header = "Authorization: token %s"\n' "$GITHUB_TOKEN") "$@")
  case "$accepted" in
    *" $status "*) ;;
    *)
      echo "error: the server answered $status to: ${*: -1}" >&2
      head -c 2000 "$body" >&2
      echo >&2
      exit 1
      ;;
  esac
}

encoded_tag=$(jq -rn --arg tag "$tag" '$tag | @uri')
request "200 404" --retry 3 "$api/tags/$encoded_tag"
if [ "$status" = 404 ]; then
  echo "Creating the release $tag"
  # A tag such as v1.0.0-rc.1 gives a pre-release.
  jq -n --arg tag "$tag" \
    '{tag_name: $tag, name: $tag, draft: false, prerelease: ($tag | contains("-"))}' |
    request 201 -X POST -H 'Content-Type: application/json' --data-binary @- "$api"
else
  echo "The release $tag already exists"
fi
id=$(jq -er .id "$body")

request 200 --retry 3 "$api/$id/assets"
existing=$(cat "$body")
for file in "$@"; do
  name=$(basename "$file")
  echo "Uploading $name"
  request 201 -X POST -F "attachment=@$file" \
    "$api/$id/assets?name=$(jq -rn --arg name "$name" '$name | @uri')"
  # The old copies go only now, so that a failed upload loses nothing.
  for old in $(jq -r --arg name "$name" '.[] | select(.name == $name) | .id' <<<"$existing"); do
    request "204 404" -X DELETE "$api/$id/assets/$old"
  done
done
echo "Published: ${GITHUB_SERVER_URL%/}/$GITHUB_REPOSITORY/releases/tag/$tag"
