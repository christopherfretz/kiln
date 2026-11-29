// Valid friends beside using-declarations ([basic.lookup.elab]/2,
// [class.friend]/11, [dcl.type.elab]/4, [temp.friend]/1, [namespace.udecl]/11,
// [basic.scope.scope]/4):
// - non-template `friend struct X;` finds and befriends `M::X` through `using M::X;`
// - qualified `template<class U> friend struct M::X;` and `friend struct M::C;`
// - non-template `friend struct V;` beside `using M::V;` (variable)
// - friend function / function template with non-corresponding signature
// - `using M::X;` in an enclosing namespace, or `using namespace M;`
// - enclosing class member template hiding namespace `using M::X;`
// - `using` targeting a class template in a namespace enclosed by the innermost
//   enclosing namespace (nested namespace, inline namespace, global namespace).
//@ expect: run
//@ strict-diags
//@ std: c++20
namespace M {
  template<class U> struct X { static int get(); };
  struct C {
    static int get();
    template<class T> static int get_t();
    static int get_qual();
  };
  int V = 0;
  int f(int) { return 10; }
  template<class U> int g(U) { return 20; }
}

namespace N {
  using M::X;
  using M::C;
  using M::V;
  using M::f;
  using M::g;

  // Non-template friend class finds and befriends M::C through `using M::C;`.
  struct SC {
    friend struct C;
  private:
    int a = 1;
  };

  // Same inside a class template.
  template<class T> struct TSC {
    friend struct C;
  private:
    int a = 2;
  };

  // Qualified friend class template and qualified non-template friend class.
  struct SQual {
    template<class U> friend struct M::X;
    friend struct M::C;
  private:
    int a = 3;
    int b = 4;
  };

  // Non-template friend class beside using-declared variable (no conflict).
  struct SV {
    friend struct V;
  };

  // Friend function and function template with distinct signatures overload.
  struct SF {
    friend int f(double) { return 5; }
    template<class U> friend int g(U, int) { return 6; }
  };
  int f(double);
  template<class U> int g(U, int);

  // Enclosing class member template hides namespace `using M::X;`.
  struct Outer {
    template<class U> struct X { static int get(); };
    struct Inner {
      template<class U> friend struct X;
    private:
      int a = 7;
    };
  };
}

template<class U> int M::X<U>::get() { N::SQual s; return s.a; }
int M::C::get() { N::SC s; return s.a; }
template<class T> int M::C::get_t() { N::TSC<T> s; return s.a; }
int M::C::get_qual() { N::SQual s; return s.b; }
template<class U> int N::Outer::X<U>::get() { N::Outer::Inner s; return s.a; }

// `using` in an enclosing namespace does not inhabit Inner's target scope.
namespace Enc {
  using M::X;
  namespace Inner {
    struct S { template<class U> friend struct X; };
  }
}

// A using-directive does not introduce a using-declarator in NDir.
namespace NDir {
  using namespace M;
  struct S { template<class U> friend struct X; };
}

// `using` targeting a class template in a namespace enclosed by the innermost
// enclosing namespace (nested child, inline child, and global namespace).
namespace NChild {
  namespace Sub { template<class U> struct Y { static int get(); }; }
  using Sub::Y;
  struct S {
    template<class U> friend struct Y;
  private:
    int a = 8;
  };
}
template<class U> int NChild::Sub::Y<U>::get() { NChild::S s; return s.a; }

namespace NInline {
  inline namespace Sub { template<class U> struct Z { static int get(); }; }
  using Sub::Z;
  struct S {
    template<class U> friend struct Z;
  private:
    int a = 9;
  };
}
template<class U> int NInline::Sub::Z<U>::get() { NInline::S s; return s.a; }

namespace GlobalSrc { template<class U> struct GX { static int get(); }; }
using GlobalSrc::GX;
struct GlobalS {
  template<class U> friend struct GX;
private:
  int a = 11;
};
template<class U> int GlobalSrc::GX<U>::get() { GlobalS s; return s.a; }

int main() {
  int sum = 0;
  sum += M::C::get();               // 1
  sum += M::C::get_t<int>();        // 2
  sum += M::X<int>::get();          // 3
  sum += M::C::get_qual();          // 4
  sum += N::f(1.0);                 // 5
  sum += N::g(0, 1);                // 6
  sum += N::Outer::X<int>::get();   // 7
  sum += NChild::Sub::Y<int>::get();// 8
  sum += NInline::Sub::Z<int>::get();// 9
  sum += GlobalSrc::GX<int>::get(); // 11
  return sum == (1 + 2 + 3 + 4 + 5 + 6 + 7 + 8 + 9 + 11) ? 0 : 1;
}
