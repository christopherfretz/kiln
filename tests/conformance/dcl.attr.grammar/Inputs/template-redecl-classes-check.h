// The layouts of template-redecl-classes.h: size, alignment, offset of `i`.
#define CHECK(size, align, off, ...)                                           \
  static_assert(sizeof(__VA_ARGS__) == size);                                  \
  static_assert(alignof(__VA_ARGS__) == align);                                \
  static_assert(__builtin_offsetof(__VA_ARGS__, i) == off)
// Without an offset, which the size gives: `__builtin_offsetof` of a partial
// specialization has a written-reference key without a place (WP-5886).
#define CHECK_PARTIAL(size, align, ...)                                        \
  static_assert(sizeof(__VA_ARGS__) == size);                                  \
  static_assert(alignof(__VA_ARGS__) == align)
CHECK(5, 1, 1, First<int>);
CHECK(9, 1, 1, First<double>);
CHECK(5, 1, 1, Middle<int>);
CHECK(5, 1, 1, Def<int>);
CHECK(64, 64, 4, AlignFirst<int>);
CHECK(64, 64, 0, UnionFirst<int>);
CHECK(5, 1, 1, ClassFirst<int>);
CHECK(6, 2, 1, Both<int>);
CHECK(64, 64, 4, StrictFirst<int>);
CHECK(64, 64, 4, StrictLast<int>);
CHECK(32, 32, 1, Steps<int>);
CHECK(32, 32, 4, Keyword<int>);
CHECK(64, 64, 4, GnuThenKeyword<int>);
CHECK(8, 4, 4, DepFirst<int>);
CHECK(32, 32, 4, DepDef<int>);
CHECK(8, 8, 4, DepLast<int>);
CHECK(5, 1, 1, DepPacked<int>);
CHECK(8, 4, 4, After<int>);
CHECK(5, 1, 1, Friend<int>);
CHECK(5, 1, 1, Outer<int>::M);
CHECK(64, 64, 4, Outer<int>::A);
CHECK(9, 1, 1, Outer<int>::MT<int>);
CHECK(5, 1, 1, Outer<int>::In<int>);
CHECK_PARTIAL(8, 4, Outer<int>::P<int *>);
CHECK(8, 4, 4, Outer<short>::M);
CHECK(5, 1, 1, Outer<long>::A);
CHECK(32, 32, 4, Outer<short>::MT<int>);
CHECK(5, 1, 1, Spec<int>);
CHECK_PARTIAL(8, 4, Spec<int *>);
CHECK_PARTIAL(5, 1, Spec<int &>);
CHECK(8, 4, 4, Spec<char>);
CHECK(8, 4, 4, Spec<long>);
CHECK(5, 1, 1, Spec<short>);
static_assert(local_size<int> == 5);
#undef CHECK
#undef CHECK_PARTIAL
