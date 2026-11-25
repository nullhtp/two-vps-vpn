FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl iproute2 nftables nginx-core libnginx-mod-stream \
 && rm -rf /var/lib/apt/lists/*

FROM runtime
COPY --chmod=0755 bin/ /usr/local/bin/
RUN vpn-node --version && xray version && awg --version && nginx -V
ENTRYPOINT ["/usr/local/bin/vpn-node"]
CMD ["serve"]
