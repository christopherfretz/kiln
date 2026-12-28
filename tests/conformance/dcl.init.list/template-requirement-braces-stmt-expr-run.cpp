// [expr.prim.req.general]. A statement expression in a requirement holds
// a reference declared with doubled braces, in direct or copy list form.
//@ expect: run
//@ std: c++26
//@ args: -w
//@ stdout: 0 0
//@ xfail(kiln): The reference in the statement expression makes both requirements true. A later ticket can address this if needed.
extern "C" int printf(const char *, ...);
template <class T> bool q(int i) { return requires { ({ const int &k{{i}}; }); }; }
template <class T> bool q2(int i) { return requires { ({ const int &k = {{i}}; }); }; }
int main() { printf("%d %d\n", q<int>(1), q2<int>(1)); }
