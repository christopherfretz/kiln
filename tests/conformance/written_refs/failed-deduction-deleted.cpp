// A call to a deleted function in a function template signature commits a
// Failed Deduction key with the deleted-function reason.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-deleted.refs

struct Blocked {};
struct Allowed {};

int helper(Blocked) = delete;
int helper(Allowed);

template<class T> auto invoke(T t) -> decltype(helper(t)) { return helper(t); }
long invoke(...) { return 0; }

int use() { return invoke(Blocked{}) + invoke(Allowed{}); }
static_assert(__is_same(decltype(invoke(Blocked{})), long));
static_assert(__is_same(decltype(invoke(Allowed{})), int));
