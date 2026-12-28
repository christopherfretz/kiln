// [module.interface], [temp.inst]. The cast first instantiates Vec<int>.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6408, the friend class declaration gives VecIter module linkage
//@ args: -x c++-module
export module m;
export template <class T> class Vec { T *p; template <class U> friend class VecIter; };
export template <class U> concept Cast = requires(U &u) { static_cast<U &>(u); };
static_assert(Cast<Vec<int>>);
export template <class T> class VecIter { T *p; };
