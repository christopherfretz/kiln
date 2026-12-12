// A failed `Alias` key repeated after a redeclaration of the function
// template its lookup finds (WP-4985, spec/ast.md §18.14.12): the alias
// substitution's binding coverage compares a found function modulo
// redeclaration identity, so `A<n::K>` is not diverged; `p2`'s default
// template argument repeats the same alias identity once more, against the
// committed key. `B<m::K>` is the negative: the redeclaration of `g` adds a
// default argument, so the two runs' found declarations differ and the key
// is diverged; `q`'s second run substitutes, so its key is too (WP-5001).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-redecl-repeat-alias.refs

namespace n { struct K {}; template <class T> int tj(const T &); }
template <class T> using A = decltype(tj(*(const T *)nullptr), fail(*(const T *)nullptr));
template <class T, class = A<T>> constexpr bool p(int) { return true; }
template <class T> constexpr bool p(...) { return false; }
bool a1 = p<n::K>(0);
namespace n { template <class T> int tj(const T &) { return 0; } }
bool a2 = p<n::K>(0);
template <class T, class = A<T>> constexpr bool p2(int) { return true; }
template <class T> constexpr bool p2(...) { return false; }
bool a3 = p2<n::K>(0);

namespace m { struct K {}; int g(const K &, int); }
template <class T> using B = decltype(g(*(const T *)nullptr));
template <class T, class = B<T>> constexpr bool q(int) { return true; }
template <class T> constexpr bool q(...) { return false; }
bool b1 = q<m::K>(0);
namespace m { int g(const K &, int = 0); }
bool b2 = q<m::K>(0);
