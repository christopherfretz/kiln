using info = decltype(^^int);
template<class T> struct CT { };
template<template<class> class TT> constexpr info a1 = ^^TT;
template<template<class> class TT> struct U { };
template<template<class> class TT> U<TT> c1;
template<template<class> class TT> constexpr info a2 = ^^TT<int>;
constexpr info u1 = a1<CT>, u2 = a2<CT>;
