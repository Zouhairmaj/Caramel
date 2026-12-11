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
