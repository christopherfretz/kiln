// WP-6391 (spec/ast.md §18.16.4): two rows beside the qualified ones that keep their record.
// The unqualified `M` in M names a class template that a friend in another class template
// declares first: the row does not say that the name was found as the injected-class-name, as
// the row of `P` does (WP-6710). A using-declaration with `using_if_exists` that finds nothing
// has an entity of its own and no route to it: its set is not complete.
//@ written-refs: qualified-route-friend-key.refs
//@ std: c++20
namespace n {
template <class T> class It { template <class U> friend class M; };
template <class T> class M { int v; template <class U> friend class M; };
template <class T> class P { int v; template <class U> friend class P; };
void f(int);
}  // namespace n
using n::missing [[clang::using_if_exists]];
