// Closure types in the initializers of static data members.
int sink(int);
template <class F> int take(F f) { return f(1); }
struct A {
    static inline auto a = [](int i) { return i; };
    static inline auto b = [](int i) { return i + 1; };
    static constexpr auto c = [](long i) { return i; };
    static inline auto g = [](auto i) { return i; };
    static inline int x = take([](int i) { return i; });
    static const int k = [](int i) { return i + 1; }(1);
    int f = [](int i) { return sink(i); }(1);
    int h = [](int i) { return sink(i); }(2);
    int d(int v = [](int i) { return sink(i); }(3)) { return v; }
    struct In { static inline auto e = [](int i) { return i; }; };
};
namespace n {
    struct B { static inline auto a = [](int i) { return i; }; };
    inline auto v = [](int i) { return i; };
}
template <class T> struct C {
    static inline auto a = [](T i) { return i; };
    static int o;
    static T t;
    struct N { static int y; };
};
template <class T> int C<T>::o = [](int i) { return sink(i); }(1);
template <class T> T C<T>::t = [](T i) { return sink(i); }(1);
template <class T> int C<T>::N::y = [](int i) { return sink(i); }(1);
struct L {
    static inline auto l = [](int i) {
        struct M { int m() { return sink(1); } };
        static int s = sink(2);
        return M().m() + s;
    };
};
struct O { static int o; };
inline int O::o = [](int i) { return sink(i); }(1);
template <> inline int C<char>::o = [](int i) { return sink(i); }(1);
int use() {
    A a;
    return A::a(1) + A::b(1) + A::c(1) + A::g(1) + A::x + A::k + a.f + a.d() + A::In::e(1)
        + n::B::a(1) + n::v(1) + take(A::a) + take(n::v) + C<int>::a(1) + C<int>::o + C<int>::t
        + C<int>::N::y + L::l(1) + O::o + C<char>::o;
}
// idle _ZN1A1kE
// idle _ZN1CIcE1aE
// idle _ZN1CIcE1tE
// idle _ZNK1CIcE1aMUlcE_clEc
// left _Z4takeIN1AUliE1_EEiT_
// left _Z4takeIN1AUliE_EEiT_
// left _ZGVZNK1LUliE5_clEiE1s
// left _ZNK1A2InUliE3_clEi
// left _ZNK1AUlT_E_clIiEEDaS0_
// left _ZNK1AUliE0_clEi
// left _ZNK1AUliE1_clEi
// left _ZNK1AUliE_clEi
// left _ZNK1AUllE_clEl
// left _ZNK1CIcEUliE7_clEi
// left _ZNK1CIiEUliE8_clEi
// left _ZNK1LUliE5_clEi
// left _ZNK1OUliE6_clEi
// left _ZNK1n1BUliE4_clEi
// left _ZZNK1LUliE5_clEiE1s
// left _ZZNK1LUliE5_clEiEN1M1mEv
