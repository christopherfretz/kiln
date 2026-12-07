// A private member lookup that fails access checking during function template
// deduction commits a Failed Deduction key with the access failure reason.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-access.refs

class Locked {
  using type = int;
};
struct Open {
  using type = int;
};

template<class T> typename T::type pick(T) { return 1; }
long pick(...) { return 0; }

int use() { return pick(Locked{}) + pick(Open{}); }
static_assert(__is_same(decltype(pick(Locked{})), long));
static_assert(__is_same(decltype(pick(Open{})), int));
