#!/bin/bash
# Replace a PR's text only if its live text is still the copy the new one was made from.
# pr-body.sh NUMBER COPY.md NEW.md     (COPY: `gh pr view N --json body -q .body` when the edit began)
set -eu
n=$1 copy=$2 new=$3 repo=${KILN_REPO:-christopherfretz/kiln}
live=$(gh pr view "$n" -R "$repo" --json body -q .body)
if ! diff -B <(printf '%s\n' "$live") "$copy" >&2; then
  echo "#$n was edited since $copy was taken: nothing published" >&2; exit 1
fi
if grep -nE "${KILN_HOST_PATHS:?set it to a pattern of the paths of your own host}" "$new" >&2; then echo "host path in $new" >&2; exit 1; fi
gh pr edit "$n" -R "$repo" --body-file "$new"
gh pr view "$n" -R "$repo" --json body -q .body | diff -B - "$new" && echo "#$n published"
