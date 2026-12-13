---
name: feature-catalog
description: Catalog every feature of an application, user-facing and internal (not tooling or CI), as a FEATURES.md index plus one page per feature. Use when generating the catalog for an existing app, when a PR adds, changes or removes an app feature, or when reviewing such a PR.
---

> **Caramel note** (takes precedence over the rest of this file)
>
> - **`CLAUDE.md` wins** over everything below (§3, rule 10).
> - Caramel's catalog is `docs/FEATURES.md` with its pages in `docs/features/<category>/`, not at the root: the
>   README, the site and the public agent skill on caramel.video link to that path.
> - Caramel fields: `platforms` in every page (and a *Platforms* column), and for `audience: user` pages a
>   *Compared to Plex / Jellyfin* section ("Not compared yet." rather than a guess).
> - `verified: device` means tried on real hardware: ZouNAS (DS223j), the owner's Mac, a real TV or phone app.
>   A `broken` feature gets a Linear ticket (team "Caramel Dev") in the current project's next beta milestone.

# Feature catalog

Agents ship fast. After a few weeks nobody can say, in one place, everything the app does, inside and out,
which parts are stable, and what each one really does. The catalog is that place, and it feeds the web site, the docs, the release
notes, comparison pages and the context of a new agent without anyone digging through commits.

There are two cases, and this skill covers both:

1. **Generating the catalog** once from a project that already exists (section 6).
2. **Keeping it true**: the agent working on a feature creates or completes its page and its row in the same PR
   (section 7).

```mermaid
flowchart LR
    PR["PR that adds, changes<br/>or removes a feature"] --> F["Feature page<br/>features/&lt;category&gt;/&lt;feature&gt;.md"]
    PR --> I["Index line<br/>FEATURES.md"]
    F --> R["Review checks<br/>both match the code"]
    I --> R
    R --> U["Used by: site, docs,<br/>release notes, agents"]
```

## 1. Two levels, both required from day one

| File | What it holds | Who reads it |
| --- | --- | --- |
| `FEATURES.md` | **Every** feature, one table row each, grouped in sections by category | Someone who wants the whole picture in two minutes |
| `features/<category>/<feature>.md` | One page per feature: what it does, how it works, where it lives in the code, its limits | Someone who writes the site, the docs or a release note, or an agent about to change it |

A row without its page, or a page without its row, is a mistake the review catches. The page is not optional:
writing it at the same time as the row is what makes the catalog worth trusting.

Default location: the repository root. If the project already keeps its documentation in a folder (`docs/`),
put both there (`docs/FEATURES.md`, `docs/features/…`) and write the path in the project's `CLAUDE.md` /
`AGENTS.md`. Move an existing file only if nothing links to it, or update every link in the same PR.

## 2. Scope: everything the app does, visible or inside

The catalog lists **everything the application itself does** when it runs, not only what a user sees. A feature
is anything someone could ask "does the app do X, and how?" about:

| `audience` | What it covers | Examples |
| --- | --- | --- |
| `user` | What a person using the app sees or relies on | a screen, a setting, a file format, an install method, an integration with another app |
| `internal` | What runs inside the app to make that work or keep it safe, invisible to users | the engine (parsers, caches, queues, background jobs), the APIs it serves, its data model and migrations, its security guards (sessions, rate limits, path checks), its own update and signature checks, its configuration |

**Not features of the app**, so not in the catalog: how the project is built and run around the app, such as
tooling, CI checks, review gates, release and deploy pipelines, test harnesses, benchmarks, the project's web
site, and its documentation. They are documented where they live (`CLAUDE.md`, `CONTRIBUTING.md`, a `docs/` page
of their own). A refactor with no new behaviour, a renamed variable or a dependency bump is not a feature either.
The test: if it is not in what the user installs and runs, it is not in the catalog.

## 3. Categories: two families

- **User categories** (`audience: user`), named by what the user does: "Playback", "Accounts & sharing",
  "Install & updates". Not by crate or package name. A feature that touches three modules still lives in one
  category: the one where a user would look for it.
- **Internal categories** (`audience: internal`), named by the part of the app a developer works on: "Engine",
  "APIs", "Data", "Security", "Background jobs". Here a code area is the right name.

`FEATURES.md` shows the user categories first, then the internal ones under a heading "Inside <Product>", so a
reader who only wants the product stops before the internals. Pick 5 to 10 categories per family. Folder names
are short kebab-case English words (`playback/`, `engine/`, `security/`). Add a category when one has more than
about 15 features and splits naturally; never create one for a single feature.

Name feature files after the feature, not the ticket: `features/playback/dolby-vision-profile-7.md`, not
`features/playback/car-36.md`.

## 4. `FEATURES.md`

```markdown
# <Product> features

Everything <Product> does today, one line per feature. Each name links to its detailed page.
Status: **stable** (in a stable release), **beta** (in a pre-release or on the integration branch only),
**broken** (in the app but does not work as shown), **planned** (not in the code yet).
Verified: **device** (tried on real hardware), **tests** (automated tests only), **none** (not checked).
Last checked against the code: <date> (<branch>@<short sha>).

## <User category title>

<One or two sentences: what this category covers, for a user.>

| Feature | In one line | Status | Verified | Since |
| --- | --- | --- | --- | --- |
| [<Feature name>](features/<category>/<feature>.md) | <What the user gets, in one sentence> | stable | device | 1.2.0 |

# Inside <Product>

## <Internal category title>

<What this part of the project does.>

| Feature | In one line | Status | Verified | Since |
| --- | --- | --- | --- | --- |
| [<Feature name>](features/<category>/<feature>.md) | <What it guarantees or makes possible> | stable | tests | 1.0.0 |
```

Rules:

- **Every** feature of the app has a row, user or internal, including small ones (a setting, a badge, a cache, a
  rate limit).
- *In one line* says what it gives, in plain words, without file names: for a user feature, what the user gets
  (the line the site or a release note can reuse as is); for an internal one, what it guarantees or makes
  possible ("A file that disappears during a scan never deletes its watch history").
- *Since* is the first version (pre-release included) that shipped it, as written in the release notes.
  Unknown? Find it with `git log -S` or the tag that first contains the commit; never guess.
- Order rows inside a section from most to least important for a user.
- A project may add columns that matter to it (`Platforms`, `Plan`), declared once in the header and filled on
  every row.

## 5. Feature page

```markdown
---
name: <Feature name, same as in FEATURES.md>
category: <category folder>
audience: user | internal
status: stable | beta | broken | planned
verified: device | tests | none
since: <version, or empty for planned>
tickets: [<IDS-1>, <IDS-2>]
depends_on: [<feature-slug>, …]
related: [<feature-slug>, …]
docs: <link to the public docs page, or empty>
<project fields, declared once in the project's CLAUDE.md / AGENTS.md>
---

# <Feature name>

## In one line

<Same sentence as in FEATURES.md.>

## What it does

<user: what they see, where, when it happens, what they need. internal: what it does, when it runs, what
relies on it. Short paragraphs or a list.>

## How it works

<For a developer or an agent: the main steps, the settings and environment variables, the formats or protocols
involved, the measurements and their conditions.>

## Where in the code

- `path/to/folder/` or `path/to/file.ext`: <what this part does> (entry point: `function_or_module_name`)
- Tests: `path/to/test_file.ext` (`test_name`, when one test matters most)
- Settings / environment: `SETTING_NAME`, <screen › tab>

## Limits

<What it does not do, what was not tried on real hardware, known bugs, the conditions where it falls back.
"None known" is allowed only after looking.>

## Verified

<device: which device, app and version, and when. tests: which tests. none: what would be needed to check it.>
```

- **Status, honestly.** `broken` means the app shows it or claims it, but it does not work: a button whose
  handler only closes a menu, a setting that is never read, a feature a bug has stopped. A `broken` feature always
  has a ticket to fix it (or to remove it); if the tracker refuses a new ticket, attach it to the closest open one
  and say so. It is never `stable` because it is on screen.
- **Verified: how sure we are.** `device` only when someone tried it on real hardware or a real third-party app
  (say which, and when, under *Verified*); `tests` when automated tests cover it; `none` otherwise. A test with a
  synthetic file is `tests`, not `device`. When a later change touches the feature, the level drops back to
  `tests` (or `none`) until it is tried again.
- **Links between features.** `depends_on` lists the features this one cannot work without (a user feature
  usually depends on internal ones); `related` lists features a reader should also look at. Use the slugs of other
  pages. Before changing a feature, read the pages that depend on it: they say what may break.
- **Only verified facts.** Every claim comes from the code, a test, a release note or a measurement, and the
  page says which. Not tried on a real device? Write it under *Limits*. A number without its conditions (machine,
  file, build) is not written.
- **Where in the code, without line numbers.** List the main files or folders, the entry functions or modules
  by name, and the tests. Line numbers go stale with the next commit; names can be searched. The review checks
  that every path still exists.
- **Same words everywhere.** Use the product's names for things as the interface shows them.
- Keep a page under about 150 lines. If it grows past that, it is probably two features.

## 6. Case 1: generating the catalog from an existing project

Use this once, when a project has code but no catalog (or an old, partial list).

1. **Inventory the sources**: the user interface (every screen, menu, button and setting), the APIs, the
   application's code tree (each package and module: what does it do?), its data model and migrations, its
   configuration, the release notes and changelog, the tracker's done tickets, the public
   docs, the README, any older feature list.
   The code wins when they disagree.
2. **Draft the categories** (section 3) and put every feature found in one of them.
3. **Check each feature in the code** before writing its row: find where it lives, whether it is wired up, and
   in which version it shipped, and how it was verified. Drawn but not wired (a button whose handler only closes a
   menu, a setting that is never read) means `broken`, with a ticket. Fill `depends_on` and `related`.
4. **Write the pages**, then the index. Migrate an older feature list into the new pages so nothing is lost,
   then replace it (or turn it into a link) and update every link to it.
5. **Add the upkeep rules** of case 2 to the project's agent rules, PR template and review checklist.
6. **Report** to the owner what surprised you: features no doc mentions, controls that do nothing, claims in the
   docs that the code does not back.

## 7. Case 2: the agent working on a feature

Every agent that adds, changes or removes a feature of the app, user or internal, owns its catalog entry, in the same PR. The
catalog is only useful if it never lags behind the code.

```mermaid
flowchart LR
    S["Start: read the page<br/>(or create it, status planned)"] --> W["Work: note decisions,<br/>files, limits found"]
    W --> P["Before the PR: page and<br/>row match the code"]
    P --> R["Review: catalog<br/>checked with the diff"]
    R --> L["Release: status and<br/>Since updated"]
```

1. **At the start**, read the feature's page: it is the quickest summary of what exists and what is known to be
   missing. A new feature gets its page right away, with `status: planned`, so other agents see it is in progress.
2. **While working**, fill the page as you learn: *Where in the code* (files, entry functions, tests), the
   settings, and every limit you meet (a device you could not try, a format left out, a fallback).
3. **Before opening the PR**, make the page and the row match the code of the PR: *In one line*, *What it does*,
   *How it works*, *Where in the code*, *Limits*, *Verified*, `depends_on`, `related`, `status: beta` once it merges into the integration branch, `since:` the next
   pre-release. A change updates the parts it touches; a removal deletes both and the release note says so.
4. **The review checks it**: the reviewer compares the diff with the catalog. A visible change without a catalog
   change, a row without a page, or a page that says more than the code does, is a requested change.
5. **After a real-device test**, whoever ran it sets `verified: device` and writes what was tried under
   *Verified*. A bug found there turns the feature `broken` (with a ticket) until it is fixed.
6. **At each release**, whoever runs it updates the catalog in the release PR (the `release-flow` skill calls this
   step):
   - **Pre-release**: every feature the release carries gets `status: beta` and `since:` the real version just
     published (replace a guessed "next pre-release").
   - **Stable**: every `beta` feature the stable carries becomes `stable`; `since` keeps the first pre-release that
     had it.
   - **Check against the release notes**: each user-facing line of the notes matches a row (added, changed or
     `broken` fixed), and no row claims a feature the release does not ship. Update `verified` where the release
     was tried on a real device.

Put these rules where agents read them: one line in `CLAUDE.md` / `AGENTS.md` (with the catalog's path and the
project's own fields), one box in the PR template ("App feature added, changed or removed (user or internal): `FEATURES.md`
and its feature page updated"), one line in the review checklist. **No generator script**: the catalog is prose
written by whoever changes the feature and checked by the reviewer; a script cannot know what the user sees.

## 8. Using the catalog

- **Site and docs**: build feature sections from the user rows' *In one line* column and the *What it does* part; never
  promise a `planned` row.
- **Release notes**: the pages of the features a release touches give the user-facing wording.
- **New agent**: reading `FEATURES.md` is the fastest way to learn what the product does before changing it, and
  a page's *Where in the code* is the fastest way to find where to start.
- **Comparisons**: a project may add a *Compared to <competitor>* part to its pages; keep it factual and sourced.
