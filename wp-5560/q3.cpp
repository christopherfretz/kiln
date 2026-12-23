using info = decltype(^^int);
struct S { int a; };
template<class T> concept HasA = (^^T::a == ^^T::a);
template<class T> requires HasA<T> struct R {}; R<S> r;
template<class T> requires (^^T::a != ^^int) struct R2 {}; R2<S> r2;
template<class T> requires (sizeof(&T::a) > 1) struct R3 {}; R3<S> r3;
