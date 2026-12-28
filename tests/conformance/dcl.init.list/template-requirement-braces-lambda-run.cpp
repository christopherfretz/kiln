// A statement expression inside a generic lambda can name a local
// variable without depending on the template parameter. Its checked
// braces do not change the branch on substitution (WP-6441).
//@ expect: run
//@ std: c++20
//@ args: -Wno-many-braces-around-scalar-init
//@ stdout: 1 1
extern "C" int printf(const char *, ...);
int f(int n) {
  return [](auto t, int i) {
    if constexpr (requires { ({ int k = i; int{{k}}; }); }) return 1; else return 2;
  }(1, n);
}
int g(int n) { return [](auto t, int i) { return requires { sizeof(({ int k = i; int{{k}}; })); }; }(1, n); }
int main() { printf("%d %d\n", f(1), g(1)); }
