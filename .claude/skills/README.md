# Skills de dev

Skills chargés par les agents qui **développent Kinomo** (Claude Code, sous-agents, worktrees). Versionnés ici pour que
tous lisent la même copie. Rien à voir avec `skills/` à la racine, qui est le skill Kinomo **livré aux clients**.

Quel skill charger, et à quelle étape : table « Skills de dev » de [CLAUDE.md](../../CLAUDE.md).

## Origine

Chaque skill est **figé sur un commit précis** de son dépôt (dernière version au jour de l'import, dépôt non archivé).

| Skill | Dépôt source | Commit | Date du commit | Licence | Importé par |
| --- | --- | --- | --- | --- | --- |
| `write-swift`, `apple-design`, `review-animations` (+ `STANDARDS.md`), `break-ui` (+ `CATALOG.md`), `animation-performance` | [emilkowalski/skills](https://github.com/emilkowalski/skills) | `715c180` | 9 novembre 2026 | MIT : [LICENSE-emilkowalski](LICENSE-emilkowalski) | #195 |
| `emil-design-eng`, `find-animation-opportunities`, `animate` (+ `RECIPES.md`), `animation-vocabulary`, `choreograph` (+ `RECIPES.md`), `gestures`, `improve-animations` (+ `AUDIT.md`, `PLAN-TEMPLATE.md`), `remove-animations`, `prototype` (+ `PICKER.md`) | [emilkowalski/skills](https://github.com/emilkowalski/skills) | `715c180` | 9 novembre 2026 | MIT : [LICENSE-emilkowalski](LICENSE-emilkowalski) | #273 |
| `systematic-debugging` (+ 5 fichiers), `test-driven-development` (+ `writing-good-tests.md`), `verification-before-completion`, `receiving-code-review` | [obra/superpowers](https://github.com/obra/superpowers) (`skills/`) | `22f0b46` | 3 novembre 2026 | MIT : [LICENSE-obra-superpowers](LICENSE-obra-superpowers) | #273 |
| `spec-standards-review` (`code-review` à l'origine), `improve-codebase-architecture` (+ `HTML-REPORT.md`), `codebase-design` (+ `DEEPENING.md`, sans `DESIGN-IT-TWICE.md`) | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/engineering/`) | `4ae2317` | 31 octobre 2026 | MIT : [LICENSE-mattpocock](LICENSE-mattpocock) | #273 |
| `pr` (+ `CREDITS.md`), `retro` | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/engineering/`) | `4ae2317` | 31 octobre 2026 | MIT : [LICENSE-mattpocock](LICENSE-mattpocock) | #279 |
| `writing-for-agents` (+ `SKILL-MECHANICS.md`) | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/productivity/`) | `4ae2317` | 31 octobre 2026 | MIT : [LICENSE-mattpocock](LICENSE-mattpocock) | #279 |
| `differential-review` (+ 4 fichiers), `sharp-edges` (+ `references/`) | [trailofbits/skills](https://github.com/trailofbits/skills) (`plugins/<nom>/skills/<nom>/`) | `e4dd0bb` | 6 novembre 2026 | CC BY-SA 4.0 : `LICENSE` et `ATTRIBUTION.md` **dans le dossier de chaque skill** | #273 |
| `security-audit` (+ fiches par domaine, schéma et validateurs) | [cloudflare/security-audit-skill](https://github.com/cloudflare/security-audit-skill) (`skills/security-audit/`) | `c1c8a8c` | 14 septembre 2026 | MIT : [LICENSE-cloudflare](LICENSE-cloudflare) | #273 |

Commits complets : `715c1807e08c497cfd1dc4feb450a2a3300ef2a9`, `22f0b463e7a5e579904dd6211a520321035526f7`,
`4ae2317ddb22b046e26455e4f9c9b3aaaf62212d`, `e4dd0bb5b15535f7c5a0834187dffba6ac37e4ff`,
`c1c8a8c1471069fb0e188eeaff69b8e8db6564a8`.

## Modifications faites ici

Import du 10 novembre 2026 (#195) :
- bloc « Initial Response » retiré de chaque `SKILL.md` (phrase d'accueil imposée, qui bloque un agent autonome) ;
- encart « Règles Kinomo prioritaires » ajouté sous le titre de chaque `SKILL.md` ;
- `disable-model-invocation: true` retiré de `review-animations` (un agent doit pouvoir le charger seul).

Import du 10 novembre 2026 (#273) :
- encart **« Réglages Kinomo »** ajouté en tête de chaque `SKILL.md`, juste après l'en-tête : `CLAUDE.md` l'emporte, Swift 6
  strict, XCTest (pas de Swift Testing avant #256), compilation par `tools/agent-build.sh`, constats dans les issues
  GitHub et jamais de rapport écrit dans le dépôt, aucun sous-agent lancé par un skill, puis les lignes propres au skill ;
- `code-review` (mattpocock) **renommé `spec-standards-review`**, dossier et `name:` de l'en-tête : il entrait en
  collision avec la commande `/code-review` de Claude Code ;
- bloc « Initial Response » retiré des huit skills emilkowalski qui l'avaient (`gestures` n'en a pas) ;
- `disable-model-invocation: true` retiré de `improve-codebase-architecture` et de `prototype` ;
- `codebase-design` (mattpocock) ajouté parce qu'`improve-codebase-architecture` y prend son vocabulaire ; son fichier
  `DESIGN-IT-TWICE.md` n'est **pas** recopié (il lance des sous-agents en parallèle) ;
- le skill `prototype` est celui d'**emilkowalski/skills** ; mattpocock/skills a aussi un `prototype`
  (`skills/engineering/prototype`), non importé : ne pas l'ajouter sous ce nom ;
- Trail of Bits : seul le dossier du skill est recopié, pas les définitions de sous-agents (`agents/*.md`) ni la commande
  du plugin ; la liste est dans l'`ATTRIBUTION.md` de chaque dossier, qui reste sous CC BY-SA 4.0 avec ses modifications.

Import du 10 novembre 2026 (#279), suite du benchmark #275 :
- encart **« Réglages Kinomo »** ajouté en tête de `pr`, `retro` et `writing-for-agents`, comme en #273 ;
- `disable-model-invocation: true` retiré de `retro` ;
- `pr` : le gabarit reste en anglais dans la copie, l'encart donne les titres français du corps de PR ; `CREDITS.md`
  (attribution du skill `show-me` de Dex Horthy, dont vient la section « Summary ») est recopié tel quel ;
- **pas importés** : `diagnosing-bugs` (un seul skill de débogage, `systematic-debugging`), `prototype` de mattpocock
  (collision de nom, voir ci-dessus), `wizard` (à revoir pour la vague `rc`), `grilling` (cadrage de la 0.7.0), et
  `git-guardrails-claude-code` : son script bloque tous les `git push`. Le garde-fou git est **le nôtre**, voir plus bas.

Passage à Swift 6.4 du 10 novembre 2026 (#256) :
- ligne des encarts « Réglages Kinomo » sur les tests : XCTest reste la règle, Swift Testing et les autres nouveautés de
  Swift 6.4 ne s'écrivent que dans leur issue dédiée (règle « Code » de `CLAUDE.md`) ;
- encart de `write-swift` : chaîne du dépôt (Swift 6.4.2, `swift-tools-version:6.4`), lignes ⚠ « unreleased » de la
  copie signalées comme périmées, deux avertissements apparus avec 6.4 à corriger et non à faire taire.

Le reste est la copie exacte du commit, fichiers de référence compris.

## Garde-fou git (écrit ici, pas importé)

`.claude/settings.json` branche un hook `PreToolUse` sur l'outil Bash : [`.claude/hooks/git-guard.mjs`](../hooks/git-guard.mjs)
lit chaque commande avant son exécution et refuse, avec un message en français :
- `git clean` qui vise la racine du dépôt (`git clean -fd`, `… .`, `:/`, `git -C <dépôt> clean … .`, ou après un `cd`) ;
  `git clean -n` et un chemin précis (`git clean -fd apps/mac/.build`) passent ;
- `git reset --hard` ;
- un push forcé (`--force`, `-f`, `--force-with-lease`, `+branche`) vers `alpha`, `beta` ou `main`, branche courante
  comprise, la suppression de ces branches sur le dépôt distant (`--delete`, `:branche`) et `git push --mirror` ;
- `git branch -D` (ou `-d --force`) sur `alpha`, `beta` ou `main`.

Tout le reste passe, dont les `git push` ordinaires et le push forcé d'une branche de travail. C'est un filet contre
les accidents, pas une barrière de sécurité : une commande cachée dans une variable, un alias git ou un script lui
échappe. Il ne vaut que pour les sessions Claude Code ouvertes **dans ce dépôt ou l'un de ses worktrees** (c'est là que
`.claude/settings.json` est lu) et demande `node` dans le `PATH`.

Essais : `node .claude/hooks/git-guard-test.mjs` (liste de commandes à bloquer et à laisser passer, envoyées au vrai
script ; lancé aussi par le contrôle « Tests Node »). Toute nouvelle règle s'ajoute avec ses cas dans cet essai.

## Mettre à jour

Recopier depuis un commit précis (vérifier par `gh api repos/<dépôt>` que le dépôt n'est pas archivé et que la licence
n'a pas changé), refaire les modifications ci-dessus, relire chaque `SKILL.md` en entier contre `CLAUDE.md` et ajuster
son encart, puis changer le commit et la date dans le tableau (et dans `ATTRIBUTION.md` pour Trail of Bits). Vérifier
enfin que chaque `name:` est unique, égal au nom du dossier, et ne reprend pas le nom d'une commande de Claude Code.
