#!/bin/bash
# A landing stack: one merge commit per package. First parent = the package's approved head (or its landing commit on top of that head),
# second parent = the layer below (for the lowest layer: main). The other order can be refused, or read as code nobody reviewed.
#   layer.sh new   HEAD BELOW MSGFILE    the merge; prints its sha. At a conflict it names the files and stops: then merge by hand in a worktree
#                                        (git checkout --detach HEAD; git merge --no-ff BELOW).
#   layer.sh move  OLDLAYER NEWBELOW     the same layer on another layer below; its hand resolution is carried over
#   layer.sh size  LAYER [REVIEWED]      bytes a reviewer reads: the merge as a remerge-diff, in both conflict styles. Give REVIEWED when the first
#                                        parent is a landing commit: the size then holds that commit too.
#                                        The tracker's limit (204,800) is on the SUM over a stack's layers.
#   layer.sh order LAYER REVIEWED BELOW  checks the order of the parents; no output and exit 0 when it is right
# Nothing here touches a working tree or a branch: push with `git push origin SHA:refs/heads/wip/NAME`.
# No textual conflict does not mean a right merge: run the tests that store a dump, format_record, lints and the package's own tests on each layer.
set -eu
c=$1; shift
tree() { t=$(git merge-tree --write-tree "$@") || { echo "conflict:" >&2; echo "$t" | grep '^CONFLICT' >&2; exit 1; }; echo "$t" | head -n 1; }
case $c in
  new) t=$(tree "$1" "$2"); git commit-tree "$t" -p "$(git rev-parse "$1^0")" -p "$(git rev-parse "$2^0")" -F "$3" ;;
  move) t=$(tree --merge-base="$1^2" "$1" "$2"); git log -1 --format=%B "$1" | git commit-tree "$t" -p "$(git rev-parse "$1^1")" -p "$(git rev-parse "$2^0")" ;;
  size) m=$(git commit-tree "$1^{tree}" -p "$(git rev-parse "${2:-$1^1}^0")" -p "$(git rev-parse "$1^2")" -m size)
       for s in merge diff3; do echo "$s $(git -c merge.conflictStyle=$s show --remerge-diff --format= "$m" | wc -c)"; done ;;
  order) git merge-base --is-ancestor "$2" "$1^1" || { echo "first parent does not hold $2" >&2; exit 1; }
       [ "$(git rev-parse "$1^2")" = "$(git rev-parse "$3^0")" ] || { echo "second parent is not $3" >&2; exit 1; } ;;
  *) exit 2 ;;
esac
