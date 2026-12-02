// in-class-ctor-spec-module-run.cpp through the module's declaration
// image (`-fkiln-bmi-image`; a run test builds two-step): the image
// carries which pattern members are class-scope specializations matched
// only in an instantiation (spec/modules.md §11.11), so
// `Q<int *>::Q(int *)` stays explicit and `f((int *)0)` picks the
// ellipsis (WP-3861).
//@ module: icspec=Inputs/in-class-ctor-spec.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ expect: run
//@ std: c++20
import icspec;
char f(...);
int f(Q<int *>);
static_assert(sizeof(f((int *)0)) == 1);
static_assert(!__is_convertible(int *, Q<int *>));
static_assert(__is_constructible(Q<int *>, int *));
int main() { return Q<int *>((int *)0).v == 2 ? 0 : 1; }
