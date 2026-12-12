# Security policy

## Supported versions

| Version | Supported |
| :--- | :--- |
| Latest stable release (`main`) | Yes |
| Latest beta (`beta`) | Yes |
| Older releases | No: please update first |

## Reporting a vulnerability

Please **do not open a public issue** for a security problem.

Report it privately through GitHub: open the [Security tab](https://github.com/Zouhairmaj/caramel/security) and click **Report a vulnerability**. Include the version, the steps to reproduce it and the impact you expect.

You can expect a first answer within 7 days. Once a fix is released, the advisory is published with credit to you, unless you prefer to stay anonymous.

## Verifying a download

From 0.4.0-beta.4 on, each release carries:

- `SHA256SUMS`: the SHA-256 of every release file except the checksum and signature files (`sha256sum -c SHA256SUMS --ignore-missing`);
- a GitHub build provenance attestation for the Synology `.spk` files, the Linux downloads (`caramel-<version>-linux-<arch>.tar.gz`) and the Mac zip, which proves the file was built by this repository's workflows from the tagged commit: `gh attestation verify <file> --repo Zouhairmaj/caramel`. A published Docker image carries one too: `gh attestation verify oci://ghcr.io/zouhairmaj/caramel:<version> --repo Zouhairmaj/caramel`;
- `caramel-<version>-sbom.cdx.json`: the CycloneDX list of every crate inside the server, for every target system.

## Scope

Caramel is a self-hosted media server, often reachable from the internet. Reports about these areas are especially welcome:

- authentication, sessions and account permissions (including the Jellyfin-compatible API);
- path traversal or reading files outside the media libraries;
- parsing of untrusted media files (MKV, MP4, subtitles, fonts);
- the update mechanism of the Mac app (Ed25519-signed checksums).

Caramel sends no telemetry. A report showing user data leaving the server is treated as a vulnerability.

## Known limits

These are deliberate choices, not oversights. A report that only restates one of them will be closed with a link to this section; a way around the stated condition is a vulnerability.

- **Plain HTTP on the home network.** Caramel listens on HTTP, like other self-hosted media servers, and the Synology launcher opens that address. Passwords and sessions are not encrypted between the browser and the server on that network. For access from outside, put Caramel behind HTTPS (Tailscale, or a reverse proxy with a certificate).
- **Jellyfin artwork needs no sign-in.** `/Items/{id}/Images/...` answers without a token, as a Jellyfin server does, because Jellyfin apps load posters that way. An image can only be fetched by someone who already knows the item's random identifier. The other routes that answer without a session are the ones a Jellyfin app calls before it signs in: sign-in itself (password and Quick Connect), and server details such as `/System/Info/Public`, `/System/Ping`, the time and branding, which name the server but list no library or account. A few more answer without a session with a fixed reply that holds no data (for example an empty list, or "204 No Content" for calls Caramel ignores, sign-out of a Jellyfin app included), so that apps do not stop on an error. Video playback URLs (the stream, its HLS playlists and segments, and subtitle files) accept, instead of the session token, a signed stream ticket for that one item, or the play session id that carries it. The ticket is issued from a session, lasts 12 hours, and stops working when the account's password changes or the account is deleted. Every route that returns library or account data needs a session.
- **Whoever can write to a library folder is trusted.** Caramel reads what the folders contain with its own rights. A person with write access to a library folder can already make Caramel serve what they put there, including a symbolic link to another file Caramel can read, or swap a file between two reads. Give write access to library folders only to people you would give the files to.
- **Media files are parsed with limits, not in a sandbox.** Caramel limits what a single file can make it allocate or compute, is still tightening those limits, and treats a crash or runaway memory use caused by a crafted file as a bug to fix. It does not isolate parsing in a separate process.
