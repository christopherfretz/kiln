// A template declared with `S<T, 1>` and defined with `S<T, 2 - 1>` is one
// template ([temp.over.link]/6 makes the pair ill-formed, no diagnostic
// required). Its symbol has the constant as the FIRST declaration writes it.
// clang 19 and 22 write it as the latest declaration at the first use does
// (`_Z1gIiQ1SIT_XmiLi2ELi1EEEEiS0_`), so an object from clang and one from
// kiln do not link here (docs/status/deviations.md; WP-6030, WP-6092).
// A partial specialization whose template parameter is `S<1> auto V` in one
// declaration and `S<2 - 1> auto V` in the other is one, too, as in GCC;
// clang has two, and the use is ambiguous.
//@ expect: run
//@ std: c++20
//@ skip(clang): the symbol follows the latest declaration, and the partial specialization is ambiguous
//@ stdout: 1 1 2
template <class T, int N> concept S = sizeof(T) >= N;
template <class T> requires S<T, 1> int g(T);
template <class T> requires S<T, 2 - 1> int g(T) { return 1; }
int symbol(int) __asm__("_Z1gIiQ1SIT_Li1EEEiS0_");

template <class T, auto V> struct P;
template <class T, S<1> auto V> struct P<T *, V>;
template <class T, S<2 - 1> auto V> struct P<T *, V> { int v = 2; };

extern "C" int printf(const char *, ...);
int main() { printf("%d %d %d\n", g(0), symbol(0), P<int *, 1>().v); }
