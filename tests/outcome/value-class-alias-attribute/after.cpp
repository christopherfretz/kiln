struct S { unsigned x = 0; int y = 5; };
extern "C" int impl() { return 1; }
template <S V> int f();
template <> __attribute__((alias("impl"))) int f<S{}>();
