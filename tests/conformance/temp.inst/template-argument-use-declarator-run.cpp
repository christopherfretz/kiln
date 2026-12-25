// [temp.inst]/8, [basic.def.odr]/8, [expr.prim.lambda.closure] (WP-6464): `A<&v<4>>` names the
// variable template specialization `v<4>` only as a template argument. Written directly in the
// parameters of a generic lambda in an ordinary function it starts `v<4>`; in the lambda's return
// type or `noexcept`, behind the parameters, it starts nothing, called or not: also in a discarded
// statement and in a default argument or member initializer of a local class. A default argument
// is a context of its own: that the lambda stands in an unevaluated operand or in a constraint
// does not matter outside a template. Inside one it starts nothing in such an operand. A function
// named the same way is used, and defined once.
//@ expect: run
//@ std: c++20
//@ skip(gcc): GCC 14 and 16 instantiate `bad<int>`, an error
namespace std { class type_info {}; }
extern "C" int printf(const char *, ...);
int started[80];
int start(int i) {
  ++started[i];
  return i;
}
template <int N> int v = start(N);
// Has no definition for `int`: naming it as an argument must not instantiate it.
template <class T> int bad = T::none;
template <int *P> struct A {
  using type = int;
  int x = 1;
  static constexpr bool yes = true;
};
template <const int *P> struct Read {
  static int get() { return *P; }
};
template <int N> int f() { return v<N>; }
template <int (*)()> struct B { int x = 1; };
template <int (&)()> struct R { int x = 1; };

// 1, 2: never started. 3-9: not in a discarded statement for clang 22, in clang 19 they are.
int discarded() {
  if constexpr (false) {
    [](auto) -> A<&v<1>>::type { return 1; }(0);
    [](auto) noexcept(A<&v<2>>::yes) { return 1; }(0);
    [](auto) -> A<&bad<int>>::type { return 1; }(0);
    [](auto) noexcept(A<&bad<int>>::yes) { return 1; }(0);
    []<class T, class U = A<&v<3>>::type>(T) { return 1; }(0);
    []<class T, int I = A<&v<4>>{}.x>(T) { return 1; }(0);
    []<class T, A<&v<5>>::type I = 1>(T) { return 1; }(0);
    [](auto, A<&v<6>>::type i) { return i; }(0, 1);
    [](auto, A<&v<7>> *p) { return p; }(0, nullptr);
    [](auto, A<&v<8>> a) { return a.x; }(0, {});
    [](auto, int i = A<&v<9>>{}.x) { return i; }(0);
  }
  return 1;
}

// 11-14: never started.
int local_class() {
  struct L {
    int by_return(int i = [](auto) -> A<&v<11>>::type { return 1; }(0)) { return i; }
    int by_noexcept(int i = [](auto) noexcept(A<&v<12>>::yes) { return 1; }(0)) { return i; }
    int bad_return(int i = [](auto) -> A<&bad<int>>::type { return 1; }(0)) { return i; }
    int bad_noexcept(int i = [](auto) noexcept(A<&bad<int>>::yes) { return 1; }(0)) { return i; }
    int j = [](auto) -> A<&v<13>>::type { return 1; }(0);
    int k = [](auto) noexcept(A<&v<14>>::yes) { return 1; }(0);
    int bad_j = [](auto) -> A<&bad<int>>::type { return 1; }(0);
    int bad_k = [](auto) noexcept(A<&bad<int>>::yes) { return 1; }(0);
  } l;
  return l.by_return() + l.by_noexcept() + l.bad_return() + l.bad_noexcept() + l.j + l.k + l.bad_j +
         l.bad_k;
}

// 21-30: started, the default argument of a lambda in an operand that is not evaluated or in a
// constraint.
using Fn = decltype([](auto, int i = A<&v<21>>{}.x) { return i; });
template <class T>
concept C = [](auto, int i = A<&v<22>>{}.x) { return i; }(0) == 1;
static_assert(C<int>);
struct S {
  template <class T>
    requires ([](auto, int i = A<&v<23>>{}.x) { return i; }(0) == 1)
  int called(T) { return 1; }
  template <class T>
    requires ([](auto, int i = A<&v<24>>{}.x) { return i; }(0) == 1)
  int never(T) { return 1; }
};
// 15: not started, the constraint of a class template's member, which nothing instantiates.
template <class T> struct Never {
  template <class U>
    requires ([](auto, int i = A<&v<15>>{}.x) { return i; }(0) == 1)
  int member(U) { return 1; }
};
// 16, 17: not started, a lambda's return type and noexcept in a constraint that is checked; 38:
// started, the lambda's body reads it.
template <class T>
concept Return = [](auto) -> A<&v<16>>::type { return 1; }(0) == 1;
template <class T>
concept Noexcept = [](auto) noexcept(A<&v<17>>::yes) { return 1; }(0) == 1;
template <class T>
concept Body = [](auto) -> A<&v<38>>::type { return true || Read<&v<38>>::get(); }(0) == 1;
static_assert(Return<int> && Noexcept<int> && Body<int>);
int operands() {
  (void)sizeof([](auto, int i = A<&v<25>>{}.x) { return i; }(0));
  (void)noexcept([](auto, int i = A<&v<26>>{}.x) { return i; }(0));
  (void)typeid([](auto, int i = A<&v<27>>{}.x) { return i; }(0));
  (void)requires { [](auto, int i = A<&v<28>>{}.x) { return i; }(0); };
  using Local = decltype([](auto, int i = A<&v<29>>{}.x) { return i; });
  // Also when the argument is read.
  using Reads = decltype([](auto, int i = Read<&v<30>>::get()) { return i; });
  return Fn{}(0) + Local{}(0) + S{}.called(0) + Reads{}(0);
}

// 31-37: started by the definition of f<N>, which the argument uses.
template <class T> int free_function(T, int i = B<&f<31>>{}.x) { return i; }
struct M {
  int member(auto, int i = B<&f<32>>{}.x) { return i; }
  int reference(auto, int i = R<f<33>>{}.x) { return i; }
  int never(auto, int i = B<&f<34>>{}.x) { return i; }
};
int functions() {
  return free_function(0) + M{}.member(0) + M{}.reference(0) +
         [](auto, int i = B<&f<35>>{}.x) { return i; }(0) +
         [](auto, int i = R<f<36>>{}.x) { return i; }(0) +
         sizeof([](auto, int i = B<&f<37>>{}.x) { return i; }(0)) / sizeof(int);
}

// 41, 42: started, a default argument and a member initializer of a local class in an operand.
// 43-46: not started, read in the operand after a default argument or member initializer.
int operand_after() {
  int size = 0;
  size += sizeof(({ struct L { int m(int i = A<&v<41>>{}.x) { return i; } }; 1; }));
  size += sizeof(({ struct L { int m = A<&v<42>>{}.x; }; 1; }));
  size += sizeof(({ struct L { int m(int i = 1) { return i; } }; v<43>; }));
  size += sizeof(({ struct L { int m = 1; }; v<44>; }));
  size += sizeof([](int i = 1) { return i; }() + v<45>);
  size += sizeof(([](int i = 1) { return i; }(), v<46>));
  return size / sizeof(int);
}

// 47: started by the definition of f<47> before clang 22 only, as 9.
void discarded_function() {
  if constexpr (false) {
    [](auto, int i = B<&f<47>>{}.x) {};
  }
}

// 51-62: not started, the default argument of a lambda in an operand inside a template. Nor is
// `bad<int>` instantiated there.
template <class T> int in_template(T) {
  int size = sizeof([](int i = A<&v<51>>{}.x) { return i; });
  size += sizeof(decltype([](auto, int i = A<&v<52>>{}.x) { return i; }));
  size += noexcept([](int i = A<&v<53>>{}.x) { return i; });
  size += requires { [](auto, int i = B<&f<54>>{}.x) { return i; }; };
  size += sizeof([](int i = A<&bad<int>>{}.x) { return i; });
  if constexpr (false)
    size += sizeof([](auto, int i = A<&v<55>>{}.x) { return i; });
  return size;
}
template <class T> struct Class {
  int member() { return sizeof([](int i = A<&v<56>>{}.x) { return i; }); }
  int data = sizeof([](auto, int i = A<&v<57>>{}.x) { return i; });
  int argument(int j = sizeof([](int i = A<&v<58>>{}.x) { return i; })) { return j; }
};
struct Plain {
  int by_noexcept(auto) noexcept(sizeof([](int i = A<&v<59>>{}.x) { return i; }) > 0);
  int bad_noexcept(auto) noexcept(sizeof([](int i = A<&bad<int>>{}.x) { return i; }) > 0);
};
int templates() {
  Class<int> c;
  return in_template(0) + c.member() + c.data + c.argument() +
         [](auto) { return sizeof([](int i = A<&v<60>>{}.x) { return i; }); }(0) +
         [](auto) { return sizeof(({ struct L { int m = A<&v<61>>{}.x; }; 'a'; })); }(0) +
         [](auto) { return sizeof(({ struct L { int m(int i = A<&v<62>>{}.x); }; 'a'; })); }(0);
}
// 48-50: started, an operand under a template head and outside a template's definition.
template <class T> int by_noexcept(T) noexcept(sizeof([](int i = A<&v<48>>{}.x) { return i; }) > 0);
template <class T> int variable = sizeof([](int i = A<&v<49>>{}.x) { return i; });
struct Member {
  template <class T> int m(T, int j = sizeof([](int i = A<&v<50>>{}.x) { return i; }));
};

// A call in the default argument is no part of the `decltype` operand around the lambda: its
// temporary is destroyed, here with a destructor that can throw.
struct Thrower {
  ~Thrower() noexcept(false) {}
};
Thrower make() noexcept { return {}; }
using Requirement = decltype([](bool i = requires { { make() } noexcept; }) { return i; });

// The default argument's state ends with it. A call of a consteval function in a template that
// follows such an operand is evaluated in the definition as anywhere else; the function has no
// code, so a call that is left does not link.
consteval int after(int i) { return i; }
int operand_before = sizeof([](int i = 1) { return i; });
template <class T> int consteval_after(T) { return after(7); }
// So too in the default argument itself, outside a template.
consteval int inside(int i) { return i; }
using Consteval = decltype([](int i = inside(7)) { return i; });
// And the last call of a `decltype` operand may still have an incomplete type behind the lambda.
struct Incomplete;
Incomplete incomplete();
using Last = decltype([](int i = 1) { return i; }(), incomplete());

int main() {
  int sum = discarded() + local_class() + operands() + functions() + operand_after() + Requirement{}();
  discarded_function();
  int wrong = sum != 1 + 8 + 33 + 6 + 6 || templates() != 11;
  if (wrong)
    printf("sum %d\n", sum);
  if (consteval_after(0) != 7 || Consteval{}() != 7) {
    printf("consteval %d %d\n", consteval_after(0), Consteval{}());
    wrong = 1;
  }
  for (int i = 1; i < 80; ++i) {
    int want = (((i >= 3 && i <= 9) || i == 47) && __clang_major__ < 22) || (i >= 21 && i <= 38) ||
               i == 41 || i == 42 || (i >= 48 && i <= 50);
    if (started[i] != want) {
      printf("%d started %d times\n", i, started[i]);
      wrong = 1;
    }
  }
  return wrong;
}
