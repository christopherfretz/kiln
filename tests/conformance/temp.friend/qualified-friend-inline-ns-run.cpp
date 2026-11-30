// [dcl.meaning.general]/2, [namespace.memdef]/3, [temp.friend]/1:
// - Valid single inline namespace: qualified friend function and qualified
//   friend function template match the unique target in N::I1 and grant
//   private access.
// - Hidden friend in an inline namespace + qualified friend in a class
//   template: redeclaration lookup finds the hidden friend and grants private
//   access on instantiation (WP-3825).
//@ expect: run
//@ strict-diags

namespace Single {
  inline namespace I1 {
    int g(int);
    template<class T> int peek(const T&);
  }
  class S {
    static constexpr int secret = 7;
    friend int Single::g(int);
    template<class T> friend int Single::peek(const T&);
  };
  inline namespace I1 {
    int g(int x) { return S::secret + x; }
    template<class T> int peek(const T& x) { return S::secret + static_cast<int>(x); }
  }
}

namespace HiddenInline {
  inline namespace I {
    struct H {
      template<class T> friend int hpeek(const T& x) { return x.secret; }
    };
  }
  template<class V> struct S {
    template<class T> friend int HiddenInline::hpeek(const T&);
  private:
    int secret = 42;
  };
}

int main() {
  int a = Single::g(3);
  int b = Single::peek(4);
  HiddenInline::S<int> s1;
  HiddenInline::S<long> s2;
  int c = hpeek(s1);
  int d = hpeek(s2);
  return (a == 10 && b == 11 && c == 42 && d == 42) ? 0 : 1;
}
