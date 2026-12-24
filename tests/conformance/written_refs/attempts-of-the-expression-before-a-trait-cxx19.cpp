// attempts-of-the-expression-before-a-trait.cpp at -fclang-compat=19 (WP-5938).
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys -fclang-compat=19
//@ skip(clang): the option is kiln's
//@ written-refs: attempts-of-the-expression-before-a-trait-cxx19.refs
#include "attempts-of-the-expression-before-a-trait.cpp"
