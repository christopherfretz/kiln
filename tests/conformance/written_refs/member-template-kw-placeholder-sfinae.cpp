// Failed written-reference row for `p->template _<...>` on a class with
// ambiguous placeholder `_` members falls through to member lookup and records
// `fail=sema_placeholder_ambiguous` with no `found=` and no `naming=`
// (WP-5530).
//@ std: c++26
//@ args: -fkiln-written-ref-keys
//@ written-refs: member-template-kw-placeholder-sfinae.refs

struct S { int _; int _; };
template<class T> auto f(T* p, int) -> decltype(p->template _<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
int q(S* s) { return f(s, 0); }
