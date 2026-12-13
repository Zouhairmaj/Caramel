# Docker image

`ghcr.io/zouhairmaj/caramel`, for `linux/amd64` and `linux/arm64` (CAR-174).

One image name, two contents (CAR-295):

- `linux/arm64`: the static binary of the Linux download, a CA bundle and an empty `/tmp`.
  No shell, no package manager, no base distribution.
- `linux/amd64`: the glibc binary of the Linux download on Debian 13 slim, with VA-API
  (`libva2`, `libva-drm2`) and its Intel drivers (`intel-media-va-driver`,
  `i965-va-driver`; no AMD driver, which would more than double the download), so that Caramel can convert video with a video chip.
  A static binary cannot load a driver, hence the base distribution.

It is built and started by `.github/workflows/build-spk.yml` for every pull request that
touches it and for every release. It is pushed to the GitHub registry only when the
repository variable `CARAMEL_DOCKER_PUBLISH` is `true`.

| Tag | Points to |
| :-- | :-- |
| `latest` | newest stable release (none has the image yet: use `beta`) |
| `beta` | newest release, beta or stable |
| `0.4.0-beta.5`, `0.4.0`… | that version (first image: `0.4.0-beta.5`) |

## Run

```sh
docker run -d --name caramel --restart unless-stopped \
  -p 8096:8096 \
  -v caramel-config:/config \
  -v /path/to/movies:/media/movies:ro \
  -v /path/to/shows:/media/shows:ro \
  ghcr.io/zouhairmaj/caramel:beta
```

Then open `http://<machine>:8096` and add `/media/movies` and `/media/shows` as libraries.

```yaml
# compose.yaml
services:
  caramel:
    image: ghcr.io/zouhairmaj/caramel:beta
    restart: unless-stopped
    ports:
      - "8096:8096"
    volumes:
      - caramel-config:/config
      - /path/to/movies:/media/movies:ro
volumes:
  caramel-config:
```

- `/config` holds the database, artwork and settings: keep it in a volume.
- The server runs as root inside the container, like Jellyfin's image. To run it as your
  own user, add `--user "$(id -u):$(id -g)"` and use a `/config` folder that user owns.
- Jellyfin apps find Caramel on the local network by UDP port 7359. Docker's default
  bridge network does not carry that broadcast: use `--network host` for discovery, or
  type the server address in the app.
- Settings from the environment work as everywhere: `CARAMEL_LISTEN_ADDR`,
  `CARAMEL_LOG_LEVEL`, `CARAMEL_TMDB_API_KEY`…

## Video chip (experimental, amd64)

Not tried on a real chip yet, so it is off until `CARAMEL_TRANSCODE_HW=1` is set. Without a
usable chip Caramel converts with the processor.

```sh
# Intel (VA-API)
docker run … --device /dev/dri/renderD128 -e CARAMEL_TRANSCODE_HW=1 ghcr.io/zouhairmaj/caramel:beta
# NVIDIA (NVENC), with the NVIDIA Container Toolkit on the host
docker run … --gpus all -e CARAMEL_TRANSCODE_HW=1 ghcr.io/zouhairmaj/caramel:beta
# What Caramel found, or why nothing was usable
docker exec caramel caramel --video-chip
```

With `--user`, also add `--group-add "$(stat -c %g /dev/dri/renderD128)"` so that the user
may open the chip. The image sets `NVIDIA_DRIVER_CAPABILITIES=compute,video,utility` so that
the toolkit mounts the NVENC and CUDA libraries.
