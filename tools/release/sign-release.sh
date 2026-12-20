#!/usr/bin/env bash
# Sign SHA256SUMS.txt for the in-app updater. Run in the release directory after release-assets.sh:
#   sign-release.sh <tag> <update-signing-keys.txt>
# The minisign secret key (an unencrypted `minisign -G -W` key file) comes from
# MINISIGN_SECRET_KEY. With public keys listed, an unsigned release is refused; with none listed and
# no secret key, nothing is signed, as before signing existed.
set -euo pipefail

tag="${1:?pass the release tag}"
keys_file="${2:?pass the public key list}"
if [[ ! "$tag" =~ ^v[0-9A-Za-z.+-]+$ ]]; then
  echo "Invalid release tag: $tag" >&2
  exit 1
fi
if [[ ! -f SHA256SUMS.txt ]]; then
  echo "SHA256SUMS.txt is missing; run release-assets.sh first" >&2
  exit 1
fi

keys=()
while IFS= read -r line; do
  line="${line%%#*}"
  line="${line//[[:space:]]/}"
  [[ -n "$line" ]] && keys+=("$line")
done < "$keys_file"

if [[ -z "${MINISIGN_SECRET_KEY:-}" ]]; then
  if (( ${#keys[@]} > 0 )); then
    echo "OpenPly checks release signatures against $keys_file, but OPENPLY_MINISIGN_SECRET_KEY is not set. Refusing to publish an unsigned release." >&2
    exit 1
  fi
  echo "No update signing key is configured; SHA256SUMS.txt is not signed."
  exit 0
fi
if (( ${#keys[@]} == 0 )); then
  echo "Warning: no public key is listed in $keys_file, so OpenPly will not check this signature." >&2
fi

comment="openply-release $tag"
secret="$(umask 077 && mktemp "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/minisign.XXXXXX")"
trap 'rm -f -- "$secret"' EXIT
printf '%s\n' "$MINISIGN_SECRET_KEY" > "$secret"
rm -f SHA256SUMS.txt.minisig
minisign -S -s "$secret" -m SHA256SUMS.txt -x SHA256SUMS.txt.minisig -t "$comment" < /dev/null > /dev/null

if (( ${#keys[@]} > 0 )); then
  for key in "${keys[@]}"; do
    if signed="$(minisign -V -Q -P "$key" -m SHA256SUMS.txt -x SHA256SUMS.txt.minisig 2> /dev/null)" &&
       [[ "$signed" == "$comment" ]]; then
      echo "Signed SHA256SUMS.txt for $tag."
      exit 0
    fi
  done
  rm -f SHA256SUMS.txt.minisig
  echo "OPENPLY_MINISIGN_SECRET_KEY does not match any public key in $keys_file." >&2
  exit 1
fi
echo "Signed SHA256SUMS.txt for $tag."
