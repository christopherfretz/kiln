// spec-destructor-qualifier-failed-lookup.cpp at -fclang-compat=19: the same rows
// (WP-6274).
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys -fclang-compat=19
//@ skip(clang): the option is kiln's
//@ written-refs: spec-destructor-qualifier-failed-lookup-cxx19.refs
#include "spec-destructor-qualifier-failed-lookup.cpp"
