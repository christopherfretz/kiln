export module m;
export { struct A { template<class> friend class P; }; template<class T> class P {}; template<class T> class P<T *> {}; }
