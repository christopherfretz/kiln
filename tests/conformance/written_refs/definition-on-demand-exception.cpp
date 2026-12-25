// The exception specification of `sw<H>` is made in the body of `f`, which needs
// it first, but `f` is not its record (spec/ast.md §18.14.11, WP-5834). A build
// with debug assertions stops here when what the specification reads goes to
// the record of `f`.
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ written-refs: definition-on-demand-exception.refs
template <bool B> struct ic { static constexpr bool value = B; };
template <class T> struct nmc : ic<__is_nothrow_constructible(T, T &&)> {};
template <class T> constexpr int sw(T &) noexcept(nmc<T>::value) {
  return noexcept(T(static_cast<T &&>(*(T *)0)));
}
struct H { int i; };
constexpr int f(H a) { return sw(a); }
