# Verifier error: member typedef of a class instantiated in a module

A class template whose member typedef names a dependent member type
(`using bad = typename TrB<T>::type;`), instantiated inside a module
interface (`N<long>`), trips the written-reference verifier in a unit that
imports the module through its image. A bare `import m;` is enough. The
importer built by replay is clean, and so is the image importer without the
verifier. The module interface itself builds cleanly under the verifier.

Reproduces at commit `c944493b951ce813bbbba9c51e8be8c034113c60`.

Files: `m.cppm` (the module interface) and `use.cpp` (`import m;`).

## Commands

```
export KILN_VERIFY_WRITTEN_REFS=1

# Module image: the importer fails.
kiln++ -std=c++20 -fkiln-written-ref-keys -fkiln-bmi-image --precompile m.cppm -o m.pcm
kiln++ -std=c++20 -fkiln-written-ref-keys -fsyntax-only -fkiln-bmi-image -fmodule-file=m=m.pcm use.cpp

# Replay: the importer is clean (rc 0).
kiln++ -std=c++20 -fkiln-written-ref-keys --precompile m.cppm -o m-replay.pcm
kiln++ -std=c++20 -fkiln-written-ref-keys -fsyntax-only -fmodule-file=m=m-replay.pcm use.cpp
```

The image importer exits with rc 1:

```
m.cppm:4:60: error: kiln internal check failed (written-reference ranges): dependent type 'type' in instantiated declaration 'bad' has neither specialization row nor spec-miss
    4 | template <class T> struct N { using bad = typename TrB<T>::type; };
      |                                                            ^
1 error generated.
```

Each module build exits with rc 0. Without `KILN_VERIFY_WRITTEN_REFS=1`
the image importer also exits with rc 0. If the instantiation
`using p = N<long>::bad;` is removed from `m.cppm`, the image importer is
clean. clang++-22 builds and imports the module without diagnostics.
