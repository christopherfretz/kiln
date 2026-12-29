struct S { unsigned x = 0; int y = 5; };
template <S V> int f() { return 1; }
template <class T> int k() {
  if constexpr (sizeof(T) == 1) return f<S{}>(); else return 2;
}
int g() { return k<int>(); }
