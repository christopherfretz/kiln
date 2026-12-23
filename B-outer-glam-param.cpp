struct S { static constexpr bool v = true; }; struct N { static constexpr bool v = false; };
template<class T> concept V = T::v;
template<int> struct R;
template<class T> int d(T *) requires ([](auto t) { return requires { [](T *) requires (decltype(t)::v) { return 1; }((T *)nullptr); }; }(T{}));
template<class T> char (&d(...))[9];
R<sizeof(d<X>((X *)nullptr))> r;
