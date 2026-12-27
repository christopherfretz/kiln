// Member types of alias template specializations.
int sink(int);
template <class T> struct A {
    T v;
    using type = T;
    using value_type = T;
    struct In { T q; };
    template <class U> using re = U;
};
template <class T, class U> struct P { using type = T; using first = U; };
template <class T> struct Tr { using cat = T; using ref = T&; };
template <class T> using aa = A<T>;
template <class T> using an = A<A<T>>;
template <class T> using ap = P<T, int>;
template <class T, class U> using asw = P<U, T>;
template <class T, class U> using aeq = P<T, U>;
template <class T> using ty = typename A<T>::type;
template <class T> using id = T;
template <class T> using ctr = Tr<typename A<T>::type>;
template <class T> using ad = A<ty<T>>;
template <class T, class U = int> using adf = P<T, U>;
template <class T> using aco = const A<T>;
template <class T> typename aa<T>::type b1(T) { return T(); }
template <class T> typename an<T>::value_type b2(T) { return {}; }
template <class T> typename ap<T>::type b3(T) { return T(); }
template <class T, class U> typename asw<T, U>::first b4(T, U) { return T(); }
template <class T, class U> typename aeq<T, U>::type b5(T, U) { return T(); }
template <class T> typename ctr<T>::cat b6(T) { return T(); }
template <class T> typename ad<T>::type b7(T) { return T(); }
template <class T> typename id<A<T>>::type b8(T) { return T(); }
template <class T> typename adf<T>::type b9(T) { return T(); }
template <class T> typename Tr<aa<T>>::cat c1(T) { return {}; }
template <class T> typename Tr<ty<T>>::cat c2(T) { return T(); }
template <class T> typename aa<ty<T>>::type c3(T) { return T(); }
template <class T> typename aa<T>::In c4(T) { return {}; }
template <class T> typename aa<int>::type c5(T) { return 1; }
template <class T> typename aa<T>::template re<T> c6(T) { return T(); }
template <class T> typename aco<T>::type c7(T) { return T(); }
template <class T> void c8(T, typename aa<T>::type*, typename aeq<T, T>::type,
    typename ap<T>::type) {
}
int use() {
    b1(1); b2(1); b3(1); b4(1, 'c'); b5(1, 'c'); b6(1); b7(1); b8(1); b9(1); c1(1); c2(1); c3(1);
    c4(1); c5(1); c6(1); c7(1); c8(1, (int*)0, 1, 1); return 0;
}
// idle _Z4sinki
// left _Z2b1IiEN2aaIT_E4typeES1_
// left _Z2b2IiEN2anIS0_IT_EE10value_typeES1_
// left _Z2b3IiEN2apIT_iE4typeES1_
// left _Z2b4IicEN3aswIT0_T_E5firstES2_S1_
// left _Z2b5IicEN3aeqIT_T0_E4typeES1_S2_
// left _Z2b6IiEN3ctrIN1AIT_E4typeEE3catES2_
// left _Z2b7IiEN2adINS0_IT_E4typeEE4typeES1_
// left _Z2b8IiEN2idIT_E4typeES1_
// left _Z2b9IiEN3adfIT_iE4typeES1_
// left _Z2c3IiEN2aaINS0_IT_E4typeEE4typeES1_
// left _Z2c4IiEN2aaIT_E2InES1_
// left _Z2c6IiEN2aaIT_E2reIS1_EES1_
// left _Z2c7IiEN3acoIT_E4typeES1_
// left _Z2c8IiEvT_PN2aaIS0_E4typeEN3aeqIS0_S0_E4typeENS5_IS0_iE4typeE
