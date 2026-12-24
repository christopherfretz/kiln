// A template declared with `S<T, 1>` and defined with `S<T, 2 - 1>` is one
// template ([temp.over.link]/6 makes the pair ill-formed, no diagnostic
// required). Its symbol has the constant as the FIRST declaration writes it.
// clang 19 and 22 write it as the latest declaration at the first use does
// (`_Z1gIiQ1SIT_XmiLi2ELi1EEEEiS0_`), so an object from clang and one from
// kiln do not link here (docs/status/deviations.md; WP-6030, WP-6092).
//@ expect: run
//@ std: c++20
//@ skip(clang): the symbol follows the latest declaration
//@ stdout: 1 1
template <class T, int N> concept S = sizeof(T) >= N;
template <class T> requires S<T, 1> int g(T);
template <class T> requires S<T, 2 - 1> int g(T) { return 1; }
int symbol(int) __asm__("_Z1gIiQ1SIT_Li1EEEiS0_");

extern "C" int printf(const char *, ...);
int main() { printf("%d %d\n", g(0), symbol(0)); }
