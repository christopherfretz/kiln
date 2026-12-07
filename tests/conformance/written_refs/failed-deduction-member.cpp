// A failed member-type lookup during function template deduction commits a
// Failed Deduction key with its unresolved lookup and failure point.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-member.refs

struct Empty {};
struct HasType {
  using type = int;
};

template<class T> typename T::type pick(T) { return 1; }
long pick(...) { return 0; }

int use() { return pick(Empty{}) + pick(HasType{}); }
static_assert(__is_same(decltype(pick(Empty{})), long));
static_assert(__is_same(decltype(pick(HasType{})), int));
