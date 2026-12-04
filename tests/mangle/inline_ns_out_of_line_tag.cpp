// WP-4235: out-of-line tag definitions qualified via an outer namespace for
// entities declared in an inline namespace keep the outer namespace as
// Decl::ctx() (matching clang's ABI for member functions, ctors/dtors, nested
// classes, local statics, lambdas, static data members, and elaborated-specifier
// classes), whereas out-of-line functions, variables, and variable templates
// redirect to the inline namespace.

namespace L {
inline namespace v1 {
struct C;
struct D;
template <class T>
struct TC;
int fn();
extern int iv;
template <class T>
extern T tv;
} // namespace v1
} // namespace L

struct L::C {
  C();
  ~C();
  int f() {
    static int sl = 1;
    auto lam = []() { return 2; };
    return sl + lam();
  }
  struct Nested {
    int g() { return 3; }
  };
  struct Fresh *p;
};

L::C::C() : p(nullptr) {}
L::C::~C() {}

struct L::D {
  static int sd;
};
int L::D::sd = 7;

template <class T>
struct L::TC {
  int m() { return 4; }
  static T sd;
};
template <class T>
T L::TC<T>::sd = T(5);

int L::fn() { return 6; }
int L::iv = 8;
template <class T>
T L::tv = T(9);

void use_fresh(L::Fresh *p) { (void)p; }

int drive() {
  L::C c;
  L::C::Nested n;
  L::TC<int> tc;
  use_fresh(c.p);
  return c.f() + n.g() + L::D::sd + tc.m() + L::TC<int>::sd + L::fn() + L::iv +
         L::tv<int>;
}
