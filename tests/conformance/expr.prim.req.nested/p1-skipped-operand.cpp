// [expr.prim.req.nested]/1, [temp.constr.op]/2, /3: a nested requirement is
// checked by the rules of satisfaction, so the right operand of a `&&` whose
// left operand is not satisfied, and of a `||` whose left operand is, is not
// substituted: `Bad<X>` is never instantiated. clang 19 and 22 and GCC 13, 14
// and 16.1 agree, except where noted (WP-5771).
//@ expect: compile-ok
//@ std: c++20
struct X {};
template <class T> struct Bad {
  static_assert(sizeof(T) == 0, "instantiated");
  static constexpr bool v = true;
  using type = int;
};
template <class T> concept A = requires { typename T::a; };
template <class T> concept Any = sizeof(T) > 0;
template <class T> concept Hit = sizeof(Bad<T>) > 0;
template <class T> constexpr bool hit_v = Bad<T>::v;
template <class T, class U> concept First = true || sizeof(U) > 0;

// The skipped operand in every form.
template <class T> concept and_sizeof = requires { requires A<T> && (sizeof(Bad<T>) > 0); };
template <class T> concept and_concept = requires { requires A<T> && Hit<T>; };
template <class T> concept and_variable = requires { requires A<T> && hit_v<T>; };
template <class T> concept and_argument = requires { requires A<T> && First<T, typename Bad<T>::type>; };
template <class T> concept and_nested = requires { requires A<T> && requires { requires sizeof(Bad<T>) > 0; }; };
template <class T> concept and_type = requires { requires A<T> && requires { typename Bad<T>::type; }; };
static_assert(!and_sizeof<X> && !and_concept<X> && !and_variable<X>);
static_assert(!and_argument<X> && !and_nested<X> && !and_type<X>);
template <class T> concept or_sizeof = requires { requires (!A<T>) || (sizeof(Bad<T>) > 0); };
template <class T> concept or_concept = requires { requires (!A<T>) || Hit<T>; };
template <class T> concept or_variable = requires { requires (!A<T>) || hit_v<T>; };
template <class T> concept or_argument = requires { requires (!A<T>) || First<T, typename Bad<T>::type>; };
template <class T> concept or_nested = requires { requires (!A<T>) || requires { requires sizeof(Bad<T>) > 0; }; };
template <class T> concept or_type = requires { requires (!A<T>) || requires { typename Bad<T>::type; }; };
static_assert(or_sizeof<X> && or_concept<X> && or_variable<X>);
static_assert(or_argument<X> && or_nested<X> && or_type<X>);

// Chains, parentheses, mixed operators, a left operand with no parameter.
template <class T> concept chain = requires { requires Any<T> && A<T> && sizeof(Bad<T>) > 0; };
template <class T> concept parens = requires { requires (Any<T> && ((A<T>) && (Hit<T>))); };
template <class T> concept left_and = requires { requires (A<T> && Hit<T>) || Any<T>; };
template <class T> concept left_or = requires { requires (Any<T> || Hit<T>) && A<T>; };
template <class T> concept no_param = requires { requires false && Hit<T>; };
static_assert(!chain<X> && !parens<X> && left_and<X> && !left_or<X> && !no_param<X>);

// A local parameter in either operand.
template <class T> concept local_left = requires(T t) { requires sizeof(t) == 99 && sizeof(Bad<T>) > 0; };
template <class T> concept local_right = requires(T t) { requires Any<T> || sizeof(Bad<decltype(t)>) > 0; };
template <class T> concept local_kept = requires(T t) { requires A<T> || sizeof(t) > 0; };
static_assert(!local_left<X> && local_right<X> && local_kept<X>);

// A skipped atom that is not `bool`, not a constant, or not valid.
template <class T> constexpr int one() { return 1; }
template <class T> constexpr bool raise(int x) { if (x) throw 1; return true; }
template <class T> concept skip_int = requires { requires Any<T> || one<T>(); };
template <class T> concept skip_throw = requires { requires A<T> && raise<T>(1); };
template <class T> concept skip_invalid = requires { requires Any<T> || sizeof(typename T::q) > 0; };
static_assert(skip_int<X> && !skip_throw<X> && skip_invalid<X>);

// Evaluated, a failing right operand is not an error; nor is a failing left
// one that leaves the decision to the right.
template <class T> concept right_fails = requires { requires Any<T> && sizeof(typename T::q) > 0; };
template <class T> concept right_fails_or = requires { requires A<T> || sizeof(typename T::q) > 0; };
template <class T> concept left_fails = requires { requires sizeof(typename T::q) > 0 || Any<T> || Hit<T>; };
static_assert(!right_fails<X> && !right_fails_or<X> && left_fails<X>);

// Outside a concept.
template <class T> constexpr int in_if() {
  if constexpr (requires { requires (!A<T>) || Hit<T>; }) return 7; else return 50;
}
static_assert(in_if<X>() == 7);
template <class T> struct S {
  static constexpr int f(int) requires requires { requires A<T> && Hit<T>; } { return 50; }
  static constexpr int f(long) { return 7; }
  template <class U> requires requires { requires A<T> && (sizeof(Bad<T>) > sizeof(U)); }
  static constexpr int g(int) { return 50; }
  template <class U> static constexpr int g(long) { return 7; }
};
static_assert(S<X>::f(1) == 7 && S<X>::g<int>(1) == 7);

// In a generic lambda, partly substituted with the function's arguments.
template <class T> constexpr bool lambda_outer() {
  return [](auto x) { return requires { requires A<T> && (sizeof(Bad<T>) > sizeof(x)); }; }(1);
}
static_assert(!lambda_outer<X>());

// The left operand is evaluated once: the friend the right one defines does
// not change its value.
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Inj { friend constexpr auto probe(Tag<T>) { return 1; } };
template <class T, auto = [] {}> constexpr bool fresh() {
  return !requires { probe(Tag<T>{}); };
}
template <class T> concept once = requires { requires fresh<T>() && (sizeof(Inj<T>) > 0); };
static_assert(once<X>);
// The same in parentheses, and with a left operand that asks a declared
// function whether it is constant yet.
template <class T, int> concept once_parens = requires { requires (fresh<T>() && (sizeof(Inj<T>) > 0)); };
static_assert(once_parens<X *, 0>);
struct Flag {};
constexpr int flag(Flag);
template <class T> struct Define { friend constexpr int flag(Flag) { return 1; } };
template <class T> constexpr bool unset() { return !__builtin_constant_p(flag(Flag{})); }
template <class T> concept once_flag = requires { requires ((unset<T>()) && (sizeof(Define<T>) > 0)); };
static_assert(once_flag<X>);

// A class completed after the first check: each check has its own answer.
struct Late;
template <class T, auto = [] {}> constexpr bool complete = requires { sizeof(T); };
template <class T, int> concept before = requires { requires !complete<T> || Hit<T>; };
static_assert(before<Late, 0>);
struct Late {};
template <class T, int> concept after = requires { requires complete<T> || Hit<T>; };
static_assert(after<Late, 1>);

// A requires-expression behind a generic lambda, in the same function.
template <class T> constexpr bool no() { return false; }
template <class T> constexpr bool behind_lambda() {
  auto l = [](auto x) { return sizeof(x); };
  if constexpr (requires { requires no<T>() && (sizeof(Bad<T>) > 0); }) return l(1) == 0; else return true;
}
static_assert(behind_lambda<X>());

// A member template that is only declared with the class's argument: the left
// operand, an error if evaluated, is not needed yet.
template <class T> constexpr bool hard() { typename Bad<T>::q z; return true; }
template <bool> struct B {};
template <class T> struct M {
  template <class U> B<requires { requires hard<T>() && (sizeof(U) > 0); }> g(U);
};
template struct M<X>;
