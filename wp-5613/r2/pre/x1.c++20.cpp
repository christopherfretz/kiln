struct S {};
template <class T> using al = decltype([](T *p, int n = []{ return 1; }()) { return 0; }((T *)nullptr));
al<S> a;
