// [class.copy.assign]/12: an implicitly-defined assignment operator assigns
// a base "ignoring any possible virtual overriding functions in more derived
// classes": the base's own operator= runs, not the override of the class
// that is assigned or of a class derived from it. Each operator= appends a
// digit to the log of the subobject it runs on (WP-6459).
//@ expect: run
//@ stdout: base 1 1 1 1
//@ stdout: move 1 1
//@ stdout: two bases 1 3
//@ stdout: further down 1 1
//@ stdout: pure 1 1
//@ stdout: covariant 1
//@ stdout: virtual base 1 1
//@ stdout: member 1 1 1 2
//@ stdout: written 2 1 1
extern "C" int printf(const char *, ...);

struct B {
  int log = 0;
  constexpr virtual B &operator=(const B &) { log = log * 10 + 1; return *this; }
  constexpr virtual B &operator=(B &&) { log = log * 10 + 1; return *this; }
};
struct C {
  int logc = 0;
  constexpr virtual C &operator=(const C &) { logc = logc * 10 + 3; return *this; }
};

struct Implicit : B {
  constexpr B &operator=(const B &) override { log = log * 10 + 2; return *this; }
  constexpr B &operator=(B &&) override { log = log * 10 + 2; return *this; }
};
struct InClass : B {
  constexpr B &operator=(const B &) override { log = log * 10 + 2; return *this; }
  constexpr B &operator=(B &&) override { log = log * 10 + 2; return *this; }
  constexpr InClass &operator=(const InClass &) = default;
  constexpr InClass &operator=(InClass &&) = default;
};
struct OutOfLine : B {
  constexpr B &operator=(const B &) override { log = log * 10 + 2; return *this; }
  constexpr B &operator=(B &&) override { log = log * 10 + 2; return *this; }
  constexpr OutOfLine &operator=(const OutOfLine &);
};
constexpr OutOfLine &OutOfLine::operator=(const OutOfLine &) = default;
template <class T> struct Template final : T {
  constexpr T &operator=(const T &) override { this->log = this->log * 10 + 2; return *this; }
  constexpr Template &operator=(const Template &) = default;
};
struct Two : B, C {
  constexpr B &operator=(const B &) override { log = log * 10 + 2; return *this; }
  constexpr C &operator=(const C &) override { logc = logc * 10 + 4; return *this; }
  constexpr Two &operator=(const Two &) = default;
};
struct Middle : B {
  union { int i = 1; float f; };
};
struct Bottom : Middle {
  constexpr B &operator=(const B &) override { log = log * 10 + 2; return *this; }
  constexpr B &operator=(B &&) override { log = log * 10 + 2; return *this; }
};
// A pure function with a definition is called as well ([class.abstract]/2).
struct Pure {
  int log = 0;
  constexpr virtual Pure &operator=(const Pure &) = 0;
};
constexpr Pure &Pure::operator=(const Pure &) { log = log * 10 + 1; return *this; }
struct OfPure : Pure {
  constexpr Pure &operator=(const Pure &) override { log = log * 10 + 2; return *this; }
  constexpr OfPure &operator=(const OfPure &) = default;
};
template <class T> struct PureTemplate {
  int log = 0;
  constexpr virtual PureTemplate &operator=(const PureTemplate &) = 0;
};
template <class T>
constexpr PureTemplate<T> &PureTemplate<T>::operator=(const PureTemplate &) {
  log = log * 10 + 1;
  return *this;
}
template <class T> struct OfPureTemplate : PureTemplate<T> {
  constexpr PureTemplate<T> &operator=(const PureTemplate<T> &) override {
    this->log = this->log * 10 + 2;
    return *this;
  }
  constexpr OfPureTemplate &operator=(const OfPureTemplate &) = default;
};
struct Covariant : B {
  constexpr Covariant &operator=(const B &) override { log = log * 10 + 2; return *this; }
  constexpr Covariant &operator=(const Covariant &) = default;
};
struct VirtualBase : virtual B {
  B &operator=(const B &) override { log = log * 10 + 2; return *this; }
  B &operator=(B &&) override { log = log * 10 + 2; return *this; }
};
// A member is a complete object: its own operator= is the final overrider.
struct Holder {
  B one;
  B many[2];
  InClass d;
};

template <class T> constexpr int copied_log() { T a, b; a = b; return a.log; }
template <class T> constexpr int moved_log() { T a, b; a = static_cast<T &&>(b); return a.log; }
template <class T> constexpr int middle_log() {
  T a, b;
  static_cast<Middle &>(a) = static_cast<const Middle &>(b);
  return a.log;
}
template <class T> constexpr int middle_move_log() {
  T a, b;
  static_cast<Middle &>(a) = static_cast<Middle &&>(b);
  return a.log;
}
constexpr int two_logs() { Two a, b; a = b; return a.log * 10 + a.logc; }
constexpr int holder_logs() {
  Holder a, b;
  a = b;
  return a.one.log * 100 + a.many[1].log * 10 + a.d.log;
}

// The evaluator runs the same functions.
static_assert(copied_log<Implicit>() == 1);
static_assert(copied_log<InClass>() == 1);
static_assert(copied_log<OutOfLine>() == 1);
static_assert(copied_log<Template<B>>() == 1);
static_assert(moved_log<Implicit>() == 1);
static_assert(moved_log<InClass>() == 1);
static_assert(two_logs() == 13);
static_assert(middle_log<Bottom>() == 1);
static_assert(middle_move_log<Bottom>() == 1);
static_assert(copied_log<OfPure>() == 1);
static_assert(copied_log<OfPureTemplate<int>>() == 1);
static_assert(copied_log<Covariant>() == 1);
static_assert(holder_logs() == 111);

int main() {
  printf("base %d %d %d %d\n", copied_log<Implicit>(), copied_log<InClass>(),
         copied_log<OutOfLine>(), copied_log<Template<B>>());
  printf("move %d %d\n", moved_log<Implicit>(), moved_log<InClass>());
  printf("two bases %d %d\n", two_logs() / 10, two_logs() % 10);
  printf("further down %d %d\n", middle_log<Bottom>(), middle_move_log<Bottom>());
  printf("pure %d %d\n", copied_log<OfPure>(), copied_log<OfPureTemplate<int>>());
  printf("covariant %d\n", copied_log<Covariant>());
  printf("virtual base %d %d\n", copied_log<VirtualBase>(), moved_log<VirtualBase>());
  Holder a, b;
  a = b;
  B &base = a.d;
  base = b.one;
  printf("member %d %d %d %d\n", a.one.log, a.many[1].log, a.d.log / 10, a.d.log % 10);
  // Calls the program writes: virtual unless qualified.
  InClass x, y, z;
  static_cast<B &>(x) = y;
  y.B::operator=(z);
  z.InClass::operator=(static_cast<const InClass &>(x));
  printf("written %d %d %d\n", x.log, y.log, z.log);
}
