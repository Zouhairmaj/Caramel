# Caramel features

Everything the Caramel app does, one line per feature: first what you see and use, then what runs inside it (engine, APIs, data, security, the desktop app shell). Each name links to its detailed page (what it does, how it works, where it lives in the code, its limits; for user features, how it compares with Plex and Jellyfin). The project's tooling, CI and release pipelines are not app features: see `CLAUDE.md` and `CONTRIBUTING.md`.

Status: **stable** (in a stable release), **beta** (in a pre-release, or in `alpha` only), **broken** (in the app but does not work as shown; each has a ticket), **planned** (not in the code yet). Verified: **device** (tried on real hardware or a real app), **tests** (automated tests only), **none** (not checked). *Platforms* says where it runs or where you see it.

137 features (90 for users, 47 inside the app): 105 stable, 30 beta, 2 planned; verified on a device 3, by tests 128, not checked 6. Last checked against the code: 2026-12-22 (`alpha`@87e8bd1).

How this file is kept: see the `feature-catalog` rule in [`CLAUDE.md`](../CLAUDE.md).

## Contents

**What you use**

- [Playback & formats](#playback--formats)
- [Picture & HDR](#picture--hdr)
- [Sound](#sound)
- [Subtitles](#subtitles)
- [Library & metadata](#library--metadata)
- [Web app](#web-app)
- [TV & phone apps](#tv--phone-apps)
- [Accounts, privacy & security](#accounts-privacy--security)
- [Install & updates](#install--updates)
- [Speed & small NAS](#speed--small-nas)

**Inside Caramel**

- [Engine](#engine)
- [Background jobs](#background-jobs)
- [APIs](#apis)
- [Data](#data)
- [Security](#security)
- [Desktop app shell](#desktop-app-shell)

## Playback & formats

How Caramel gets a film from the disk to a screen: the original file when the device can play it, a light remux when it needs another container, and a conversion only as a last resort.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Direct Play of the original file](features/playback/direct-play.md) | Devices that can read the file get it exactly as it is, with seeking, over signed links. | stable | tests | 0.1.0-beta.1 | web app, Jellyfin apps |
| [MKV/MP4 → HLS remux without re-encoding](features/playback/hls-remux.md) | Films a browser or TV cannot open as they are play over HLS, with the video copied, never re-encoded, and no FFmpeg. | stable | tests | 0.1.0-beta.2 | web app, Jellyfin apps |
| [AV1 and VP9 without conversion](features/playback/av1-vp9-hls.md) | AV1 and VP9 films play as they are when the device can decode them, with a clear message when it cannot. | stable | tests | 0.3.0-beta.2 | web app, Jellyfin apps |
| [Fallback video conversion to H.264, without FFmpeg](features/playback/fallback-video-conversion.md) | When a device cannot decode a film's video (DVD MPEG-2, ProRes, 10-bit H.264, HEVC in Firefox…), Caramel converts it to H.264 on the fly. | stable | tests | 0.3.0-beta.2 | web app |
| [A clear reason when a film cannot play](features/playback/unplayable-reason.md) | When a device cannot play a video and the server cannot convert it, the player says why, with the codec and the resolution. | stable | tests | 0.4.0-beta.7 | web app |
| [Conversion on the Mac's video chip](features/playback/mac-video-chip-encoding.md) | On a Mac, converted video is encoded by the video chip: about twice as fast, far less CPU, and 1080p stays 1080p. | beta | tests | 0.5.0-beta.3 | Mac |
| [Video conversion for Jellyfin apps](features/playback/conversion-for-jellyfin-apps.md) | Jellyfin apps that say they cannot decode a film's video get it converted to H.264, like the web player. | beta | tests | 0.5.0-beta.3 | Jellyfin apps |
| [Conversion on NVIDIA, Intel and AMD video chips (Linux, Docker)](features/playback/linux-video-chip-encoding.md) | Experimental: on a Linux PC or in the x86-64 Docker image, converted video can be encoded by an NVIDIA, Intel or AMD video chip, once you turn it on. | beta | tests | 0.5.0-beta.5 | Linux, Docker |
| [Intel video chip in the Synology package](features/playback/synology-video-chip-encoding.md) | Experimental: on a Synology NAS with an Intel video chip and DSM 7.2 or newer, the chip can encode converted video, once you turn it on. | beta | tests | 0.5.0-beta.5 | Synology |
| [Conversion on NVIDIA, Intel and AMD video chips (Windows)](features/playback/windows-video-chip-encoding.md) | Experimental: on a Windows PC, converted video can be encoded by the NVIDIA, Intel or AMD video chip, once you turn it on. | beta | tests | 0.5.0-beta.5 | Windows |
| [Conversion on PC and NAS video chips](features/playback/gpu-conversion.md) | Planned. Video chips used without a setting on PCs and NAS, an AMD driver pack for Docker, and hardware decoding. | planned | none | — | Windows, Linux, Docker, Synology, Mac |

## Picture & HDR

Dolby Vision, HDR10+, HDR10 and HLG: detected at scan time and adapted on the fly to what each TV or browser can show, without re-encoding the video.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [HDR, Dolby Vision and HLG detected at scan time](features/picture-hdr/hdr-detection.md) | HDR10, HDR10+, Dolby Vision (Profiles 5, 7, 8) and HLG are read from the file at scan time and shown as badges. | stable | tests | 0.1.0-beta.1 | web app, Jellyfin apps |
| [Dolby Vision Profile 7 → 8.1 over HLS](features/picture-hdr/dolby-vision-7-to-8-hls.md) | UHD Blu-ray rips (Dolby Vision Profile 7) play in Dolby Vision on Android TV boxes instead of a green or purple picture. | stable | device | 0.1.0-beta.2 | web app, Jellyfin apps |
| [Dolby Vision profile picked for each TV](features/picture-hdr/dolby-vision-auto-profile.md) | Caramel reads what the TV app says about Dolby Vision and sends Profile 8.1, the original, or HLS without anyone choosing. | stable | tests | 0.2.0-beta.5 | Jellyfin apps |
| [HDR10+ → Dolby Vision 8.1](features/picture-hdr/hdr10plus-to-dolby-vision.md) | On Dolby Vision screens without HDR10+ (Sony TVs, for example), HDR10+ films play in Dolby Vision instead of static HDR10. | stable | tests | 0.2.0-beta.6 | web app, Jellyfin apps |
| [Dolby Vision clean-up for older and HDR10 TVs](features/picture-hdr/dolby-vision-cleaner.md) | Grey bars, Dolby Vision bugs on older TVs and green or purple pictures on HDR10 TVs are fixed on the fly. | stable | tests | 0.2.0-beta.7 | web app, Jellyfin apps |
| [Dolby Vision Profile 7 → 8.1 in Direct Play](features/picture-hdr/dolby-vision-7-direct-play.md) | Profile 7 films are served as Profile 8.1 in Direct Play too, at exactly the same file size, with seeking and every track intact. | beta | tests | 0.5.0-beta.1 | Jellyfin apps |
| [Dolby Vision → HDR10+ for Samsung TVs](features/picture-hdr/dolby-vision-to-hdr10plus-samsung.md) | Samsung TVs, which have no Dolby Vision, get Dolby Vision films as HDR10+ with each frame's brightness, instead of plain HDR10. | beta | tests | 0.5.0-beta.1 | Jellyfin apps |
| [HDR → SDR with true colours](features/picture-hdr/hdr-to-sdr.md) | When a film must be converted, HDR10, HDR10+, HLG and Dolby Vision come out in SDR with their real colours and brightness. | beta | tests | 0.5.0-beta.2 | web app, Jellyfin apps |

## Sound

Dolby, DTS, TrueHD, Atmos and lossless tracks: passed through untouched when the device can play them, converted in pure Rust when it cannot.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Dolby Digital and Dolby Digital Plus in the browser](features/sound/dolby-in-browser.md) | AC-3 and E-AC-3 sound, silent in browsers, is converted to Opus 5.1 on the fly while the video stays untouched. | stable | tests | 0.1.0-beta.7 | web app |
| [Dolby Atmos kept over HLS](features/sound/atmos-passthrough-hls.md) | Dolby Digital Plus with Atmos is sent as it is over HLS, with a Dolby Atmos badge on the title page. | stable | tests | 0.2.0-beta.6 | web app, Jellyfin apps |
| [DTS and TrueHD in the browser](features/sound/dts-truehd-in-browser.md) | DTS, DTS-HD MA, DTS:X, TrueHD and Atmos films play with sound in the web player, converted on the fly. | stable | tests | 0.2.0-beta.8 | web app, Jellyfin apps |
| [Lossless tracks untouched in Direct Play](features/sound/lossless-passthrough.md) | TrueHD Atmos, DTS-HD MA and DTS:X reach Infuse, Kodi, Android TV and Shield bit for bit. | stable | tests | 0.1.0-beta.1 | Jellyfin apps |
| [DTS core for TVs and sound bars](features/sound/dts-core-extraction.md) | TVs and sound bars that only decode plain DTS get the DTS 5.1 core of DTS-HD MA and DTS:X, at 0 % CPU. | stable | tests | 0.2.0-beta.7 | Jellyfin apps |
| [Night mode (clear voices)](features/sound/night-mode.md) | An extra stereo track with louder dialogue and evened-out loud scenes, for every sound format, set per account. | stable | tests | 0.2.0-beta.7 | web app, Jellyfin apps |
| [AAC sound for Apple and smart TVs](features/sound/aac-output.md) | Safari, Apple TV, Samsung, LG and Roku get AAC sound over HLS when they do not take Opus. | stable | tests | 0.2.0-beta.10 | web app, Jellyfin apps |
| [Lossless FLAC bridge](features/sound/flac-bridge.md) | Players that take FLAC get TrueHD, DTS-HD or PCM converted to FLAC without any loss. | stable | tests | 0.2.0-beta.10 | Jellyfin apps |
| [Lossless LPCM bridge](features/sound/lpcm-bridge.md) | Players that read PCM but not FLAC get the sound uncompressed and untouched. | beta | tests | 0.5.0-beta.2 | Jellyfin apps |
| [7.1 kept as 7.1](features/sound/seven-one.md) | When Caramel converts sound, 7.1 tracks (TrueHD, Atmos, PCM, FLAC…) keep their 8 channels instead of being folded to 5.1. | beta | tests | 0.5.0-beta.2 | web app, Jellyfin apps |
| [Sound in step with the picture](features/sound/audio-sync.md) | Converted sound no longer plays a few milliseconds late, and joins between pieces no longer shift. | beta | tests | 0.5.0-beta.5 | web app, Jellyfin apps |
| [Pick another audio track in the web player](features/sound/web-audio-track-switch.md) | Choosing another language in the player's Audio menu switches the sound from the current position. | beta | tests | 0.5.0-beta.1 | web app |

## Subtitles

Text, styled, Blu-ray, DVD and TV subtitles, inside the file or next to it, shown in the web player and in Jellyfin apps.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Subtitles inside the MKV, fast](features/subtitles/embedded-text-subtitles.md) | Text subtitles stored in the film (SRT, ASS/SSA, WebVTT) appear in about 2 seconds, without reading the whole film. | stable | tests | 0.2.0-beta.1 | web app, Jellyfin apps |
| [Subtitle files next to the film](features/subtitles/external-subtitles.md) | `.srt`, `.vtt`, `.ass` and `.ssa` files next to the film or in a `Subs/` folder show up, with language and "forced" read from the name; `.ass` keeps its styling in the web player. | stable | tests | 0.2.0-beta.8 | web app, Jellyfin apps |
| [Blu-ray PGS and styled ASS subtitles](features/subtitles/pgs-ass-styled.md) | The web player shows Blu-ray PGS subtitles and styled ASS/SSA subtitles with the fonts stored in the MKV, without burning them in. | stable | tests | 0.3.0-beta.1 | web app |
| [DVD subtitles (VobSub)](features/subtitles/vobsub-dvd.md) | The web player shows the DVD picture subtitles (VobSub) of an MKV, drawn over the film without converting it. | beta | tests | 0.6.0-beta.1 | web app |
| [Subtitles inside TV recordings and Blu-ray streams](features/subtitles/tv-recording-subtitles.md) | The web player shows the DVB, teletext and Blu-ray PGS subtitles stored in a `.ts` or `.m2ts` file. | beta | tests | 0.6.0-beta.2 | web app |
| [Languages remembered per series](features/subtitles/languages-per-series.md) | The audio and subtitle languages picked in one episode are used for the next ones, per account. | stable | tests | 0.3.0-beta.6 | web app, Jellyfin apps |
| [Subtitle timing offset](features/subtitles/subtitle-sync-offset.md) | Subtitles can be moved earlier or later by half a second at a time from the player. | stable | tests | 0.1.0-beta.10 | web app |
| [Subtitle download](features/subtitles/subtitle-download.md) | An admin searches OpenSubtitles.com and SubDL for a title and saves the subtitle they pick next to the video, from the web player. | beta | tests | 0.6.0-beta.1 | web app, server |
| [Automatic subtitles](features/subtitles/automatic-subtitles.md) | When a new film or episode has no subtitles in the owner's languages, Caramel finds them online and saves them next to the video. Off by default. | beta | tests | 0.6.0-beta.1 | web app, server |

## Library & metadata

Adding folders, recognising titles, posters and details, collections, categories, search and watch history.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Library folders and automatic rescan](features/library/library-folders.md) | Add film and series folders; Caramel scans them and notices files you add, rename or delete. | stable | tests | 0.1.0-beta.1 | web app |
| [Blu-ray disc folders](features/library/blu-ray-folders.md) | A Blu-ray copied as a folder (BDMV) shows up as one film, named by its folder, with the languages of its tracks, and plays like a .m2ts file, whole even when the disc cuts it over several files. | beta | tests | 0.6.0-beta.1 | web app, Jellyfin apps, server |
| [Blu-ray disc images (.iso)](features/library/disc-images.md) | The image of an unprotected Blu-ray (.iso) shows up as one film, named by its file, and plays without being mounted or unpacked. | beta | tests | 0.6.0-beta.2 | web app, Jellyfin apps, server |
| [TS and M2TS files](features/library/ts-m2ts-files.md) | TV recordings, camcorder clips and Blu-ray streams (.ts, .mts, .m2ts) are added to the library with their tracks, languages and length, and play in the web player. | beta | tests | 0.6.0-beta.1 | web app, Jellyfin apps, server |
| [AVI files](features/library/avi-files.md) | Old DivX and Xvid films (.avi, .divx) are added to the library with their tracks and length, and sent as they are to the apps that play them; the web player says it cannot. | beta | tests | 0.6.0-beta.2 | web app, Jellyfin apps, server |
| [An unplugged disk deletes nothing](features/library/missing-folder-keeps-titles.md) | A scan while a disk or share is unplugged keeps its titles and their watch history. | stable | tests | 0.3.1-beta.1 | all |
| [Moved or renamed files keep their history](features/library/moved-files-keep-history.md) | Films and episodes moved or renamed on the disk keep "Watched", their progress and their collections. | stable | tests | 0.3.0-beta.6 | all |
| [Posters and details from .nfo files and TMDB](features/library/metadata-nfo-tmdb.md) | Titles, summaries, posters, title logos, cast photos and episode images come from local .nfo files first, then TMDB, with nothing to set up. | stable | tests | 0.1.0-beta.2 | web app, Jellyfin apps |
| [TMDB switch and own TMDB key](features/library/tmdb-switch-and-key.md) | An admin can use their own TMDB key, or turn TMDB off so the server never contacts it. | stable | tests | 0.3.0-beta.3 | web app |
| [Details in your language](features/library/metadata-language.md) | Titles, summaries and taglines from TMDB come in the language picked in Settings › Metadata. | stable | tests | 0.4.0-beta.3 | web app, Jellyfin apps |
| [TMDB rating in stars](features/library/tmdb-rating.md) | The home banner and each film page show TMDB's own score in stars with its number of votes. | stable | tests | 0.3.0-beta.6 | web app |
| [Collections (sagas)](features/library/collections.md) | Films of the same saga are grouped in collections, on the home page and in their own page. | stable | tests | 0.1.0-beta.5 | web app, Jellyfin apps |
| [Categories by genre and theme](features/library/categories.md) | Browse by genre and by theme (Samurai, Superheroes, True Story, Space…) from Home, Movies and TV Shows, each card with its own poster. | stable | tests | 0.2.0-beta.6 | web app |
| [Search the whole library](features/library/search.md) | Find a film or series by title, other title, actor, director or genre from anywhere in the app, even with a typo. | stable | tests | 0.1.0-beta.1 | web app, Jellyfin apps |
| [Watched status and progress](features/library/watched-status.md) | Each account has its own "Watched" badges and resume positions, shared between the web app and Jellyfin apps. | stable | tests | 0.1.0-beta.8 | web app, Jellyfin apps |
| [Sort and filter Movies and Series](features/library/sort-and-filter.md) | Sort by recently added, title, release date or rating, and filter by unwatched, in progress, 4K Dolby Vision or your top genres. | stable | tests | 0.1.0-beta.3 | web app |

## Web app

The app built into the server, on a computer and on a phone: home page, title pages, player and settings.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [A home banner for each account](features/web-app/home-banner.md) | The banner at the top of Home is chosen for each account and changes every day: what you are watching, the latest addition, your favourite genres, one random title. | stable | tests | 0.1.0-beta.6 | web app |
| [Home rows](features/web-app/home-rows.md) | Home shows Continue Watching, Discover (best rated unwatched), New Movies, New Series, Collections and Genres. | stable | tests | 0.1.0-beta.12 | web app |
| [Film and series pages](features/web-app/title-pages.md) | Each title has a page with its backdrop, logo, rating, cast, seasons and episodes, and the real quality, sound and size of its files. | stable | none | 0.1.0-beta.1 | web app |
| [Web player](features/web-app/player.md) | A cinema-style player with resume, 10-second jumps, volume, the Audio & Subtitles panel and a Playback Stats overlay. | stable | tests | 0.1.0-beta.1 | web app |
| [Preview thumbnails on the progress bar](features/web-app/scrub-preview.md) | Hovering the progress bar shows a picture of the film at that point, HDR included. | stable | tests | 0.2.0-beta.8 | web app |
| [Skip Intro, Recap, Credits and Preview](features/web-app/skip-intro.md) | Buttons to skip the intro, recap, credits or preview, from the file's chapter names, with no audio analysis. | stable | tests | 0.2.0-beta.8 | web app, Jellyfin apps |
| [First launch in 3 steps](features/web-app/first-launch.md) | On a wall of posters: create the admin account, pick your folders with "Browse…", and the library fills in. | stable | tests | 0.3.0-beta.3 | web app |
| [Phone layout](features/web-app/phone-layout.md) | On a phone, a bottom tab bar (Home, Movies, Series, Collections, Search), 3-column grids and Play first on title pages. | stable | none | 0.4.0-beta.7 | web app |
| [Fast pages with thousands of titles](features/web-app/fast-grids.md) | Home, Movies, Series and category pages stay fast with thousands of titles, in one scroll, with no "next page". | stable | tests | 0.3.0-beta.5 | web app |
| [Light web app](features/web-app/light-web-app.md) | The web app loads fast on a phone or a slow network: each page loads only its own code. | stable | none | 0.2.0-beta.3 | web app |
| [Active Streams (who is watching now)](features/web-app/active-streams.md) | Admins see every film playing right now, how it is sent, the subtitle track on screen and whether the server keeps up (what is sent, in Direct play), with Stop, a log and a graph per stream. | beta | tests | 0.5.0-beta.5 | web app |
| [Hardware found, in Settings](features/web-app/hardware-card.md) | Admins see the video chip, processor and memory Caramel found, whether it uses each, why a chip is not used and how to fix it, and can turn the chip on or off. | beta | tests | 0.5.0-beta.5 | web app, Mac, Windows, Linux, Docker, Synology |
| [Title and episode menus: My List, collections, playlists, edit, share, delete](features/web-app/title-menu-actions.md) | Planned. Add a title to My List, a collection or a playlist, edit or fix its details, refresh them, share it or delete it, from the ••• menus of a title page and of an episode. | planned | none | — | web app |
| [Trailer button](features/web-app/trailer-button.md) | Watch a film's or a series' trailer from its page, in a small window, in your metadata language when TMDB has one. | beta | tests | 0.5.0-beta.6 | web app |
| [Playback preference switches](features/web-app/playback-preference-switches.md) | Each account chooses how a film starts in the web app: original or own language, automatic subtitles, Direct Play or conversion. | beta | tests | 0.5.0-beta.8 | web app |
| [caramel.local address on the home network](features/web-app/caramel-local.md) | On the home network, open Caramel at `http://caramel.local` (no port on the Mac and Windows apps, or once port 80 is turned on) instead of the server's IP address. | beta | tests | 0.5.0-beta.8 | web app, Mac, Windows, Linux, Synology |

## TV & phone apps

Caramel answers Jellyfin apps (Infuse, Swiftfin, Findroid, Wholphin, Jellyfin for Android TV, Kodi…) like a Jellyfin server, so they work without anything to install on the server.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Works with Jellyfin apps](features/tv-and-phone-apps/jellyfin-api.md) | Infuse, Swiftfin, Findroid, Streamyfin, Wholphin, Jellyfin for Android TV and Kodi connect to Caramel as to a Jellyfin 12.4 server. | stable | tests | 0.1.0-beta.6 | Jellyfin apps |
| [Apps find Caramel by themselves](features/tv-and-phone-apps/local-discovery.md) | Jellyfin apps on the home network find Caramel without typing its address. | stable | tests | 0.4.0-beta.3 | Jellyfin apps |
| [Quick Connect](features/tv-and-phone-apps/quick-connect.md) | Sign a TV in without a password: type the 6-digit code it shows in Settings › Account, or approve it from another Jellyfin app. | stable | tests | 0.4.0-beta.3 | web app, Jellyfin apps |
| [Chapters and thumbnails in apps](features/tv-and-phone-apps/chapters-thumbnails-in-apps.md) | Jellyfin apps get the film's chapters and the same preview thumbnails as the web player. | stable | tests | 0.4.0-beta.3 | Jellyfin apps |
| [Kodi with JellyCon](features/tv-and-phone-apps/kodi-jellycon.md) | Films and episodes start in Kodi's JellyCon add-on. | stable | tests | 0.4.0-beta.3 | Jellyfin apps |
| [Blurred previews while posters load](features/tv-and-phone-apps/blurred-poster-previews.md) | Jellyfin apps show a blurred version of each poster and backdrop while the real picture loads, instead of an empty box. | beta | tests | 0.5.0-beta.8 | Jellyfin apps |

## Accounts, privacy & security

Accounts for the family, how sign-in is protected, and what the server never sends anywhere.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Accounts for the family](features/accounts-security/family-accounts.md) | Admins add accounts in Settings › Users & Family; each person has their own progress, watched badges and languages. | stable | tests | 0.2.0-beta.1 | web app, Jellyfin apps |
| [Protected sign-in](features/accounts-security/sign-in-protection.md) | Every page, API call and stream needs a signed-in account; passwords are hashed and repeated wrong passwords pause sign-in. | stable | tests | 0.1.0-beta.1 | web app, Jellyfin apps |
| [Zero telemetry](features/accounts-security/zero-telemetry.md) | The server sends no telemetry about you or your library; Settings › About says "Telemetry: None" and lists, for an admin, the outside services it contacts once both settings are read. | stable | none | 0.1.0-beta.1 | all |

## Install & updates

Where Caramel runs (Synology, Mac, Windows, Linux, Docker), the apps around the server, and how updates arrive.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Synology package](features/install-updates/synology-package.md) | A native DSM 7 package for ARM and x86, with updates in Package Center from caramel.video/synology. | stable | device | 0.1.0-beta.3 | Synology |
| [Mac app in the menu bar](features/install-updates/mac-app.md) | Caramel.app shows the server status, local addresses, what is playing, scans and Launch at Login in a native menu. | stable | device | 0.3.0-beta.3 | Mac |
| [Windows app](features/install-updates/windows-app.md) | A per-user installer without administrator rights, and a Windows 11-style panel in the notification area. | stable | tests | 0.4.0-beta.4 | Windows |
| [Linux in one line, and Docker](features/install-updates/linux-docker.md) | `curl -fsSL https://caramel.video/install \| sh` installs Caramel as a service; a Docker image runs on amd64 and arm64. | stable | tests | 0.4.0-beta.5 | Linux, Docker |
| [Updates in one click on the Mac](features/install-updates/app-updates.md) | The Mac app finds new versions every 4 hours and installs them in one click, only if signed by Caramel. | stable | tests | 0.3.0-beta.5 | Mac, Windows |

## Speed & small NAS

What keeps Caramel fast and light, down to a 1 GB ARM Synology.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Small memory footprint, one binary](features/performance/small-footprint.md) | One self-contained program with the web app inside; no FFmpeg, Node.js or .NET at runtime. | stable | tests | 0.1.0-beta.1 | all |
| [Scans without ffprobe](features/performance/no-ffprobe-scan.md) | Caramel reads the headers of video files itself, so scans stay fast on a small NAS. | stable | tests | 0.1.0-beta.1 | all |
| [Playback first on a small NAS](features/performance/memory-guard.md) | Scans, thumbnails and TMDB downloads wait when memory is short and slow down while a film plays; HLS pieces are no longer prepared ahead when memory is short or the machine swaps. | stable | tests | 0.4.0-beta.3 | all |
| [NAS disks stay asleep while browsing](features/performance/nas-disk-sleep.md) | Disks are woken only when a film page opens, so playback starts without waiting. | stable | tests | 0.2.0-beta.7 | all |

# Inside Caramel

What runs inside the app to make the features above work or keep them safe. Not visible to users.

## Engine

The media pipeline inside the server: reading MKV and MP4, building HLS, converting sound and video, Dolby Vision metadata, thumbnails and subtitles.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Catalogue served from memory](features/engine/catalog-in-memory.md) | Lists are kept ready in memory as long as nothing changes. | stable | tests | 0.3.0-beta.5 | server |
| [Fewer disk calls](features/engine/fewer-disk-calls.md) | Files are read with far fewer system calls, and scans run in batches. | stable | tests | 0.3.0-beta.5 | server |
| [Memory handed back on the glibc Linux builds](features/engine/glibc-malloc.md) | The glibc Linux builds (Linux x86_64, Docker amd64) cap the system allocator to 2 memory pools and return free memory above 1 MB, so a server no longer keeps half a gigabyte after a few 4K players. | beta | tests | 0.5.0-beta.8 | Linux, Docker, Synology |
| [Faster memory allocator on the static builds](features/engine/musl-allocator.md) | The static Linux builds (Synology package, Linux arm64, Docker arm64) and the Mac app use jemalloc instead of the system allocator, which makes HLS pieces about 3 times faster on Linux, and hand unused memory back after about 1 s, sooner with 2 GB of RAM or less. | beta | tests | 0.5.0-beta.8 | Synology, Linux, Docker, Mac |
| [Half the memory for a 4K remux](features/engine/no-needless-copies.md) | HLS pieces and Direct Play avoid needless copies. | stable | tests | 0.3.0-beta.6 | server |
| [MKV, MP4, TS and AVI reader (probe)](features/engine/media-probe.md) | Reads tracks, codecs, HDR, Dolby Vision and Atmos from MKV, MP4, MPEG-TS / M2TS and AVI files, and chapters from MKV and MP4, in pure Rust, without ffprobe. | stable | tests | 0.1.0-beta.1 | server |
| [MKV block reader with its index](features/engine/mkv-reader.md) | Finds any moment of an MKV through its Cues index, and reads only the blocks of the tracks it needs. | stable | tests | 0.1.0-beta.2 | server |
| [fMP4 and HLS writer](features/engine/fmp4-hls-writer.md) | Builds HLS playlists and fMP4 init and media segments, with exact codec strings, from frames read in the source. | stable | tests | 0.1.0-beta.2 | server |
| [Audio conversion pipeline](features/engine/audio-conversion-pipeline.md) | Decodes AC-3, E-AC-3, DTS, TrueHD, AAC, FLAC, ALAC, MPEG audio (MP1, MP2, MP3), Vorbis, PCM and Opus, mixes channels, and encodes Opus, AAC, FLAC or LPCM, in pure Rust. | stable | tests | 0.1.0-beta.7 | server |
| [Video conversion pipeline](features/engine/video-conversion-pipeline.md) | Decodes, deinterlaces, scales, tone-maps and encodes video to H.264 frame by frame, one conversion at a time. | stable | tests | 0.3.0-beta.2 | server |
| [Dolby Vision and HDR10+ metadata toolkit](features/engine/dolby-vision-toolkit.md) | Rewrites Dolby Vision RPUs (7 → 8.1, CM v4.0 → v2.9, L5 reset), builds RPUs from HDR10+, and writes HDR10+ from Dolby Vision. | stable | tests | 0.1.0-beta.2 | server |
| [Range streaming with read-ahead](features/engine/range-streaming.md) | Serves a file by byte ranges inside its library folder, with a bounded read-ahead buffer and no needless copies. | stable | tests | 0.1.0-beta.1 | server |
| [Thumbnail decoder](features/engine/thumbnail-engine.md) | Decodes one keyframe every 10 s of H.264 or HEVC, 8 or 10-bit, and tone-maps HDR to SDR, without FFmpeg. | stable | tests | 0.2.0-beta.8 | server |
| [Subtitle extraction and cache](features/engine/subtitle-engine.md) | Extracts text, ASS, PGS, VobSub, DVB and teletext subtitles and the MKV's fonts (where they are kept in at most 1 MiB, each font checked again when served), reads external .srt/.vtt/.ass/.ssa files, and keeps whole tracks on disk. | stable | tests | 0.2.0-beta.1 | server |
| [Playback decision](features/engine/playback-decision.md) | Chooses for each playback between Direct Play, remux, sound conversion and video conversion, from the file and what the player can do. | stable | tests | 0.1.0-beta.2 | server |
| [Each HLS piece prepared once](features/engine/segment-once.md) | When a player asks again for a piece still being prepared, Caramel finishes it once and sends it to both requests. | beta | tests | 0.5.0-beta.2 | web app, Jellyfin apps |
| [Next HLS piece prepared ahead](features/engine/segment-prefetch.md) | While the player downloads one piece, the server prepares the next one, so a slow NAS no longer adds its time to the network's. | beta | tests | 0.5.0-beta.3 | web app, Jellyfin apps |

## Background jobs

Work the server does on its own: scanning folders, fetching details and artwork, detecting intros, waking disks.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Images processed in the background](features/background-jobs/background-images.md) | Resizing posters and reading .nfo files never slows the interface or a film. | stable | tests | 0.2.0-beta.3 | server |
| [Library scanner and file watcher](features/background-jobs/library-scanner.md) | Walks library folders in batches, recognises films and episodes from names, and rescans when a folder changes. | stable | tests | 0.1.0-beta.1 | server |
| [Details and artwork fetching](features/background-jobs/metadata-enrichment.md) | Reads .nfo files and local images, asks TMDB for the rest, and stores resized, compressed artwork on the server. | stable | tests | 0.1.0-beta.2 | server |
| [Intro and credits detection](features/background-jobs/intro-detection.md) | Finds intro, recap, credits and preview times from chapter names, and from TheIntroDB when an admin allows it. | stable | tests | 0.2.0-beta.8 | server |
| [Disk pre-wake](features/background-jobs/disk-prewake.md) | Wakes a sleeping NAS disk with a 4 KB read as soon as a title page opens, not while browsing. | stable | tests | 0.2.0-beta.7 | server |
| [Poster wall of the first launch](features/background-jobs/poster-wall-showcase.md) | Prepares the wall of posters shown behind the first-launch steps. | stable | tests | 0.3.0-beta.3 | server |

## APIs

What the server answers: its own REST API, the Jellyfin-compatible API, local discovery, the embedded web app, logs and configuration.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Caramel REST API](features/apis/rest-api.md) | The `/api/v1` API the web app and the desktop apps use: library, media, playback, subtitles, settings, users, system. | stable | tests | 0.1.0-beta.1 | server |
| [Jellyfin-compatible API layer](features/apis/jellyfin-api-layer.md) | Answers Jellyfin routes (users, items, playback info, sessions, chapters, trickplay, Quick Connect) as Jellyfin 12.4. | stable | tests | 0.1.0-beta.6 | server |
| [Local discovery responder](features/apis/udp-discovery.md) | Answers Jellyfin's discovery question on UDP 7359, only to devices on the local network. | stable | tests | 0.4.0-beta.3 | server |
| [Embedded web app](features/apis/embedded-web-app.md) | Serves the React web app from inside the binary, compressed, with no Node.js at runtime. | stable | tests | 0.1.0-beta.1 | server |
| [Logs](features/apis/logs.md) | Writes one line per request and a rotating log file, readable by admins and from the Mac/Windows menu. | stable | tests | 0.1.0-beta.10 | server |
| [Configuration](features/apis/configuration.md) | Reads settings from an optional TOML file and `CARAMEL_*` environment variables, with command-line overrides. | stable | tests | 0.1.0-beta.1 | server |

## Data

The SQLite database: schema, migrations, search index and the caches kept in it.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Indexed database, no N+1 queries](features/data/indexed-database.md) | Lists and search stay fast with thousands of titles on a small ARM CPU. | stable | tests | 0.2.0-beta.3 | server |
| [SQLite database and migrations](features/data/database-schema.md) | One SQLite file holds the library, accounts, progress and caches, upgraded in place by numbered migrations. | stable | tests | 0.1.0-beta.1 | server |
| [Full-text search index](features/data/search-index.md) | An FTS5 index over titles, other titles, summaries, taglines, cast and crew names and genres, kept in step by triggers. | stable | tests | 0.1.0-beta.1 | server |
| [Change counters](features/data/change-counters.md) | SQLite triggers count every change to the catalogue, so cached lists know when they are stale. | stable | tests | 0.3.0-beta.5 | server |
| [History kept across moves](features/data/moved-file-history.md) | Remembers a vanished file long enough to match it with the same file at a new path. | stable | tests | 0.3.0-beta.6 | server |
| [Per-account preferences](features/data/per-account-preferences.md) | Stores each account's night mode, languages per series and metadata language. | stable | tests | 0.2.0-beta.7 | server |

## Security

Guards inside the server: sessions, passwords, sign-in limits, forged requests, file paths, untrusted files and update signatures.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Sessions and passwords](features/security/sessions-passwords.md) | Hashes passwords with Argon2 and signs session tokens and stream links with the server's own secret. | stable | tests | 0.1.0-beta.1 | server |
| [Sign-in limiter](features/security/login-limiter.md) | Pauses sign-in after repeated wrong passwords, with a bounded memory and an honest wait time. | stable | tests | 0.2.0-beta.2 | server |
| [Forged request guard](features/security/forged-request-guard.md) | Refuses writes that another website sends through the user's browser. | stable | tests | 0.4.0-beta.7 | server |
| [First run reachable from the home network only](features/security/first-run-local-only.md) | Before the first account exists, folder browsing and account creation answer only the local computer or the home network. | stable | tests | 0.3.0-beta.3 | server |
| [Safe file paths](features/security/path-containment.md) | Every file served stays inside its library folder, and folder browsing cannot escape where it is allowed. | stable | tests | 0.1.0-beta.1 | server |
| [Bounded parsing of untrusted files](features/security/bounded-parsing.md) | A damaged or crafted media, image, NFO or subtitle file cannot make the server reserve unbounded memory or work. | stable | tests | 0.4.0-beta.7 | server |
| [Signed updates only](features/security/update-signature-check.md) | The Mac app installs an update only if its checksum file carries Caramel's Ed25519 signature, comes from GitHub over HTTPS and has a safe file name. | stable | tests | 0.3.0-beta.6 | Mac |
| [No unsafe code in the server](features/security/no-unsafe-code.md) | The whole server forbids `unsafe` Rust, except the two small bridges to the Mac's menu and video chip. | stable | tests | 0.1.0-beta.1 | server |

## Desktop app shell

What wraps the server on a Mac or a Windows PC: the menu bridge, the notification area panel, start at login and the update checker.

| Feature | In one line | Status | Verified | Since | Platforms |
| --- | --- | --- | --- | --- | --- |
| [Mac menu bridge](features/app-shell/mac-menu-bridge.md) | Connects the server to the native Swift menu of Caramel.app: status, addresses, now playing, scans, alerts. | stable | tests | 0.3.0-beta.3 | Mac |
| [Windows notification area panel](features/app-shell/windows-panel.md) | A borderless WebView2 panel in the Windows 11 style, fed by the same state as the Mac menu. | stable | tests | 0.3.0-beta.4 | Windows |
| [Start at login](features/app-shell/launch-at-login.md) | Starts Caramel when the user signs in to the Mac or the PC, when the switch is on. | stable | tests | 0.3.0-beta.3 | Mac, Windows |
| [Update checker](features/app-shell/update-checker.md) | Checks for a new release every 4 hours on the chosen channel, through caramel.video with GitHub as a fallback. | stable | tests | 0.3.0-beta.5 | Mac, Windows |
