#!/usr/bin/env bash
# The two toolchain trees kiln's CI lanes use and Debian does not ship together. Idempotent.
# usage: KILN_TREES=<folder with 2 GB free> toolchain-trees.sh     needs clang 22 and 19 with both libc++ from the package manager
#   $KILN_TREES/llvm22cxx19 : LLVM 22 tools + libc++ 19 headers and libraries (a symlink farm over /usr/lib/llvm-{22,19})
#   $KILN_TREES/gcc16       : /usr/local of the official Docker image gcc:16.1.0-trixie (the image kiln's CI runs in)
set -euo pipefail
R=${KILN_TREES:?set KILN_TREES to a folder}

T=$R/llvm22cxx19
if [ ! -e "$T/include/c++/v1/vector" ] || [ ! -e "$T/bin/llc" ] || [ -L "$T/bin" ]; then
  [ ! -L "$T/bin" ] || rm -f "$T/bin"
  # bin/ must be a real directory: headers are found through bin/../include, which would follow a linked bin/ to LLVM 22.
  mkdir -p "$T/include/c++" "$T/lib" "$T/bin"
  for e in /usr/lib/llvm-22/*; do n=$(basename "$e"); case $n in include|lib|bin) ;; *) ln -sfn "$e" "$T/$n";; esac; done
  for e in /usr/lib/llvm-22/bin/*; do ln -sfn "$e" "$T/bin/$(basename "$e")"; done
  for e in /usr/lib/llvm-22/include/*; do n=$(basename "$e"); [ "$n" = c++ ] || ln -sfn "$e" "$T/include/$n"; done
  ln -sfn /usr/lib/llvm-19/include/c++/v1 "$T/include/c++/v1"
  for h in cxxabi.h __cxxabi_config.h; do [ ! -e "/usr/lib/llvm-19/include/$h" ] || ln -sfn "/usr/lib/llvm-19/include/$h" "$T/include/$h"; done
  for e in /usr/lib/llvm-22/lib/*; do n=$(basename "$e"); case $n in libc++*|libunwind*) ;; *) ln -sfn "$e" "$T/lib/$n";; esac; done
  for e in /usr/lib/llvm-19/lib/libc++* /usr/lib/llvm-19/lib/libunwind*; do ln -sfn "$e" "$T/lib/$(basename "$e")"; done
fi

G=$R/gcc16
if [ ! -x "$G/usr/local/bin/g++" ]; then
  mkdir -p "$G"
  python3 -I - "$G" "$(dpkg --print-architecture)" <<'PY'
import hashlib, json, os, subprocess, sys, tempfile, urllib.request
dest, arch = sys.argv[1:3]
REPO, TAG, REG = "library/gcc", "16.1.0-trixie", "https://registry-1.docker.io/v2/"
tok = json.load(urllib.request.urlopen(f"https://auth.docker.io/token?service=registry.docker.io&scope=repository:{REPO}:pull"))["token"]
class NoAuthRedirect(urllib.request.HTTPRedirectHandler):       # blobs redirect to a CDN: do not send the token there
    def redirect_request(self, *a):
        r = super().redirect_request(*a)
        if r: r.headers.pop("Authorization", None); r.unredirected_hdrs.pop("Authorization", None)
        return r
op = urllib.request.build_opener(NoAuthRedirect)
ACC = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json"
def get(path): return op.open(urllib.request.Request(REG + REPO + path, headers={"Authorization": "Bearer " + tok, "Accept": ACC}))
def checked(digest):
    b = get("/manifests/" + digest).read()
    assert "sha256:" + hashlib.sha256(b).hexdigest() == digest, digest
    return json.loads(b)
idx = json.load(get("/manifests/" + TAG))
m = checked(next(x["digest"] for x in idx["manifests"] if x["platform"]["architecture"] == arch and x["platform"]["os"] == "linux"))
for l in m["layers"]:
    with tempfile.NamedTemporaryFile(dir=dest) as f:
        h = hashlib.sha256()
        with get("/blobs/" + l["digest"]) as r:
            while c := r.read(1 << 20): h.update(c); f.write(c)
        f.flush(); assert "sha256:" + h.hexdigest() == l["digest"], l["digest"]
        names = subprocess.run(["tar", "tf", f.name], capture_output=True, text=True, check=True).stdout.split("\n")
        if any(n.startswith("usr/local/") and len(n) > 11 for n in names):
            subprocess.run(["tar", "xf", f.name, "-C", dest, "--no-same-owner", "--exclude=*/.wh.*", "usr/local"], check=True)
            print("layer", l["digest"][:19], l["size"], "extracted")
PY
fi
"$G/usr/local/bin/g++" --version | head -1
grep -hm1 "define _LIBCPP_VERSION" "$T/bin/../include/c++/v1/__config"
# Tests with GCC 16.1's <meta> look for .toolchain/gcc-16.1.0-image/usr/local in an enclosing directory of the checkout and pass WITHOUT testing
# when it is missing: KILN_WORKTREES is the folder that holds the checkouts.
if [ -n "${KILN_WORKTREES:-}" ]; then
  mkdir -p "$KILN_WORKTREES/.toolchain/gcc-16.1.0-image/usr"
  ln -sfn "$G/usr/local" "$KILN_WORKTREES/.toolchain/gcc-16.1.0-image/usr/local"
fi
