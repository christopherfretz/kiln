// WP-4585: _BitInt widths deduce an otherwise unknown constant parameter's
// type as int. An independently deduced type takes precedence and the
// original width must fit it. Array bounds still contribute size_t.
//@ expect: run
//@ std: c++17
//@ stdout: 1 1 8 8 8 1

template<class T, T N> char bi(_BitInt(N), T);
long bi(...);
template<class T, T N> T bt(_BitInt(N));

long r[] = {
  sizeof(bi((_BitInt(100))0, (signed char)0)),
  sizeof(bi((_BitInt(127))0, (signed char)0)),
  sizeof(bi((_BitInt(128))0, (signed char)0)),
  sizeof(bi((_BitInt(2))0, false)),
  sizeof(bi((unsigned _BitInt(1))0, false))
};

template<class T, T N> constexpr T bu(unsigned _BitInt(N)) { return N; }
static_assert(__is_same(decltype(bu((unsigned _BitInt(1))0)), int));
static_assert(bu((unsigned _BitInt(1))0) == 1);

template<class T, T N> constexpr T at(int (&)[N]) { return N; }
int a[8];
static_assert(__is_same(decltype(at(a)), decltype(sizeof(0))));
static_assert(at(a) == 8);

template<class T, T N> char mixed(_BitInt(N), int (&)[N]);
long mixed(...);
static_assert(__is_same(decltype(mixed((_BitInt(8))0, a)), long));

int main() {
  for (long x : r) __builtin_printf("%ld ", x);
  __builtin_printf("%d\n", (int)__is_same(decltype(bt((_BitInt(8))0)), int));
}
