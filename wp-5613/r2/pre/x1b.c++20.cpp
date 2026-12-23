struct S {};
template <class T> using al = decltype([](T *p) { struct L {}; return 0; }((T *)nullptr));
al<S> a;
