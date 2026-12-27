// Template parameters whose type depends on another, or is deduced.
int sink(int);
template <class T> struct is { static constexpr bool value = true; };
template <bool B, class T = void> struct en { using type = T; };
template <class T, typename en<is<T>::value, int>::type = 0> int f1(T t) { return sink(t); }
template <auto V> int f2() { return sink(int(V)); }
template <auto V> struct A2 { int g() { return sink(int(V)); } };
template <class T, T V> int f3() { return sink(int(V)); }
template <class T, T V> struct C3 { T g() { return V; } };
template <auto... V> int f4() { return sink(sizeof...(V)); }
template <class T, T... V> int f5() { return sink(sizeof...(V)); }
template <decltype(auto) V> int f6() { return sink(int(V)); }
struct M {
    template <class T, typename en<is<T>::value, bool>::type = true> M(T t) { sink(t); }
    template <auto V> int h() { return V; }
};
template <class T> struct N {
    template <typename en<sizeof(T) == 4, int>::type = 0> int h() { return 1; }
    template <T V> int k() { return V; }
};
template <int I, long J = I> int f7() { return J; }
template <int I, class T = char, T* P = nullptr> int f8() { return I; }
int use() {
    M m(3);
    return f1(2) + f2<3>() + f2<'c'>() + A2<5>().g() + A2<true>().g() + f3<int, 4>() + C3<long,
        6>().g() + f4<1, 2u, 'c'>() + f4<>() + f5<int, 1, 2>() + f5<char>() + f6<3>() + m.h<3>() +
        N<int>().h() + N<int>().k<3>() + f7<3>() + f8<2>();
}
// idle _ZN1M{C1,C2,C5}EOS_ _ZN1M{C1,C2,C5}ERKS_ _ZN1M{D1,D2,D5}Ev _ZN1NIiE{C1,C2,C5}Ev
// idle _ZN2A2ILb1EE{C1,C2,C5}Ev _ZN2A2ILi5EE{C1,C2,C5}Ev _ZN2C3IlLl6EE{C1,C2,C5}Ev
// idle _ZN2isIiE5valueE
// left _Z2f1IiLi0EEiT_
// left _Z2f2ILc99EEiv
// left _Z2f2ILi3EEiv
// left _Z2f3IiLi4EEiv
// left _Z2f4IJEEiv
// left _Z2f4IJLi1ELj2ELc99EEEiv
// left _Z2f5IcJEEiv
// left _Z2f5IiJLi1ELi2EEEiv
// left _Z2f6ILi3EEiv
// left _Z2f8ILi2EcLPc0EEiv
// left _ZN1M1hILi3EEEiv
// left _ZN1MC1IiLb1EEET_
// left _ZN1MC2IiLb1EEET_
// left _ZN1MC5IiLb1EEET_
