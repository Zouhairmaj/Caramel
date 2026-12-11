#!/bin/zsh
# Self-hosted GitHub Actions runner on this Mac for Caramel's workflows (.github/workflows/):
# automatic publishing of releases (beta/stable), AI release notes through the local `claude` CLI,
# and later macOS signing/notarization.
#
#   tools/install-runner.sh            installs, registers on Zouhairmaj/caramel, starts the launchd service
#   tools/install-runner.sh status     local status and as seen by GitHub
#   tools/install-runner.sh uninstall  stops the service, unregisters, deletes the folder
set -e
REPO=Zouhairmaj/caramel
VERSION=2.338.2
SHA256=25a065af409ffa317ab4d5a3b614dd15fc9c40f2172bc1b35a1b1258e919a388   # actions-runner-osx-arm64-2.338.2.tar.gz
DIR=${CARAMEL_RUNNER_DIR:-$HOME/actions-runner-caramel}
DIR=${DIR:A}
NAME=caramel-$(scutil --get LocalHostName 2>/dev/null || hostname -s)
TAR=actions-runner-osx-arm64-$VERSION.tar.gz

die() { print -u2 "install-runner.sh: $*"; exit 1; }

status() {
  [[ -d $DIR ]] && (cd $DIR && ./svc.sh status 2>/dev/null | tail -3) || print "no runner in $DIR"
  gh api repos/$REPO/actions/runners --jq '.runners[] | "\(.name) · \(.status) · \(if .busy then "busy" else "idle" end) · \([.labels[].name] | join(","))"'
}

uninstall() {
  [[ -d $DIR ]] || die "nothing to uninstall ($DIR missing)"
  cd $DIR
  ./svc.sh stop 2>/dev/null || true
  ./svc.sh uninstall 2>/dev/null || true
  ./config.sh remove --token "$(gh api -X POST repos/$REPO/actions/runners/remove-token --jq .token)"
  cd ~ && rm -rf "$DIR"
  print "runner removed from $REPO and from this Mac"
}

install() {
  [[ $(uname -m) == arm64 ]] || die "Apple Silicon Mac expected (osx-arm64)"
  command -v gh >/dev/null && gh auth status >/dev/null 2>&1 || die "gh must be installed and signed in (gh auth login)"
  [[ -f $DIR/.runner ]] && die "already installed in $DIR (status | uninstall)"
  mkdir -p "$DIR" && cd "$DIR"
  if [[ ! -f $TAR ]]; then
    curl -fsSL -o "$TAR.tmp" "https://github.com/actions/runner/releases/download/v$VERSION/$TAR" || { rm -f "$TAR.tmp"; die "download of $TAR failed"; }
    mv "$TAR.tmp" "$TAR"
  fi
  local got=$(shasum -a 256 "$TAR" | cut -d' ' -f1)
  local published=$(gh api repos/actions/runner/releases/tags/v$VERSION --jq .body | sed -n 's/.*BEGIN SHA osx-arm64 -->\([0-9a-f]*\)<!--.*/\1/p')
  if [[ $got != $SHA256 ]]; then
    rm -f "$TAR"
    die "unexpected checksum: $got (pinned $SHA256)"
  fi
  if [[ $got != $published ]]; then
    rm -f "$TAR"
    die "checksum differs from the release page: $published"
  fi
  print "checksum verified: $got"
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
  *) die "usage: tools/install-runner.sh [install|status|uninstall]";;
esac
