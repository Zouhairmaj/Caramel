# Changelog

Every public Caramel release (betas and stable), written for users.
The source notes of each release are in `release-notes/`.

## 0.5.0 — 2026-12-16 — Caramel 0.5: Dolby Vision on more TVs, video chips, Active Streams and a lot less memory

The fifth stable version of Caramel. It gathers everything tested in the ten 0.5 betas: Dolby Vision films play on more TVs, the Mac and the PC or NAS video chips convert films, an Active Streams page shows who is watching, search forgives typos, Caramel opens at `caramel.local`, and a busy server uses much less memory.

### New

- Dolby Vision Profile 7 films (dual-layer UHD Blu-ray remuxes, MKV) are served as Profile 8.1, in Direct Play at exactly the same size and in HLS. Android TV apps such as Wholphin that refuse Profile 7 now get the file directly, rewritten on the fly, instead of HLS. Downloading the film still gives the original file.
- Samsung TVs get HDR10+ from Dolby Vision films (Profile 7 and 8.1) instead of the plain HDR10 picture.
- HDR films converted for the web player (HDR10, HDR10+, HLG, the HDR10 base of Dolby Vision) are tone-mapped to SDR with their real colours.
- 7.1 sound keeps its 8 channels when converted (Opus 7.1), and a lossless LPCM output joins FLAC for players that ask for it.
- Jellyfin apps (Infuse, Swiftfin, Android TV apps…) that cannot decode a film's video get it converted to H.264, based on the app's own device profile.
- The video conversion uses the video chip: VideoToolbox on the Mac, on by default. On PCs and NAS it is experimental and off by default: NVIDIA, Intel and AMD on Linux and Windows, Intel and NVIDIA in the amd64 Docker image, Intel in the x86_64 Synology package (DSM 7.2 or newer). Turn it on in Settings › Playback › This server, which also shows the chip, processor and memory Caramel found, or with `CARAMEL_TRANSCODE_HW=1`.
- Settings › Active Streams, for admins: who is watching what, on which device, how each film is sent, whether the server keeps up, a graph and a log per stream, a Stop button with a message, and an optional per-account limit on streams at once.
- Search forgives typos, sequel numbers, joined words and years, and finds titles by actor, director, genre or another title, in the web app, Infuse and the Jellyfin apps.
- On the home network, Caramel opens at `http://caramel.local`. The Mac and Windows apps answer on port 80 when it is free; on Linux and Docker add `:8096` (`:8098` on Synology), or set `CARAMEL_PORT_80=1` to drop the port when port 80 is free.
- The trailer button on film and series pages plays the TMDB trailer in a small window, from YouTube's privacy-enhanced player, only after you click.
- Jellyfin apps show a soft blurred preview while a poster loads (BlurHash).
- The playback switches in Settings (Prefer Direct Play, Prefer original audio, Enable subtitles automatically) are saved per account and apply in the web app.

### Improved

- Much less memory: one HLS segment is prepared ahead instead of two, sent segments are not kept, the static builds and the Mac app use jemalloc and hand freed memory back within about a second, and in-memory lists have ceilings in bytes (`CARAMEL_LIST_CACHE_MB` for the TV app lists). Measured on a static Linux build: 8 HLS players peak at 238 MB instead of 350 MB and the server is back near 70 MB a minute later.
- HLS on a small NAS: a piece a TV asks for twice is prepared once, the next piece is prepared while the current one downloads, and preparing ahead pauses when the machine is short of memory or swapping (Linux).
- Posters, backdrops and episode images are cached as JPEG, 5 to 6 times lighter. A new season's episode images download 3 at a time.
- Direct Play finds the file in one database query instead of six. MKV files without an index open faster, and fonts inside MKV files are read one at a time.
- Playback position reports from Jellyfin apps are saved at most every 5 seconds per title, so a chatty app no longer locks the database.
- Playback Stats in the web player and Settings › About show only what is really measured: real buffer, dropped frames and server memory, and the outside services the server really contacts.

### Fixed

- The web player's Audio menu switches the sound for real, and the track you pick in an MP4 with several audio tracks is the one you hear.
- Converted sound no longer plays a few milliseconds behind the picture, and AAC or Dolby sound sent as is lines up with it too.
- 6.1 sound keeps all seven channels when converted.
- A video chip that stops answering no longer freezes a film: after 15 seconds the processor takes over (Mac and Windows; on Linux, a call the driver never answers can still hold the film).
- A fifth player at the same time no longer fills the memory, and an episode with a remembered audio language starts once, in that language.
- A search typo far from every title finds nothing instead of unrelated titles.

### Security

- The sign-in limit can no longer grow past its bound, and the wait it announces is long enough for the retry to succeed. `SECURITY.md` lists the routes that answer before sign-in.
- At start-up, Caramel tries to make an existing session secret file readable by its owner only (macOS, Linux, NAS, Docker), and writes a warning in its log when it cannot.

### Good to know

- Several of these changes were checked against FFmpeg or on the owner's Mac and NAS, but not yet on every kind of TV: the Samsung HDR10+ conversion, 7.1 TrueHD conversion and the PC and NAS video chips were not tried on real hardware. Feedback is welcome.
- The Linux x86_64 download needs glibc 2.28 or newer; older or musl systems can use Docker. The amd64 Docker image is 53 MB, to carry the Intel drivers.
- On Synology, DSM keeps port 80: keep `:8098` or use a reverse proxy rule (caramel.video/docs/install#without-the-port). In Docker, `caramel.local` works only with `--network host`.
- The `zero_telemetry` field of `/api/v1/health` keeps its name: the server sends no telemetry.

## 0.5.0 Beta 10 — 2026-12-16 — Small fixes after beta.9

The tenth 0.5 beta: the memory check of beta.9 now really sees a NAS that swaps during a film, files with very many fonts stop reading them all again, and Settings › About no longer shows a wrong line for a moment.

### Fixed

- On Synology, Linux and Docker, the memory check that stops preparing the next HLS segment ahead now reads swap use every 2 seconds while a film plays. In beta.9 it only read it when a segment was asked for, about every 6 seconds, so a machine that was swapping all along could keep preparing ahead. The reading stops 30 seconds after playback ends. (#375)
- In an MKV file whose list of fonts is over 1 MiB, each font request no longer reads and checks every font again: Caramel keeps where each font is and reads only the one asked for. (#375)
- Settings › About no longer says "Contacts no outside service" for a moment before the update settings are loaded: the line now waits for them. (#375)

### Good to know

- Corrected notes: in beta.8, `CARAMEL_PORT_80=1` drops the port only when port 80 is free; on Synology, keep `:8098` or use a reverse proxy rule. In beta.5, the stream limit counts streams, not films, and AAC sent as is was about 21 ms late (the 5 ms figure was for Dolby audio). (#375)
- The `zero_telemetry` field of `/api/v1/health` keeps its name: the server still sends no telemetry. Its documentation now says what it covers. (#375)

## 0.5.0 Beta 9 — 2026-12-15 — Less memory on Mac, honest stats and a stricter search

The ninth 0.5 beta: the Mac app gives back the memory a scan used, Playback Stats and Settings › About show only what is really measured, and a search typo no longer finds unrelated titles.

### Improved

- The Mac app hands back the memory its idle threads freed, for example after a library scan. Measured on an iMac with 3 000 titles: 66 MB at rest after the scan instead of 97 MB on beta.8, and 45 MB a minute after 4 HLS players instead of 54 MB. (#371)
- On Synology, Linux and Docker, the next HLS segment is no longer prepared ahead when the machine is short of memory, so a small NAS does not start swapping; the player then gets the segment prepared on request. The log line `HLS: next segments no longer prepared ahead` shows when it happens. (#354)
- The first scan of a new season downloads its episode images 3 at a time instead of one by one, with the same pace of calls to TMDB: 20 images in about 1.8 s instead of 4.7 s in a test with a slow fake TMDB. (#370)
- Fonts inside MKV files are checked again before they are sent, and the memory kept to find them has a ceiling of 1 MiB. (#370)

### Fixed

- A search typo far from every title in the library now finds nothing, instead of unrelated titles through a short word of another language (`dnue` with no Dune in the library no longer shows Rush Hour). Close typos still work. (#369)
- Playback Stats in the web player show the real buffer and dropped frames, read from the browser every second, and the server's real memory. Values nothing measures (CPU, GPU, frame rate, Dolby Vision profile) are no longer shown. (#370)
- Settings › About no longer says "0 outbound requests". Telemetry reads "None", and admins see which services the server really contacts: TMDB, TheIntroDB when skip times are looked up online, and, for the Mac and Windows apps, caramel.video and GitHub for updates. (#372)

### Good to know

- The memory check before preparing a segment ahead reads memory on Linux only; on Mac and Windows the next segment is always prepared ahead, as before. `CARAMEL_LOAD_GUARD=off` turns the check off.
- The `zero_telemetry` field of `/api/v1/health` is unchanged: telemetry stays off.

## 0.5.0 Beta 8 — 2026-12-15 — Smarter search, caramel.local and a lot less memory

The eighth 0.5 beta: search finds what you mean, Caramel opens at `caramel.local` on your home network, the playback switches in Settings now work, and a busy server hands its memory back much sooner.

### New

- Search forgives typos (`dnue` finds Dune), sequel numbers, joined words and years, and finds titles by actor, director, genre or another title. It is the same search in the web app, Infuse and the Jellyfin apps. (#340, #344)
- On the home network, open Caramel at `http://caramel.local` instead of its IP address. The Mac and Windows apps also answer on port 80 when it is free, so no port is needed there. On Linux and Docker the address is `http://caramel.local:8096` (`:8098` on Synology); `CARAMEL_PORT_80=1` drops the port there when port 80 is free. On Synology, DSM keeps port 80: keep `:8098` or use a reverse proxy rule (caramel.video/docs/install#without-the-port). In Docker, the name only works when the container uses `--network host` (caramel.video/docs/install/docker#apps). Admins find both addresses, with a Copy button, in Settings › About. The Mac menu and the Windows panel open the name. (#347, #361, #364)
- Jellyfin apps show a soft blurred preview while a poster loads (BlurHash). (#338)
- Settings › Playback lets admins choose how much memory the lists of the TV apps may use, see what they hold and clear them. (#362)

### Improved

- A busy server uses much less memory and gives it back much sooner after the films stop (within about a second on the static builds): one segment is prepared ahead instead of two, segments already sent are no longer kept, the Synology, Linux arm64, Docker arm64 and Mac builds use jemalloc, and the glibc Linux builds hand freed memory back. Measured on a static Linux build: 8 HLS players peak at 238 MB instead of 350 MB, and a minute later the server is back near 70 MB instead of 200 MB. (#335, #346, #350, #352, #358)
- The database keeps a smaller pool at rest: about 20 MB less once a large library has been listed. (#351)
- The lists kept in memory now have a ceiling in bytes. The TV app lists get 15 MiB per 2 GB of RAM (up to 120 MiB), and `CARAMEL_LIST_CACHE_MB` sets them by hand; the web app lists keep to 10 MiB, and the Active Streams history and the scrubbing thumbnails to a fixed 5 MiB each. (#341, #342, #343)
- Posters, backdrops and episode images are cached as JPEG: 5 to 6 times lighter, so the home page loads faster on a NAS. (#332)
- MKV files without an index (`Cues`) open faster: only the start of each cluster is read. (#356)
- Settings shows the memory Caramel really uses on Mac, Windows and Linux kernels with 16K or 64K pages. (#355)

### Fixed

- The playback switches in Settings (Prefer Direct Play, Prefer original audio, Enable subtitles automatically) are now saved per account and change how a film starts in the web app. The original language comes from TMDB. (#339, #359)
- A fifth player at the same time no longer fills the memory: HLS sessions in use are kept, idle ones go first. (#334)
- An episode with a remembered audio language starts once, in that language, instead of starting twice. (#330)
- HDR10+ films converted to Dolby Vision keep correct scene starts when a player asks for two segments at once. (#331)
- Active Streams names the subtitle really on screen and the Dolby Vision 7 rewrite in HLS. (#337)

### Good to know

- On Linux and Docker, port 80 stays off unless you set `CARAMEL_PORT_80=1`: on a server, port 80 is often open to the Internet. On Synology, DSM keeps port 80; the docs explain the reverse proxy rule (caramel.video/docs/install#without-the-port), not tried on DSM yet.
- The playback switches apply to the web app. Infuse and the Jellyfin apps keep their own settings.
- Posters, backdrops and episode images already cached are converted to JPEG during the next library scan, and cast photos the first time they are shown. Old image addresses keep working.

## 0.5.0 Beta 7 — 2026-12-14 — Watch the trailer from a film or series page

The seventh 0.5 beta: the trailer button on film and series pages now plays the trailer, and Dolby Vision direct play and fonts inside MKV files are read with less work.

### New

- The trailer button on a film or series page plays its trailer in a small window. Caramel finds it on TMDB, in the language of your metadata first, then in English. The button is hidden when there is no trailer or when TMDB is turned off. The video plays from YouTube's privacy-enhanced player, and only after you click. (#326)

### Improved

- Dolby Vision Profile 7 films in direct play and fonts stored inside MKV files are read with fewer disk reads and system calls. A font is now read on its own instead of with every font before it. The bytes sent do not change. (#328)

### Good to know

- Trailer files stored next to a film (`Movie-trailer.mkv`, `Trailers/`) are not used yet.

## 0.5.0 Beta 6 — 2026-12-13 — See the hardware Caramel uses, and an Active Streams page that tells the whole story

The sixth 0.5 beta: Settings shows the video chip, processor and memory Caramel found and lets you turn the video chip on, Active Streams says exactly what a direct play stream gets, and a video chip that stops answering no longer freezes a film.

### New

- Settings › Playback › This server, for the server's admin: the video chip, processor and memory Caramel found, and whether it uses them. When a chip is not used, one sentence says why and how to fix it. A "Convert video with the chip" switch turns the chip on without editing `CARAMEL_TRANSCODE_HW`; when that variable is set, it still wins and the switch is shown locked. (#321)

### Improved

- Active Streams, for direct play: the card says when Dolby Vision 7 is converted to 8.1 on the fly, shows the film's average bitrate, what is being sent now and what has been sent so far, and names the subtitle track the player shows when the app reports it. The Graph draws the bitrate sent, its time axis no longer repeats the same minute, and Copy starts with a one-line summary. (#323, #324)
- Active Streams: the lowest buffer turns red only after a real stop to buffer, and a paused stream no longer counts as converting. (#323)
- The ••• menus of a title and of an episode only show entries that work. (#319)

### Fixed

- A video chip that stops answering no longer freezes the film: on Mac and Windows, each call to the chip waits at most 15 seconds, the segment is then converted by the processor, and Caramel stops using that chip until it restarts. On a Mac, the chip must encode a test picture before Caramel uses it. (#322)

### Good to know

- The Active Streams changes and the hardware card were not tried yet on a real TV or on a NAS with a video chip.
- In direct play the server cannot see when the player stops to buffer; the summary says so.

## 0.5.0 Beta 5 — 2026-12-13 — See who is watching, and let a PC or NAS video chip convert films

The fifth 0.5 beta: a new Active Streams page shows every film playing right now and whether the server keeps up, the video conversion can use the video chip of a PC or an Intel NAS (experimental, off by default), and 6.1 sound keeps all its channels.

### New

- Settings › Active Streams, for the server's admin: who is watching what, on which app and device, how each film is sent (direct or converted), and whether the server keeps up. Each stream has a Stop button with an optional message, its log and a graph of the player's buffer and the server's speed. A per-account limit on streams at once can be set: it counts streams, not films, but plays of the same film from one account and one IP address share one stream, when Caramel sees them from one address (for example behind one proxy); two devices on the home network each have their own address and count as two. The stop message shows in the Caramel web player; Jellyfin apps get a playback error. (#308)
- The video conversion (H.264 fallback) can use a video chip, experimental and off by default: NVIDIA, Intel and AMD on Linux, Intel and NVIDIA in the amd64 Docker image, Intel in the x86_64 Synology package, and NVIDIA, Intel and AMD on Windows through Media Foundation. Turn it on with `CARAMEL_TRANSCODE_HW=1` (or `true`, `on`, `yes`); on a Synology NAS, write the line `CARAMEL_TRANSCODE_HW=1` in `/var/packages/Caramel/var/caramel.env` (only `0` or `1` there) and restart the package. `caramel --video-chip` says which chip was found, or why none is usable. When no chip opens, the processor converts as before. On a Mac nothing changes: VideoToolbox already converts on the Mac's video chip by default, and `CARAMEL_TRANSCODE_HW=0` turns it off there too. (#307, #315, #316)

### Improved

- Direct Play finds the file in one database query instead of six, at the start and at every jump. (#311)
- The comparison pages on caramel.video show the benchmark rerun on Caramel 0.4.0 stable. (#305)

### Fixed

- 6.1 sound (AAC, FLAC, TrueHD…) kept only its left and right channels when converted. All seven now reach the output, the back centre spread over both back speakers. (#306, #309)
- Converted AAC sound joined segments a few samples off, Dolby sound sent as is played about 5 ms late, and AAC sound sent as is about 21 ms late (1,024 samples). All three now line up with the picture. (#306, #309)

### Good to know

- The video chip support was not tried on a real NVIDIA, Intel or AMD chip: none was available. It only runs with `CARAMEL_TRANSCODE_HW=1`.
- On Synology, the Intel video chip needs DSM 7.2 or newer: on DSM 7.0 and 7.1 the package keeps starting the build without the video chip.
- The Linux x86_64 download now needs glibc 2.28 or newer (Debian 10, Ubuntu 18.10, RHEL 8); `install.sh` points older or musl systems to Docker. The amd64 Docker image grows from 16 MB to 53 MB to carry the Intel drivers. arm64 builds and the ARM Synology package are unchanged.
- Active Streams was not tried yet on a real TV, Infuse or a NAS.

## 0.5.0 Beta 4 — 2026-12-13 — Dolby Vision Profile 7 films play directly in Android TV apps

The fourth 0.5 beta: a Dolby Vision Profile 7 film (a UHD Blu-ray remux) now plays straight from the file in Android TV apps such as Wholphin, converted to Profile 8.1 on the fly, instead of going through HLS.

### Fixed

- Dolby Vision Profile 7 films in Jellyfin apps that refuse Profile 7 (Wholphin, Jellyfin for Android TV): when the app can play the MKV file, its video and the sound it picked, Caramel now sends the file directly and rewrites Profile 7 to 8.1 as it streams, for almost no CPU. Before, these films always went through HLS, and on a small NAS preparing each piece of the film could take longer than playing it, so the picture paused every few seconds. Apps that cannot take the file still get HLS, as before. (#302)

### Good to know

- This has not been tried on a real TV yet.
- Night mode, DTS Core, the HDR10 / HDR10+ conversions and the H.264 fallback still go through HLS.

## 0.5.0 Beta 3 — 2026-12-13 — Video conversion for Jellyfin apps, on the Mac's video chip, and 4K that keeps up on a NAS

The third 0.5 beta: Jellyfin apps that cannot decode a film now get a converted H.264 stream instead of a file they cannot play, the Mac converts video on its video chip, and HLS prepares the next pieces of a film while the player downloads the current one.

### New

- Jellyfin apps (Infuse, Swiftfin, Android TV apps and others) that say they cannot decode a film's video now get it converted to H.264, as the web player already did. Caramel reads the app's own device profile: codec, size, bit depth, profile and HDR type. Apps that can play the file, and apps that send no profile, still get the original file. (#296)
- On a Mac, converted video is now encoded on the Mac's video chip (VideoToolbox): about twice as fast for a 1080p film, with far less CPU, and films up to 1080p are converted at 1080p instead of 720p. PCs, NAS and Docker keep the software encoder. (#297)

### Improved

- HLS streaming prepares the next 2 pieces of the film while the player downloads the current one, so on a small NAS the preparation no longer adds to the download time. A seek stops the pieces nobody needs any more. (#298)
- Playback position reports from Jellyfin apps are saved at most every 5 seconds per title, so an app that reports many times a second no longer locks the database. Start and stop are always saved. (#298)

### Good to know

- The conversion for Jellyfin apps and the faster HLS have not been tried on a real TV yet. Caramel does not know the profile or bit depth of an SDR video track, so an SDR HEVC Main 10 film on an app without Main 10 is still sent as is.
- On a NAS, the TV's Wi-Fi can still be the limit for a 4K remux: preparing pieces ahead removes the server's share of the wait, not the network's.
- 4K conversion on the Mac stays at 720p: decoding is still done in software.

## 0.5.0 Beta 2 — 2026-12-12 — Smoother 4K on TVs, true colours for HDR in the browser, and 7.1 sound

The second 0.5 beta: a TV that gives up waiting for a piece of a 4K film no longer makes the server do the same work several times, HDR films converted for the browser keep their real colours, 7.1 sound stays 7.1 when it is converted, and converted sound is back in sync with the picture.

### New

- HDR films converted for the web player (HDR10, HDR10+, HLG and the HDR10 base of Dolby Vision 7 and 8.1) are now tone-mapped to SDR with their real colours and brightness. Before, the picture looked washed out on an ordinary screen. (#287)
- 7.1 sound keeps its 8 channels when Caramel converts it: TrueHD / Atmos and other 7.1 tracks become Opus 7.1 instead of being folded to 5.1. A lossless LPCM output joins FLAC for players that ask for it. (#283)

### Improved

- HLS streaming: when a player asks again for a piece of the film it is still waiting for, the server now finishes that one piece once and sends it to both requests. If nobody is waiting any more, the work stops. On a small NAS, a 4K film no longer gets stuck in a loop of retries. (#282)

### Fixed

- Converted sound (AC-3, E-AC-3, AAC and Opus tracks in MKV files, converted to Opus, AAC or FLAC) no longer plays a few milliseconds behind the picture: the encoder's priming samples are now skipped. (#284)
- Dolby Vision Profile 7 in Direct Play: frames stored in laced blocks and frames that cannot be converted are handled, so a player never gets Profile 7 data under a Profile 8.1 header. Seeking returns exactly the same bytes as playing from the start. (#286)
- MP4 files with several audio tracks: the track you pick is the one you hear, in the web player and in HLS. (#286)

### Security

- On macOS, Linux, NAS and Docker, Caramel now tries at start-up to make an existing session secret file readable by its owner only, for installs updated from before 0.4.0-beta.7, and writes a warning in its log when it cannot. (#285)

### Good to know

- The 7.1 conversion has not been tried with a real TrueHD Atmos Blu-ray yet, and converting 8 channels costs more on a NAS than 5.1. DTS-HD MA 7.1 still gives its 5.1 core.
- The HDR to SDR conversion has not been tried on a real HDR film in a browser yet.

## 0.5.0 Beta 1 — 2026-12-12 — Dolby Vision that plays on more TVs

The first 0.5 beta: dual-layer Dolby Vision films now play directly on TVs and players that only understand single-layer Dolby Vision, Samsung TVs get HDR10+ from Dolby Vision films, and the audio menu of the web player switches the sound for real.

### New

- Dolby Vision Profile 7 films (dual-layer UHD Blu-ray remuxes, MKV) are now served as Profile 8.1 in Direct Play, at exactly the same size. Seeking, every audio track and every subtitle keep working, and the picture is the same. Players that cannot decode the enhancement layer used to show a purple or green picture, or fall back to SDR. Downloading the film still gives the original file. (#279)
- Samsung TVs: Dolby Vision films (Profile 7 and 8.1) are converted on the fly to HDR10+, which Samsung TVs read, instead of showing only the plain HDR10 picture. The brightness of each frame comes from the film's Dolby Vision data. (#278)

### Fixed

- Web player: picking another audio track in the Audio menu now switches the sound, from the current position. Before, only the tick moved. The audio language remembered per series now applies in the browser too. (#277)

### Security

- The sign-in limit can no longer grow past its bound when an attempt's own entry has just expired, and when it is full, the wait it announces is long enough for the retry to succeed. (#276)
- `SECURITY.md` now lists exactly which routes answer before sign-in, and what a signed stream link gives access to. (#276)

### Good to know

- Neither conversion has been tried on a real TV yet: both were checked frame by frame against FFmpeg. Feedback from a Samsung TV or an LG TV with a dual-layer film is welcome.
- Dolby Vision in MP4 files stays as it is, and a Profile 8.2 or 8.4 film on a Samsung TV only loses its Dolby Vision layer.

## 0.4.0 — 2026-12-12 — Caramel 0.4: Windows, Linux and Docker, a phone layout, and Jellyfin apps that find Caramel by themselves

The fourth stable version of Caramel. It gathers everything tested in the eight 0.4 betas: Caramel now installs on Windows, Linux and Docker as well as Mac and Synology, the web app has a real phone layout, Jellyfin apps find the server and sign TVs in with a code, and a security pass covers the whole server.

### New

- Windows 10 (1809 or later) and Windows 11, 64-bit: `irm https://caramel.video/install | iex` in PowerShell downloads the installer, checks its SHA-256 and installs Caramel for your account, without administrator rights. Caramel runs in the notification area and starts again when you sign in. The installer is also attached to each release.
- Linux: `curl -fsSL https://caramel.video/install | sh` installs Caramel and, with systemd, starts it as a service (`| sudo sh` installs it for every user of the machine). The download is checked against its SHA-256.
- Docker: an image for `linux/amd64` and `linux/arm64` at `ghcr.io/zouhairmaj/caramel`, with the same static binary as the Synology package and nothing else. This release is the first under the `latest` tag.
- Phones: the web app has its own phone layout. A tab bar at the bottom (Home, Movies, Series, Collections, Search) hides while you scroll. Poster grids show 3 columns, title pages put Play first, and the player keeps its controls on screen in both orientations.
- Jellyfin apps on your home network (Swiftfin, Findroid, Jellyfin for Android TV, Streamyfin…) find Caramel by themselves. Only devices on the local network get an answer.
- Quick Connect: sign a TV in without a password. Type the 6-digit code it shows in Settings › Account of the web app, or approve it from another Jellyfin app. A code lasts 10 minutes and works once.
- Chapters and preview thumbnails in Jellyfin apps, and titles, summaries and taglines from TMDB in the language you pick in Settings › Metadata.
- Subtitle files placed next to a film (.srt, .vtt) appear in Infuse and other Jellyfin apps.
- "Receive Beta Updates" switch in Settings › About (admins, Mac and Windows app). With it off, the app stays on stable releases and never goes back to an older version.
- A new candy icon on every platform, and one colour per account for avatars.

### Improved

- On a small NAS like the DS223j, library scans, preview thumbnails and TMDB downloads wait when memory is short and slow down while a film plays, so playback comes first.
- When a device cannot play a video and the server cannot convert it, the player says why, with the codec and the resolution.
- One style for every alert on the Mac menu, the Windows panel and the web app. The Mac menu keeps working when a drive is unplugged, and its cards can be used from the keyboard.
- The apps check for a new version every 4 hours instead of once a day.
- Every release comes with `SHA256SUMS`, an SBOM, `THIRD_PARTY_LICENSES.md` and GitHub build attestations, so you can check where each file comes from.
- The Mac and Windows apps now ask caramel.video for the list of releases, and the site counts these requests to know roughly how many apps run each day. It keeps only the system, the processor, the version, the update channel and a once-a-day flag: no identifier, no IP address and no crash report. If the site does not answer, the app asks GitHub directly. `CARAMEL_UPDATE_CHECK_DISABLED=1` turns the check off.
- The players guide on caramel.video covers Samsung TVs (not tried with Caramel yet) and comparison pages with Plex, Jellyfin and Emby.

### Fixed

- MKV files without an index (`Cues`): segments start on keyframes whenever the file has them, seeking follows the right video track, and the film's length is no longer cut short.
- HLS playback keeps reading the same file to the end, even if a rescan picks another version of the film.
- MP4 films whose Dolby sound is converted no longer play the first seconds about 5 ms late.
- Films and episodes start in Kodi's JellyCon add-on.
- The Synology package feed always offers the latest stable release, however many betas came after it.
- Subtitles in Jellyfin apps show `&`, `<` and `>` as written.

### Security

- Writes sent to Caramel by another website through your browser are refused. First-run setup creates a single administrator even under concurrent requests. On macOS, Linux, NAS and Docker, a new session secret file is readable by its owner only (an existing file is made private at start from 0.5.0-beta.2). On Windows, the file takes the permissions of its folder, which for the Windows app is your own user folder.
- A damaged or crafted media file can no longer make the server reserve unbounded memory or work. This covers artwork, NFO and subtitle files, MKV and MP4 reading, audio and video decoding, thumbnails and Dolby Vision metadata.
- Track names and languages from a file can no longer add lines to an HLS playlist.
- The web app no longer keeps your watch progress or your TMDB key in the browser's storage.
- serde_json updated for RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659. `SECURITY.md` lists the known limits.

### Good to know

- On Windows, "Update" still opens the release page: the app does not install its own updates yet. The installer is not signed with a Microsoft certificate yet, so Windows may warn when you open it from a browser.
- The Jellyfin app for LG TVs does not work with Caramel yet. The Samsung app has not been tried.
- Building Caramel from source needs Rust 1.99 or later.

## 0.4.0 Beta 8 — 2026-12-12 — Smoother sound in MP4 films, and Samsung TVs in the players guide

The eighth and last 0.4 beta: converted sound no longer jumps at the start of some MP4 films, the update check now goes through caramel.video, and the players guide covers Samsung TVs.

### Improved

- The Mac and Windows apps now ask caramel.video for the list of releases, which hands back GitHub's list unchanged. The site counts these requests to know roughly how many apps run each day. It keeps only the system, the processor, the version, the update channel and a once-a-day flag: no identifier, no IP address and no crash report. If the site does not answer, the app asks GitHub directly, as before. `CARAMEL_UPDATE_CHECK_DISABLED=1` still turns the check off. (#262, #265)
- Players guide on caramel.video: a page for Samsung TVs. Nobody has tried the Jellyfin app for Samsung TVs with Caramel yet, and the page says so. LG and Samsung cards now use a plain TV icon. (#264)

### Fixed

- MP4 films whose sound is converted (Dolby Digital Plus to Opus): the first few seconds no longer play about 5 ms late before jumping back into place. This happened with MP4 files that tell the player to skip the encoder's first samples. (#266)

### Good to know

- The server's tests now run, and must pass, on macOS and Windows as well as Linux. (#266)

## 0.4.0 Beta 7 — 2026-12-12 — A real phone layout, and a security pass

The seventh 0.4 beta: the web app is now laid out for phones, a security review of the whole server is closed, and when a video cannot play the player says why.

### New

- Phones: the web app has its own phone layout, in the same style as on a computer. A tab bar at the bottom (Home, Movies, Series, Collections, Search) hides while you scroll, poster grids show 3 columns, title pages put Play first, and the player keeps its controls on screen in both orientations. Computers and tablets are unchanged. (#255)

### Improved

- When a device cannot decode a video and the server cannot convert it, the player now says why, with the codec and the resolution, for example a 4K HEVC film on a phone whose browser cannot play HEVC 10-bit while the NAS converts up to 1080p only. (#253)
- The web app no longer keeps your watch progress or your TMDB key in the browser's storage. (#252)

### Fixed

- caramel.video changelog: links to several pull requests in one line keep their commas. (#207)
- The 0.4.0-beta.6 notes now say that a Windows update keeps the "Start with Windows" choice made in the panel. (#251)

### Security

- Writes sent to Caramel by another website through your browser are refused on the Caramel API, and lose your sign-in cookie on the Jellyfin-compatible routes; Jellyfin apps, which sign in with a token, are not affected. (#252, #258)
- First-run setup creates a single administrator, even when two setups are sent at the same time. Many sign-in attempts with made-up names no longer lift a running block. On macOS, Linux, NAS and Docker, a new session secret file is readable by its owner only (an existing file is made private at start from 0.5.0-beta.2). On Windows, the file takes the permissions of its folder, which for the Windows app is your own user folder. (#252)
- A damaged or crafted media file can no longer make the server reserve unbounded memory or work: limits on artwork, NFO and subtitle files, MKV and MP4 reading, audio and video decoding, thumbnails, and Dolby Vision metadata, which is now refused when damaged instead of trusted. (#252, #254, #257)
- Track names and languages from a file can no longer add lines to an HLS playlist. (#252)
- `SECURITY.md` lists the known limits: plain HTTP on the home network, Jellyfin artwork, and who can write to your library folders. (#252)

## 0.4.0 Beta 6 — 2026-12-11 — Caramel for Windows

The sixth 0.4 beta: Caramel now has a Windows installer, installed in one line from PowerShell, and this release fixes what the beta.5 review found in the Linux installer, Quick Connect and MKV files without an index.

### New

- Windows 10 (1809 or later) and Windows 11, 64-bit: in PowerShell, `irm https://caramel.video/install | iex` downloads the installer, checks it against its SHA-256 and installs Caramel for your account only, without administrator rights. Caramel runs in the notification area, starts again when you sign in, and keeps its library in `%LOCALAPPDATA%\Caramel`, which uninstalling (Settings › Apps) leaves in place. The installer, `Caramel-<version>-windows-x64-setup.exe`, is also attached to each release. While no stable release has a Windows installer, the line installs the newest beta. (#239)
- Windows: the "Start with Windows" switch of the panel and the installer's "Start Caramel when I sign in" are now the same setting. The installer sets it only on a first install: an update keeps the choice made in the panel. (#239)

### Improved

- Mac menu: the "Folder not found" and update cards can be used from the keyboard. Arrow keys highlight the card and Return retries the missing folders, starts the update, or cancels a running one. (#240)
- Quick Connect in the web app: after 5 wrong codes, the card unlocks as soon as the server allows a new try instead of after a fixed 10 minutes. Delete and Cut now clear a digit, and the account menu always reopens the Account settings. (#240)

### Fixed

- Linux installer: when the service cannot be enabled at boot, the installer now shows the error and the command to retry instead of saying Caramel will start with the machine. On the stable channel, an older stable release with a Linux download is preferred to a beta. (#240)
- MKV files without an index (`Cues`): seeking follows the same video track as playback (the default track first), blocks that cannot be fully read are no longer taken for keyframes, and the estimated length of the film is no longer cut short. (#240)
- Docker: rebuilding an older release no longer moves the `beta` or `latest` tags back to it. (#240)

### Good to know

- On Windows, Caramel shows new versions, but "Update" still opens the release page: the app does not install its own updates yet.
- The Windows installer is not signed with a Microsoft certificate yet, so Windows may warn when you open it from a browser download. The PowerShell line is not affected.

## 0.4.0 Beta 5 — 2026-12-11 — Linux and Docker installs, Quick Connect from the web app

The fifth 0.4 beta: Caramel now installs on Linux in one line and ships as a Docker image, a TV app can be signed in by typing its code in the Caramel web app, and playback stays steady when a film has several versions or no index.

### New

- Linux: `curl -fsSL https://caramel.video/install | sh` installs Caramel and, on systems with systemd, starts it as a service (`| sudo sh` installs it for every user of the machine). Without systemd, the installer prints the command to start it. The download is checked against its SHA-256 before it is installed. (#234)
- Docker: an image for `linux/amd64` and `linux/arm64` is published at `ghcr.io/zouhairmaj/caramel` (`beta` tag for this release, `latest` for stable releases). It holds the same static binary as the Synology package and nothing else. (#234)
- Quick Connect from the web app: when a TV app shows a 6-digit code, type it in Settings › Account. Caramel shows which device asked before you approve it, and an administrator can sign the device in as another account. (#232)

### Improved

- The release files now carry a build attestation that names the commit of the release tag itself. (#234)
- Subtitles from Jellyfin apps: `&`, `<` and `>` in WebVTT files show as written, and SRT files served to Jellyfin apps no longer show `&amp;`. (#231)

### Fixed

- HLS playback keeps reading the same file to the end, even if a rescan picks another version of the film while it plays. (#235)
- MKV files without an index (`Cues`): segments now start on clusters that begin with a keyframe whenever the file has them, so far fewer segments come out without a picture. (#235)
- The Synology package feed always offers the latest stable release, however many betas came after it. (#235)
- Mac and Windows menus: the update check that follows a change of update channel now waits for the network instead of being lost, and turning "Receive Beta Updates" off while a check is running no longer brings the beta offer back. The setting is saved in one step, so a full disk cannot erase it. (#231)
- Web player: the dark background behind playback errors is back. (#231)

## 0.4.0 Beta 4 — 2026-12-11 — A steadier Mac menu, a security update, and release files you can verify

The fourth 0.4 beta: the Mac menu keeps working when a drive is unplugged, a library Caramel relies on gets a security fix, and every release now comes with checksums, a list of what is inside and the licenses of the code it uses.

### New

- Every release now also includes `SHA256SUMS` (a checksum of each file), an SBOM listing every Rust crate inside the server, and `THIRD_PARTY_LICENSES.md`. The .spk packages and the Mac app also get a GitHub build attestation: `gh attestation verify <file> --repo Zouhairmaj/caramel` shows they were built by this repository's workflow from this release's commit. (#225)

### Improved

- Mac menu: "Check for Updates…" stays available when a library folder is missing; it only needs the internet. (#221)
- Mac menu: "Retry" on the missing-folder card keeps the menu open, shows a small spinner while Caramel looks again, then "Still not found" if a folder is still missing. Once every folder is back, the card goes away by itself. (#221)

### Fixed

- Mac menu: an alert card whose sentence wraps onto two lines no longer loses its top border. (#221)

### Security

- serde_json updated to 1.0.157 for RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659, which affect how request bodies are read. (#222)

### Good to know

- The web player no longer bundles a GPL-3.0 polyfill for `requestVideoFrameCallback`: every current browser has it built in. Nothing changes on screen. (#225)
- Building Caramel from source now needs Rust 1.99 or later.

## 0.4.0 Beta 3 — 2026-12-10 — Jellyfin apps find Caramel by themselves, Quick Connect, and a lighter touch on small NAS

The third 0.4 beta: Jellyfin apps on your network list Caramel without typing an address, TVs sign in with a code, films show their chapters and preview thumbnails in those apps, and background work steps aside while you watch.

### New

- Jellyfin apps on your home network (Swiftfin, Findroid, Jellyfin for Android TV, Streamyfin…) now find Caramel by themselves when they look for servers. Only devices on the local network get an answer. (#212)
- Quick Connect: sign a TV in without typing a password. The TV shows a 6-digit code, and you approve it from another Jellyfin app where you are already signed in. A code lasts 10 minutes and works once. (#215)
- Chapters and preview thumbnails in Jellyfin apps: films and episodes show their chapters, and the seek bar shows thumbnails once they are ready for that film. (#215)
- Titles, summaries and taglines from TMDB in the language you pick in Settings › Metadata. Titles already in your library are updated in the background, and a summary nobody translated stays in English. (#215)

### Improved

- On small NAS like the DS223j, library scans, preview thumbnails and TMDB downloads now wait when memory is short or the system is swapping, and slow down while a film is playing, so playback comes first. A task never waits more than a minute. (#213)
- Home page loads with fewer database requests when you have shows in progress. (#214)
- The Mac menu bar icon now spins during every library scan, whether it was started from the menu, the web page or by Caramel itself. (#218)

### Fixed

- Films and episodes now start in Kodi's JellyCon add-on, which asks for the video without a sign-in token. Caramel accepts it only for the exact title it just prepared for that player. Not tried with a real Kodi yet. (#204)

### Good to know

- Quick Connect codes are approved from another Jellyfin app for now; a screen to type the code in Caramel's web page will come later.
- Episode titles and the posters of titles already in your library are not switched to the new language yet.
- The memory guard reads memory and swap on Linux (NAS, Docker); on Mac and Windows only the slowdown during playback applies.
- Release notes are now written in English only.

## 0.4.0 Beta 2 — 2026-12-09 — Clearer alerts, beta updates on demand, and subtitle files in Infuse

The second 0.4 beta: every alert now looks the same on the Mac, Windows and the web, you choose whether the app receives betas, and the subtitle files next to your films show up in Infuse and Jellyfin apps.

### New

- Subtitle files placed next to a film (.srt, .vtt) now appear in Infuse and other Jellyfin apps, and are picked by default like on Jellyfin. Languages remembered per series can now point to one of these files. (#199)
- "Receive Beta Updates" switch in Settings > About (admins, Mac and Windows app): turn it on to get betas, off to stay on stable releases. Changing it checks for an update right away. (#198)

### Improved

- One style for every alert on the Mac menu, the Windows panel and the web app: a framed card with the library name, the folder path, one sentence and the right buttons. Red for errors, amber for warnings, and missing folders grouped in a single card. (#193)
- The app now checks for a new version every 4 hours instead of once a day: a new release shows up within about 4 hours. (#198)
- The Mac menu and the Windows panel no longer show "Friends & Family": accounts are managed in Settings. (#197)

### Good to know

- With the switch off on a beta, the app waits for the next stable release: it never goes back to an older version.
- .ass subtitle files next to a film are not offered to Infuse and Jellyfin apps yet.

## 0.4.0 Beta 1 — 2026-12-09 — A new candy icon everywhere, and one colour per account

The first 0.4 beta: Caramel's new candy icon on the Mac, Windows, Synology, the menu bar and the browser tab, and account avatars you can tell apart at a glance.

### New

- New app icon: the candy drawn for Caramel, on the Mac app (with the macOS 26 look when the system supports it), the Windows app, the Synology package, the menu bar and notification area icons, and the web app's tab and home screen icons. (#195)
- One colour per account: each account's avatar is a solid colour, always the same, with its initial in bold white. It shows in the account menu, the Users & Family list, and "Now Playing" in the Mac menu and the Windows panel. (#194)

### Good to know

- The Windows icon has not been tried on a real Windows PC yet.
- The new Mac icon was checked on a recent macOS; older versions (macOS 12 to 25) use the classic icon file, which carries the same candy.

## 0.3.1 — 2026-12-09 — Titles stay put when a disk or share goes away

A fix release: a library scan no longer deletes your titles, and what you watched, when the disk or network share behind a library is unplugged.

### Improved

- The TMDB vote counts shown next to the rating ("8.2 on TMDB · 29.7K votes") are fetched when the server starts, so a library scanned before 0.3 gets them without a new scan. (#189)
- The Mac app shows a single progress bar while it updates, and it follows the download instead of jumping to the end. (#186)
- The README lists what Caramel 0.3 does and how to install the Mac app, and its version line now updates by itself with each stable release. (#188, #190)

### Fixed

- A scan that runs while a library's disk or network share is unplugged, or unmounting, no longer deletes its titles and their "Watched" status. An empty, missing or unmounted folder deletes nothing: the scan stops with a "library folder offline" error. When more than half of a library (at least 5 files) vanishes at once, Caramel waits for a second scan that finds the same files missing before removing anything. (#187)

### Good to know

- If you empty a library's folder on purpose, its titles now stay. To forget them, remove the library in Settings.

## 0.3.1 Beta 1 — 2026-12-09 — Titles stay put when a disk or share goes away

A fix release: a library scan no longer deletes your titles, and what you watched, when the disk or network share behind a library is unplugged.

### Improved

- The TMDB vote counts shown next to the rating ("8.2 on TMDB · 29.7K votes") are fetched when the server starts, so a library scanned before 0.3 gets them without a new scan. (#189)
- The Mac app shows a single progress bar while it updates, and it follows the download instead of jumping to the end. (#186)
- The README lists what Caramel 0.3 does and how to install the Mac app, and its version line now updates by itself with each stable release. (#188, #190)

### Fixed

- A scan that runs while a library's disk or network share is unplugged, or unmounting, no longer deletes its titles and their "Watched" status. An empty, missing or unmounted folder deletes nothing: the scan stops with a "library folder offline" error. When more than half of a library vanishes at once, Caramel waits for a second scan that finds the same files missing before removing anything. (#187)

### Good to know

- If you empty a library's folder on purpose, its titles now stay. To forget them, remove the library in Settings.

## 0.3.0 — 2026-12-09 — Caramel 0.3: a Mac app, every subtitle in the browser, and much lighter on a small NAS

The third stable version of Caramel. It gathers everything tested in the six 0.3 betas: a Mac app in the menu bar that updates itself, Blu-ray and anime subtitles in the web player, videos the browser cannot play converted on the fly, a first launch with nothing to set up, and a server that asks much less of a small NAS.

### New

- Caramel.app for Mac (macOS 12 or later, Apple Silicon and Intel): a native menu in the menu bar with the server status, local addresses, what is playing, library scans and Launch at Login. It finds new versions by itself and installs them in one click, and only installs an update signed by Caramel. Install it with one line from caramel.video/install.
- Windows notification area panel in the Windows 11 style, with the same information as the Mac menu.
- The web player shows Blu-ray PGS subtitles and styled ASS/SSA subtitles with the fonts stored in the MKV file.
- Fallback video conversion, without FFmpeg: when the browser cannot play a film's video (DVD MPEG-2, 10-bit H.264, HEVC in Firefox…), Caramel converts it to H.264 on the fly, up to 720p on a computer and 480p on an ARM NAS. AV1 and VP9 films play without conversion.
- First launch in 3 steps over a wall of posters: admin account, then your folders, with a "Browse…" button instead of typing paths.
- Posters and summaries with nothing to set up, thanks to a built-in TMDB key, and a switch in Settings to never contact TMDB.
- Languages per series: the audio and subtitle languages you pick in an episode are used for the next ones, per account, in Jellyfin apps. The web player remembers subtitles.
- Films and episodes moved or renamed on the disk keep "Watched", their progress and their collections.
- A new look: new logo, icons and orange colour everywhere.

### Improved

- Much lighter on a small NAS: lists served from memory, files read with far fewer disk calls, scans in batches that leave room for whoever is watching, 4K playback with about half the memory, and subtitles inside MKV files that start in about 2 seconds instead of 16 to 20 on the DS223j.
- Movies, Series and Home stay fast with thousands of titles, and search in Jellyfin apps pages correctly past 200 results.
- Honest ratings: TMDB's own score in stars with its number of votes, instead of made-up Rotten Tomatoes, IMDb and Metacritic badges.
- Series pages show the real quality, sound, size and number of episodes of their files.
- "Recently Added" is ordered by when the file arrived on the disk. Categories are on Home, dark title logos are readable, and Back goes to the page you came from.

### Fixed

- A library scan finishes even if you close the tab, and a scan from the Mac menu fetches posters too.
- "Who is watching" shows a play after 3 seconds.
- Quit and Restart from the menu no longer freeze while a film is playing.

### Security

- Before the first account exists, creating the admin account and browsing folders only work from the computer running Caramel or your home network, and refuse pages reached through a public domain name.
- Mac app updates must carry Caramel's signature, come from GitHub over HTTPS and have a safe file name.

### Good to know

- Your libraries and watch history are kept. The first start updates vote counts and file details in the background.
- The first account cannot be created over Tailscale: do it from your home Wi-Fi.
- The Mac app is not signed by Apple yet: a copy downloaded with a browser is blocked the first time it opens. The install line avoids this.
- The web player still plays a film's default audio track: choosing another one, or a remembered one, only works in Jellyfin apps for now.
- Video conversion is slow on a small ARM NAS such as the DS223j: about 0.7 times real speed at 480p, so it can stutter there.
- The Windows panel has not been tried on a Windows 11 PC yet.

## 0.3.0 Beta 6 — 2026-12-09 — Series remember your languages, moved files keep their history

An episode starts in the audio and subtitle languages you chose last in its series, a film moved or renamed on the disk keeps "Watched" and its progress, and 4K playback needs much less memory.

### New

- Languages per series: the audio and subtitle languages you pick in an episode are used for the next episodes of that series, per account, in Jellyfin apps (Infuse, Swiftfin, Android TV…). The web player remembers subtitles, and turning them off; it still plays the file's default audio track. Choosing a track by hand, or naming one in the address, always wins. (#178)
- Moved or renamed files keep their history: when a film or an episode moves to another folder or library, or gets a new name, the next scans give it back "Watched", where you stopped and its collections. Only a file of the same size and the same length counts. (#173)

### Improved

- Honest ratings: the home page and the film page show TMDB's own score in stars with its number of votes ("8.2 on TMDB · 29.7K votes"). The Rotten Tomatoes, IMDb and Metacritic badges, which were not real scores, are gone. Existing libraries get the vote counts at their next scan. (#183)
- 4K playback uses much less memory: each video piece is built once, at its exact size, and played-directly files are sent without extra copies. On a test server, the memory peak of a 70 Mbit/s film went from 81 MB to 44 MB. (#175)
- Subtitles inside MKV files start much faster the first time: Caramel goes straight to the subtitle lines using the file's own index instead of reading the whole film (on 5 test files, 859 MB read became 2.3 MB). Files whose index looks incomplete are still read the old way. (#179)
- The Audio & Subtitles menu of the web player stays inside the screen: a long list of tracks scrolls inside it. (#180)
- When a film has the same picture as an MP4 and as an MKV, the MP4 now counts the sound browsers play themselves (MP3, Opus, FLAC), so it is no longer passed over for a version with no playable sound. (#176)
- Preview thumbnails of films removed from your libraries are deleted, at startup and when another film is scrubbed. (#177)

### Fixed

- A library scan started from the web page finishes even if you close or reload the tab: before, the titles after that moment kept their file name and no poster. A scan from the Mac menu now fetches the posters and details too. (#181)
- "Who is watching" shows a play after 3 seconds instead of 15 to 20, and an open Mac menu updates its line at once. (#181)
- Infuse and other Jellyfin apps keep the series' remembered audio language when they get the converted stream. (#182)
- A moved file only gets a history back when its size (never 0) and its duration match, so two unrelated files of the same size no longer share one. (#182)

### Security

- Mac app updates are signed: the app now installs an update only if it carries Caramel's signature (made with a key that never leaves the release Mac), comes from GitHub over HTTPS and has a safe file name. A partial download is always deleted. (#182)

### Good to know

- The memory figures were measured on a test server, not yet on a Synology NAS.
- Languages are remembered from this version on: the first episode you watch sets them.
- History is given back by the scan after the move: it shows up once both folders have been scanned.

## 0.3.0 Beta 5 — 2026-12-09 — Faster on a small NAS, and the Mac app updates itself

Pages and TV apps answer from memory while nothing changes, files are read with far fewer disk calls, and the Mac app now finds and installs new versions by itself.

### New

- App updates: the Mac and Windows app looks for a new Caramel at launch, then once a day, and when you click "Check for Updates…". On Mac, "Update" downloads it, checks it and restarts Caramel in one click. On Windows, the button opens the release page. A beta is offered betas and stables, a stable only stables. The check only reads the public list of releases on GitHub, sends nothing about you, and can be turned off with `CARAMEL_UPDATE_CHECK_DISABLED=1`. (#166)
- TMDB switch: Settings has a "Get posters and details from TMDB" switch. Turned off, Caramel never contacts TMDB, not even with its built-in key, and only uses the `.nfo` files and pictures next to your films. `CARAMEL_TMDB_DISABLED=1` turns it off from the very first launch. (#164)

### Improved

- Home, Movies and Series load a much lighter list of titles (about 2.4 MB instead of 11 MB for a big library), kept in memory and served again until the library changes. A browser that already has it gets an empty answer. (#165)
- Infuse and other Jellyfin apps: series, seasons, episodes and genres are shared between the many requests a TV screen makes, instead of being read again for each one. On a test server, a list of series went from 283 ms to 6 ms. (#165)
- Files are read with far fewer disk calls: analysing a film went from about 11,000 system calls to 8, and converting the sound of a film no longer reads its picture. (#169)
- Movies, Series and category pages with thousands of titles open and re-sort faster: the browser only lays out the posters near the screen. Home rows show 24 cards, "See All" opens the rest. (#171)
- Search in Infuse and other Jellyfin apps gives the exact number of results and full pages past the first 200. (#172)
- Scans analyse files in folder order, a batch at a time with a few threads, and save each batch before the next: new films show up during a scan, and a scan leaves the processor to whoever is watching something. (#169)
- Whole subtitle tracks (ASS, Blu-ray PGS) are kept on disk after the first time, up to 256 MB, instead of reading the film again each time. (#169)
- "Recently Added" is ordered by when the file arrived on the disk, like Jellyfin, not by the scan that found it. A new episode brings its series back to the top. Existing libraries are fixed by their next scan. (#170)
- Mac menu: Launch at Login is the real macOS switch, the status pill stays on one line, and when the server stopped, the reason has its own line. (#168)
- Quit and Restart in the Mac and Windows menus no longer freeze while a film is playing: the server gives open connections 3 seconds, then stops. (#164)

### Fixed

- The server refuses to convert a video it cannot handle (Dolby Vision Profile 5, and above 1080p on a NAS, whose memory is too small), even when the address is typed by hand. (#164)
- A conversion the player gave up on (seek, closed tab) stops instead of making the next one wait. (#164)
- First-time setup refuses a page reached through a public domain name pointed at your NAS (DNS rebinding). (#164)
- "Retry" in the menu reads the folders again at once, and "Settings…" is greyed out while the server is not running. (#164)
- Blu-ray subtitles the server refuses say so at once instead of failing silently. (#164)

### Good to know

- These speed-ups were measured on a test server, not yet on a Synology NAS.
- The first time a subtitle track is used, the whole film is still read once to extract it.
- Updates from the app start with this version: a Mac on beta.4 or older still updates with the install script once.
- The Mac app is still not signed by Apple. The Windows panel has not been tried on a Windows 11 PC yet.

## 0.3.0 Beta 4 — 2026-12-08 — A native Mac menu and a Windows 11 panel

The Caramel icon in the menu bar now opens a real macOS menu, and the Windows panel takes on the look of Windows 11.

### New

- Native Mac menu: clicking the Caramel icon opens a real macOS menu, with its glass, keyboard navigation and Scan submenu. It shows the server status with a "Live" dot (green, orange or red), the local addresses with a copy button, what is playing with its progress, the first-setup welcome and alerts (server offline, folder not found). Launch at Login is now a switch. (#159)
- Windows 11 panel: the notification area panel uses the Windows 11 translucent background, rounded corners and shadow, Segoe UI Variable, icons in front of every action, a Windows 11 switch for "Start with Windows", and alerts shown as Windows info bars. Where the translucent background is not available (Windows 10), the panel is plain dark grey. (#160)

### Improved

- "Running" is now "Live" everywhere: Mac menu, Windows panel and the icon tooltip. (#159, #160)
- "On This Network" shows your home network address even when a VPN such as Tailscale holds the default route. (#159)
- Categories are back on Home, as one row that scrolls sideways before New Movies, and no longer repeat on the Movies and Series pages. (#163)
- The poster wall of the first launch fills in on its own when TMDB is slow the first time, instead of needing a page reload, and gains a fifth column so wide screens have no empty corner.

### Fixed

- The Windows build of the menu compiles again. (#160)

### Good to know

- The Mac app now needs macOS 12 (Monterey) or later. The install script stops with a clear message on older Macs.
- The Mac app is still not signed by Apple: a copy downloaded with a browser is blocked the first time it opens.
- The Windows panel was checked on a Windows Server 2025 machine on GitHub, not yet on a Windows 11 PC.
- Remote access and update checks are not in the menu yet. "Check for Updates" opens the releases page.

## 0.3.0 Beta 3 — 2026-12-08 — Caramel on the Mac, a new first launch, and posters with nothing to set up

Caramel now runs as a Mac app in the menu bar, the first launch walks you through setup over a wall of posters, posters and summaries arrive without a TMDB key, and you can pick your library folders instead of typing their paths.

### New

- Caramel.app for Mac (Apple Silicon and Intel): it lives in the menu bar, with no Dock icon, and keeps its data in your Library folder. Each release now also ships a Mac zip next to the Synology packages. The app is not signed by Apple yet, so a copy downloaded with a browser is blocked the first time it opens. (#143)
- Menu bar panel, on Mac and Windows: server status with a colored pill, local address with a copy button, what is playing, library scans, Show Logs, Launch at Login, Restart and Quit. If the server cannot start (port in use, no access to the data folder), Caramel stays in the menu bar and says why. (#147, #155)
- New first launch in 3 steps: a slowly scrolling wall of posters, then the admin account, then your folders with the number of videos in each, and a live scan progress before Home opens. (#149)
- Posters and summaries with nothing to set up: Caramel builds come with a built-in TMDB key, like Jellyfin. Your own key in Settings is still used first if you add one. (#146)
- "Browse…" button to pick library folders. On the computer running Caramel it opens the Finder or File Explorer, elsewhere it lists the server's folders, for the admin only. (#144, #145)

### Improved

- Dark title logos are now readable on the Home banner: a dark, single-color logo is drawn in white, and colored logos stay as they are. (#141)
- Categories moved to the bottom of Collections, in a grid that wraps instead of scrolling sideways. Movies, Series and Collections now use the full width of the screen. (#142)
- The category page has its gradient back and shows five posters on wide screens. (#148)
- "Release Date" sorting groups titles by the year shown on the card, and Jellyfin apps sort by the same date they display. (#151)
- During a TMDB outage, a scan no longer waits for TMDB on every title without a release date; it tries again on the next scan. (#156)
- The top menu is always centered, whether the logo or Back is shown, and moves to a second line on phones. (#157)
- Fields filled in by the browser keep the dark theme instead of turning light blue. (#140)

### Security

- Before the first account exists, folder browsing only answers the computer running Caramel, and creating the admin account only works from that computer or a device on your home network. Neither goes through a proxy or another website. (#150, #152)

### Good to know

- The first account cannot be created over Tailscale: do it from your home Wi-Fi, Tailscale works as usual afterwards.
- Setting up from another device, for example a Synology NAS from your computer: type the folder path. Browse and the video count only work on the computer running Caramel until the admin account exists, then Browse works from Settings.
- To find posters and summaries, Caramel sends the titles of your library to TMDB, like Jellyfin does.
- The posters on the welcome wall come from TMDB, only until the first account exists.
- The menu bar panel does not show remote access or update checks yet. "Check for Updates" opens the releases page.
- Not tested on Windows yet.

## 0.3.0 Beta 2 — 2026-12-08 — Videos the browser can't play now play, AV1 and VP9 films, and a new look

When the browser can't read a film's video, Caramel now converts it on the fly, without FFmpeg. AV1 and VP9 films play without conversion, the Back button goes where you expect, and Caramel has a new look.

### New

- Fallback video conversion: when the browser can't play a film's video (DVD MPEG-2, 10-bit H.264, HEVC in Firefox, AV1 or VP9 on older devices), the web player asks Caramel to convert it to H.264 on the fly, still without FFmpeg. It is capped at 720p on a computer or an Intel NAS, and at 480p on an ARM NAS such as the DS223j, which does not convert 4K films. Only one piece of video is converted at a time, and films your browser can play are never converted. (#137)
- AV1 and VP9 films in MKV and MP4 play in the web player without conversion. When a device really can't play a video, the player now says so instead of staying black. (#135)
- A new look: new logo and icons in the web app, the menu bar, Synology Package Center and the browser tab, and a new README banner. (#138)

### Improved

- Back goes up to the page you came from: film page → player → Back → film page → Back now returns to the list instead of restarting the film. Escape in the player goes back to the film page, and the Back button looks the same everywhere. (#136)
- "TV Shows" is now called "Series" everywhere in the web app. (#136)

### Good to know

- Converting video is heavy for a small NAS: on the DS223j the encoder alone reaches about 24 frames per second at 480p, and the full conversion has not been measured there yet. Converted films are 8-bit H.264. An HDR film keeps its HDR labels after conversion and may look washed out.
- Jellyfin apps do not ask for conversion yet: only the web player does.
- Not tested yet on a TV.

## 0.3.0 Beta 1 — 2026-12-08 — Blu-ray and styled anime subtitles in the browser, and accurate series pages

The web player now shows Blu-ray image subtitles and styled ASS subtitles with their own fonts, and series pages describe the real files of their episodes.

### New

- The web player shows Blu-ray PGS subtitles and styled ASS/SSA subtitles (colours, positions, signs), using the fonts stored in the MKV file. The video is not re-encoded, and the ±0.5 s subtitle delay works with them too. If the browser cannot draw ASS subtitles, the player falls back to plain text. (#132)

### Improved

- The README now only lists what Caramel really does, with a "Not there yet" section, and no longer promises a fixed memory figure. (#131)

### Fixed

- A series page now shows the quality, sound and subtitles of its best episode file, the range of resolutions when episodes differ (for example 1080p–4K), the total size of its files and the real number of seasons and episodes. It used to show default values such as 1080p, AAC 2.0 and 0.0 GB. Each episode also shows its own resolution and length. (#130, #133)

### Good to know

- PGS and ASS subtitles have only been tried with a test file in Chromium: not yet with real Blu-ray or anime files on the NAS, in Safari or on a TV.
- The ASS subtitle engine is only loaded when you pick an ASS track, so Caramel uses no more memory when idle.

## 0.2.0 — 2026-12-08 — Caramel 0.2: accounts for the family, a home page for each of them, and sound that plays everywhere

The second stable version of Caramel. It gathers everything tested in the ten 0.2 betas: accounts for friends and family, browsing by genre, Skip Intro, previews on the progress bar, and Dolby, DTS and TrueHD sound that plays in the browser and on more TVs.

### New

- Accounts for friends and family: admins add them in Settings › Users & Family. Each account has its own Continue Watching, positions and watched badges, in the web app and in Jellyfin apps, and everyone can change their own password.
- A home banner chosen for each account that changes every day: what you are watching, the latest addition, picks from your favourite genres and one title at random.
- Categories: browse by genre and by theme (Samurai, Superheroes, True Story, Space…) from the home page, Movies and TV Shows, each card with its own poster.
- Skip Intro, Recap and Credits in the web player and in Jellyfin apps that support it, from the file's chapters, and from TheIntroDB if an admin turns it on.
- Hover the progress bar of the web player to see a preview of the film at that point.
- Subtitle files (.srt, .vtt) stored next to a film show up in the web player.
- Night Mode: an extra stereo audio track with clearer voices and loud scenes evened out, for Dolby, DTS, TrueHD, AAC and most other sound formats.
- DTS, DTS-HD MA, DTS:X, TrueHD and Atmos films play with sound in the web player, and on Apple TV and smart TVs that cannot play them directly.
- Dolby Atmos and HDR10+ badges on film pages. HDR10+ films play as Dolby Vision on screens that only support Dolby Vision, and Dolby Vision films play as clean HDR10 on screens without it.
- Jellyfin apps see Caramel as a Jellyfin 12.4 server, while Infuse and older apps keep working as before.

### Improved

- Safer sign-in: your library always requires an account, and repeated wrong passwords pause sign-in for a while.
- Faster on the NAS: grouped database queries, compressed web pages, faster image resizing, the disk woken up before playback, and a read-ahead buffer for 4K.
- Search covers your whole library instead of the first 100 titles.

### Fixed

- Episodes of a series play with their own audio and subtitle tracks in the web player.
- Dolby Vision Profile 7 films no longer restart in a loop in Jellyfin for Android TV, and no longer show tinted bars.

### Good to know

- The first start of this version refreshes genres, Atmos and HDR10+ details for your whole library in the background. Your watch history is kept.
- Not tested yet on every TV: Infuse and Swiftfin with the Jellyfin 12.4 version number, and HDR10+ to Dolby Vision on LG TVs, still need a real-device check.
- Blu-ray PGS and ASS subtitles are read by the server but not shown in the player yet.

## 0.2.0 Beta 10 — 2026-12-08 — Newer Jellyfin apps, Night Mode for every sound, and Skip Intro without going online

Caramel now talks to Jellyfin apps like a Jellyfin 12.4 server, Night Mode and DTS/TrueHD reach Apple TV and smart TVs, and TheIntroDB is only asked when you turn it on.

### New

- Jellyfin apps now see Caramel as a Jellyfin 12.4 server. Recent apps such as Streamyfin can filter your library by audio and subtitle language. Infuse and older apps keep working as before. (#124)
- Night Mode now works with AAC sound in 5.1 and 7.1, not just stereo. (#127)
- Apple TV, Safari, Samsung, LG and Roku apps that cannot play Opus now receive Night Mode and converted DTS/TrueHD sound as AAC, so they are no longer silent. (#127)
- Films with DTS or TrueHD sound in an MP4 file are no longer silent in the web player. (#125)

### Improved

- Skip Intro: TheIntroDB is now off by default. Caramel uses the file's chapters, and only asks TheIntroDB when an admin turns it on in Settings › Playback. When the chapters already mark both the intro and the credits, it does not ask at all. (#125)
- Progress bar previews use less of the NAS: one preview is made at a time, and the preview cache is capped at 256 MB, oldest films first. (#125)
- In the web player, the preview image no longer reloads at every step while you drag along the progress bar, and seeking back into a recap after an intro no longer skips it again. (#125)
- The navigation buttons at the top of the web app have a stronger frosted-glass blur, which also works in Safari. (#126)

### Good to know

- Infuse and Swiftfin have not been tried yet on a real device with the Jellyfin 12.4 version number.
- Not tested yet on a TV.

## 0.2.0 Beta 9 — 2026-12-07 — A home page picked for each account, and a different poster on every category

The big banner at the top of the home page now changes every day and follows what each person watches, and category cards no longer repeat the same poster.

### New

- The banner at the top of the home page is now chosen for each account and changes every day: what you are watching, the latest addition you have not seen, picks from the genres you watch most, and one title at random. It never shows two titles from the same main genre, and stays the same for the whole day. A new account with no history gets the best-rated titles it has not seen. (#122)

### Improved

- Each category card now shows its own poster: the same film no longer appears on several cards. (#121)
- The film logo in the home banner is bigger, and the "Movie · year · length" line above it is gone. (#122)

### Good to know

- The "New" slide of the banner can still show a series when you finished one episode but have not started the next.
- Not tested yet on a TV.

## 0.2.0 Beta 8 — 2026-12-07 — Skip Intro, DTS and TrueHD in the browser, and previews on the progress bar

Skip intros and credits, hear DTS and TrueHD films in the web player, see a frame when you hover the progress bar, and use subtitle files stored next to your films.

### New

- Skip Intro, Recap, Credits and Preview: a button appears at the right moment in the web player, and Jellyfin apps that read media segments show it too. Caramel uses the file's chapters, then TheIntroDB, a free service that only receives the TMDB id (plus season and episode numbers for a series). Admins can turn TheIntroDB off in Settings › Playback. "Automatically skip intros" now works and is remembered. (#117)
- Films whose only sound is DTS, DTS-HD MA, DTS:X, TrueHD or TrueHD Atmos are no longer silent in the web player: the sound is converted to 5.1 on the fly. (#115)
- Hover the progress bar in the web player to see a preview of the film at that point. (#118)
- Subtitle files (.srt, .vtt) stored next to a film or in a Subs folder show up in the web player, with their language and "forced" flag read from the file name. (#116)
- Categories now include themes such as Samurai, Superheroes, True Story, Space, Dystopia and Anime. (#114)
- Caramel's server can now read Blu-ray PGS subtitles, raw ASS subtitles and the fonts embedded in MKV files. Showing them in the web player and in apps comes in a later version. (#113)

### Improved

- Series are sorted into the right genres: a show tagged "Sci-Fi & Fantasy" or "Action & Adventure" by TMDB now keeps only the half that fits, so The Boys is no longer under Fantasy. (#114)
- Night Mode now also works with AAC (stereo), FLAC, MP3, Vorbis, PCM and Opus sound, not just Dolby Digital. (#112)
- Posters and backdrops are resized faster on the NAS. (#111)

### Good to know

- The first time this version starts, Caramel looks up every film and series on TMDB once more to refresh genres and themes, in the background.
- Preview images are kept on the NAS disk and not cleaned up yet (about 720 small images per 2-hour film).
- Not tested yet with real Blu-ray files, nor on a TV.

## 0.2.0 Beta 7 — 2026-12-07 — Night Mode audio, DTS on more devices and cleaner Dolby Vision

Watch late at night without waking the house, play DTS-HD and DTS:X films on devices that only know plain DTS, and get a clean picture on HDR10 screens.

### New

- Night Mode: films and shows with Dolby Digital or Dolby Digital Plus sound get an extra audio track, named after its language code, for example "ENG — Mode Nuit (2.0)". It mixes down to stereo, makes voices clearer and evens out loud scenes. Pick it like any other audio track; the picture is not touched. (#108)
- DTS-HD MA and DTS:X films now play on devices that support plain DTS but not DTS-HD: Caramel sends them the 5.1 DTS core of the track instead. Devices that handle DTS-HD keep the full track. (#107)
- Dolby Vision films with an HDR10 base play as clean HDR10 on screens that support HDR10 but not Dolby Vision. (#105)

### Improved

- Opening a film or episode page wakes the NAS disk in advance, so playback starts sooner when the disk was asleep. (#106)
- MKV files added or changed from now on open and seek faster, because Caramel remembers where each part of the file is. (#106)
- Smoother playback of high-bitrate 4K films thanks to a small read-ahead buffer. (#106)

### Fixed

- Converting Dolby Vision Profile 7 to 8.1 no longer leaves grey or tinted bars above and below the picture. (#105)

### Good to know

- Night Mode tracks are shown for every account. There is no switch in the app to hide them yet.
- None of these changes has been tried on a real TV or AV receiver yet.

## 0.2.0 Beta 6 — 2026-12-07 — Browse by genre, Dolby Atmos badges and HDR10+ on Dolby Vision screens

Find films and shows by genre, see which ones have Dolby Atmos or HDR10+, and play HDR10+ films on screens that only know Dolby Vision.

### New

- Categories: browse your films and shows by genre from the home page, from the bottom of Movies and TV Shows, and on a page per genre with All / Movies / TV Shows / Unwatched tabs and sorting. Genres also appear in Infuse and other Jellyfin apps. (#99)
- Films with Dolby Atmos or HDR10+ now show it on their page and in Jellyfin apps, and Atmos is kept when Caramel streams over HLS. (#101)
- HDR10+ films play as Dolby Vision 8.1 on devices that accept Dolby Vision but not HDR10+. The picture is never re-encoded; every other device keeps playing the file directly. (#102)

### Improved

- Posters and category cards have smooth squircle corners. (#99)

### Fixed

- Dolby Vision Profile 7 films no longer restart in a loop in Jellyfin for Android TV. (#98)
- The web player plays the episode you picked, with its own audio and subtitle tracks, and saves your position on that episode instead of the show. (#100)

### Good to know

- The first time this version starts, Caramel reads your library once more to find Atmos and HDR10+, and fetches genres for titles already there, in the background. Your posters, details and watch history are kept.
- HDR10+ to Dolby Vision does not kick in on LG TVs yet, because the Jellyfin app on webOS says it supports HDR10+.

## 0.2.0 Beta 5 — 2026-12-07 — Caramel 0.2.0 Beta 5

Release 0.2.0 Beta 5 of Caramel.

### New

- Auto-remux Dolby Vision Profile 7 MKVs to 8.1 HLS when DeviceProfile excludes DOVIWithEL (#95)

### Fixed

- Multi-client compat (DirectStream, routes, A-Z/Years filters, HTTPS LocalAddress) (#94)

## 0.2.0 Beta 4 — 2026-12-07 — Caramel 0.2.0 Beta 4

Release 0.2.0 Beta 4 of Caramel.

### Fixed

- Sign per-item stream ticket in PlaybackInfo ETag for Android TV and Wholphin (#92)
- Portal episode actions menu to body so horizontal rail never clips it (#91)

## 0.2.0 Beta 3 — 2026-12-07 — Caramel 0.2.0 Beta 3

Release 0.2.0 Beta 3 of Caramel.

### Improved

- Batch SQL hydration for REST and Jellyfin endpoints (CAR-78) (#89)
- Code-split routes/hls.js/mockData and cache MKV text subtitles (CAR-80) (#88)
- Offload WebP to spawn_blocking, O(E) episode thumbs, skip idle catalog load (CAR-79) (#87)
- Indexed FTS5 triggers on text columns only and gzip compression (CAR-77) (#84)

### Fixed

- Keep player tracks on progress save, lazy FTS5 search, lift 100-item catalog cap (#85)

## 0.2.0 Beta 2 — 2026-12-07 — Safer sign-in, ready to open Caramel to your friends

Sign-in is hardened so Caramel can be reached from outside your home without putting your NAS at risk.

### Fixed

- A flood of sign-in attempts with random names can no longer use up the NAS memory: Caramel checks at most 4 passwords at the same time and asks the others to try again a moment later. (#82)
- Changing a password while someone is signing in with the old one no longer leaves them a valid session. (#82)
- Very long usernames sent to the sign-in page no longer take up memory. (#82)
- Sign-in protection now recognises home-network addresses correctly when Caramel listens on IPv6 as well. (#82)
- In Settings › Users & Family, the add and edit dialogs keep the keyboard focus, close with Escape and work with screen readers. (#82)

## 0.2.0 Beta 1 — 2026-12-07 — Accounts for friends and family, and sign-in required everywhere

Give each person their own account, with their own history, and get Caramel ready to be reached from outside your home.

### New

- Admins can add accounts for friends and family in Settings › Users & Family: name, username, password and role (Member or Admin), then change a password or remove an account later. (#78)
- Each account keeps its own Continue Watching, resume positions and watched badges, in the web app and in Infuse or other Jellyfin apps. (#78)
- Everyone can change their own password in Settings › Account. Members only see the settings that concern them. (#78)

### Improved

- Your library, streams and artwork now always require a signed-in account, and only admins can change libraries and metadata settings. (#78)
- Changing a password signs out every other session of that account, and a removed account is signed out at once. (#78)
- After 5 wrong passwords in 15 minutes, sign-in is paused with a clear message, in the web app and in Jellyfin apps. On your home network the owner is never locked out. (#78)
- The sign-in screen no longer shows the admin's name. (#78)
- On the home page, each Collections card is exactly as wide as two posters and the row scrolls like the others, instead of stretching across the screen. (#79)

## 0.1.0 — 2026-12-07 — Caramel 0.1: your movies and shows, from your NAS to every screen

The first stable version of Caramel: a light media server that scans your library, plays your files as they are, and works with Infuse and other Jellyfin apps. It gathers everything tested in the thirteen betas.

### New

- Add your movie and show folders: Caramel scans them quickly, recognizes titles, seasons and episodes from file names, and notices files you add, rename or delete. It reads MKV and MP4 details (resolution, codecs, audio and subtitle tracks, HDR) on its own, with no extra software.
- Titles, descriptions, posters, title logos, cast photos and episode images come from your local .nfo files first, then from TMDB, cached on your server.
- A cinema-style web app: a home banner that skips what you have already seen, Continue Watching, a Discover row of your best rated unwatched titles, collections, sorting by release date, fast search, and a "watched" badge on posters.
- Direct Play streams files exactly as they are. MKV files play in the browser over HLS without re-encoding, Dolby Vision Profile 7 is converted on the fly to Profile 8.1, and Dolby Digital (Plus) sound is converted so it plays in Chrome, in 5.1.
- The web player shows text subtitles named by language, saves your position every 15 seconds, and resumes where you stopped.
- Infuse, Swiftfin and other Jellyfin apps can sign in, browse your library and play your files directly. Caramel answers them like a real Jellyfin 10.11 server, and watched status and positions are shared with the web app.
- A native Synology DSM 7 package, with updates in Package Center from caramel.video/synology. On the NAS, Caramel keeps its own log file, which admins can read from Caramel.
- User accounts with password sign-in, and no data sent anywhere: Caramel has zero telemetry.

## 0.1.0 Beta 13 — 2026-12-07 — A home page that suggests what you haven't seen, and no more duplicate movies

The big banner and a new Discover row now skip titles you have already watched, and a movie renamed by TMDB no longer shows up twice.

### New

- The big banner at the top of the home page no longer shows movies you have finished or shows whose episodes you have all watched. Titles you are in the middle of still come first. (#71)
- "Recently Added" becomes "Discover": movies and shows mixed together, chosen from your whole library, best rated first, without the ones you have seen. It updates as soon as you mark a title watched or unwatched. "New Movies" and "New TV Shows" stay sorted by date added. (#71, #72)

### Fixed

- A movie or show that TMDB renamed (for example "Avatar Fire And Ash" becoming "Avatar: Fire and Ash") no longer appears twice after a new scan, and the empty duplicate left by earlier versions is removed at the next scan. (#73)

## 0.1.0 Beta 12 — 2026-12-06 — A "watched" badge on posters, and Continue Watching keeps your place

Posters show a check mark once you have seen a title, and a movie stopped in Infuse now shows up in Continue Watching.

### New

- A black circle with a white check mark appears on the poster of every movie or episode you have watched, and on a show once all its episodes are watched. Titles marked as watched from Infuse count too. (#67)

### Fixed

- Starting a movie no longer erases the position you stopped at, so a title stopped in Infuse now appears in Continue Watching. As on Jellyfin, a title stopped in its first 5% is not kept. (#68)

## 0.1.0 Beta 11 — 2026-12-06 — Infuse gets past sign-in, and the log can be read from Caramel

Infuse on Apple TV no longer stops with "An error occurred" right after signing in. Admins can also read Caramel's log without opening DSM.

### New

- Admins can read the end of Caramel's log file from Caramel itself, without logging in to DSM. (#64)

### Fixed

- Infuse no longer shows "An error occurred" after signing in: Caramel now answers its request for library grouping options, as a real Jellyfin server does. (#64)
- Jellyfin apps get an empty answer instead of "not found" for pages Caramel has no content for yet, such as Live TV, trailers or years, checked against a real Jellyfin 10.11 server. (#64)

## 0.1.0 Beta 10 — 2026-12-06 — Subtitles in the web player, a closer match to Jellyfin, a log file on the NAS

Text subtitles now show in the web player. Caramel answers Jellyfin apps the way a real Jellyfin server does, and on a Synology it keeps a log file you can read when something goes wrong.

### New

- Text subtitles (SRT, ASS/SSA, WebVTT and MP4 subtitles) are shown in the web player, and the sync buttons shift them. Picture subtitles (PGS, VobSub) are marked as not shown in the browser. (#56)
- On a Synology NAS, Caramel writes its own log file, capped at 10 MB with two older copies kept. It records each request and each playback start, so you can see what an app asked for. (#59)

### Improved

- Jellyfin apps get the same answers as from a real Jellyfin 10.11 server, checked call by call against one: more of the pages they ask for are available, and an unknown request gets a clear "not found" instead of a web page. (#60)

## 0.1.0 Beta 9 — 2026-12-06 — Resume where you stopped, Dolby MP4 sound in Chrome, Infuse sign-in

Resume now starts the movie where you left it. MP4 files with Dolby sound play with sound in Chrome, and Infuse can sign in to Caramel again.

### New

- Movies and TV Shows can be sorted by release date, newest first, using the real release day instead of only the year. (#51)

### Improved

- Subtitle tracks are named by their language, such as "English" or "Français", with "Forced" when it applies, instead of a technical codec name. (#52)
- Automatic collections are only shown once your library holds at least two films from them. (#53)

### Fixed

- Resume starts at the saved position, and your position is saved every 15 seconds, on pause and when you leave the player. (#52)
- MP4 files with Dolby Digital or Dolby Digital Plus sound now play with sound in Chrome. (#52)
- The "Skip Intro" button no longer appears at the wrong moment. (#52)
- Infuse no longer reports a wrong username or password when signing in to Caramel. (#54)

## 0.1.0 Beta 8 — 2026-12-06 — Seeking works again, and Mark as watched is saved

Clicking on the timeline now jumps to that moment instead of restarting the movie. Mark as watched and Mark as unwatched are now saved on your server.

### Improved

- When Dolby sound is converted for your browser, the player now says "Audio → Opus" instead of "Direct Play". (#48)

### Fixed

- Clicking on the timeline no longer restarts the movie from the beginning. (#48)
- The movie tagline no longer appears over the video as if it were a frozen subtitle. (#48)
- Mark as watched and Mark as unwatched are now saved on the server, for a movie, a whole series, a season or one episode, and stay after a reload. (#47)

## 0.1.0 Beta 7 — 2026-12-06 — Dolby sound in Chrome, actor photos and episode images

Movies with Dolby Digital sound now play with sound in Chrome, and 5.1 tracks stay in 5.1. Movie pages show the cast with their photos, and each episode gets its own image.

### New

- Movie pages show the cast in a scrolling row with each actor's photo. (#40)
- Each episode shows its own image, from a local thumbnail next to the file or from TMDB, instead of the series backdrop. (#42)

### Improved

- The movie page title block is centred in the header. (#40)
- Title logos in the home carousel are bigger. (#41)

### Fixed

- Movies with Dolby Digital (AC-3) or Dolby Digital Plus (E-AC-3) sound now play with sound in Chrome. (#39)
- 5.1 Dolby tracks are no longer shown as stereo when streamed. (#39)

## 0.1.0 Beta 6 — 2026-12-06 — Infuse and Swiftfin support, new home carousel

You can now browse and play your Caramel library from Jellyfin apps such as Infuse and Swiftfin. The home screen shows a carousel of five titles, and movie pages open again.

### New

- Jellyfin apps such as Infuse and Swiftfin can connect to Caramel, browse your library and play your files directly. (#32)
- The top of the home screen now rotates through five titles: what you are watching first, then your latest additions. (#33)

### Fixed

- Opening a movie page with cast and crew information no longer shows an error. (#34)

## 0.1.0 Beta 5 — 2026-12-06 — Sign-in screen and smoother HEVC playback

This beta adds a sign-in screen to the web app, plays HEVC streams without glitches, and picks the version of a movie you can actually hear. Caramel now also appears in Synology Package Center.

### New

- The web app now has a sign-in screen and a sign-out button, and saving your TMDB key no longer fails. (#28)

### Fixed

- HEVC movies streamed as HLS no longer show glitches between segments. (#27)
- When a movie has several versions, Caramel plays the one whose video and sound can be streamed, for example an MP4 with AAC sound instead of an MKV with DTS that would play silent. (#27, #31)
- After your session expires or you sign in with another account, data from the previous account is no longer shown. (#31)
- The Collections screen only shows the collections that exist on your server, and an unknown collection link now says so. (#30)
- Caramel now appears in Synology DSM Package Center. (#26)

## 0.1.0 Beta 4 — 2026-12-05 — Title logos from TMDB and a cleaner Web UI

Movies and shows can now display their official title logo, fetched from TMDB, and the Web interface has been polished. Installing on Synology through Package Center is also more reliable.

### New

- Movies and shows now display their official title logo from TMDB in the Web interface.

### Improved

- The Web interface has been visually polished.

### Fixed

- Caramel now appears and installs correctly from Synology DSM 7 Package Center.

## 0.1.0 Beta 3 — 2026-12-05 — Synology package, TMDB metadata and a redesigned web app

Caramel now installs natively on Synology DSM 7 through Package Center, fills your library with TMDB posters and details, and plays MKV files directly in the browser. The web app has also been fully redesigned.

### New

- Install Caramel as a native Synology DSM 7 package, and get updates in Package Center by adding caramel.video/synology as a package source.
- Your library now pulls titles, descriptions, posters and artwork from TMDB, and you can set up TMDB in the settings.
- MKV files now play in the browser over HLS, with no full transcode.

### Improved

- The web app has a complete redesign, with a cleaner and more consistent interface across all screens.

## 0.1.0 Beta 2 — 2026-12-04 — Instant MKV playback, Dolby Vision, metadata, menu bar

This beta lets you play MKV files directly in the browser and on Apple devices without re-encoding, makes Dolby Vision Profile 7 files playable, enriches your library with posters and details, and adds a menu bar mode on macOS.

### New

- MKV files now play directly as HLS streams in the browser and on Apple TV, converted on the fly with no re-encoding and no loss of quality.
- Dolby Vision Profile 7 files (common on UHD Blu-ray rips) are converted on the fly to Profile 8.1, so they play on devices that don't support Profile 7.
- Your library now shows titles, descriptions and artwork, read from your local .nfo files first and completed from TMDB, with images cached locally for faster browsing.
- Caramel can run from the macOS menu bar or the system tray, so the server stays out of your way while it runs.

## 0.1.0 Beta 1 — 2026-12-04 — First beta: scan, browse and play your library

Caramel's first public beta brings the essentials of a self-hosted media server in a single standalone app: it scans your movie and show folders, organizes them, and plays them in your browser with no conversion.

### New

- Add your movie and show folders and Caramel scans them quickly, picks up only what changed on later scans, and automatically notices files you add, rename or delete.
- Titles, years, seasons and episodes are recognized straight from your file names.
- Caramel reads the details of your MKV and MP4 files (resolution, codecs, audio and subtitle tracks, HDR) on its own, with no extra software to install.
- Direct Play streams your files exactly as they are, with instant seeking and no transcoding.
- A new cinema-style web interface lets you browse your library and watch from any browser.
- Fast search across your whole library.
- User accounts with password sign-in protect access to your server.
- The caramel.video website is live, with a first presentation of the project.
