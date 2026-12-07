// A function template's own dependent default template arguments record their
// rows directly into its Deduction key rather than separate DefaultArg keys.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-default.refs

struct Partial {
  using first = int;
};
struct Complete {
  using first = int;
  using second = int;
};

template<class T, class A = typename T::first, class B = typename T::second>
int pick(T) {
  return 1;
}
long pick(...) { return 0; }

int use() { return pick(Partial{}) + pick(Complete{}); }
static_assert(__is_same(decltype(pick(Partial{})), long));
static_assert(__is_same(decltype(pick(Complete{})), int));
