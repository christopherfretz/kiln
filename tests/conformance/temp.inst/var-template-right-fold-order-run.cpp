//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 substitute the elements of a right fold from the last to the first
//@ skip(gcc): g++ 13, 14 and 16 use the initial operand after all elements
// WP-5674: a fold-expression substitutes its initial operand, then the elements
// from the first to the last, also in a right fold, and combines them only
// then. So the variables and functions that the elements name are defined in
// that order, those of the conversions of the combinations last
// (docs/status/deviations.md). The order is unspecified
// ([basic.start.dynamic]/1), but programs see it.
extern "C" int printf(const char *, ...);
inline int order[100], count;
template<int N> struct S { int id; S() : id(N) { order[count++] = N; } };
template<class T> T v = T();
template<class T> struct ToInt { int a; operator int() const { return v<S<30 + sizeof(T) - 4>>.id - 30 + a; } };
template<int N> int f() { return v<S<N>>.id; }
int id(int x) { return x; }
template<int... N> int elements() { return (v<S<N>>.id + ...); }
template<int I, int... N> int initial() { return (v<S<N>>.id + ... + v<S<I>>.id); }
template<int I, int... N> int left() { return (v<S<I>>.id + ... + v<S<N>>.id); }
template<int... N> int functions() { return (f<N>() + ... + f<10 + sizeof...(N) - 3>()); }
template<int... N> int comma() { return ((void)v<S<N>>.id, ..., 0); }
template<int... N> int logical() { return (v<S<N>>.id && ...); }
template<int I, int... N> int operands() { return (id(ToInt<int>{v<S<N>>.id}) + ... + v<S<I>>.id); }
template<int I, int... N> int converted() { return (ToInt<unsigned>{v<S<N>>.id} + ... + v<S<I>>.id); }
int main() {
  int r = elements<1, 2, 3>() + initial<4, 5, 6>() + left<7, 8, 9>() + functions<11, 12, 13>();
  r += comma<14, 15>() + logical<16, 17>() + operands<18, 19, 20>() + converted<21, 22, 23>();
  int want[] = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 30, 20, 21, 22, 23};
  for (int i = 0; i < count; ++i)
    if (i >= 24 || order[i] != want[i]) return printf("%d is number %d\n", order[i], i), 1;
  return count != 24 ? 2 : r != 6 + 15 + 24 + 46 + 1 + 57 + 66 ? 3 : 0;
}
