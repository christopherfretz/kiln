// The initializer list of a local array of trivially copyable elements may
// become one constant that is copied. The user-provided copy constructor of an
// element is still called, once for each element (WP-6272).
//@ std: c++20
//@ expect: run
//@ stdout: Plain 11 12 13 14 15 16 calls 6
//@ stdout: Pick<true> 11 12 13 14 15 16 calls 6
//@ stdout: Pick<false> 1 2 3 4 5 6 calls 0
//@ stdout: const Pick<true> 11 12 13 14 15 16 calls 6
extern "C" int printf(const char *, ...);
int calls;
// The copy members with `requires(!User)` are ruled out in Pick<true>.
template <bool User> struct Pick {
    int v;
    constexpr Pick(int i) : v(i) {}
    Pick(const Pick &) requires(!User) = default;
    Pick(const Pick &o) requires User : v(o.v + 10) { ++calls; }
    Pick &operator=(const Pick &) requires(!User) = default;
    Pick &operator=(const Pick &o) requires User { v = o.v + 10; return *this; }
};
struct Plain {
    int v;
    constexpr Plain(int i) : v(i) {}
    Plain(const Plain &o) : v(o.v + 10) { ++calls; }
    Plain &operator=(const Plain &o) { v = o.v + 10; return *this; }
};
template <class T> struct Const { const T t; };
template <class T> void show(const char *name) {
    constexpr T a = 1, b = 2, c = 3, d = 4, e = 5, f = 6;
    calls = 0;
    T x[6] = {a, b, c, d, e, f};
    printf("%s %d %d %d %d %d %d calls %d\n", name, x[0].v, x[1].v, x[2].v, x[3].v, x[4].v, x[5].v, calls);
}
int main() {
    show<Plain>("Plain");
    show<Pick<true>>("Pick<true>");
    show<Pick<false>>("Pick<false>");
    constexpr Pick<true> a = 1, b = 2, c = 3, d = 4, e = 5, f = 6;
    calls = 0;
    Const<Pick<true>> x[6] = {{a}, {b}, {c}, {d}, {e}, {f}};
    printf("const Pick<true> %d %d %d %d %d %d calls %d\n", x[0].t.v, x[1].t.v, x[2].t.v, x[3].t.v, x[4].t.v, x[5].t.v, calls);
}
