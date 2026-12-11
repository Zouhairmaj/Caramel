# Caramel server image (CAR-174): the same static musl binary as the Synology package and
# the Linux download, nothing else. No shell, no package manager, no base distribution.
#
# Built by .github/workflows/build-spk.yml for linux/amd64 and linux/arm64. The build
# context is prepared by that workflow (packaging/docker/prepare-context.sh):
#   <context>/amd64/caramel, <context>/arm64/caramel   static binaries
#   <context>/ca-certificates.crt                      CA bundle (TMDB, update checks)
#
#   docker run -d --name caramel -p 8096:8096 \
#     -v caramel-config:/config -v /path/to/movies:/media/movies:ro \
#     ghcr.io/zouhairmaj/caramel:latest
FROM scratch

ARG TARGETARCH

# HTTPS needs the system's certificate authorities (rustls reads this file on Linux).
COPY ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
# /tmp, mode 1777 (sticky, writable by any `--user`): ADD unpacks a local tar with its modes.
ADD rootfs.tar /
COPY --chmod=0755 ${TARGETARCH}/caramel /usr/local/bin/caramel

# Database, artwork cache and settings live in /config: keep it in a volume.
ENV CARAMEL_DATA_DIR=/config \
    CARAMEL_LISTEN_ADDR=0.0.0.0:8096 \
    TMPDIR=/tmp
VOLUME ["/config"]
WORKDIR /config

# 8096: web interface and Jellyfin-compatible API. 7359/udp: Jellyfin apps find the server
# on the local network (needs --network host to cross Docker's bridge).
EXPOSE 8096/tcp 7359/udp

ENTRYPOINT ["/usr/local/bin/caramel"]
