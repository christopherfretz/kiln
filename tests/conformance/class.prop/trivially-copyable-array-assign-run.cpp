// A defaulted assignment copies an array member with `memcpy` if its elements
// are trivially copyable. A user-provided assignment operator that is selected
// is called for every element, also when the class has a trivial one that its
// constraints rule out (WP-6272).
//@ std: c++20
//@ expect: run
//@ stdout: Plain 11 12 13 5
//@ stdout: Pick<true> 11 12 13 5
//@ stdout: Pick<false> 1 2 3 5
//@ stdout: two dimensions 11 12 13 14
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
template <class T> struct Holder { T m[3]; int b; };
template <class T> void show(const char *name) {
    Holder<T> x{{1, 2, 3}, 5}, y{{0, 0, 0}, 0};
    y = x;
    printf("%s %d %d %d %d\n", name, y.m[0].v, y.m[1].v, y.m[2].v, y.b);
}
struct Two { Pick<true> m[2][2]; };
int main() {
    show<Plain>("Plain");
    show<Pick<true>>("Pick<true>");
    show<Pick<false>>("Pick<false>");
    Two x{{{1, 2}, {3, 4}}}, y{};
    y = x;
    printf("two dimensions %d %d %d %d\n", y.m[0][0].v, y.m[0][1].v, y.m[1][0].v, y.m[1][1].v);
}
