// The written-reference table (spec/ast.md §18.15.1): of placeholders with
// equal constant arguments, each has the conversion's token-less row at its
// own argument, held by its own declaration, in every place of a
// placeholder; an earlier one in a template that is not instantiated takes
// none of them (WP-6030).
//@ written-refs: type-constraint-argument-repeated.refs
//@ args: --target=aarch64-unknown-linux-gnu
//@ std: c++20
template <class T, int N> concept C = true;
struct K { constexpr operator int() const { return 1; } };

template <class Z> C<K{}> auto unused(Z z) { return z; }
C<K{}> auto variable1 = 1;
C<K{}> auto variable2 = 1;
C<K{}> auto function1() { return 1; }
C<K{}> auto function2() { return 1; }
auto trailing1() -> C<K{}> auto { return 1; }
auto trailing2() -> C<K{}> auto { return 1; }
auto *new1 = new C<K{}> auto(1);
auto *new2 = new C<K{}> auto(1);
template <class Z> C<K{}> auto template1(Z z) { return z; }
template <class Z> auto template2(Z z) -> C<K{}> auto { return z; }
int parameter1(auto (*p)(int) -> C<K{}> auto);
int parameter2(auto (*p)(int) -> C<K{}> auto);
int use = template1(1) + template2(2);
