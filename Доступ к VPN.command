#!/bin/sh
cd "$(dirname "$0")" || exit 1
./vpn access
result=$?
if [ -t 0 ]; then
    printf '\nНажмите Enter, чтобы закрыть окно. '
    IFS= read -r answer
fi
exit "$result"
