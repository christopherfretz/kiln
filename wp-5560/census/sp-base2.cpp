using info = decltype(^^int);
struct S { }; template<class T> struct CT { };
struct A3 : typename [: ^^CT :]<int> { };
