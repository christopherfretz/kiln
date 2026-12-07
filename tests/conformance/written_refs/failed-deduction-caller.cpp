// Both an alias template and a concept calling a failing function template
// delegate to its committed Deduction key with zero unaccounted misses.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-caller.refs

struct Empty {};

template<class T> typename T::type pick(T) { return 1; }
long pick(...) { return 0; }

template<class T> using PickResult = decltype(pick(T{}));
template<class T> concept PicksInt = __is_same(decltype(pick(T{})), int);

static_assert(__is_same(PickResult<Empty>, long));
static_assert(!PicksInt<Empty>);
