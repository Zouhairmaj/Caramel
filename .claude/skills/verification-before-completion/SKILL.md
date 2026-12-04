---
name: verification-before-completion
description: Use when about to claim work is complete, fixed, or passing, before committing or creating PRs - requires running verification commands and confirming output before making any success claims; evidence before assertions always
---

> **Réglages Kinomo** (prioritaires sur le reste de ce fichier)
>
> - **`CLAUDE.md` l'emporte** sur tout ce qui suit, puis `README.md` et `docs/`. En cas de contradiction, suivre le dépôt et le signaler.
> - Code de l'app en **Swift 6, concurrence stricte** ; tests Swift en **XCTest** ; Swift Testing et les autres nouveautés de Swift 6.4 seulement dans leur issue dédiée (règle « Code » de `CLAUDE.md`).
> - Compiler et tester **uniquement par `tools/agent-build.sh`** (`build`, `test --filter Motif`, `run -- …`), jamais `swift build`, `swift test` ou `tools/build.sh` lancés directement. Tests Node : `node tools/…` comme dans `.github/workflows/tests-node.yml`.
> - Constats dans les **issues GitHub** (ou en commentaire de la PR), **jamais de rapport ni de plan écrit dans le dépôt**.
> - **Aucun sous-agent lancé par ce skill** : faire le travail soi-même, dans la conversation en cours.
> - Travailler et rendre compte en français ; le rapport final de l'agent cite ce skill parmi les skills utilisés.
> - À appliquer avant de passer une issue en « In Review » et avant le rapport final : la section Vérification de la PR sépare **fait** (commande et résultat) et **non fait** (ce qui reste à vérifier à la main).
> - Les lignes « Agent delegation » ne s'appliquent qu'au travail d'un agent lancé par l'orchestrateur, jamais à un sous-agent lancé d'ici.
> - Une vérification ne se fait jamais contre la production ni dans `/Applications/Kinomo.app` ou `~/Documents/Kinomo` : serveur local et app d'essai isolée (`tools/agent-build.sh make-app <Lot>`).

# Verification Before Completion

## Overview

**Core principle:** Evidence before claims, always.

**Violating the letter of this rule is violating the spirit of this rule.**

## The Iron Law

```
NO COMPLETION CLAIMS WITHOUT FRESH VERIFICATION EVIDENCE
```

If you haven't run the verification command in this message, you cannot claim it passes.

## The Gate Function

```
BEFORE claiming any status or expressing satisfaction:

1. IDENTIFY: What command proves this claim?
2. RUN: Execute the FULL command (fresh, complete)
3. READ: Full output, check exit code, count failures
4. VERIFY: Does output confirm the claim?
   - If NO: State actual status with evidence
   - If YES: State claim WITH evidence
5. ONLY THEN: Make the claim

Skip any step = lying, not verifying
```

## Common Failures

| Claim | Requires | Not Sufficient |
|-------|----------|----------------|
| Tests pass | Test command output: 0 failures | Previous run, "should pass" |
| Linter clean | Linter output: 0 errors | Partial check, extrapolation |
| Build succeeds | Build command: exit 0 | Linter passing, logs look good |
| Bug fixed | Test original symptom: passes | Code changed, assumed fixed |
| Regression test works | Red-green cycle verified | Test passes once |
| Agent completed | VCS diff shows changes | Agent reports "success" |
| Requirements met | Line-by-line checklist | Tests passing |

## Red Flags - STOP

- Using "should", "probably", "seems to"
- Expressing satisfaction before verification ("Great!", "Perfect!", "Done!", etc.)
- About to commit/push/PR without verification
- Trusting agent success reports
- Relying on partial verification
- Thinking "just this once"
- Tired and wanting work over
- **ANY wording implying success without having run verification**

## Rationalization Prevention

| Excuse | Reality |
|--------|---------|
| "Should work now" | RUN the verification |
| "I'm confident" | Confidence ≠ evidence |
| "Just this once" | No exceptions |
| "Linter passed" | Linter ≠ compiler |
| "Agent said success" | Verify independently |
| "I'm tired" | Exhaustion ≠ excuse |
| "Partial check is enough" | Partial proves nothing |
| "Different words so rule doesn't apply" | Spirit over letter |

## Key Patterns

**Tests:**
```
✅ [Run test command] [See: 34/34 pass] "All tests pass"
❌ "Should pass now" / "Looks correct"
```

**Regression tests (TDD Red-Green):**
```
✅ Write → Run (pass) → Revert fix → Run (MUST FAIL) → Restore → Run (pass)
❌ "I've written a regression test" (without red-green verification)
```

**Build:**
```
✅ [Run build] [See: exit 0] "Build passes"
❌ "Linter passed" (linter doesn't check compilation)
```

**Requirements:**
```
✅ Re-read plan → Create checklist → Verify each → Report gaps or completion
❌ "Tests pass, phase complete"
```

**Agent delegation:**
```
✅ Agent reports success → Check VCS diff → Verify changes → Report actual state
❌ Trust agent report
```

## When To Apply

**ALWAYS before:**
- ANY variation of success/completion claims
- ANY expression of satisfaction
- ANY positive statement about work state
- Committing, PR creation, task completion
- Moving to next task
- Delegating to agents

**Rule applies to:**
- Exact phrases
- Paraphrases and synonyms
- Implications of success
- ANY communication suggesting completion/correctness
