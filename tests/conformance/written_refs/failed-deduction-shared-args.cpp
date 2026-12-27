// A closure of a repeated attempt stands for the first attempt's wherever the
// arguments of a key name it, so equal calls share the key of `bad` too
// (WP-5613, spec/ast.md 18.14.1). One function template per form of the
// argument.
// [temp.deduct.general]/8, [expr.prim.lambda.closure]/2.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-shared-args.refs

struct S { int size; };
struct Q { int size; };
template <class X> auto bad(int) -> decltype(X::nope);
template <class X> struct Box {
  using type = X;
  struct In { template <class Z> static auto fail(Z z) -> decltype(z.nope); };
  template <class Z> static auto fail(Z z) -> decltype(z.nope);
};
template <class... Xs> struct Pack {};
template <class X> using Fn = int(int, X);

// A pointer.
template <class T> auto ptr(T) -> decltype(bad<decltype([](auto p) { return p; }) *>(0));
constexpr int ptr(...) { return 0; }
static_assert(ptr(S{}) == 0);
static_assert(ptr(S{}) == 0);

// An lvalue reference.
template <class T> auto lref(T) -> decltype(bad<decltype([](auto p) { return p; }) &>(0));
constexpr int lref(...) { return 0; }
static_assert(lref(S{}) == 0);
static_assert(lref(S{}) == 0);

// An rvalue reference.
template <class T> auto rref(T) -> decltype(bad<decltype([](auto p) { return p; }) &&>(0));
constexpr int rref(...) { return 0; }
static_assert(rref(S{}) == 0);
static_assert(rref(S{}) == 0);

// A pointer to a member of the closure.
template <class T> auto memb(T) -> decltype(bad<int decltype([](auto p) { return p; })::*>(0));
constexpr int memb(...) { return 0; }
static_assert(memb(S{}) == 0);
static_assert(memb(S{}) == 0);

// A pointer to a member of its type.
template <class T> auto pointee(T) -> decltype(bad<decltype([](auto p) { return p; }) S::*>(0));
constexpr int pointee(...) { return 0; }
static_assert(pointee(S{}) == 0);
static_assert(pointee(S{}) == 0);

// Arrays.
template <class T> auto known(T) -> decltype(bad<decltype([](auto p) { return p; })[2]>(0));
constexpr int known(...) { return 0; }
static_assert(known(S{}) == 0);
static_assert(known(S{}) == 0);
template <class T> auto unknown(T) -> decltype(bad<decltype([](auto p) { return p; })[]>(0));
constexpr int unknown(...) { return 0; }
static_assert(unknown(S{}) == 0);
static_assert(unknown(S{}) == 0);

// A function type: the result and a parameter.
template <class T> auto ret(T) -> decltype(bad<decltype([](auto p) { return p; })()>(0));
constexpr int ret(...) { return 0; }
static_assert(ret(S{}) == 0);
static_assert(ret(S{}) == 0);
template <class T> auto par(T) -> decltype(bad<Fn<decltype([](auto p) { return p; })>>(0));
constexpr int par(...) { return 0; }
static_assert(par(S{}) == 0);
static_assert(par(S{}) == 0);

// A qualified class.
template <class T> auto quals(T) -> decltype(bad<const decltype([](auto p) { return p; })>(0));
constexpr int quals(...) { return 0; }
static_assert(quals(S{}) == 0);
static_assert(quals(S{}) == 0);

// A specialization over it, and one inside another.
template <class T> auto spec(T) -> decltype(bad<Box<decltype([](auto p) { return p; })>>(0));
constexpr int spec(...) { return 0; }
static_assert(spec(S{}) == 0);
static_assert(spec(S{}) == 0);
template <class T> auto nest(T) -> decltype(bad<Box<Box<decltype([](auto p) { return p; })> *>>(0));
constexpr int nest(...) { return 0; }
static_assert(nest(S{}) == 0);
static_assert(nest(S{}) == 0);

// Its member class.
template <class T> auto mem(T) -> decltype(bad<typename Box<decltype([](auto p) { return p; })>::In>(0));
constexpr int mem(...) { return 0; }
static_assert(mem(S{}) == 0);
static_assert(mem(S{}) == 0);

// A pack.
template <class T> auto pack(T) -> decltype(bad<Pack<int, decltype([](auto p) { return p; })>>(0));
constexpr int pack(...) { return 0; }
static_assert(pack(S{}) == 0);
static_assert(pack(S{}) == 0);

// The member template of a specialization over it, and of that one's class.
template <class T> auto member(T t) -> decltype(Box<decltype([](auto p) { return p; })>::fail(t));
constexpr int member(...) { return 0; }
static_assert(member(S{}) == 0);
static_assert(member(S{}) == 0);
template <class T> auto inner(T t) -> decltype(Box<decltype([](auto p) { return p; })>::In::fail(t));
constexpr int inner(...) { return 0; }
static_assert(inner(S{}) == 0);
static_assert(inner(S{}) == 0);

// Two closures of one lambda-expression: a key each, not one for both. In a
// call, not a fold: a discarded fold's operators have extents no walk reaches.
template <class X> auto opt(int) -> decltype(X::nope);
template <class X> constexpr int opt(...) { return 0; }
constexpr int sum(...) { return 0; }
template <class... Ts> auto count(Ts... ts) -> decltype(sum(opt<decltype([](Ts *) { return 0; })>(0)...), (ts.nope + ...));
constexpr int count(...) { return 0; }
static_assert(count(S{}, S{}) == 0);
static_assert(count(S{}, S{}) == 0);

// The closure of a parameter belongs to the pattern, also in a repeat: it is
// not the closure of a specialization made before it (WP-5677).
template <class T> auto pattern(T) -> decltype(bad<int(decltype([](auto p) { return p; }))>(0));
constexpr int pattern(...) { return 0; }
static_assert(pattern(S{}) == 0);
static_assert(pattern(S{}) == 0);

// In the head of a lambda whose own template is made after it.
template <class T> auto head(T t) -> decltype([]<class U, decltype([](auto p) { return p; }) N = {}>(U u) -> decltype(u.nope) {}(t));
constexpr int head(...) { return 0; }
static_assert(head(S{}) == 0);
static_assert(head(Q{}) == 0);
static_assert(head(S{}) == 0);
template <class T> auto deflt(T t) -> decltype([]<class U, class V = decltype([](U *) { return 0; })>(U u) -> decltype(u.nope) {}(t));
constexpr int deflt(...) { return 0; }
static_assert(deflt(S{}) == 0);
static_assert(deflt(S{}) == 0);

// In the type of a parameter, called there.
template <class X> auto take(X x) -> decltype(x.nope);
template <class T> auto parm(T t, decltype(take([](auto p) { return [](auto q) { return q; }; }(t))) *p = 0) -> decltype(t.nope);
constexpr int parm(...) { return 0; }
static_assert(parm(S{}) == 0);
static_assert(parm(S{}) == 0);

// The rows of a repeat name the closure's members.
template <class T, class L> auto call(T t, L l) -> decltype(l.template operator()<T>(t).nope);
template <class T> auto member_row(T t) -> decltype(call(t, [](auto p) { return p; }));
constexpr int member_row(...) { return 0; }
static_assert(member_row(S{}) == 0);
static_assert(member_row(S{}) == 0);

// The key of the default argument, which the deduction relies on, is over the
// closure too.
template <class X> using Nope = decltype(X::nope);
template <class X, class = Nope<X>> int dflt(X);
template <class T> auto child(T) -> decltype(dflt([](auto p) { return p; }));
constexpr int child(...) { return 0; }
static_assert(child(S{}) == 0);
static_assert(child(S{}) == 0);
