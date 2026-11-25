#!/bin/sh
cd "$(dirname "$0")" || exit 1
if python3 -c 'import sys; sys.exit(sys.version_info < (3, 9))' 2>/dev/null; then
    python3 vpn access
    result=$?
else
    printf '%s\n' 'Install Python 3.9 or newer from https://www.python.org/downloads/macos/ and reopen VPN Access.'
    result=1
fi
if [ "$result" -ne 0 ] && [ -t 0 ]; then
    printf '\nPress Enter to close this window. '
    IFS= read -r answer
fi
exit "$result"
