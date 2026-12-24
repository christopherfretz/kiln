#!/bin/bash
# A landing stack: one merge commit per package. First parent = the layer below (or main), second parent = the package's approved head
# (or its landing commit on top of that head).
#   layer.sh new   BELOW HEAD MSGFILE    the merge; prints its sha. At a conflict it names the files and stops: then merge by hand in a worktree
#                                        (git checkout --detach BELOW; git merge --no-ff HEAD).
#   layer.sh move  OLDLAYER NEWBELOW     the same layer on another layer below; its hand resolution is carried over
#   layer.sh size  LAYER REVIEWED        bytes a reviewer reads: the merge seen from the REVIEWED head, as a remerge-diff, in both conflict styles.
#                                        The tracker's limit (204,800) is on the SUM over a stack's layers.
# Nothing here touches a working tree or a branch: push with `git push origin SHA:refs/heads/wip/NAME`.
# No textual conflict does not mean a right merge: run the tests that store a dump, format_record, lints and the package's own tests on each layer.
set -eu
c=$1; shift
tree() { t=$(git merge-tree --write-tree "$@") || { echo "conflict:" >&2; echo "$t" | grep '^CONFLICT' >&2; exit 1; }; echo "$t" | head -n 1; }
case $c in
  new) t=$(tree "$1" "$2"); git commit-tree "$t" -p "$1" -p "$2" -F "$3" ;;
  move) t=$(tree --merge-base="$1^1" "$2" "$1"); git log -1 --format=%B "$1" | git commit-tree "$t" -p "$2" -p "$(git rev-parse "$1^2")" ;;
  size) m=$(git commit-tree "$1^{tree}" -p "$2" -p "$(git rev-parse "$1^1")" -m size)
       for s in merge diff3; do echo "$s $(git -c merge.conflictStyle=$s show --remerge-diff --format= "$m" | wc -c)"; done ;;
  *) exit 2 ;;
esac
