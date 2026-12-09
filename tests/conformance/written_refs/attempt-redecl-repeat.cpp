// An attempt repeated after a redeclaration of the function template its
// lookup finds is the same attempt (WP-4985, spec/ast.md §18.14.12): the
// second `x != y` tries V's constructor template with the same arguments,
// its default argument's `toJSON` lookup now reaches the definition instead
// of the declaration, and nothing else differs. The repeat compares that row
// modulo redeclaration identity, so the `It<n::K>` key is not diverged and
// keeps the first run's route, to the declaration. The reverse order
// (definition first) is attempt-redecl-repeat-rev.cpp. The definition's body
// is `throw 0;` so that it constructs no V of its own. The namespace is
// reopened between the attempts so that written_refs_carry's PCH prefix
// holds the first run and the repeat is in the consumer.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-redecl-repeat.refs

namespace n {
template <class T> struct It { bool operator!=(const It &) const; };
template <class T> struct O {};
struct V { template <class T, class = decltype(toJSON(*(const T *)nullptr))> V(const T &); };
bool operator!=(const V &, const V &);
struct K {};
template <class T> V toJSON(const O<T> &);
inline bool a(It<K> x, It<K> y) { return x != y; }
}

namespace n {
template <class T> V toJSON(const O<T> &) { throw 0; }
inline bool b(It<K> x, It<K> y) { return x != y; }
}
