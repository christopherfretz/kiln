// [namespace.memdef]/3, [temp.friend]/1, [dcl.meaning.general]/2:
// - K-h: a hidden friend declared in R is found by redeclaration lookup of a
//   later qualified friend in a class template S<V>, and grants private access.
// - K-k: a qualified friend in an out-of-line member class definition of a
//   class template matches its target and grants private access.
// - Item 4: `template<class T> friend struct I2::C;` where `I2` has
//   `using M::C;` befriends `M::C` and grants private access.
//@ expect: run
//@ strict-diags

namespace Kh {
  struct R {
    template<class T> friend int peek(const T& x) { return x.secret; }
  };
  template<class V> struct S {
    template<class T> friend int Kh::peek(const T&);
  private:
    int secret = 11;
  };
}

namespace Kk {
  template<class T> int peek(const T& x) { return x.secret; }
  template<class V> struct O {
    struct In;
  };
}
template<class V> struct Kk::O<V>::In {
  template<class T> friend int Kk::peek(const T&);
private:
  int secret = 22;
};

namespace M {
  template<class T> struct C {
    static int get();
  };
}
namespace I2 {
  using M::C;
}
struct S4 {
  template<class T> friend struct I2::C;
private:
  static constexpr int secret = 33;
};
template<class T> int M::C<T>::get() { return S4::secret; }

int main() {
  Kh::S<long> kh;
  Kh::S<int> kh2;
  Kk::O<int>::In kk;
  int a = peek(kh);
  int a2 = peek(kh2);
  int b = Kk::peek(kk);
  int c = M::C<int>::get();
  return (a == 11 && a2 == 11 && b == 22 && c == 33) ? 0 : 1;
}
