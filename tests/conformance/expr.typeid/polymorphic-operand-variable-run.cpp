// [expr.typeid]/3, [basic.def.odr]/4-5, [temp.inst]/8, [temp.point]: a
// `typeid` evaluates an operand that is a glvalue of polymorphic class type,
// so a variable template specialization or a static data member of a class
// template specialization that it names is odr-used: it is instantiated and
// initialized. kiln left it zero: its constructor never ran, and a function
// that returns a reference to it gave `typeid` an object without a vtable
// (WP-5599).
//@ expect: run
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression
//@ skip(gcc): GCC initializes the variables in another order, which is not specified
//@ stdout: init 16
//@ stdout: init 1
//@ stdout: init 2
//@ stdout: init 3
//@ stdout: init 4
//@ stdout: init 5
//@ stdout: init 6
//@ stdout: init 7
//@ stdout: init 8
//@ stdout: init 9
//@ stdout: init 10
//@ stdout: init 11
//@ stdout: init 12
//@ stdout: init 13
//@ stdout: init 14
//@ stdout: init 15
//@ stdout: 1 1 1 1 1 1 1 1 1 1 1 1
extern "C" int printf(const char *, ...);
namespace std {
class type_info {
public:
  virtual ~type_info();
};
}
bool operator==(const std::type_info &a, const std::type_info &b) { return &a == &b; }
struct Al {
  int v;
  Al(int x) : v(x) { printf("init %d\n", x); }
  virtual ~Al() {}
};
template <int N> Al al(N);
template <int N> struct S { static Al s; static inline Al in{N + 1}; };
template <int N> Al S<N>::s(N);
Al &idr(const Al &x) { return const_cast<Al &>(x); }

template <class T> bool f() { return typeid(al<6>) == typeid(Al); }
template <class T> bool g() { return typeid(idr(S<7>::s)) == typeid(Al); }
// A default argument that a call uses.
bool h(bool b = typeid(al<8>) == typeid(Al)) { return b; }
// A lambda in the initializer of a variable template that is used.
template <class T> bool (*w)() = [] { return typeid(al<9>) == typeid(Al); };
// The order of the initializations is not specified ([basic.start.dynamic]/1);
// here it is the order of the text, also for two or more names of one
// operand (init 10 to 15), as with clang; g++ has another order.
Al &mid(Al &, Al &b, Al &) { return b; }
template <class T> bool m() { return typeid(mid(al<13>, al<14>, al<15>)) == typeid(Al); }
// The variable template is only declared here and defined below; `n` is the
// first function in the text, so init 16 comes first.
template <int N> extern Al later;
bool n() { return typeid(later<16>) == typeid(Al); }
template <int N> Al later(N);

int main() {
  bool r1 = typeid(al<1>) == typeid(Al);
  bool r2 = typeid(idr(al<2>)) == typeid(Al);
  bool r3 = typeid(S<3>::s) == typeid(Al);
  bool r4 = typeid(idr(S<4>::s)) == typeid(Al);
  bool r5 = typeid(S<4>::in) == typeid(Al);
  bool r6 = f<int>();
  bool r7 = g<int>();
  bool r8 = h();
  bool r9 = w<int>();
  bool r10 = typeid(mid(al<10>, al<11>, al<12>)) == typeid(Al);
  bool r11 = m<int>();
  bool r12 = n();
  printf("%d %d %d %d %d %d %d %d %d %d %d %d\n", r1, r2, r3, r4, r5, r6, r7, r8,
         r9, r10, r11, r12);
}
