#!/bin/sh
cd "$(dirname "$0")" || exit 1
./vpn access
result=$?
if [ "$result" -ne 0 ] && [ -t 0 ]; then
    printf '\nPress Enter to close this window. '
    IFS= read -r answer
fi
exit "$result"
