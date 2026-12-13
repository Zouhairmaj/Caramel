# Caramel server image (CAR-174, CAR-295): one image name, two contents.
#
#   linux/arm64  the static musl binary and nothing else: no shell, no package manager, no
#                base distribution. The ARM boards Caramel runs on have no video chip it
#                could encode with.
#   linux/amd64  the glibc binary of the Linux download on a small Debian, with the libraries
#                that reach a video chip: VA-API and its Intel drivers. NVIDIA's
#                libraries come from the host through the NVIDIA Container Toolkit
#                (`--gpus all`). A static binary cannot load any of them.
#
# Built by .github/workflows/build-spk.yml. The build context is prepared by that workflow
# (packaging/docker/prepare-context.sh):
#   <context>/amd64/caramel       glibc binary (x86_64-unknown-linux-gnu)
#   <context>/arm64/caramel       static binary (aarch64-unknown-linux-musl)
#   <context>/ca-certificates.crt CA bundle (TMDB, update checks)
#   <context>/rootfs.tar          an empty /tmp, mode 1777, for the arm64 image
#
#   docker run -d --name caramel -p 8096:8096 \
#     -v caramel-config:/config -v /path/to/movies:/media/movies:ro \
#     ghcr.io/zouhairmaj/caramel:beta
ARG TARGETARCH

FROM scratch AS base-arm64
# /tmp, mode 1777 (sticky, writable by any `--user`): ADD unpacks a local tar with its modes.
ADD rootfs.tar /

FROM debian:13-slim AS base-amd64
# libva2 + libva-drm2: VA-API itself. intel-media-va-driver: Intel processors from 2014
# (Broadwell) on, the build Debian ships in `main` (no non-free shaders). i965-va-driver:
# older Intel. No AMD driver (`mesa-va-drivers`): it alone would more than double the download
# (123 MB instead of 53 MB, measured 2026-12-13).
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      libva2 libva-drm2 intel-media-va-driver i965-va-driver \
 && rm -rf /var/lib/apt/lists/* /var/cache/apt/archives/* /var/log/apt /var/log/dpkg.log
# With `--gpus all`, have the NVIDIA Container Toolkit mount the encode (NVENC) and CUDA
# libraries, not only the default ones. Without an NVIDIA runtime these do nothing.
ENV NVIDIA_DRIVER_CAPABILITIES=compute,video,utility

FROM base-${TARGETARCH}
ARG TARGETARCH

# HTTPS needs the system's certificate authorities (rustls reads this file on Linux).
COPY ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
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
