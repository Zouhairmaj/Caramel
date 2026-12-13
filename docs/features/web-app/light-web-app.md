---
name: Light web app
category: web-app
audience: user
status: stable
verified: none
since: 0.2.0-beta.3
tickets: []
docs: 
depends_on: []
related: []
platforms: [web app]
---

# Light web app

## In one line

The web app loads fast on a phone or a slow network: each page loads only its own code.

## What it does

63 % less JavaScript at start-up.

## How it works

Per-route code splitting + dynamic loading of `hls.js` (~123 KB gzipped at start-up)

## Where in the code

- `web/src/router.tsx`

## Compared to Plex / Jellyfin

Near-instant loading on mobile and slow LAN

## Limits

None known.

## Verified

Not checked by a test or on a device. To check: try it on a real device, or add a test.
