//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-dependent-ttp-excluded.refs

struct Fixed { using type = int; };
template<template<class> class TT, class R> using A = typename R::type;
template<template<class> class TT> struct U { A<TT, Fixed> x; };
template<class R, template<class> class... TTs> using B = typename R::type;
template<template<class> class... TTs> struct V { B<Fixed, TTs...> y; };
