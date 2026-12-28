// [module.reach]/3. Even the first declaration in the private module
// fragment is unreachable. The importer sees an incomplete array (WP-5941).
//@ expect: run
//@ std: c++20
//@ module: private_first=Inputs/private-first.cppm
//@ stdout: 0
import private_first;
extern "C" int printf(const char *, ...);
template <class T> int bd(T (&)[]) { return 0; }
template <class T, int N> int bd(T (&)[N]) { return N; }
int main() { printf("%d\n", bd(a)); }
