#!/bin/zsh
# Exécutant GitHub Actions auto-hébergé sur ce Mac pour les workflows de Caramel (.github/workflows/) :
# publication automatique des versions (bêta/stable), notes de version IA via `claude` CLI local,
# et plus tard signature/notarisation macOS.
#
#   tools/install-runner.sh            installe, enregistre sur Zouhairmaj/caramel, démarre le service launchd
#   tools/install-runner.sh status     état local et vu par GitHub
#   tools/install-runner.sh uninstall  arrête le service, désenregistre, supprime le dossier
set -e
REPO=Zouhairmaj/caramel
VERSION=2.338.2
SHA256=25a065af409ffa317ab4d5a3b614dd15fc9c40f2172bc1b35a1b1258e919a388   # actions-runner-osx-arm64-2.338.2.tar.gz
DIR=${CARAMEL_RUNNER_DIR:-$HOME/actions-runner-caramel}
DIR=${DIR:A}
NAME=caramel-$(scutil --get LocalHostName 2>/dev/null || hostname -s)
TAR=actions-runner-osx-arm64-$VERSION.tar.gz

die() { print -u2 "install-runner.sh : $*"; exit 1; }

status() {
  [[ -d $DIR ]] && (cd $DIR && ./svc.sh status 2>/dev/null | tail -3) || print "aucun exécutant dans $DIR"
  gh api repos/$REPO/actions/runners --jq '.runners[] | "\(.name) · \(.status) · \(if .busy then "occupé" else "libre" end) · \([.labels[].name] | join(","))"'
}

uninstall() {
  [[ -d $DIR ]] || die "rien à désinstaller ($DIR absent)"
  cd $DIR
  ./svc.sh stop 2>/dev/null || true
  ./svc.sh uninstall 2>/dev/null || true
  ./config.sh remove --token "$(gh api -X POST repos/$REPO/actions/runners/remove-token --jq .token)"
  cd ~ && rm -rf "$DIR"
  print "exécutant retiré de $REPO et de ce Mac"
}

install() {
  [[ $(uname -m) == arm64 ]] || die "Mac Apple Silicon attendu (osx-arm64)"
  command -v gh >/dev/null && gh auth status >/dev/null 2>&1 || die "gh doit être installé et connecté (gh auth login)"
  [[ -f $DIR/.runner ]] && die "déjà installé dans $DIR (status | uninstall)"
  mkdir -p "$DIR" && cd "$DIR"
  if [[ ! -f $TAR ]]; then
    curl -fsSL -o "$TAR.tmp" "https://github.com/actions/runner/releases/download/v$VERSION/$TAR" || { rm -f "$TAR.tmp"; die "échec du téléchargement de $TAR"; }
    mv "$TAR.tmp" "$TAR"
  fi
  local got=$(shasum -a 256 "$TAR" | cut -d' ' -f1)
  local published=$(gh api repos/actions/runner/releases/tags/v$VERSION --jq .body | sed -n 's/.*BEGIN SHA osx-arm64 -->\([0-9a-f]*\)<!--.*/\1/p')
  if [[ $got != $SHA256 ]]; then
    rm -f "$TAR"
    die "empreinte inattendue : $got (épinglée $SHA256)"
  fi
  if [[ $got != $published ]]; then
    rm -f "$TAR"
    die "empreinte différente de la page de la version : $published"
  fi
  print "empreinte vérifiée : $got"
  tar xzf "$TAR" && rm -f "$TAR"
  ./config.sh --unattended --replace --url https://github.com/$REPO \
    --token "$(gh api -X POST repos/$REPO/actions/runners/registration-token --jq .token)" \
    --name "$NAME" --labels caramel --work _work
  ./svc.sh install
  ./svc.sh start
  sleep 5
  status
}

case ${1:-install} in
  install) install;;
  status) status;;
  uninstall) uninstall;;
  *) die "usage : tools/install-runner.sh [install|status|uninstall]";;
esac
