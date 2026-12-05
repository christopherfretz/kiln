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
template int Inline::f(long*);

namespace Nested {
  namespace Plain {
    template<class T> T f(T t) { return t; }
    int f(double);
  }
  inline namespace I {
    inline namespace J {
      template<class T> T f(T t) { return t; }
      template<class T> T vt = 3;
      template<class T> struct C {
        template<class U> U m(U u) { return u; }
      };
    }
  }
  using I::f;
  using I::vt;
}
namespace Alias = Nested::I;
extern template int Nested::Plain::f(int);
template long Nested::Plain::f(long);
extern template int Nested::f(int);
template long Alias::f(long);
extern template int Nested::vt<int>;
template long Alias::vt<long>;
template long Nested::C<int>::m(long);
