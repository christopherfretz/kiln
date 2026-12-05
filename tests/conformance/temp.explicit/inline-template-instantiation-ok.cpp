// WP-4587, [temp.explicit]. Qualified lookup finds a single variable
// template or a function overload set with one matching specialization.
//@ expect: compile-ok
//@ std: c++20

namespace Direct {
  template<class T> T vt = 1;
  template<class T> T f(T t) { return t; }
}
extern template int Direct::vt<int>;
template int Direct::vt<int>;
extern template int Direct::f<int>(int);
template int Direct::f<int>(int);

namespace Inline {
  template<class T> int f(T) {
    static_assert(sizeof(T) == 0);
    return 0;
  }
  inline namespace I {
    template<class T> T vt = 2;
    template<class T> int f(T*) { return 1; }
  }
}
extern template int Inline::vt<int>;
template int Inline::vt<int>;
extern template int Inline::f<int>(int*);
template int Inline::f<>(int*);
