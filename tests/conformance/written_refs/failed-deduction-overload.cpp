// A failed unqualified ADL call during function template deduction commits a
// Failed Deduction key carrying the ADL lookup and failure reason.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-overload.refs

namespace adl {
struct Miss {};
struct Hit {};
int probe(Hit);
}

template<class T> auto select(T t) -> decltype(probe(t)) { return probe(t); }
long select(...) { return 0; }

int use() { return select(adl::Miss{}) + select(adl::Hit{}); }
static_assert(__is_same(decltype(select(adl::Miss{})), long));
static_assert(__is_same(decltype(select(adl::Hit{})), int));
