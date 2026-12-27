// Member types of dependent types.
int sink(int);
namespace lib {
    template <class T, T V> struct constant {
        static constexpr T value = V;
        using type = constant;
    };
    template <class T> struct is_int : constant<bool, false> {};
    template <> struct is_int<int> : constant<bool, true> {};
    template <class T> constexpr bool is_int_v = is_int<T>::value;
    template <bool B, class T = void> struct enable {};
    template <class T> struct enable<true, T> { using type = T; };
    template <bool B, class T = void> using enable_t = typename enable<B, T>::type;
    template <class T> struct unref { using type = T; };
    template <class T> struct unref<T&> { using type = T; };
    template <class T> using unref_t = typename unref<T>::type;
    template <class...> using none = void;
    template <class... T> struct common { using type = long; };
    template <class T> struct vec {
        using value_type = T;
        using iterator = T*;
        using const_iterator = const T*;
        T operator[](int) const { return T(); }
        T* begin() { return nullptr; }
    };
}
namespace n {
    template <class T> struct Tr {
        using type = T;
        using ref = T&;
        struct In { T v; };
        template <class U> struct Re { using other = U; };
        static int f(int) { return 1; }
    };
    template <class T> using al = typename Tr<T>::type;
    template <class T> struct Der : Tr<T> {
        typename Tr<T>::type g(typename Tr<T>::ref) { return T(); }
        template <class U> typename Tr<U>::type h(typename Tr<U>::type*) { return U(); }
    };
}
template <class T> typename n::Tr<T>::type a1(T) { return T(); }
template <class T> void a2(T, typename n::Tr<T>::ref) { sink(1); }
template <class T> typename n::Tr<T>::In* a3(T, const typename n::Tr<T>::In&) { return nullptr; }
template <class T> typename n::Tr<T>::template Re<T>::other a4(T) { return T(); }
template <class T> n::al<T> a5(T) { return T(); }
template <class T> typename T::value_type a6(const T& t) { return t[0]; }
template <class T> typename T::iterator a7(T& t, typename T::const_iterator, typename T::iterator) {
    return t.begin();
}
template <class T, class U> typename n::Tr<typename n::Tr<T>::type>::type a8(T,
    typename n::Tr<U>::type) {
    return T();
}
template <class T> typename lib::enable<lib::is_int<T>::value, int>::type a9(T) { return 1; }
template <class T> lib::enable_t<sizeof(T) == 4, T> b1(T) { return 1; }
template <class T> lib::enable_t<lib::is_int_v<T>, T> b2(T) { return 1; }
template <class T> typename lib::unref<T>::type&& b3(T&& t) {
    return static_cast<typename lib::unref<T>::type&&>(t);
}
template <class T> lib::unref_t<T> b4(T&& t) { return t; }
template <class T> lib::unref_t<T>* b5(T, lib::vec<typename T::value_type>) { return nullptr; }
template <class T, class = typename n::Tr<T>::type> int b6(T) { return 1; }
template <class T, class = lib::enable_t<sizeof(T) == 4>> int b7(T) { return 1; }
template <class T, class = void> struct SF { int g() { return 1; } };
template <class T> struct SF<T, lib::none<typename T::value_type>> { int g() { return 2; } };
template <class T> struct Q {
    using value_type = T;
    T operator[](int) const { return T(); }
    typename n::Tr<T>::type m(typename n::Tr<T>::In*) { return T(); }
    template <class U> typename n::Tr<U>::type mm(typename n::Tr<T>::type) { return U(); }
    template <class U> Q(U, typename n::Tr<U>::type) { sink(1); }
    Q() {}
};
template <class T> typename Q<T>::value_type c1(Q<T>) { return T(); }
template <class T> const typename n::Tr<T>::type* c2(T, typename n::Tr<T>::type**, const T*) {
    return 0;
}
template <int N> typename lib::constant<int, N>::type c3() { return {}; }
template <class... T> typename lib::common<T...>::type c4(T...) { return 1; }
int use() {
    int i = 0; lib::vec<char> s; lib::vec<int> v; Q<int> q; Q<int> q2(1, 2); n::Der<int> d; d.g(i);
    d.h<char>(0); q.m(0); q.mm<char>(1); a1(1); a1(s); a2(i, i); n::Tr<int>::In in{}; a3(1, in);
    a4(1); a5(1); a5(s); a6(v); a6(s); a7(v, v.begin(), v.begin()); a7(s, s.begin(), s.begin());
    a8<int, char>(1, 'c'); a9(1); b1(1); b2(1); b3(i); b3(s); b4(i); b4(s); b5(v, v); b6(1); b7(1);
    SF<int>().g(); SF<Q<int>>().g(); c1(q); c2(1, (int**)nullptr, (const int*)nullptr); c3<3>();
    c4(1, 2L); return 0;
}
// idle _ZN1QIiE{C1,C2,C5}EOS0_ _ZN1QIiE{C1,C2,C5}ERKS0_ _ZN1QIiE{D1,D2,D5}Ev
// idle _ZN1n2TrIN3lib3vecIcEEE1fEi _ZN1n2TrIcE1fEi _ZN1n2TrIiE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN1n2TrIiE1fEi _ZN1n2TrIiE2In{D1,D2,D5}Ev _ZN1n3DerIiE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN2SFI1QIiEvE{C1,C2,C5}Ev _ZN2SFIivE{C1,C2,C5}Ev _ZN3lib3vecIcE{C1,C2,C5}EOS1_
// idle _ZN3lib3vecIcE{C1,C2,C5}ERKS1_ _ZN3lib3vecIcE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN3lib3vecIiE{C1,C2,C5}EOS1_ _ZN3lib3vecIiE{C1,C2,C5}ERKS1_
// idle _ZN3lib3vecIiE{C1,C2,C5,D1,D2,D5}Ev _ZN3lib8constantIbLb0EE5valueE
// idle _ZN3lib8constantIbLb1EE5valueE _ZN3lib8constantIiLi3EE5valueE _ZN3lib8is_int_vIiEE
// idle _ZNK1QIiEixEi
// left _Z2a9IiEN3lib6enableIXsrNS0_6is_intIT_EE5valueEiE4typeES3_
// left _Z2b1IiEN3lib6enableIXeqstT_Li4EES2_E4typeES2_
// left _Z2b2IiEN3lib6enableIX8is_int_vIT_EES2_E4typeES2_
