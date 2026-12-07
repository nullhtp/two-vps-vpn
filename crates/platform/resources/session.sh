# An authenticated SSH session is the only management transport.
# The input stream carries a fixed operation, a byte count, and its exact payload.
set -eu
umask 077
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
stack=/opt/vpn-access-containers
project=vpn-access-v2
image='@NODE_IMAGE@'
compose() { docker compose --project-name "$project" -f "$stack/compose.json" "$@"; }
owned() { test -f "$stack/.vpn-access-v2" && test "$(cat "$stack/.vpn-access-v2")" = "$project"; }
user_home() {
  h=$(getent passwd "$1" 2>/dev/null | awk -F: 'NR == 1 { print $6; exit }' || true)
  if [ -z "$h" ]; then
    h=$(awk -F: -v u="$1" '$1 == u { print $6; exit }' /etc/passwd 2>/dev/null || true)
  fi
  printf '%s' "$h"
}
replace_config() {
  name=$1
  mode=$2
  owned || return 3
  final="$stack/$name"
  if test -f "$final" && cmp -s "$work/in" "$final"; then return 0; fi
  next=$(mktemp "$stack/.$name.XXXXXXXX") || return 1
  if ! install -m "$mode" "$work/in" "$next"; then rm -f "$next"; return 1; fi
  if test "$name" = compose.json && ! docker compose --project-name "$project" -f "$next" config --quiet; then
    rm -f "$next"; return 1
  fi
  if test -f "$final"; then
    mkdir -p -m 700 "$stack/backups" || return 1
    copy=$(mktemp "$stack/backups/$name.XXXXXXXX") && cp -p "$final" "$copy" || return 1
  fi
  mv "$next" "$final"
}
manage() {
  case "$1" in
    machine) cat /etc/machine-id ;;
    arch) uname -m ;;
    os) cat /etc/os-release ;;
    tun) test -c /dev/net/tun ;;
    addresses) ip -j address ;;
    route4) ip -j -4 route get 1.1.1.1 ;;
    route6) read -r dest < "$work/in"; case "$dest" in *[!a-fA-F0-9:]*) return 2;; esac; ip -j -6 route get "$dest" ;;
    listeners) ss -H -lntu; if command -v docker >/dev/null && docker info >/dev/null 2>&1; then docker ps --format '{{.Ports}}'; fi ;;
    docker) docker info --format '{{.ServerVersion}}' && docker compose version --short ;;
    install-docker)
      if ! docker info >/dev/null 2>&1 || ! docker compose version >/dev/null 2>&1; then
        . /etc/os-release
        export DEBIAN_FRONTEND=noninteractive
        case "$ID" in
          ubuntu) engine=docker.io; plugin=docker-compose-v2 ;;
          debian)
            case "${VERSION_CODENAME:-}" in
              bookworm|trixie) ;;
              *) echo "Use Debian 12/13, Ubuntu, or install Docker Engine and Compose manually." >&2; return 2 ;;
            esac
            engine=docker-ce
            plugin=docker-compose-plugin
            ;;
          *) echo "Use Ubuntu or Debian 12/13, or install Docker Engine and Compose manually." >&2; return 2 ;;
        esac
        if ! command -v docker >/dev/null || ! docker compose version >/dev/null 2>&1; then
          apt-get update -qq || return 1
          if test "$ID" = debian && ! apt-cache show docker-compose-plugin >/dev/null 2>&1; then
            apt-get install -y --no-remove ca-certificates curl || return 1
            install -d -m 755 /etc/apt/keyrings || return 1
            curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' https://download.docker.com/linux/debian/gpg -o "$work/docker.asc" || return 1
            install -m 644 "$work/docker.asc" /etc/apt/keyrings/vpn-access-docker.asc || return 1
            arch=$(dpkg --print-architecture) || return 1
            printf 'deb [arch=%s signed-by=/etc/apt/keyrings/vpn-access-docker.asc] https://download.docker.com/linux/debian %s stable\n' "$arch" "$VERSION_CODENAME" > "$work/docker.list"
            install -m 644 "$work/docker.list" /etc/apt/sources.list.d/vpn-access-docker.list || return 1
            apt-get update -qq || return 1
          fi
          if command -v docker >/dev/null; then
            apt-get install -y --no-remove "$plugin" || return 1
          else
            apt-get install -y --no-remove "$engine" "$plugin" || return 1
          fi
        fi
        systemctl enable --now docker || return 1
      fi
      docker info --format '{{.ServerVersion}}' && docker compose version --short ;;
    stored-plan) if owned && test -f "$stack/deployment.json"; then cat "$stack/deployment.json"; else printf 'null'; fi ;;
    image-load) docker image load --input "$work/in" ;;
    image-present) docker image inspect "$image" --format '{{.Id}}' ;;
    stage)
      if test -e "$stack"; then owned || return 3; else test -z "$(docker ps -aq --filter label=com.docker.compose.project=$project)" || return 3; mkdir -m 700 "$stack" && printf '%s' "$project" > "$stack/.vpn-access-v2" || return 1; fi
      if test -e "$stack/deployment.json"; then cmp -s "$work/in" "$stack/deployment.json" || return 4; else install -m 600 "$work/in" "$stack/deployment.new" && mv "$stack/deployment.new" "$stack/deployment.json"; fi ;;
    manifest) replace_config compose.json 600 ;;
    relay) replace_config relay.conf 644 ;;
    init) owned && compose run --rm --no-deps -T gateway rpc < "$work/in" ;;
    validate)
      owned && compose run --rm --no-deps -T --entrypoint xray gateway run -test -config /etc/vpn-xray/config.json &&
      docker run --rm --pull never --network none --read-only --cap-drop ALL --security-opt no-new-privileges --tmpfs /tmp --user 65533:65533 -v "$stack/relay.conf:/etc/vpn-relay.conf:ro" --entrypoint nginx "$image" -t -e stderr -c /etc/vpn-relay.conf ;;
    rpc) owned && compose exec -T gateway vpn-node rpc < "$work/in" ;;
    reload-xray) owned && compose restart xray ;;
    up) owned && compose up --detach --wait --wait-timeout 300 ;;
    status) owned && compose ps --format json ;;
    down) owned && compose down --timeout 20 ;;
    install-key)
      IFS= read -r key < "$work/in" || true
      test -n "$key" || return 2
      test "$(tr -d '\r\n' < "$work/in")" = "$key" || return 2
      case "$key" in
        ssh-ed25519\ *|ssh-rsa\ *|ecdsa-sha2-*) ;;
        *) return 2 ;;
      esac
      if [ -n "${SUDO_USER:-}" ]; then
        target_home=$(user_home "$SUDO_USER")
      else
        target_home=${HOME:-}
        if [ -z "$target_home" ]; then
          target_home=$(user_home "$(id -un)")
        fi
      fi
      test -n "$target_home" || return 1
      mkdir -p -m 700 "$target_home/.ssh"
      auth="$target_home/.ssh/authorized_keys"
      touch "$auth"
      chmod 600 "$auth"
      if ! grep -qxF -- "$key" "$auth"; then
        printf '%s\n' "$key" >> "$auth"
      fi
      if [ -n "${SUDO_USER:-}" ]; then
        target_group=$(id -gn "$SUDO_USER" 2>/dev/null || printf '%s' "$SUDO_USER")
        chown -R "$SUDO_USER:$target_group" "$target_home/.ssh"
      fi
      ;;
    *) return 64 ;;
  esac
}
printf 'VPN-ACCESS/2 READY\n'
while IFS=' ' read -r opcode length; do
  case "$length" in ''|*[!0-9]*) exit 65;; esac
  test "$length" -le 536870912 || exit 65
  head -c "$length" > "$work/in"
  test "$(wc -c < "$work/in")" -eq "$length" || exit 66
  if (set -e; manage "$opcode") > "$work/out"; then code=0; else code=$?; fi
  printf '%s %s\n' "$code" "$(wc -c < "$work/out")"
  cat "$work/out"
done
