struct S {};
template <class T> using al = decltype([]<class X>(X *p, decltype([](X *) { return 1; }((X *)nullptr)) n = 0) { return 0; }((T *)nullptr));
al<S> a;
