using info = decltype(^^int);
struct S { }; template<class T> struct D : [: ^^T :] { }; template<class T> struct C : T { }; D<S> z; C<S> y;
template<class T> struct D2 : [: ^^typename T::M :] { }; template<class T> struct C2 : T::M { }; struct R { struct M { }; }; D2<R> z2; C2<R> y2;
