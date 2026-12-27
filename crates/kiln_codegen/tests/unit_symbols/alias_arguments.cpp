// Members of alias template specializations as template arguments.
int sink(int);
template <class T> struct A {
    T v;
    using type = T;
    template <class U> using re = U;
    template <class U> struct Me { using type = U; };
};
template <class T, class U> struct P { using type = T; using first = U; };
template <class T> struct Tr { using cat = T; using ref = T&; };
template <class T> struct Fn { };
template <class... T> struct Fn2 { };
template <class T> using aa = A<T>;
template <class T> using an = A<A<T>>;
template <class T> using ap = P<T, int>;
template <class T> using ty = typename A<T>::type;
template <class T> using ad = A<ty<T>>;
template <class T> using id = T;
template <class T> using tya = typename aa<T>::type;
template <class T> using ptr = T*;
template <class T> P<typename aa<T>::type, int> b1(T) { return {}; }
template <class T> P<typename ad<T>::type, typename ad<T>::type> b2(T) { return {}; }
template <class T> P<typename an<T>::type, int>* b3(T) { return {}; }
template <class T> P<typename aa<T>::type*, int> b4(T) { return {}; }
template <class T> P<const typename ap<T>::type&, int> b5(T) { return {}; }
template <class T> P<Tr<typename ap<T>::type>, int> b6(T) { return {}; }
template <class T> typename Tr<typename ad<T>::type>::cat b7(T) { return {}; }
template <class T> typename Tr<typename aa<T>::type>::ref b8(T& t) { return t; }
template <class T> tya<T> b9(T) { return {}; }
template <class T> Tr<tya<T>> c1(T) { return {}; }
template <class T> void c2(T, P<typename aa<T>::type, typename ap<T>::first>,
    typename aa<T>::type) {
}
template <class T> P<typename aa<T>::template Me<T>::type, int> c3(T) { return {}; }
template <class T> Fn<typename aa<T>::type(typename ap<T>::type)> c4(T) { return {}; }
template <class T> Fn<typename aa<T>::type[3]> c5(T) { return {}; }
template <class T> void c6(T, id<typename aa<T>::type>, ptr<typename ap<T>::type>) {}
template <class... T> Fn2<P<typename aa<T>::type, typename ap<T>::type>(int)...>* c7(T...) {
    return {};
}
template <class T> int c8(P<typename ad<T>::type, int>*, T, void (*)(typename aa<T>::type)) {
    return {};
}
int g(int) { return 1; }
void gg(int) {}
int use() {
    int i = 1; b1(1); b2(1); b3(1); b4(1); b5(1); b6(1); b7(1); b8(i); b9(1); c1(1);
    c2(1, P<int, int>(), 1); c3(1); c4(1); c5(1); c6(1, 1, &i); c7(1, 'c');
    c8((P<int, int>*)0, 1, gg); return 0;
}
// idle _Z4sinki _ZN1PIiiE{C1,C2,C5}Ev
// left _Z2c2IiEvT_1PIN1AIS0_E4typeENS1_IS0_iE5firstEES4_
// left _Z2c8IiEiP1PIN1AINS1_IT_E4typeEE4typeEiES2_PFvS4_E
