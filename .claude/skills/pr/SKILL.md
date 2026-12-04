---
name: pr
description: "Use when writing a PR body."
metadata:
  credits:
    skill: show-me
    author: Dex Horthy
    organisation: Humanlayer
    url: "https://github.com/humanlayer/skills/blob/main/plugins/show-me/skills/show-me/SKILL.md"
---

> **Réglages Kinomo** (prioritaires sur le reste de ce fichier)
>
> - **`CLAUDE.md` l'emporte** sur tout ce qui suit, puis `README.md` et `docs/`. En cas de contradiction, suivre le dépôt et le signaler.
> - Code de l'app en **Swift 6, concurrence stricte** ; tests Swift en **XCTest** ; Swift Testing et les autres nouveautés de Swift 6.4 seulement dans leur issue dédiée (règle « Code » de `CLAUDE.md`).
> - Compiler et tester **uniquement par `tools/agent-build.sh`** (`build`, `test --filter Motif`, `run -- …`), jamais `swift build`, `swift test` ou `tools/build.sh` lancés directement. Tests Node : `node tools/…` comme dans `.github/workflows/tests-node.yml`.
> - Constats dans les **issues GitHub** (ou en commentaire de la PR), **jamais de rapport ni de plan écrit dans le dépôt**.
> - **Aucun sous-agent lancé par ce skill** : faire le travail soi-même, dans la conversation en cours.
> - Travailler et rendre compte en français ; le rapport final de l'agent cite ce skill parmi les skills utilisés.
> - Sert à écrire le **corps de chaque PR**, juste avant de l'ouvrir, une fois `verification-before-completion` passé.
> - Corps **en français**, avec ces titres à la place de ceux du gabarit : `## Résumé` (« Summary »), `## Vérification` (« Evidence » : avant → après, ce qui est fait **et ce qui n'a pas pu être vérifié**), `## Danger de fusion` (« Merge Danger » : **Porte** à sens unique ou à double sens, **Rayon d'impact**). Puis `Closes #N` (ou `Refs #N`) et la ligne de fin de Claude Code.
> - Titre de la PR : celui de l'issue, au format Conventional Commit, en français. Jamais `[skip ci]`.
> - Cause trouvée d'un bug : la dire dans le Résumé, avec « vérifiée » ou « supposée ».
> - Portes à sens unique chez Kinomo : migration D1, changement du format des projets, changement du Worker incompatible avec la version déjà en ligne, publication d'une version, suppression de données. Le dire en clair : ces PR demandent l'accord de la personne.
> - `GLOSSARY.md` n'existe pas : le vocabulaire est celui de `CLAUDE.md` (« animation », jamais « film » ; aucun nom de fournisseur).
> - Preuves : sortie de `tools/agent-build.sh test --filter …` ou des tests Node, avant et après ; captures jointes à la PR, pas rangées dans le dépôt.
> - Dépendance, outil ou API ajouté ou mis à jour : écrire « actuelle → dernière, décision ».

Use this template for writing the PR body:

```markdown
## Summary

<diagram, diff-sketch, or tree>

## Evidence

- **Before:** <screenshot/output/failing test run>
  **After:** <screenshot/output/passing test run>

## Merge Danger

**Door:** <one-way or two-way>

<optional: description>

**Blast Radius:** <one-word description>

<optional: potential ramifications of merge>
```

## Sections

Skip all preambles and keep prose brief. Use the user's domain language from `GLOSSARY.md`.

### Summary

Pick the smallest view that makes the key point clear.

- Show logic or an algorithm as pseudocode:

```text
on(save)
  if content is unchanged
    return cached result
  write new content
  return fresh result
```

- Show runtime control flow as a call tree:

```text
submitForm
  createSession
    persistPrompt
    launchAgent
  navigateToSession
```

- Show UI structure as a component tree, including state and module boundaries that matter:

```text
<SessionPage> (apps/example/src/routes/session.tsx)
  useSessionEvents()
  <SessionToolbar>
    <RunSkillButton> (packages/ui)
```

- Show file responsibility or a broad refactor as a shallow file tree:

```text
src/
├── commands/       # parses user actions
├── sessions/       # owns session state
└── transport/      # sends API requests
```

- Show component interaction, control flow, or data flow with Mermaid:

```mermaid
sequenceDiagram
    participant User
    participant UI
    participant Daemon
    User->>UI: choose command
    UI->>Daemon: send expanded prompt
    Daemon-->>UI: stream result
```

- Use `diff` when the point is what changes and the surrounding shape already exists. Match the diff shape to the topic.

For a component change:

```diff
 <SessionPage>
   useSessionEvents()
   <SessionToolbar>
+    <RunSkillButton />
   <SessionTimeline>
+    <SkillResultCard />
```

For a file-layout change:

```diff
 src/
 ├── commands/
+│   └── show-me.ts       # expands the slash command
 ├── sessions/
-└── transport.ts
+└── transport/
+    ├── client.ts
+    └── stream.ts
```

For a call-tree or call-stack change:

```diff
 submitForm
   createSession
     persistPrompt
+    expandSkillMention
     launchAgent
-  navigateToSession
+  navigateToSession
+    subscribeToEvents
```

For a state or control-flow change:

```diff
 on(save)
-  write content
+  if content is unchanged
+    return cached result
+  write new content
+  invalidate cache
```

- Show the whole block when most of it is new, when omitted context would hide ownership or order, or when the user needs a copyable target shape:

```ts
function expandSkill(command: string): string {
  const skillName = command.slice(1);
  return `use the ${skillName} skill`;
}
```

#### Guidance

Place each visual next to the short text it supports. Keep only the calls, files, props, states, and boundaries needed to answer the user's current question or the options to resolve the current discussion point.

You may use one of these, you may use several, it is unlikely you will use all of them. Use your judgement and don't overwhelm the user.

### Evidence

Concrete evidence that the change works. Show a before and after.

Screenshots are S-tier - when the environment is set up for it and the change is visual.

Execution-based evidence is A-tier. Test results, console output. Show the exact test that now fails and passes, using pseudocode.

### Merge Danger

Describe whether it's a one-way or two-way door. You can walk back through two-way doors, but not one-way doors. A PR that is cheap to roll back is lower risk. Changes that involve destructive actions or hard-to-reverse decisions are one-way doors.

The blast radius is the potential impact or scope of the changes introduced by this PR. Consider all possibilities. Examples are layout shift, breakages for consumers, mobile responsiveness, etc.
