// The search for a newer declaration ends at the one the using-declaration
// named. The importer declares the function first, without the default argument
// the module's header has; the module's using-declaration named the one with it.
// A declaration of the importer is no newer one ([over.match.viable]/2.3;
// clang 22 and 19 and GCC 16.1 agree, GCC 14 calls f(long); WP-5941).
//@ expect: run
//@ std: c++20
//@ module: redeclared_named_first=Inputs/redeclared-after-using-named-first.cppm
//@ stdout: 5
namespace n {
int f(int, int);
int f(long);
} // namespace n
import redeclared_named_first;
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", q::f(0)); }
