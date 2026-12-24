template <class A> struct O2 {
  template <class U, bool B = sizeof(A) == 1> struct W { typedef long type; };
  template <class U> struct W<U, true> { typedef char type; };
};
template <class T> struct By { typedef typename O2<T>::template W<int>::type type; };
By<char> b1;
