// attempt-redecl-repeat.cpp in the other order (WP-4985, spec/ast.md
// §18.14.12): the definition of `toJSON` comes first and a plain
// redeclaration sits between the two attempts. The `It<n::K>` key keeps the
// first run's route to the definition and is not diverged. The namespace is
// reopened between the attempts so that written_refs_carry's PCH prefix
// holds the first run and the repeat is in the consumer.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-redecl-repeat-rev.refs

namespace n {
template <class T> struct It { bool operator!=(const It &) const; };
template <class T> struct O {};
struct V { template <class T, class = decltype(toJSON(*(const T *)nullptr))> V(const T &); };
bool operator!=(const V &, const V &);
struct K {};
template <class T> V toJSON(const O<T> &) { throw 0; }
inline bool a(It<K> x, It<K> y) { return x != y; }
}

namespace n {
template <class T> V toJSON(const O<T> &);
inline bool b(It<K> x, It<K> y) { return x != y; }
}
