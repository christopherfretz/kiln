// Members of alias template specializations in the forms of a signature.
template <class T> struct A {
    T v;
    using type = T;
    template <class U> using re = U;
    template <class U> struct Me { using type = U; };
    struct In { using type = T; };
};
template <class T, class U> struct P { using type = T; using first = U; };
template <class T> struct Tr { using cat = T; };
template <class T> using aa = A<T>;
template <class T> using ap = P<T, int>;
template <class T> using ab = aa<T>;
template <class T> using ptr = T*;
template <class T> typename aa<T>::template Me<T>::type d1(T) { return {}; }
template <class T> int d2(T, void (*)(typename aa<T>::type)) { return {}; }
template <class T> int d3(T, typename aa<T>::type (&)[3]) { return {}; }
template <class T> int d4(T, typename ap<T>::type (*)(int)) { return {}; }
template <class T> int d5(T, int aa<T>::*) { return {}; }
template <class... T> int d6(T..., typename aa<T>::type...) { return {}; }
template <class T> typename aa<T>::In::type d7(T) { return {}; }
template <class T> typename ab<T>::type d8(T) { return {}; }
template <class T> typename aa<T>::type d9(T, const typename ap<T>::first&) { return {}; }
template <class T> int e1(T, typename aa<T>::type A<T>::*) { return {}; }
template <class T> int e2(T, P<int, T>*, ptr<typename aa<T>::type>, typename aa<T>::type) {
    return {};
}
template <class T> typename A<typename aa<T>::type>::In::type e3(T) { return {}; }
template <class T> typename aa<typename aa<T>::type>::type e4(T) { return {}; }
int gi(int) { return 1; }
void gg(int) {}
int use() {
    int i = 1; int a[3]; d1(1); d2(1, gg); d3(1, a); d4(1, gi); d5(1, (int A<int>::*)0);
    d6<int, char>(1, 'c', 1, 'c'); d7(1); d8(1); d9(1, 1); e1(1, (int A<int>::*)0);
    e2(1, (P<int, int>*)0, &i, 1); e3(1); e4(1); return 0;
}
// left _Z2d1IiEN2aaIT_E2MeIS1_E4typeES1_
// left _Z2d2IiEiT_PFvN2aaIS0_E4typeEE
// left _Z2d3IiEiT_RA3_N2aaIS0_E4typeE
// left _Z2d4IiEiT_PFN2apIS0_iE4typeEiE
// left _Z2d6IJicEEiDpT_DpN2aaIS0_E4typeE
// left _Z2d7IiEN2aaIT_E2In4typeES1_
// left _Z2d8IiEN2abIT_E4typeES1_
// left _Z2d9IiEN2aaIT_E4typeES1_RKN2apIS1_iE5firstE
// left _Z2e1IiEiT_M1AIS0_ENS2_4typeE
// left _Z2e2IiEiT_P1PIiS0_EPN1AIS0_E4typeES6_
// left _Z2e4IiEN2aaINS0_IT_E4typeEE4typeES1_
