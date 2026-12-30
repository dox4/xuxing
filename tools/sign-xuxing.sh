#!/bin/sh
set -eu

: "${CODESIGN_IDENTITY:=xuxing Development}"
: "${CODESIGN_IDENTIFIER:=com.github.dox4.xuxing}"

if [ "$#" -ne 1 ]; then
    echo "Usage: $0 PATH_TO_BINARY" >&2
    exit 64
fi

security find-certificate -c "$CODESIGN_IDENTITY" -p login.keychain-db >/dev/null

exec codesign --force \
    --sign "$CODESIGN_IDENTITY" \
    --identifier "$CODESIGN_IDENTIFIER" \
    --timestamp=none \
    "$1"
