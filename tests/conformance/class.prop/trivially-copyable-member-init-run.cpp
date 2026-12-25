// A defaulted copy constructor copies neighbouring members with one `memcpy`.
// A member whose selected copy constructor is user-provided is not in it, also
// when the class has a trivial copy constructor that its constraints rule out,
// and also behind a `const` member (WP-6272).
//@ std: c++20
//@ expect: run
//@ stdout: Plain 1 11 2
//@ stdout: Pick<true> 1 11 2
//@ stdout: Pick<false> 1 1 2
//@ stdout: const Plain 1 11 2
//@ stdout: const Pick<true> 1 11 2
extern "C" int printf(const char *, ...);
// The copy members with `requires(!User)` are ruled out in Pick<true>.
template <bool User> struct Pick {
    int v = 1;
    Pick() = default;
    Pick(int i) : v(i) {}
    Pick(const Pick &) requires(!User) = default;
    Pick(const Pick &o) requires User : v(o.v + 10) {}
    Pick &operator=(const Pick &) requires(!User) = default;
    Pick &operator=(const Pick &o) requires User { v = o.v + 10; return *this; }
};
struct Plain {
    int v = 1;
    Plain() = default;
    Plain(int i) : v(i) {}
    Plain(const Plain &o) : v(o.v + 10) {}
    Plain &operator=(const Plain &o) { v = o.v + 10; return *this; }
};
template <class T> struct Const { const T t; };
template <class T> struct Holder { int a = 1; T m; int b = 2; };
int main() {
    { Holder<Plain> x, y(x); printf("Plain %d %d %d\n", y.a, y.m.v, y.b); }
    { Holder<Pick<true>> x, y(x); printf("Pick<true> %d %d %d\n", y.a, y.m.v, y.b); }
    { Holder<Pick<false>> x, y(x); printf("Pick<false> %d %d %d\n", y.a, y.m.v, y.b); }
    { Holder<Const<Plain>> x, y(x); printf("const Plain %d %d %d\n", y.a, y.m.t.v, y.b); }
    { Holder<Const<Pick<true>>> x, y(x); printf("const Pick<true> %d %d %d\n", y.a, y.m.t.v, y.b); }
}
