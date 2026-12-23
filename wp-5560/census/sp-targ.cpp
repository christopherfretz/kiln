using info = decltype(^^int);
int f(); extern int v; namespace n { } struct S { int a; }; template<class T> struct CT { };
template<info R> struct G { }; template<auto V> struct H { }; template<class T> struct I { }; template<template<class> class T> struct J { };
G<^^f> a1; G<^^v> a2; G<^^n> a3; G<^^S::a> a4; G<^^CT> a5; G<^^S> a6; G<^^CT<int>> a7;
H<&f> c1; H<&v> c2; H<&S::a> c4; J<CT> c5; I<S> c6;
H<&[: ^^f :]> b1; I<typename [: ^^S :]> b2; I<typename [: ^^CT :]<int>> b4;
