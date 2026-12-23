// [over.match.viable]/3: the requires-clause of a non-generic lambda is
// checked when the lambda is called in the constraints of a function
// ([temp.constr.atomic]/3: a call that is not valid there makes the
// constraint unsatisfied).
//@ std: c++20
struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
template <class T> concept V = T::v;
template <int I> struct Num { char x[I]; };
using Yes = Num<4>;
using No = Num<9>;
#define CALL [](T *) requires (T::v) { return 1; }((T *)nullptr)
#define CHOICE(f)                                                              \
  static_assert(sizeof(f((S *)nullptr)) == 4);                                 \
  static_assert(sizeof(f((N *)nullptr)) == 9)

template <class T> Yes trailing(T *) requires (CALL == 1);
template <class T> No trailing(const T *);
CHOICE(trailing);

template <class T> requires (CALL == 1) Yes head(T *);
template <class T> No head(const T *);
CHOICE(head);

template <class T> Yes simple(T *) requires requires { CALL; };
template <class T> No simple(const T *);
CHOICE(simple);

template <class T> Yes nested(T *) requires requires { requires CALL == 1; };
template <class T> No nested(const T *);
CHOICE(nested);

template <class T> Yes operand(T *) requires (noexcept(CALL) || sizeof(CALL) == 4);
template <class T> No operand(const T *);
CHOICE(operand);

// The other direction: a function that is viable because the call is not.
template <class T> No negated(T *) requires (!requires { CALL; });
template <class T> Yes negated(const T *);
CHOICE(negated);

// One disjunct is enough.
template <class T> Yes disjunction(T *) requires (CALL == 1) || (sizeof(T) == 2);
template <class T> No disjunction(const T *);
CHOICE(disjunction);

// The clause names a concept, a function parameter and the lambda's own.
template <class T> Yes concept_id(T *) requires ([](T *) requires V<T> { return 1; }((T *)nullptr) == 1);
template <class T> No concept_id(const T *);
CHOICE(concept_id);
template <class P> struct Pointee;
template <class P> struct Pointee<P *> { static constexpr bool v = P::v; };
template <class T> Yes parameter(T *p) requires ([](T *) requires (Pointee<decltype(p)>::v) { return 1; }((T *)nullptr) == 1);
template <class T> No parameter(const T *);
CHOICE(parameter);
template <class T> Yes own(T *) requires ([](T *p) requires (Pointee<decltype(p)>::v) { return 1; }((T *)nullptr) == 1);
template <class T> No own(const T *);
CHOICE(own);

// The parameter of a requires-expression around the lambda.
template <class T> Yes required(T *) requires requires(T t) { [](T *) requires (decltype(t)::v) {}((T *)nullptr); };
template <class T> No required(const T *);
CHOICE(required);

// Captures.
template <class T> Yes captured(T *) requires ([n = T{}](T *) requires (decltype(n)::v) { return 1; }((T *)nullptr) == 1);
template <class T> No captured(const T *);
CHOICE(captured);

// A lambda in a lambda, generic or not, and a member of a local class.
template <class T> Yes in_lambda(T *) requires ([] { return requires { CALL; }; }());
template <class T> No in_lambda(const T *);
CHOICE(in_lambda);
template <class T> Yes in_generic(T *) requires ([](auto) { return requires { CALL; }; }(0));
template <class T> No in_generic(const T *);
CHOICE(in_generic);
template <class T> Yes local_class(T *) requires ([] {
  struct L {
    static constexpr bool f(int) requires (T::v) { return true; }
    static constexpr bool f(...) { return false; }
  };
  return L::f(0);
}());
template <class T> No local_class(const T *);
CHOICE(local_class);

// The conversion function to a pointer has the same constraints
// ([expr.prim.lambda.closure]/9), in a cast and as a surrogate.
template <class T> Yes conversion(T *) requires requires { static_cast<int (*)(T *)>([](T *) requires (T::v) { return 1; }); };
template <class T> No conversion(const T *);
CHOICE(conversion);
template <class T> Yes plus(T *) requires requires { +[](T *) requires (T::v) { return 1; }; };
template <class T> No plus(const T *);
CHOICE(plus);

// The address of the call operator ([over.over]/5).
template <class T> Yes address(T *) requires requires { &decltype([](T *) requires (T::v) { return 1; })::operator(); };
template <class T> No address(const T *);
CHOICE(address);

// Passed to another template, and one of two overloads.
template <class G, class T> constexpr bool callable = requires(G g, T *p) { g(p); };
template <class T> Yes passed(T *) requires (callable<decltype([](T *) requires (T::v) { return 1; }), T>);
template <class T> No passed(const T *);
CHOICE(passed);
template <class... B> struct Overloaded : B... { using B::operator()...; };
template <class... B> Overloaded(B...) -> Overloaded<B...>;
template <class T> Yes overloaded(T *) requires (Overloaded{[](T *) requires (T::v) { return true; }, [](const void *) { return false; }}((T *)nullptr));
template <class T> No overloaded(const T *);
CHOICE(overloaded);

// Members, friends, constructors, conversion functions and guides.
template <class T> struct M {
  static Yes f(int) requires (CALL == 1);
  static No f(...);
  template <class U> static Yes g(U) requires (CALL == 1);
  template <class U> static No g(...);
  friend Yes h(M, int) requires (CALL == 1) { return {}; }
  operator Yes *() requires (CALL == 1);
};
No h(...);
static_assert(sizeof(M<S>::f(0)) == 4);
static_assert(sizeof(M<N>::f(0)) == 9);
static_assert(sizeof(M<S>::template g<int>(0)) == 4);
static_assert(sizeof(M<N>::template g<int>(0)) == 9);
static_assert(sizeof(h(M<S>{}, 0)) == 4);
static_assert(sizeof(h(M<N>{}, 0)) == 9);
static_assert(__is_convertible(M<S>, Yes *));
static_assert(!__is_convertible(M<N>, Yes *));
template <class T> struct K {
  template <class U> requires (CALL == 1) K(U *);
};
static_assert(__is_constructible(K<S>, int *));
static_assert(!__is_constructible(K<N>, int *));
template <class T> struct G { G(...); };
template <class T> G(const T *) -> G<No>;
template <class T> requires (CALL == 1) G(T *) -> G<Yes>;
static_assert(__is_same(decltype(G((S *)nullptr)), G<Yes>));
static_assert(__is_same(decltype(G((N *)nullptr)), G<No>));

// A copy constructor the clause makes ineligible ([special]/6).
template <class T> struct Special {
  Special(const Special &) = default;
  Special(const Special &) requires (CALL == 1) {}
};
static_assert(!__is_trivially_copyable(Special<S>));
static_assert(__is_trivially_copyable(Special<N>));

// Constrained on a value; the address of a function.
template <bool B> Yes value(int) requires ([](int) requires (B) { return 1; }(0) == 1);
template <bool B> No value(...);
static_assert(sizeof(value<true>(0)) == 4);
static_assert(sizeof(value<false>(0)) == 9);
template <class T> int target(T *) requires (CALL == 1);
template <class T> constexpr bool has_address = requires { static_cast<int (*)(T *)>(&target<T>); };
static_assert(has_address<S>);
static_assert(!has_address<N>);

// A pack in the clause, and an expansion around the lambda.
template <class... Ts> Yes folded(Ts *...) requires ([](Ts *...) requires (Ts::v && ...) { return 1; }(((Ts *)nullptr)...) == 1);
No folded(...);
static_assert(sizeof(folded((S *)nullptr, (S *)nullptr)) == 4);
static_assert(sizeof(folded((S *)nullptr, (N *)nullptr)) == 9);
template <class... Ts> Yes expanded(Ts *...) requires (([](Ts *) requires (Ts::v) { return 1; }((Ts *)nullptr) == 1) && ...);
No expanded(...);
static_assert(sizeof(expanded((S *)nullptr, (S *)nullptr)) == 4);
static_assert(sizeof(expanded((S *)nullptr, (N *)nullptr)) == 9);

// A substitution failure in the clause leaves the call without a viable
// function; it is not an error.
template <class T> Yes failure(T *) requires ([](T *) requires (T::nope) { return 1; }((T *)nullptr) == 1);
template <class T> No failure(const T *);
static_assert(sizeof(failure((S *)nullptr)) == 9);

int main() {}
