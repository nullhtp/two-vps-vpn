# An authenticated SSH session is the only management transport.
# The input stream carries a fixed operation, a byte count, and its exact payload.
set -eu
umask 077
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
stack=/opt/vpn-access-containers
project=vpn-access-v2
compose() { docker compose --project-name "$project" -f "$stack/compose.json" "$@"; }
owned() { test -f "$stack/.vpn-access-v2" && test "$(cat "$stack/.vpn-access-v2")" = "$project"; }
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
        test "$ID" = ubuntu || return 2
        export DEBIAN_FRONTEND=noninteractive
        if command -v docker >/dev/null; then
          if ! docker compose version >/dev/null 2>&1; then apt-get update -qq && apt-get install -y docker-compose-v2 || return 1; fi
        else apt-get update -qq && apt-get install -y docker.io docker-compose-v2 || return 1; fi
        systemctl enable --now docker || return 1
      fi
      docker info --format '{{.ServerVersion}}' && docker compose version --short ;;
    stored-plan) if owned && test -f "$stack/deployment.json"; then cat "$stack/deployment.json"; else printf 'null'; fi ;;
    image-load) docker image load --input "$work/in" ;;
    image-present) docker image inspect vpn-access-node:2.0.0 --format '{{.Id}}' ;;
    stage)
      if test -e "$stack"; then owned || return 3; else mkdir -m 700 "$stack" && printf '%s' "$project" > "$stack/.vpn-access-v2" || return 1; fi
      if test -e "$stack/deployment.json"; then cmp -s "$work/in" "$stack/deployment.json" || return 4; else install -m 600 "$work/in" "$stack/deployment.new" && mv "$stack/deployment.new" "$stack/deployment.json"; fi ;;
    manifest) owned && install -m 600 "$work/in" "$stack/compose.new" && docker compose --project-name "$project" -f "$stack/compose.new" config --quiet && mv "$stack/compose.new" "$stack/compose.json" ;;
    relay) owned && install -m 644 "$work/in" "$stack/relay.new" && mv "$stack/relay.new" "$stack/relay.conf" ;;
    init) owned && compose run --rm --no-deps -T gateway rpc < "$work/in" ;;
    validate)
      owned && compose run --rm --no-deps -T --entrypoint xray gateway run -test -config /etc/vpn-xray/config.json &&
      docker run --rm --pull never --network none --read-only --cap-drop ALL --security-opt no-new-privileges --tmpfs /tmp --user 65533:65533 -v "$stack/relay.conf:/etc/vpn-relay.conf:ro" --entrypoint nginx vpn-access-node:2.0.0 -t -e stderr -c /etc/vpn-relay.conf ;;
    rpc) owned && compose exec -T gateway vpn-node rpc < "$work/in" ;;
    up) owned && compose up --detach --wait --wait-timeout 300 ;;
    status) owned && compose ps --format json ;;
    down) owned && compose down --timeout 20 ;;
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
