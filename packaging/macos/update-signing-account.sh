#!/bin/sh
# Keeps the key that signs the Mac updates out of reach of the release build (CAR-198).
#
# Before: the key sat in ~/.caramel-release/update-signing.key, readable by the account that
# runs the self-hosted runner, so any pnpm or cargo build script of a release could read it.
# After: a hidden macOS account, _caramelsign, owns the only copy the runner can use, in
# /var/db/caramel-sign (mode 700). The runner account may run one command as that account,
# through sudo and nothing else:
#
#   sudo -n -u _caramelsign /usr/local/libexec/caramel-sign-update \
#     sign-stdin /var/db/caramel-sign/update-signing.key < file.sha256 > file.sha256.sig
#
# It signs what it reads and prints the signature: the key never leaves that account. A build
# can still ask for a signature while it runs (it could also change the app it builds), but
# it can no longer copy the key to sign anything later.
#
# Usage, on the release Mac, as root (sudo or an administrator password prompt):
#   update-signing-account.sh install <runner-user> <sign_update-binary> <key-file>
#       creates the account, copies the key, installs the signer and the sudo rule.
#       <sign_update-binary>: built from a reviewed commit with
#       `cargo build --release -p caramel-server --example sign_update`.
#       The key file is copied, not moved: remove-old-key deletes it once a release is signed.
#   update-signing-account.sh check <runner-user>
#       the runner can sign through sudo and cannot read the key.
#   update-signing-account.sh remove-old-key <key-file>
#       deletes the old copy, after `check` passed (keep a backup of the key elsewhere).
set -eu

SIGN_USER="_caramelsign"
KEY_DIR="/var/db/caramel-sign"
KEY_FILE="$KEY_DIR/update-signing.key"
HELPER="/usr/local/libexec/caramel-sign-update"
SUDOERS="/etc/sudoers.d/caramel-sign-update"

fail() {
  printf 'update-signing-account: %s\n' "$*" >&2
  exit 1
}

[ "$(uname -s)" = "Darwin" ] || fail "macOS only."
[ "$(id -u)" -eq 0 ] || fail "run as root (sudo)."

free_id() {
  # First id from 450 to 499 that no account and no group uses (below 500: hidden).
  used="$( (dscl . -list /Users UniqueID; dscl . -list /Groups PrimaryGroupID) | awk '{print $2}')"
  for n in $(seq 450 499); do
    printf '%s\n' "$used" | grep -qx "$n" || {
      echo "$n"
      return 0
    }
  done
  return 1
}

create_account() {
  if dscl . -read "/Users/$SIGN_USER" >/dev/null 2>&1; then
    echo "Account $SIGN_USER already exists."
    return
  fi
  ID="$(free_id)" || fail "no free id between 450 and 499."
  dscl . -create "/Groups/$SIGN_USER"
  dscl . -create "/Groups/$SIGN_USER" PrimaryGroupID "$ID"
  dscl . -create "/Groups/$SIGN_USER" RealName "Caramel update signing"
  dscl . -create "/Users/$SIGN_USER"
  dscl . -create "/Users/$SIGN_USER" UniqueID "$ID"
  dscl . -create "/Users/$SIGN_USER" PrimaryGroupID "$ID"
  dscl . -create "/Users/$SIGN_USER" UserShell /usr/bin/false
  dscl . -create "/Users/$SIGN_USER" NFSHomeDirectory /var/empty
  dscl . -create "/Users/$SIGN_USER" RealName "Caramel update signing"
  dscl . -create "/Users/$SIGN_USER" IsHidden 1
  # No password: nobody signs in as this account.
  dscl . -create "/Users/$SIGN_USER" Password "*"
  echo "Account $SIGN_USER created (id $ID)."
}

install_all() {
  RUNNER="$1"
  BINARY="$2"
  OLD_KEY="$3"
  id "$RUNNER" >/dev/null 2>&1 || fail "no account named $RUNNER."
  [ -x "$BINARY" ] || fail "$BINARY is not a program."
  [ -s "$OLD_KEY" ] || fail "$OLD_KEY is missing or empty."
  "$BINARY" public "$OLD_KEY" >/dev/null || fail "$OLD_KEY is not an Ed25519 key."

  create_account

  mkdir -p "$KEY_DIR"
  chown "$SIGN_USER:$SIGN_USER" "$KEY_DIR"
  chmod 700 "$KEY_DIR"
  if [ -e "$KEY_FILE" ]; then
    cmp -s "$OLD_KEY" "$KEY_FILE" || fail "$KEY_FILE already holds another key: nothing changed."
    echo "Key already in $KEY_FILE."
  else
    install -m 600 -o "$SIGN_USER" -g "$SIGN_USER" "$OLD_KEY" "$KEY_FILE"
    echo "Key copied to $KEY_FILE."
  fi

  # Owned by root and not writable by anyone else: the runner cannot swap the program
  # that sudo lets it run.
  mkdir -p "$(dirname "$HELPER")"
  install -m 755 -o root -g wheel "$BINARY" "$HELPER"
  echo "Signer installed as $HELPER."

  TMP_RULE="$(mktemp)"
  printf '# Caramel (CAR-198): the release runner may sign update checksums, nothing else.\n' >"$TMP_RULE"
  printf '%s ALL=(%s) NOPASSWD: %s sign-stdin %s\n' "$RUNNER" "$SIGN_USER" "$HELPER" "$KEY_FILE" >>"$TMP_RULE"
  visudo -cf "$TMP_RULE" >/dev/null || {
    rm -f "$TMP_RULE"
    fail "the sudo rule does not parse: nothing installed in $SUDOERS."
  }
  install -m 440 -o root -g wheel "$TMP_RULE" "$SUDOERS"
  rm -f "$TMP_RULE"
  echo "Sudo rule installed in $SUDOERS."

  check "$RUNNER"
  "$BINARY" public "$KEY_FILE" >/dev/null 2>&1 &&
    echo "Note: root can still read $KEY_FILE, as expected."
  echo "Done. Once a release is signed this way: $0 remove-old-key $OLD_KEY"
}

check() {
  RUNNER="$1"
  if sudo -u "$RUNNER" test -r "$KEY_FILE"; then
    fail "$RUNNER can read $KEY_FILE."
  fi
  SIG="$(printf 'caramel signing check\n' | sudo -u "$RUNNER" sudo -n -u "$SIGN_USER" "$HELPER" sign-stdin "$KEY_FILE")" ||
    fail "$RUNNER cannot sign through sudo."
  [ -n "$SIG" ] || fail "empty signature."
  echo "ok: $RUNNER signs through sudo and cannot read the key."
}

remove_old_key() {
  OLD_KEY="$1"
  [ -s "$KEY_FILE" ] || fail "$KEY_FILE is missing: keeping $OLD_KEY."
  cmp -s "$OLD_KEY" "$KEY_FILE" || fail "$OLD_KEY differs from $KEY_FILE: keeping it."
  rm -f "$OLD_KEY"
  echo "Removed $OLD_KEY."
}

case "${1:-}" in
  install)
    [ $# -eq 4 ] || fail "usage: $0 install <runner-user> <sign_update-binary> <key-file>"
    install_all "$2" "$3" "$4"
    ;;
  check)
    [ $# -eq 2 ] || fail "usage: $0 check <runner-user>"
    check "$2"
    ;;
  remove-old-key)
    [ $# -eq 2 ] || fail "usage: $0 remove-old-key <key-file>"
    remove_old_key "$2"
    ;;
  *)
    fail "usage: $0 install <runner-user> <sign_update-binary> <key-file> | check <runner-user> | remove-old-key <key-file>"
    ;;
esac
