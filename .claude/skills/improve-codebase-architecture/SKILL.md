---
name: improve-codebase-architecture
description: Scan a codebase for deepening opportunities, present them as a visual HTML report, then grill through whichever one you pick.
---

> **Réglages Kinomo** (prioritaires sur le reste de ce fichier)
>
> - **`CLAUDE.md` l'emporte** sur tout ce qui suit, puis `README.md` et `docs/`. En cas de contradiction, suivre le dépôt et le signaler.
> - Code de l'app en **Swift 6, concurrence stricte** ; tests Swift en **XCTest** ; Swift Testing et les autres nouveautés de Swift 6.4 seulement dans leur issue dédiée (règle « Code » de `CLAUDE.md`).
> - Compiler et tester **uniquement par `tools/agent-build.sh`** (`build`, `test --filter Motif`, `run -- …`), jamais `swift build`, `swift test` ou `tools/build.sh` lancés directement. Tests Node : `node tools/…` comme dans `.github/workflows/tests-node.yml`.
> - Constats dans les **issues GitHub** (ou en commentaire de la PR), **jamais de rapport ni de plan écrit dans le dépôt**.
> - **Aucun sous-agent lancé par ce skill** : faire le travail soi-même, dans la conversation en cours.
> - Travailler et rendre compte en français ; le rapport final de l'agent cite ce skill parmi les skills utilisés.
> - L'en-tête d'origine `disable-model-invocation: true` a été retiré : un agent autonome doit pouvoir charger ce skill. Il ne se charge que si l'issue demande une revue d'architecture.
> - « Spawn a sub-agent » (étape 1) : interdit, explorer soi-même. Le « design-it-twice parallel sub-agent pattern » n'est pas importé (`DESIGN-IT-TWICE.md` lance des sous-agents) : pour comparer des interfaces, les esquisser soi-même l'une après l'autre dans l'issue.
> - Le vocabulaire (module, interface, depth, seam, adapter, leverage, locality) et ses principes sont définis dans le skill **`codebase-design`** de ce dossier (même commit) : le charger d'abord (« Call the Skill tool with "codebase-design" »). Les skills `grilling` et `domain-modeling` ne sont pas dans le dépôt, et il n'y a ni `GLOSSARY.md` ni `docs/adr/` : ne pas les créer ; les décisions déjà prises sont dans `docs/decisions.md`, `docs/architecture.md` et `CLAUDE.md`, on ne les rediscute pas.
> - Pas de rapport HTML ouvert chez la personne (`open …`) et rien dans le dépôt : les candidats vont dans **une issue par candidat** (constat, fichiers, proposition), rattachée à `0.7.0` sauf décision contraire. La « grilling loop » avec la personne ne se fait pas en autonomie.
> - **0.6.0 = version qualité** : aucun remaniement hors d'une issue. Moteur unique : `packages/engine` ne se duplique pas.

# Improve Codebase Architecture

Surface architectural friction and propose **deepening opportunities**: refactors that turn shallow modules into deep ones. The aim is testability and AI-navigability.

This command is _informed_ by the project's domain model and built on a shared design vocabulary:

- Call the Skill tool with "codebase-design" for the architecture vocabulary (**module**, **interface**, **depth**, **seam**, **adapter**, **leverage**, **locality**) and its principles (the deletion test, "the interface is the test surface", "one adapter = hypothetical seam, two = real"). Use these terms exactly in every suggestion, and don't drift into "component," "service," "API," or "boundary."
- The domain language in `GLOSSARY.md` gives names to good seams; ADRs in `docs/adr/` record decisions this command should not re-litigate.

## Process

### 1. Explore

**Scope before you scan: YAGNI.** Deepening a module pays off by making future changes to it easier, so put extra weight on the parts of the codebase that have recently changed. Decide *where* to look before you look:

- If the user named a direction (a module, a subsystem, a pain point), take it, and skip the inference below.
- Otherwise, walk back a good stretch of the commit history (`git log --oneline`) to find the codebase's hot spots, the files and areas that keep coming up, and let those paths pull your attention first. If the changes are scattered with no clear hot spot, widen the net.

Read the project's domain glossary (`GLOSSARY.md`) and any ADRs in the area you're touching first.

Then spawn a sub-agent with a fresh context window to walk the codebase. Don't follow rigid heuristics; explore organically and note where you experience friction:

- Where does understanding one concept require bouncing between many small modules?
- Where are modules **shallow**, with an interface nearly as complex as the implementation?
- Where have pure functions been extracted just for testability, but the real bugs hide in how they're called (no **locality**)?
- Where do tightly-coupled modules leak across their seams?
- Which parts of the codebase are untested, or hard to test through their current interface?

Apply the **deletion test** to anything you suspect is shallow: would deleting it concentrate complexity, or just move it? A "yes, concentrates" is the signal you want.

### 2. Present candidates as an HTML report

Write a self-contained HTML file to the OS temp directory so nothing lands in the repo. Resolve the temp dir from `$TMPDIR`, falling back to `/tmp` (or `%TEMP%` on Windows), and write to `<tmpdir>/architecture-review-<timestamp>.html` so each run gets a fresh file. Open it for the user (`xdg-open <path>` on Linux, `open <path>` on macOS, `start <path>` on Windows) and tell them the absolute path.

The report uses **Tailwind via CDN** for layout and styling, and **Mermaid via CDN** for diagrams where a graph/flow/sequence reliably communicates the structure. Mix Mermaid with hand-crafted CSS/SVG visuals: use Mermaid when relationships are graph-shaped (call graphs, dependencies, sequences), and hand-built divs/SVG when you want something more editorial (mass diagrams, cross-sections, collapse animations). Each candidate gets a **before/after visualisation**. Be visual.

For each candidate, render a card with:

- **Files**: which files/modules are involved
- **Problem**: why the current architecture is causing friction
- **Solution**: plain English description of what would change
- **Benefits**: explained in terms of locality and leverage, and how tests would improve
- **Before / After diagram**: side-by-side, custom-drawn, illustrating the shallowness and the deepening
- **Recommendation strength**: one of `Strong`, `Worth exploring`, `Speculative`, rendered as a badge

End the report with a **Top recommendation** section: which candidate you'd tackle first and why.

**Use GLOSSARY.md vocabulary for the domain, and the `/codebase-design` vocabulary for the architecture.** If `GLOSSARY.md` defines "Order," talk about "the Order intake module," not "the FooBarHandler," and not "the Order service."

**ADR conflicts**: if a candidate contradicts an existing ADR, only surface it when the friction is real enough to warrant revisiting the ADR. Mark it clearly in the card (e.g. a warning callout: _"contradicts ADR-0007, but worth reopening because…"_). Don't list every theoretical refactor an ADR forbids.

See [HTML-REPORT.md](HTML-REPORT.md) for the full HTML scaffold, diagram patterns, and styling guidance.

Do NOT propose interfaces yet. After the file is written, ask the user: "Which of these would you like to explore?"

### 3. Grilling loop

Once the user picks a candidate, call the Skill tool with "grilling" to walk the decision tree with them: constraints, dependencies, the shape of the deepened module, what sits behind the seam, what tests survive.

Side effects happen inline as decisions crystallize; call the Skill tool with "domain-modeling" to keep the domain model current as you go:

- **Naming a deepened module after a concept not in `GLOSSARY.md`?** Add the term to `GLOSSARY.md`. Create the file lazily if it doesn't exist.
- **Sharpening a fuzzy term during the conversation?** Update `GLOSSARY.md` right there.
- **User rejects the candidate with a load-bearing reason?** Offer an ADR, framed as: _"Want me to record this as an ADR so future architecture reviews don't re-suggest it?"_ Only offer when the reason would actually be needed by a future explorer to avoid re-suggesting the same thing; skip ephemeral reasons ("not worth it right now") and self-evident ones.
- **Want to explore alternative interfaces for the deepened module?** Call the Skill tool with "codebase-design" and use its design-it-twice parallel sub-agent pattern.
