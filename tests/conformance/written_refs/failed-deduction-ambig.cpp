// An ambiguous member lookup over two base classes during function template
// deduction commits a Failed Deduction key with the ambiguity failure reason.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-ambig.refs

struct BaseA {
  using type = int;
};
struct BaseB {
  using type = long;
};
struct Both : BaseA, BaseB {};
struct Single : BaseA {};

template<class T> typename T::type pick(T) { return 1; }
long pick(...) { return 0; }

int use() { return pick(Both{}) + pick(Single{}); }
static_assert(__is_same(decltype(pick(Both{})), long));
static_assert(__is_same(decltype(pick(Single{})), int));
