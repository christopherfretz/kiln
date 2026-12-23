struct S {};
template <class T> using al = decltype([](T *p, int n = 0) { return 0; }((T *)nullptr));
al<S> a;
