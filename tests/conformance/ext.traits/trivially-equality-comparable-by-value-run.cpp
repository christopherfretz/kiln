// `__is_trivially_equality_comparable` tells a library that it may compare bytes.
// With a defaulted `operator==` that takes its operands by value the answer is
// no if the selected copy constructor is user-provided: here the copy halves the
// value, so 2 == 3 holds and a byte comparison would be wrong (WP-6272).
//@ std: c++20
//@ skip(gcc): g++ has no such trait
//@ expect: run
//@ stdout: Plain bytes 0 equal 1
//@ stdout: Pick<true> bytes 0 equal 1
//@ stdout: Pick<false> bytes 1 equal 0
//@ stdout: reference bytes 1 equal 0
extern "C" int printf(const char *, ...);
// The copy constructor with `requires(!User)` is ruled out in Pick<true>.
template <bool User> struct Pick {
    int v;
    constexpr Pick(int i) : v(i) {}
    Pick(const Pick &) requires(!User) = default;
    constexpr Pick(const Pick &o) requires User : v(o.v / 2) {}
    friend constexpr bool operator==(Pick, Pick) = default;
};
struct Plain {
    int v;
    constexpr Plain(int i) : v(i) {}
    constexpr Plain(const Plain &o) : v(o.v / 2) {}
    friend constexpr bool operator==(Plain, Plain) = default;
};
struct Reference {
    int v;
    constexpr Reference(int i) : v(i) {}
    constexpr Reference(const Reference &o) : v(o.v / 2) {}
    friend constexpr bool operator==(const Reference &, const Reference &) = default;
};
template <class T> bool equal(const T &a, const T &b) {
    if constexpr (__is_trivially_equality_comparable(T)) return __builtin_memcmp(&a, &b, sizeof(T)) == 0;
    else return a == b;
}
template <class T> void show(const char *name) {
    T a = 2, b = 3;
    printf("%s bytes %d equal %d\n", name, __is_trivially_equality_comparable(T), equal(a, b));
}
int main() {
    show<Plain>("Plain");
    show<Pick<true>>("Pick<true>");
    show<Pick<false>>("Pick<false>");
    show<Reference>("reference");
}
